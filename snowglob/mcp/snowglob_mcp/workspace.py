# SPDX-License-Identifier: Apache-2.0
"""One agent's machines: branches, checkpoints and kept output.

A *space* is what one caller may touch. Its branches are sessions of the snowglob server whose ids start with a
hash of the caller's identity and the machine's name. Neither the model nor its input can name a session:
branch names have no dots and cannot leave the prefix.

What is remembered here is only convenience: long outputs and, if the server has no ids for checkpoints, the labels
of recent ones. Losing it (a restart) loses no state of a machine.
"""
from __future__ import annotations

import asyncio
import hashlib
import json
import re
import secrets
import time
from collections import OrderedDict
from dataclasses import dataclass, field
from typing import Any, Awaitable, Callable, Dict, List, Optional, Sequence, Tuple, TypeVar

from snowglob import (APIError, AsyncMachine, AsyncSnowglob, AuthError, Checkpoint, Conflict, SnowglobError, NotFound, RateLimited, Repeats, Result,
                  Status, TransportError, Unsupported)

T = TypeVar("T")
#: The server's undo history holds this many steps (`MAX_HISTORY`).
HISTORY = 64
#: The server allows 64 named states; two are ours.
NAMED = 60
MARK = "cp/"
START, BRANCHED, BEFORE = "start", "branched", "before-rewind"
#: Copies for `compare` that we could not delete are gone after this many seconds.
COPY_EXPIRES = 600
KEPT_PER_SPACE, KEPT_IN_ALL = 16 << 20, 256 << 20


class ToolError(Exception):
    """Shown to the model. Says what is wrong and what to do next."""


@dataclass
class Config:
    template: Optional[str] = None
    #: Session that new machines are forked from.
    source: Optional[str] = None
    max_machines: int = 100
    max_branches: int = 16
    #: Machines nobody has used for this long are deleted when their owner starts another one.
    expire_hours: float = 72
    #: Refuse branches with a program that is known to repeat its random numbers.
    fresh: bool = False


@dataclass
class Step:
    """The state before one change."""

    label: str
    at: Optional[float] = None
    id: str = field(default_factory=lambda: "#" + "".join(secrets.choice("abcdefghjkmnpqrstuvwxyz23456789") for _ in range(4)))


class Branch:
    def __init__(self, name: str, machine: AsyncMachine, numbered: bool, fresh: bool = False) -> None:
        self.name, self.m = name, machine
        self.lock = asyncio.Lock()
        #: Whether the server has ids for checkpoints. Then `steps` is what it said last; otherwise it mirrors
        #: the server's undo history, and the rest of this class is about keeping it right.
        self.numbered = numbered
        #: Mirrors the server's undo history, oldest first. Trusted only while `known`.
        self.steps: List[Step] = []
        self.known = fresh

    def align(self, depth: int) -> None:
        """Make `steps` fit the history the server really has."""
        n = len(self.steps)
        if depth == n - 1 and not self.known:
            self.steps.pop()  # the last change was refused before it became a step
        elif depth < n and self.known:
            del self.steps[: n - depth]  # the server has dropped the oldest ones
        elif depth != n or (not self.known and depth == HISTORY):
            self.steps = [Step("an earlier step") for _ in range(depth)]
        self.known = True

    async def sync(self) -> Status:
        st = await self.m.status()
        if self.numbered:
            self.steps = [numbered(c) for c in await self.m.checkpoints()]
        else:
            self.align(st.checkpoints)
        return st

    async def change(self, label: str, work: Callable[[], Awaitable[T]]) -> Tuple[T, Step]:
        """Do something that the server records as one step. Hold the lock."""
        if self.numbered:
            done = await work()
            id = done.checkpoint if isinstance(done, Result) else (await self.m.checkpoints())[-1].id
            return done, Step(label, id=f"#{id}")
        if not self.known:
            await self.sync()
        step = Step(label, time.time())
        self.steps.append(step)
        del self.steps[:-HISTORY]
        try:
            return await work(), step
        except BaseException:
            self.known = False
            raise


class Space:
    def __init__(self, spaces: Spaces, owner: str, machine: str) -> None:
        self._s = spaces
        self.prefix = prefix(owner, machine)
        self.branches: Dict[str, Branch] = {}
        self.loaded = False
        #: Set when `main` has just been created, until somebody has been told.
        self.new = False
        self.lock = asyncio.Lock()
        self.outputs: OrderedDict[str, str] = OrderedDict()

    def _open(self, name: str, fresh: bool = False) -> Branch:
        return Branch(name, self._s.snowglob.attach(self.prefix + name), "checkpoints" in self._s.features, fresh)

    async def load(self, create: bool) -> None:
        async with self.lock:
            if self.loaded and self.branches:
                return
            await self._s.learn()
            found = await self._s.snowglob.machines(prefix=self.prefix)
            names = [s.session_id[len(self.prefix):] for s in sorted(found, key=lambda s: -s.age_s)]
            self.branches = {n: self.branches.get(n) or self._open(n) for n in names if not n.startswith("_")}
            if not self.branches and create:
                await self._create(self._s.config.template)
            self.loaded = True

    async def _create(self, template: Optional[str]) -> None:
        cfg, snowglob = self._s.config, self._s.snowglob
        id = f"{self.prefix}main"
        try:
            if cfg.source:
                await fork(snowglob.attach(cfg.source), [id], strict=cfg.fresh)
            else:
                await snowglob.machine(id, template=template)
        except NotFound:
            if cfg.source:
                raise ToolError("The session that new machines are copied from (--from) does not exist. You cannot "
                                "repair this; tell the user.") from None
            raise ToolError(f"There is no template {template or 'default'!r}. Leave out `template`, or ask the user "
                            "which templates exist.") from None
        b = self.branches["main"] = self._open("main", fresh=True)
        await b.m.branch(MARK + START)
        self.new = True

    def pick(self, name: Optional[str]) -> Branch:
        have = ", ".join(self.branches)
        if not self.branches:
            raise ToolError("There is no such machine: it was never started, or it has been deleted. Call start and "
                            "use the machine id that it returns.")
        if name is None:
            if len(self.branches) > 1:
                raise ToolError(f"This machine has several branches: {have}. Say which one with `branch`. "
                                "Nothing was done.")
            return next(iter(self.branches.values()))
        b = self.branches.get(name)
        if not b:
            raise ToolError(f"There is no branch {name!r}. Branches: {have}. Nothing was done.")
        return b

    def forget(self) -> None:
        """Look at the server again before the next use."""
        self.loaded = False

    async def branch(self, names: List[str], source: Optional[str]) -> Tuple[Branch, str]:
        """Returns where they come from, and what to know about them."""
        async with self.lock:
            src = self.pick(source)
            taken = [n for n in names if n in self.branches]
            if taken:
                raise ToolError(f"{', '.join(taken)} exists already. Choose other names. Nothing was done.")
            room = self._s.config.max_branches - len(self.branches)
            if len(names) > room:
                raise ToolError(f"A machine can have {self._s.config.max_branches} branches and this one has "
                                f"{len(self.branches)}. Use keep to choose one and delete the others. Nothing was done.")
            async with src.lock:
                history = self._s.history
                note = await fork(src.m, [self.prefix + n for n in names], history=history, strict=self._s.config.fresh)
                for n in names:
                    self.branches[n] = b = self._open(n, fresh=True)
                    await b.m.branch(MARK + (BRANCHED if history else START))
            return src, note

    async def keep(self, name: str) -> Tuple[List[str], List[str]]:
        """Delete all other branches. Returns the deleted ones and those that could not be."""
        async with self.lock:
            winner = self.pick(name)
            others = [b for b in self.branches.values() if b is not winner]
            done = await asyncio.gather(*(b.m.delete() for b in others), return_exceptions=True)
            failed = [b.name for b, r in zip(others, done) if isinstance(r, BaseException)]
            self.branches = {b.name: b for b in self.branches.values() if b is winner or b.name in failed}
            return [b.name for b in others if b.name not in failed], failed

    async def scratch(self, b: Branch, work: Callable[[AsyncMachine], Awaitable[T]]) -> T:
        """Work on a throwaway copy, so that looking at a branch leaves no trace in it."""
        id = f"{self.prefix}_{secrets.token_hex(6)}"
        m = self._s.snowglob.attach(id)
        try:
            async with b.lock:
                await fork(b.m, [id], expires_after=COPY_EXPIRES if "expiry" in self._s.features else None)
            return await work(m)
        finally:
            await asyncio.shield(asyncio.ensure_future(quietly(m.delete())))

    # checkpoints
    async def rewind(self, b: Branch, to: str) -> Tuple[str, int, str, str]:
        """Go back. Returns what we went back to, the number of steps undone, the way to return, and what to know."""
        async with b.lock:
            st = await b.sync()
            named = [n[len(MARK):] for n in st.branches if n.startswith(MARK)]
            at = next((i for i, s in enumerate(b.steps) if s.id == to), None)
            if at is None and to not in named:
                at = next((i for i, s in enumerate(b.steps) if s.id == f"#{to}"), None)
            if at is None and to not in named:
                raise ToolError(f"Branch {b.name} has no checkpoint {to!r}. Call rewind without `to` for the list. "
                                "Nothing was done.")
            back = BEFORE if to != BEFORE else f"{BEFORE}-2"
            await b.m.branch(MARK + back)
            if at is None:
                r = await b.m.checkout(MARK + to)
                return f"checkpoint {to!r}", 0, back, repeating(r.repeats_random)
            label, n = b.steps[at].label, len(b.steps) - at
            if b.numbered:
                u = await b.m.undo(to=int(b.steps[at].id[1:]))
                return f"before {label}", n, back, repeating(u.repeats_random)
            b.known = False
            for _ in range(n):
                u = await b.m.undo()
                if not u.reverted:
                    raise ToolError(f"The machine ran out of history on the way. To return to where you were, call "
                                    f"rewind with to={back!r}.")
            del b.steps[at:]
            b.known = True
            return f"before {label}", n, back, repeating(u.repeats_random)

    async def checkpoint(self, b: Branch, name: str) -> bool:
        """Returns whether an earlier checkpoint of this name was replaced."""
        async with b.lock:
            st = await b.sync()
            old = MARK + name in st.branches
            if not old and len(st.branches) >= NAMED:
                raise ToolError(f"Branch {b.name} has {NAMED} named checkpoints, the most possible. Use the name of one "
                                "you no longer need; rewind without `to` lists them.")
            await b.m.branch(MARK + name)
            return old

    # long outputs
    def store(self, text: str) -> str:
        id = f"out:{secrets.token_hex(3)}"
        self.outputs[id] = text
        while len(self.outputs) > 1 and sum(map(len, self.outputs.values())) > KEPT_PER_SPACE:
            self.outputs.popitem(last=False)
        self._s.trim(self)
        return id


class Spaces:
    """All spaces of one MCP server."""

    def __init__(self, snowglob: AsyncSnowglob, config: Config) -> None:
        self.snowglob, self.config = snowglob, config
        self._spaces: OrderedDict[str, Space] = OrderedDict()
        self._starting = asyncio.Lock()
        self.features: Sequence[str] = ()
        self._learned = False

    async def learn(self) -> None:
        """Ask once what the server can do."""
        if not self._learned:
            self.features = (await self.snowglob.health()).features
            self._learned = True

    @property
    def history(self) -> bool:
        """Whether a branch can take the checkpoints of its origin along."""
        return {"fork_history", "checkpoints"} <= set(self.features)

    def trim(self, keep: Space) -> None:
        held = {k: sum(map(len, s.outputs.values())) for k, s in self._spaces.items()}
        total = sum(held.values())
        for k, n in held.items():
            if total <= KEPT_IN_ALL:
                break
            if self._spaces[k] is not keep:
                self._spaces[k].outputs.clear()
                total -= n

    async def get(self, owner: str, machine: str, create: bool = False) -> Space:
        key = prefix(owner, machine)
        s = self._spaces.get(key)
        if not s:
            s = self._spaces[key] = Space(self, owner, machine)
            for k in [k for k, v in self._spaces.items() if v is not s and not busy(v)][: max(0, len(self._spaces) - 1000)]:
                del self._spaces[k]
        self._spaces.move_to_end(key)
        if not s.loaded or not s.branches:
            await s.load(create)
            if not s.branches:
                self._spaces.pop(key, None)  # guesses must not fill the memory
        return s

    async def start(self, owner: str, template: Optional[str]) -> str:
        """Make a new machine and return its id, which nobody can guess."""
        async with self._starting:
            mine: Dict[str, List[Any]] = {}
            head = prefix(owner, "").rpartition("-")[0] + "-"
            await self.learn()
            for s in await self.snowglob.machines(prefix=head):
                mine.setdefault(s.session_id.partition(".")[0], []).append(s)
            for group, sessions in list(mine.items()):
                if min(s.idle_secs for s in sessions) > self.config.expire_hours * 3600:
                    for s in sessions:
                        await self.snowglob.delete(s.session_id)
                    self._spaces.pop(group + ".", None)
                    del mine[group]
            if len(mine) >= self.config.max_machines:
                raise ToolError(f"There are already {len(mine)} machines, the most allowed. Continue with the one you "
                                "have; branch and rewind give you a clean state. Otherwise ask the user to delete some.")
            id = f"m-{secrets.token_hex(12)}"
            space = Space(self, owner, id)
            await space._create(template or self.config.template)
            space.loaded = True
            self._spaces[space.prefix] = space
            return id


def busy(s: Space) -> bool:
    return s.lock.locked() or any(b.lock.locked() for b in s.branches.values())


def prefix(owner: str, machine: str) -> str:
    def h(*parts: str) -> str:
        return hashlib.sha256(json.dumps(parts).encode()).hexdigest()

    return f"mcp-{h(owner)[:12]}-{h(owner, machine)[:16]}."


async def quietly(work: Awaitable[Any]) -> None:
    try:
        await work
    except SnowglobError:
        pass


def numbered(c: Checkpoint) -> Step:
    """Labels of ours are used as they are; others are commands or paths."""
    label = c.label.replace("\n", " ")
    if c.op == "write":
        label = f"writing {label[6:] if label.startswith('/work/') else label}"
    elif not label.startswith(("`", "sql `")):
        label = f"`{label[:60]}`"
    return Step(label, c.at_unix_ms / 1000, f"#{c.id}")


def repeating(l: Optional[Sequence[Repeats]]) -> str:
    names = ", ".join(sorted({p.program for p in l or ()}))
    return (f" Note: {names} goes on with the same random numbers as before and as in every other branch. If it makes keys, tokens or ids, "
            "start it again." if names else "")


async def fork(m: AsyncMachine, ids: List[str], history: bool = False, expires_after: Optional[float] = None,
               strict: bool = False) -> str:
    """Returns what to know about the copies."""
    try:
        forks = await m.fork(ids=ids, history=history, expires_after=expires_after, fresh="strict" if strict else None)
        return repeating(forks.machines[0].repeats_random)
    except Conflict as e:
        if "random numbers" not in e.message:
            raise
        raise ToolError(f"Refused, because this MCP server was started with --fresh: {e.message.split(':')[0]}. Stop it, branch, and "
                        "start it again in each branch. Nothing was done.") from None
    except Unsupported as e:
        if "'fresh'" in e.message:
            raise ToolError("This snowglob server cannot tell which programs repeat their random numbers, so this MCP server must be started "
                            "without --fresh. You cannot repair this; tell the user. Nothing was done.") from None
        raise ToolError("This snowglob server cannot fork machines yet, so branch and compare do not work. Try one variant "
                        "at a time instead: checkpoint, change something, look at it, rewind.") from None


def explain(e: BaseException, step: Optional[str] = None) -> str:
    """What the model should know about a failure, and do. Session ids are nobody's business."""
    again = f" If it did run and you do not want that, call rewind with to={step!r}." if step else ""
    if isinstance(e, AuthError):
        return "The snowglob server refused this MCP server's API key. You cannot repair this; tell the user to check SNOWGLOB_API_KEY."
    if isinstance(e, RateLimited):
        return f"The snowglob server is busy. Nothing was done. Try again in {max(1, round(e.retry_after or 1))} s."
    if isinstance(e, TransportError):
        if not e.sent:
            return "The snowglob server cannot be reached. Nothing was done. Try once more, then tell the user."
        return ("The connection to the snowglob server broke before the answer came, so this may or may not have happened. "
                "Check the state before you repeat it: rewind without `to` lists the steps that were done." + again)
    if isinstance(e, Conflict):
        return f"The snowglob server refused: {scrub(e.message)}."
    if isinstance(e, APIError):
        if "still building" in e.message:
            return "The snowglob server is still preparing the image for new machines. Nothing was done. Try again in 10 s; if it lasts, tell the user."
        if e.status == 503:
            return (f"The snowglob server did not finish this: {scrub(e.message)}. It may or may not have happened. "
                    "Check the state before you repeat it." + again)
        what = "Something is wrong with the snowglob server" if e.status >= 500 else "The snowglob server refused"
        return f"{what}: {scrub(e.message)}."
    return f"The snowglob server gave an answer that makes no sense: {scrub(str(e))[:200]}."


def scrub(s: str) -> str:
    return re.sub(r"\bmcp-[0-9a-f]{12}-[0-9a-f]{16}\.([\w-]+)", r"\1", s).rstrip(".")
