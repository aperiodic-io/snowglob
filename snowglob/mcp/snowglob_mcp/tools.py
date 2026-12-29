# SPDX-License-Identifier: Apache-2.0
"""What the model sees: the tools, their descriptions and the wording of their results.

Rules: the first line of a result says how it went and names the checkpoint to go back to. Our own remarks come
before the machine's output, never after, so that output cannot pass for one. Every error says whether something
was done and what to do next.
"""
from __future__ import annotations

import asyncio
import difflib
import posixpath
import re
import shlex
import time
from typing import Any, Awaitable, Callable, Dict, List, Optional, Tuple

from snowglob import APIError, AsyncMachine, SnowglobError, NotFound, Result, TooLarge, TransportError

from .shell import Pipes
from .text import Page, clean, clip, count, cut, lines_of, page, size
from .workspace import BRANCHED, MARK, START, Branch, Space, Spaces, Step, ToolError, explain

MAX_TIMEOUT = 600
#: Many clients give up on a call after 60 s.
TIMEOUT = 45
MAX_COMMAND = 100_000

Schema = Dict[str, Any]


def text(description: str, **more: Any) -> Schema:
    return {"type": "string", "description": description, **more}


def integer(description: str, low: int, high: int, default: int) -> Schema:
    return {"type": "integer", "description": description, "minimum": low, "maximum": high, "default": default}


NAME = "^[a-z0-9][a-z0-9-]{0,23}$"
BRANCH = text("Branch to work on. Needed only if the machine has more than one.", pattern=NAME)
BRANCHES = {"type": "array", "items": {"type": "string", "pattern": NAME}, "minItems": 1, "maxItems": 16, "uniqueItems": True,
            "description": "In place of `branch`: do this on each."}
MACHINE = text("Machine id returned by start.", pattern="^m-[0-9a-f]{24}$")
SECONDS = integer("Stop it after this many seconds.", 1, MAX_TIMEOUT, TIMEOUT)

INTRO = """A private Linux machine that you can rewind and branch.
- Files, running processes, shell variables, the current directory and databases in the machine belong together: checkpoint, rewind and branch cover all of them.
- A checkpoint is made before every run, write_file and sql. Results show it as `undo: #17`; rewind with to="#17" takes that step and everything after it back. So try things, and rewind instead of cleaning up.
- To try alternatives, make a branch for each, work in them (run, write_file and sql take several `branches` at once), compare them, and keep one.
- Only what is inside the machine can be taken back, not requests it sent to other computers."""


class Tool:
    def __init__(self, name: str, title: str, description: str, properties: Dict[str, Schema], required: List[str],
                 *, read_only: bool = False, destructive: bool = False, idempotent: bool = False) -> None:
        self.name, self.title, self.description = name, title, description
        self.properties, self.required = properties, required
        self.hints = {"readOnlyHint": read_only, "openWorldHint": False}
        if not read_only:
            self.hints.update(destructiveHint=destructive, idempotentHint=idempotent)


TOOLS = [
    Tool("run", "Run a command",
         "Run a shell command (sh) and return its exit code and output, stdout and stderr together. The current directory "
         "and exported variables carry over to the next call. There is no terminal and no input: use flags like -y. Long "
         "output is shortened; the result says how to read the rest, so there is no need for tail or head. Start servers in the background: "
         "`nohup CMD >/work/log 2>&1 &`.",
         {"command": text("The command. Several lines are fine.", maxLength=MAX_COMMAND), "timeout_s": SECONDS, "branch": BRANCH, "branches": BRANCHES},
         ["command"], destructive=True),
    Tool("read_file", "Read a file",
         "Read a text file below /work, or the full output of an earlier call (path \"out:...\" from its result). Files "
         "elsewhere: use run with sed or cat.",
         {"path": text("Path below /work, absolute or relative to the current directory; or \"out:...\"."),
          "offset": integer("First line to read, counted from 1.", 1, 1 << 40, 1),
          "limit": integer("Number of lines.", 1, 5000, 400), "branch": BRANCH},
         ["path"], read_only=True),
    Tool("write_file", "Write or edit a file",
         "Write a text file below /work, creating directories. To edit instead of overwrite, pass in `replaces` the exact "
         "text to be replaced by `content`; it must occur exactly once in the file.",
         {"path": text("Path below /work, absolute or relative to the current directory."),
          "content": text("The new file, or the new text in place of `replaces`."),
          "replaces": text("Edit: existing text to replace, with its exact spaces and line breaks. Include enough "
                           "lines to make it unique.", minLength=1), "branch": BRANCH, "branches": BRANCHES},
         ["path", "content"], destructive=True, idempotent=True),
    Tool("sql", "Query Postgres",
         "Run SQL in the machine's Postgres and return CSV; NULL is written as NULL. Several statements run as one "
         "transaction unless they contain BEGIN or COMMIT. Each call is a new connection: SET and temporary tables do not "
         "carry over. psql commands such as \\d work on their own. Add LIMIT when you explore.",
         {"query": text("SQL, or one psql backslash command.", minLength=1, maxLength=MAX_COMMAND),
          "database": text("Default: the one the machine is configured for.", minLength=1, maxLength=63),
          "timeout_s": SECONDS, "branch": BRANCH, "branches": BRANCHES},
         ["query"], destructive=True),
    Tool("checkpoint", "Name a checkpoint",
         "Give the present state a name that you can rewind to at any time. The automatic checkpoints cover only the "
         "last 64 steps, so use this at points worth returning to, such as \"tests pass\". An existing name is moved here.",
         {"name": text("Such as \"tests pass\".", pattern="^[A-Za-z0-9][A-Za-z0-9 _.-]{0,59}$"), "branch": BRANCH},
         ["name"], idempotent=True),
    Tool("rewind", "Rewind",
         "Take a branch back to a checkpoint: files, processes, variables, current directory and database. Without `to`, "
         "nothing changes and you get the list of checkpoints. A rewind can itself be taken back.",
         {"to": text("Checkpoint id from the `undo:` of a result, such as \"#17\" (the state before that step); a name you gave; or \"start\"."),
          "branch": BRANCH}, [], destructive=True),
    Tool("branch", "Branch",
         "Make copies of a branch as it is now, with its files, running processes and database. Each works on its own from "
         "then on, with new network ports. Without `names`, lists the branches.",
         {"names": {"type": "array", "items": {"type": "string", "pattern": NAME}, "minItems": 1, "maxItems": 15,
                    "uniqueItems": True, "description": "New branches, for example [\"fix-a\", \"fix-b\"]. Lower-case letters, digits and hyphens."},
          "from": text("Branch to copy. Needed only if the machine has more than one.", pattern=NAME)}, []),
    Tool("compare", "Compare two branches",
         "Show how branch `b` differs from branch `a`: files below a directory, and tables, columns, indexes and rows "
         "if Postgres runs there. Changes neither.",
         {"a": text("The branch to start from.", pattern=NAME), "b": text("The branch to compare with it.", pattern=NAME),
          "path": text("Directory or file to compare, absolute or relative to /work. A smaller one gives more detail.", default="/work")},
         ["a", "b"], read_only=True),
    Tool("keep", "Keep one branch",
         "Choose a branch and delete all others for good, with their checkpoints. It keeps its name and becomes the only branch, "
         "so later calls need no `branch`.",
         {"branch": text("The branch to keep.", pattern=NAME)}, ["branch"], destructive=True, idempotent=True),
]


def start_tool(templates: List[str], hours: float) -> Tool:
    props = {}
    if templates:
        props["template"] = text("What the machine contains.", enum=templates, default=templates[0])
    return Tool("start", "Start a machine",
                "Start a new Linux machine and return its id, which every other tool needs. Call this once per task and use the "
                f"same machine throughout. Its state stays until nobody has used it for {hours:g} hours.", props, [])


class Toolbox:
    """The tools of one server. `one_machine` leaves out `start` and the `machine` argument."""

    def __init__(self, spaces: Spaces, one_machine: bool, templates: Optional[List[str]] = None) -> None:
        self.spaces, self.one_machine = spaces, one_machine
        tools = list(TOOLS) if one_machine else [start_tool(templates or [], spaces.config.expire_hours), *TOOLS]
        self.tools: Dict[str, Tuple[Tool, Schema]] = {}
        for t in tools:
            props, required = dict(t.properties), list(t.required)
            if not one_machine and t.name != "start":
                props, required = {"machine": MACHINE, **props}, ["machine", *required]
            schema: Schema = {"type": "object", "properties": props, "additionalProperties": False}
            if required:
                schema["required"] = required
            self.tools[t.name] = (t, schema)

    @property
    def instructions(self) -> str:
        return INTRO if self.one_machine else INTRO + "\n- Call start first, once per task."

    def listing(self) -> List[Dict[str, Any]]:
        return [{"name": t.name, "title": t.title, "description": t.description, "inputSchema": schema,
                 "annotations": t.hints} for t, schema in self.tools.values()]

    async def call(self, owner: str, machine: str, name: str, args: Dict[str, Any]) -> Tuple[str, bool]:
        """Returns the text for the model, and whether the call failed. `machine` is used with `one_machine` only."""
        schema = self.tools[name][1]
        space: Optional[Space] = None
        try:
            args = check(schema, args)
            if name == "start":
                id = await self.spaces.start(owner, args.get("template"))
                return f"Started machine {id}. Pass this id as `machine` in every call. Files belong in /work.", False
            space = await self.spaces.get(owner, args.pop("machine", machine), create=self.one_machine)
            many = args.pop("branches", None)
            if many is None:
                out, bad = await getattr(self, f"do_{name}")(space, **{k + "_" * (k == "from"): v for k, v in args.items()})
            else:
                out, bad = await self.each(space, name, many, args)
            if self.one_machine and space.new:
                out = f"(This is a new machine; nothing had been done in it before.)\n{out}"
            space.new = False
            return out, bad
        except (ToolError, SnowglobError) as e:
            return self.failure(space, e), True

    @staticmethod
    def failure(space: Optional[Space], e: Exception) -> str:
        if isinstance(e, ToolError):
            return str(e)
        if space and isinstance(e, (NotFound, TransportError)):
            space.forget()
        if isinstance(e, NotFound) and gone(e):
            return "The branch or machine was deleted while you were using it. Call branch without `names` to see what is left."
        return explain(e, getattr(e, "step", None))

    async def each(self, space: Space, name: str, branches: List[str], args: Dict[str, Any]) -> Tuple[str, bool]:
        """One call on several branches. They fail separately, and each part says which it is."""
        if "branch" in args:
            raise ToolError("Give either `branch` or `branches`. Nothing was done.")
        for b in branches:
            space.pick(b)  # all exist, or nothing is done

        async def one(b: str) -> Tuple[str, bool]:
            try:
                out, bad = await getattr(self, f"do_{name}")(space, branch=b, **args)
                return out, bad
            except (ToolError, SnowglobError) as e:
                return f"[failed on {b}]\n{self.failure(space, e)}", True

        done = await asyncio.gather(*map(one, branches))
        parts: List[str] = []
        seen: Dict[str, str] = {}
        for b, (out, _) in zip(branches, done):
            head, _, body = out.partition("\n")
            if len(body) > 200 and body in seen:
                body = f"(the same as on {seen[body]})"
            seen.setdefault(body, b)
            parts.append(f"{head}\n{body}" if body else head)
        return "\n\n".join(parts), any(bad for _, bad in done)

    # Each returns (text, failed).
    async def do_run(self, space: Space, command: str, timeout_s: int = TIMEOUT, branch: Optional[str] = None) -> Tuple[str, bool]:
        b = space.pick(branch)
        line = next(iter(command.strip().splitlines()), "").strip()
        if not line:
            raise ToolError("`command` is empty. Nothing was done.")
        pipes = Pipes(command)
        r, step = await self.exec(b, f"`{cut(line, 60)}`", pipes.command, timeout_s)
        output, hidden = pipes.read(r.output)
        notes = hidden if r.exit_code == 0 and not r.error else []
        if r.timed_out:
            notes.append(f"Stopped after {timeout_s} s; what it had done until then remains. If it needs longer, raise timeout_s "
                         f"(at most {MAX_TIMEOUT}) or start it in the background with output to a file.")
        elif r.error:
            notes.append(f"It did not run to its end: {r.error}")
        elif r.exit_code == 127:
            notes.append("Exit code 127: a program was not found.")
        elif r.exit_code == 137:
            notes.append("Exit code 137: a process was killed, possibly for using too much memory.")
        status = "stopped" if r.error else f"exit {r.exit_code}"
        where = "" if r.cwd == "/work" else f", now in {r.cwd}"
        return self.show(space, f"{status} after {seconds(r)}{where}", b, step, output, notes), r.error is not None

    async def do_sql(self, space: Space, query: str, database: Optional[str] = None, timeout_s: int = TIMEOUT,
                     branch: Optional[str] = None) -> Tuple[str, bool]:
        b = space.pick(branch)
        first = " ".join(query.split())
        r, step = await self.exec(b, f"sql `{cut(first, 60)}`", psql(query, database, timeout_s), timeout_s + 5)
        out, notes = r.output, []
        if r.error or r.exit_code:
            if r.timed_out:
                notes.append(f"Stopped after {timeout_s} s. Use EXPLAIN, a smaller query, or a larger timeout_s (at most {MAX_TIMEOUT}).")
            elif r.exit_code == 127:
                notes.append("This machine has no psql, so probably no Postgres either. Install it with run, or ask the user for a "
                             "machine made from a Postgres image.")
            elif r.exit_code == 2:
                notes.append("Postgres could not be reached. If it is not running (check with run: `ps`), start it; if it has only "
                             "just been started, try again.")
            elif "statement timeout" in out:
                notes.append(f"Raise timeout_s (at most {MAX_TIMEOUT}) or make the query smaller.")
            return self.show(space, "query failed", b, step, out, notes), True
        only_names = len(lines_of(out)) == 1 and re.match(r"(?i)(select|with|table|values)\b", first)
        return self.show(space, f"{'0 rows' if only_names else 'ok'} after {seconds(r)}", b, step, out, notes), False

    async def exec(self, b: Branch, label: str, command: str, timeout: float) -> Tuple[Result, Step]:
        async with b.lock:
            step: List[Step] = []

            async def work() -> Result:
                step.extend(b.steps[-1:] if not b.numbered else [])
                # Servers without checkpoints have no use for a label, and may refuse it.
                return await b.m.exec(command, timeout=timeout, label=label if b.numbered else None)

            try:
                return await b.change(label, work)
            except TransportError as e:
                if step:
                    e.step = step[0].id  # type: ignore[attr-defined]
                raise

    def show(self, space: Space, head: str, b: Branch, step: Step, output: str, notes: List[str]) -> str:
        output = clean(output)
        c = clip(output)
        if c.shown:
            id = space.store(output)
            notes = [*notes, f"Shown: {c.shown}. Rest: read_file path=\"{id}\" offset={c.next}. Or filter in the command (grep, tail)."]
        on = f" on {b.name}" if len(space.branches) > 1 else ""
        return "\n".join([f"[{head}{on}; undo: {step.id}]", *notes, c.text or "(no output)"])

    async def do_read_file(self, space: Space, path: str, offset: int = 1, limit: int = 400,
                           branch: Optional[str] = None) -> Tuple[str, bool]:
        if path.startswith("out:"):
            if path not in space.outputs:
                raise ToolError(f"{path} is no longer kept. Run the command again and send its output to a file in /work.")
            return paged(path, page(space.outputs[path], offset, limit)), False
        b = space.pick(branch)
        path = await self.find(b, path)
        s = await self.load(b, path)
        if not s:
            return f"[{path}: empty]", False
        return paged(path, page(s, offset, limit)), False

    @staticmethod
    async def find(b: Branch, path: str) -> str:
        """The absolute path of a file, seen from the current directory as in a shell."""
        if not path or path.endswith("/") or "\0" in path:
            raise ToolError(f"{path!r} is not a file. Nothing was done.")
        full = path if path.startswith("/") else f"{(await b.m.status()).cwd}/{path}"
        full = posixpath.normpath(full)
        if not full.startswith("/work/"):
            raise ToolError(f"{full} is outside /work, where this tool cannot go. Use run, for example `sed -n '1,200p' "
                            f"{shlex.quote(full)}` to read it. Nothing was done.")
        return full

    async def load(self, b: Branch, path: str) -> str:
        q = shlex.quote(path)
        try:
            raw = await b.m.read(path)
        except TooLarge:
            raise ToolError(f"{path} is larger than 1 MiB. Look at parts of it with run: `grep -n PATTERN {q}` or "
                            f"`sed -n '1,200p' {q}`.") from None
        except NotFound as e:
            if gone(e):
                raise
            raise ToolError(f"{path} does not exist on branch {b.name}. Find it with run: `find /work -name ...`.") from None
        except APIError as e:
            if e.status != 400:
                raise
            raise ToolError(f"{path} cannot be read ({e.message}). Is it a directory? List it with run: `ls -la {q}`.") from None
        try:
            if b"\0" in raw[:8000]:
                raise ValueError
            return raw.decode()
        except ValueError:
            raise ToolError(f"{path} is a binary file or not UTF-8 ({size(len(raw))}). Examine it with run: `file {q}` or "
                            f"`od -c {q} | head`.") from None

    async def do_write_file(self, space: Space, path: str, content: str, replaces: Optional[str] = None,
                            branch: Optional[str] = None) -> Tuple[str, bool]:
        b = space.pick(branch)
        async with b.lock:
            path = await self.find(b, path)
            new, note = content, ""
            if replaces is not None:
                old = await self.load(b, path)
                n = old.count(replaces)
                if n != 1:
                    raise ToolError(self.no_match(path, old, replaces, n))
                at = old.index(replaces)
                new = old[:at] + content + old[at + len(replaces):]
                note = f", changed at line {old.count(chr(10), 0, at) + 1}"
            if len(new.encode("utf-8", "replace")) > 1 << 20:
                raise ToolError("Files written this way can have at most 1 MiB. Create it with run instead. Nothing was done.")
            try:
                _, step = await b.change(f"writing {cut(path[6:], 60)}", lambda: b.m.write(path, new.encode("utf-8", "replace")))
            except APIError as e:
                if e.status != 400:
                    raise
                raise ToolError(f"{path} could not be written ({e.message}). Is it a directory, or is a file in the way? Look "
                                "with run: `ls -la`.") from None
        on = f" on {b.name}" if len(space.branches) > 1 else ""
        return f"[wrote {path}, {count(len(lines_of(new)), 'line')}{note}{on}; undo: {step.id}]", False

    @staticmethod
    def no_match(path: str, old: str, text: str, n: int) -> str:
        if n:
            at = -1
            lines: List[str] = []
            while len(lines) < 5 and (at := old.find(text, at + 1)) >= 0:
                lines.append(str(old.count("\n", 0, at) + 1))
            return (f"The text in `replaces` occurs {n} times in {path} (lines {', '.join(lines)}{', ...' if n > 5 else ''}). Include "
                    "more of the lines around it. Nothing was done.")
        hint = "Read the file again and copy the text exactly, including spaces."
        if "\r\n" in old and "\r\n" not in text and old.replace("\r\n", "\n").count(text):
            hint = "The file has Windows line endings (\\r\\n). Use them in `replaces` and `content`."
        elif " ".join(text.split()) in " ".join(old.split()):
            hint = "The same words are there with different spaces, tabs or line breaks. Read the file again and copy them exactly."
        return f"The text in `replaces` does not occur in {path}. {hint} Nothing was done."

    async def do_checkpoint(self, space: Space, name: str, branch: Optional[str] = None) -> Tuple[str, bool]:
        b = space.pick(branch)
        moved = await space.checkpoint(b, name)
        return f"[checkpoint \"{name}\" {'moved to' if moved else 'made at'} the present state of {b.name}]", False

    async def do_rewind(self, space: Space, to: Optional[str] = None, branch: Optional[str] = None) -> Tuple[str, bool]:
        b = space.pick(branch)
        if to is not None:
            what, n, back, note = await space.rewind(b, to)
            undone = f", {count(n, 'step')} taken back" if n else ""
            return f"[{b.name} is back at {what}{undone}. To return: rewind to=\"{back}\"]{note}", False
        async with b.lock:
            st = await b.sync()
        named = [f"  {name[len(MARK):]}" for name in st.branches if name.startswith(MARK)]
        now = time.time()
        steps = [f"  {s.id}  before {s.label}{f', {ago(now - s.at)}' if s.at else ''}" for s in reversed(b.steps[-20:])]
        more = [f"  ({len(b.steps) - 20} older ones not shown)"] if len(b.steps) > 20 else []
        return "\n".join([f"Checkpoints of {b.name}, current directory {st.cwd}. Nothing was changed.",
                          "Before each step, latest first:", *(steps or ["  none"]), *more, "Named:", *(named or ["  none"])]), False

    async def do_branch(self, space: Space, names: Optional[List[str]] = None, from_: Optional[str] = None) -> Tuple[str, bool]:
        if not names:
            space.forget()
            await space.load(False)
            if not space.branches:
                space.pick(None)
            return f"Branches: {', '.join(space.branches)}. Nothing was changed.", False
        src, note = await space.branch(names, from_)
        old = (f'In the new ones, rewind to="{BRANCHED}" returns to this moment; earlier checkpoints were copied too.' if self.spaces.history else
               f'In the new ones, rewind to="{START}" returns to this moment; earlier checkpoints stay with {src.name}.')
        return (f"[made {', '.join(names)} from {src.name}. There are now {len(space.branches)} branches: "
                f"{', '.join(space.branches)}. Say which one with `branch` from now on. {old}]{note}"), False

    async def do_keep(self, space: Space, branch: str) -> Tuple[str, bool]:
        gone, failed = await space.keep(branch)
        if failed:
            return f"Deleted {', '.join(gone) or 'nothing'}, but {', '.join(failed)} could not be deleted. Call keep again.", True
        return f"[kept {branch}" + (f", deleted {', '.join(gone)}" if gone else ", there was no other branch") + "]", False

    async def do_compare(self, space: Space, a: str, b: str, path: str = "/work") -> Tuple[str, bool]:
        if a == b:
            raise ToolError("`a` and `b` are the same branch. To see what you changed since a checkpoint, make a branch, rewind "
                            "it, and compare the two.")
        x, y = space.pick(a), space.pick(b)
        if "\0" in path or not path:
            raise ToolError("`path` must be a directory or file, such as /work/src.")
        root = path if path.startswith("/") else f"/work/{path}"
        parts: List[str] = []

        async def both(work: Callable[[AsyncMachine], Awaitable[Any]]) -> Tuple[Any, Any]:
            l, r = await asyncio.gather(work(pair[0]), work(pair[1]))
            return l, r

        async def look(m: AsyncMachine) -> None:
            pair.append(m)
            if len(pair) == 1:
                await space.scratch(y, look)
                return
            summary, details = await files(both, a, b, root)
            parts.extend([*summary, *await database(both, a, b), *details])

        pair: List[AsyncMachine] = []
        await space.scratch(x, look)
        out = "\n".join(parts)
        c = clip(out, 6_000, 6_000)
        note = f"\nShown: {c.shown}. Rest: read_file path=\"{space.store(out)}\" offset={c.next}. Or compare a smaller `path`." if c.shown else ""
        return f"[{b} compared with {a}; - is {a}, + is {b}]{note}\n{c.text}", False


def gone(e: NotFound) -> bool:
    """Whether the machine is missing, rather than a file or a named state in it."""
    return e.message.startswith("no session named") or e.message == "session was deleted"


def paged(path: str, p: Page) -> str:
    if p.first > p.total:
        return f"[{path} has only {count(p.total, 'line')}]"
    if (p.first, p.last) == (1, p.total):
        head = f"[{path}, {count(p.total, 'line')}]"
    else:
        rest = f"; next: offset={p.last + 1}" if p.last < p.total else ", the end"
        head = f"[{path}, lines {p.first}-{p.last} of {p.total}{rest}]"
    return f"{head}\n{p.text}"


def seconds(r: Result) -> str:
    s = r.exec_ns / 1e9
    return f"{s * 1000:.0f} ms" if s < 1 else f"{s:.1f} s"


def ago(s: float) -> str:
    return f"{s:.0f} s ago" if s < 100 else f"{s / 60:.0f} min ago" if s < 6000 else f"{s / 3600:.0f} h ago"


DB = '"${PGDATABASE:-${POSTGRES_DB:-$PGUSER}}"'
PSQL = r'''command -v psql >/dev/null || exit 127
export PGUSER="${PGUSER:-${POSTGRES_USER:-postgres}}" PGPASSWORD="${PGPASSWORD:-$POSTGRES_PASSWORD}"
export PGOPTIONS="$PGOPTIONS -c statement_timeout=%d" PGCONNECT_TIMEOUT=5
psql -X -w --csv -P null=NULL -v ON_ERROR_STOP=1 -d %s '''


def psql(query: str, database: Optional[str], timeout: int) -> str:
    db = shlex.quote(database) if database else DB
    # In parentheses, so that the variables do not stay in the session.
    return f"({PSQL % (timeout * 1000, db)} -c {shlex.quote(query)})"


# compare
Both = Callable[[Callable[[AsyncMachine], Awaitable[Any]]], Awaitable[Tuple[Any, Any]]]
SKIP = ("node_modules", ".git", "__pycache__", ".venv", "venv", ".mypy_cache", ".pytest_cache")
MAX_FILES, MAX_DIFFS = 100, 20
FILE_BYTES = 100_000


async def files(both: Both, a: str, b: str, root: str) -> Tuple[List[str], List[str]]:
    """What differs, and the differences of text files that both have."""
    q = shlex.quote(root)
    skip = " -o ".join(f"-name {n}" for n in SKIP)

    async def tree(m: AsyncMachine) -> Dict[str, str]:
        r = await m.exec(f"[ -e {q} ] || exit 44; find {q} -type d \\( {skip} \\) -prune -o -type f -exec sha256sum {{}} + ; "
                         f"echo; find {q} -type d \\( {skip} \\) -prune -o -type l -print | while IFS= read -r f; do "
                         "echo \"-> $(readlink \"$f\")  $f\"; done", timeout=60)
        if r.exit_code == 44:
            return {}
        if r.error:
            raise ToolError(f"Comparing {root} took too long. Choose a smaller `path`.")
        out: Dict[str, str] = {}
        for line in r.output.split("\n"):
            h, sep, f = line.partition("  ")
            if sep and (len(h) == 64 or h.startswith("-> ")):
                out[f] = h
        return out

    x, y = await both(tree)
    if not x and not y:
        return [f"Files: nothing below {root} in either branch."], []
    changed = sorted(f for f in x.keys() | y.keys() if x.get(f) != y.get(f))
    if not changed:
        return [f"Files: no differences below {root} ({', '.join(SKIP[:3])} and the like not compared)."], []
    out = [f"Files: {count(len(changed), 'difference')} below {root} ({', '.join(SKIP[:3])} and the like not compared)"]
    for f in changed[:MAX_FILES]:
        out.append(f"  {'only in ' + b if f not in x else 'only in ' + a if f not in y else 'changed'}: {f}")
    if len(changed) > MAX_FILES:
        out.append(f"  and {len(changed) - MAX_FILES} more")
    both_have = [f for f in changed if len(x.get(f, "")) == len(y.get(f, "")) == 64]
    details: List[str] = []
    for f in both_have[:MAX_DIFFS]:
        async def read(m: AsyncMachine, f: str = f) -> str:
            return (await m.exec(f"[ ! -f {shlex.quote(f)} ] || head -c {FILE_BYTES + 1} {shlex.quote(f)}", timeout=20)).output

        l, r = await both(read)
        if "\0" in l[:8000] + r[:8000] or "\ufffd" in l[:8000] + r[:8000]:
            continue
        if max(len(l), len(r)) > FILE_BYTES:
            details.append(f"(no details for {f}: larger than {size(FILE_BYTES)})")
            continue
        details += unified(l, r, f"{a}:{f}", f"{b}:{f}")
    if len(both_have) > MAX_DIFFS:
        details.append(f"(details for the first {MAX_DIFFS} changed files only)")
    return out, details


def unified(l: str, r: str, a: str, b: str) -> List[str]:
    return [cut(s, 400) for s in difflib.unified_diff(lines_of(l), lines_of(r), a, b, lineterm="", n=2)]


OURS = "n.nspname !~ '^pg_' AND n.nspname <> 'information_schema'"
SCHEMA = f"""SELECT format('table %I.%I: %I %s%s%s', n.nspname, c.relname, a.attname, format_type(a.atttypid, a.atttypmod),
  CASE WHEN a.attnotnull THEN ' not null' ELSE '' END, coalesce(' default ' || pg_get_expr(d.adbin, d.adrelid), ''))
FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped
LEFT JOIN pg_attrdef d ON d.adrelid = c.oid AND d.adnum = a.attnum
WHERE c.relkind IN ('r', 'p', 'v', 'm', 'f') AND {OURS}
UNION ALL SELECT format('index %s', pg_get_indexdef(i.indexrelid)) FROM pg_index i JOIN pg_class c ON c.oid = i.indrelid
  JOIN pg_namespace n ON n.oid = c.relnamespace WHERE {OURS}
UNION ALL SELECT format('constraint %I.%I %I: %s', n.nspname, c.relname, k.conname, pg_get_constraintdef(k.oid)) FROM pg_constraint k
  JOIN pg_class c ON c.oid = k.conrelid JOIN pg_namespace n ON n.oid = c.relnamespace WHERE {OURS}
ORDER BY 1"""
# One query per table, run by \\gexec: the name, the number of rows, and a sum of hashes that ignores their order.
ROWS = f"""SELECT format('SELECT %L, count(*), coalesce(sum(hashtextextended(t::text, 0)), 0) FROM ONLY %I.%I t', format('%I.%I', n.nspname, c.relname), n.nspname, c.relname)
FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE c.relkind = 'r' AND {OURS} ORDER BY 1 \\gexec
"""


async def database(both: Both, a: str, b: str) -> List[str]:
    async def schema(m: AsyncMachine) -> Optional[List[str]]:
        r = await m.exec(f"({PSQL % (20_000, DB)} -tA -c {shlex.quote(SCHEMA)}) 2>/dev/null", timeout=30)
        return lines_of(r.output) if r.success else None

    async def rows(m: AsyncMachine) -> Optional[Dict[str, List[str]]]:
        r = await m.exec(f"({PSQL % (30_000, DB)} -tA -f - <<'SNOWGLOB_SQL'\n{ROWS}SNOWGLOB_SQL\n) 2>/dev/null", timeout=40)
        return {w[0]: w[1:] for w in (line.rsplit("|", 2) for line in lines_of(r.output))} if r.success else None

    l, r = await both(schema)
    if l is None and r is None:
        return []
    if l is None or r is None:
        return [f"Database: Postgres answers in {b if l is None else a} only."]
    out = [s for s in unified("\n".join(l), "\n".join(r), "a", "b")[2:] if s[0] in "+-"]
    x, y = await both(rows)
    if x is None or y is None:
        out.append("(rows not compared: it took too long. Compare with sql on each branch.)")
    else:
        for t in sorted(x.keys() | y.keys()):
            p, q = x.get(t), y.get(t)
            if p != q:
                if not p or not q:
                    out.append(f"rows {t}: only in {b if not p else a}, {(q or p or ['?'])[0]}")
                elif p[0] == q[0]:
                    out.append(f"rows {t}: {p[0]} in both, but with different contents")
                else:
                    out.append(f"rows {t}: {p[0]} in {a}, {q[0]} in {b}")
    return ["Database: " + (count(len(out), "difference") if out else "no differences in tables, columns, indexes, constraints and rows"), *out]


# arguments
def check(schema: Schema, args: Dict[str, Any]) -> Dict[str, Any]:
    """Validate against the part of JSON Schema that we use. Numbers in strings are common and forgiven."""
    props: Dict[str, Schema] = schema["properties"]
    takes = ", ".join(props) or "no arguments"
    out: Dict[str, Any] = {}

    def fail(why: str) -> ToolError:
        return ToolError(f"{why} Nothing was done.")

    for k, v in args.items():
        s = props.get(k)
        if s is None:
            raise fail(f"There is no argument `{k}`. This tool takes: {takes}.")
        if v is None and k not in schema.get("required", []):
            continue
        if s["type"] == "integer":
            if isinstance(v, str) and re.fullmatch(r"\d{1,15}", v) or isinstance(v, float) and v.is_integer():
                v = int(v)
            if isinstance(v, bool) or not isinstance(v, int) or not s["minimum"] <= v <= s["maximum"]:
                raise fail(f"`{k}` must be a whole number from {s['minimum']} to {s['maximum']}.")
        items = v if s["type"] == "array" else [v]
        if s["type"] == "array":
            if not isinstance(v, list) or not s["minItems"] <= len(v) <= s["maxItems"] or len(set(map(str, v))) < len(v):
                raise fail(f"`{k}` must be a list of {s['minItems']} to {s['maxItems']} different names.")
            s = s["items"]
        if s["type"] == "string":
            for i in items:
                if not isinstance(i, str):
                    raise fail(f"`{k}` must be text.")
                if "enum" in s and i not in s["enum"]:
                    raise fail(f"`{k}` must be one of: {', '.join(s['enum'])}.")
                if "pattern" in s and not re.fullmatch(s["pattern"], i):
                    raise fail(f"`{k}` is not valid: {i[:80]!r}. " + (
                        "Use the id that start returned." if k == "machine" else
                        "Use up to 60 letters, digits, spaces and . _ -" if k == "name" else
                        "Use up to 24 lower-case letters, digits and hyphens."))
                if not s.get("minLength", 0) <= len(i) <= s.get("maxLength", 1 << 30):
                    raise fail(f"`{k}` must have {s.get('minLength', 0)} to {s.get('maxLength', 'any number of')} characters.")
                if "\0" in i and k in ("command", "query"):
                    raise fail(f"`{k}` contains a zero byte.")
        out[k] = v
    missing = [k for k in schema.get("required", []) if k not in out]
    if missing:
        more = " Call start to get one." if missing == ["machine"] else ""
        raise fail(f"`{'`, `'.join(missing)}` is missing.{more} This tool takes: {takes}.")
    return out
