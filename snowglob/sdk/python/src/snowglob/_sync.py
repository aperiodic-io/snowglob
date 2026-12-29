# SPDX-License-Identifier: Apache-2.0
"""Blocking versions of the classes in `_async.py`, which hold all the logic."""
from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor
from typing import Any, Callable, Iterator, List, Literal, Mapping, Optional, Sequence, Union

from ._async import AsyncExploration, AsyncMachine, AsyncSnowglob, AsyncStream, Data, Env
from ._http import BlockingIO, run
from .types import Branch, Checkpoint, Health, MachineInfo, Output, Repeats, Result, Service, Status, Template, Undo

#: A command, or anything that uses the machine and returns a value.
Variant = Union[str, Callable[["Machine"], Any]]


class Stream:
    """Output of a running command: iterate over it, then read `result`.

    Leaving the `with` block early stops the command."""

    def __init__(self, inner: AsyncStream) -> None:
        self._a = inner

    @property
    def result(self) -> Result:
        """Exit code and timing; `output` is empty. Available once the stream has ended."""
        return self._a.result

    def __iter__(self) -> Iterator[Output]:
        return self

    def __next__(self) -> Output:
        try:
            return run(self._a.__anext__())
        except StopAsyncIteration:
            raise StopIteration from None

    def wait(self) -> Result:
        """Discard remaining output and return the result."""
        return run(self._a.wait())

    def close(self) -> None:
        run(self._a.close())

    def __enter__(self) -> Stream:
        return self

    def __exit__(self, *_: Any) -> None:
        self.close()


class Machine:
    """A Linux machine on the server. Files, processes, working directory and exported variables stay
    between calls. Commands sent to one machine run one after another."""

    def __init__(self, inner: AsyncMachine) -> None:
        self._a = inner

    @property
    def id(self) -> str:
        return self._a.id

    @property
    def template(self) -> str:
        return self._a.template

    @property
    def created(self) -> bool:
        """False if the machine existed before."""
        return self._a.created

    @property
    def repeats_random(self) -> Optional[Sequence[Repeats]]:
        """For a fork: programs known to repeat random numbers in all copies. None says nothing: see `fork`."""
        return self._a.repeats_random

    def __repr__(self) -> str:
        return f"<{type(self).__name__} {self.id}>"

    def exec(self, command: str, *, timeout: float = 30, env: Optional[Env] = None, check: bool = False,
             label: Optional[str] = None) -> Result:
        """Run a shell command and wait for it. `env` applies to this command only. `label` is what
        `checkpoints` calls this step, instead of the command."""
        return run(self._a.exec(command, timeout=timeout, env=env, check=check, label=label))

    def stream(self, command: str, *, timeout: float = 30, env: Optional[Env] = None,
               label: Optional[str] = None) -> Stream:
        """Run a shell command and iterate over its output as it appears."""
        return Stream(self._a.stream(command, timeout=timeout, env=env, label=label))

    def rpc(self, code: Optional[str] = None, *, payload: Optional[str] = None, timeout: float = 30,
            env: Optional[Env] = None, check: bool = False, label: Optional[str] = None) -> Result:
        """Run Python in the machine's resident interpreter, which saves starting one.

        `code` gets fresh globals each time. `payload` calls the `handler(payload)` that the last such
        code, or /work/handler.py, defined."""
        return run(self._a.rpc(code, payload=payload, timeout=timeout, env=env, check=check, label=label))

    def write(self, path: str, data: Data) -> int:
        """Write a file below /work, creating directories. Returns its size."""
        return run(self._a.write(path, data))

    def read(self, path: str) -> bytes:
        """Read a file below /work."""
        return run(self._a.read(path))

    def branch(self, name: str) -> Branch:
        """Remember the machine's present state under a name, replacing an earlier one."""
        return run(self._a.branch(name))

    def checkout(self, name: str, *, fresh: Optional[Literal["strict"]] = None) -> Branch:
        """Go back to a remembered state. Unsaved changes are lost.
        `fresh="strict"` raises `Conflict` instead if a program is known to repeat random numbers."""
        return run(self._a.checkout(name, fresh=fresh))

    def delete_branch(self, name: str) -> bool:
        """Forget a remembered state; there is room for 64. False if there was none."""
        return run(self._a.delete_branch(name))

    def undo(self, *, to: Optional[int] = None, fresh: Optional[Literal["strict"]] = None) -> Undo:
        """Take back the last exec, rpc or write; or, with the id of a checkpoint, that step and all since.
        `fresh="strict"` raises `Conflict` instead if a program is known to repeat random numbers."""
        return run(self._a.undo(to=to, fresh=fresh))

    def checkpoints(self) -> List[Checkpoint]:
        """What `undo` can go back to, oldest first."""
        return run(self._a.checkpoints())

    def interrupt(self) -> bool:
        """Stop the running command, like Ctrl-C, from another thread. False if there was none."""
        return run(self._a.interrupt())

    def park(self) -> bool:
        """Put the machine to sleep, background processes included, until it is used again."""
        return run(self._a.park())

    def status(self) -> Status:
        return run(self._a.status())

    def services(self) -> List[Service]:
        """TCP ports the machine listens on."""
        return run(self._a.services())

    def wait_for_service(self, port: int, *, timeout: float = 30) -> Service:
        """Wait until the machine listens on a port."""
        return run(self._a.wait_for_service(port, timeout=timeout))

    def configure_service(self, port: int, *, sleep_through_timers: bool) -> None:
        """Choose whether timers may wake the sleeping machine while no client is connected."""
        run(self._a.configure_service(port, sleep_through_timers=sleep_through_timers))

    def stop_service(self, port: Optional[int] = None) -> int:
        """Stop the process behind a port, or behind all of them. Returns how many were stopped."""
        return run(self._a.stop_service(port))

    def fork(self, n: int = 1, *, ids: Optional[Sequence[str]] = None, branch: Optional[str] = None,
             exact: bool = False, history: bool = False, expires_after: Optional[float] = None,
             network: Optional[Mapping[str, Any]] = None, fresh: Optional[Literal["strict"]] = None) -> Forks:
        """Make `n` independent machines that start from this one's present state, or from a branch.

        `ids` names them, one machine for each id; an id that is taken raises `Conflict`. Each gets a random
        seed of its own; with `exact` they repeat this machine's random numbers. With `history` they can undo
        and check out what this machine can. `expires_after` deletes them once nobody has used them for this
        many seconds. `network` narrows what this machine may reach outside; `exact` ones reach nothing without it.
        If one cannot be made, the others are deleted again.

        A program that was running may repeat random numbers in all copies without anybody noticing, one that uses
        Rust's `rand` for example. Those that the server knows (Deno, Redis) are in `repeats_random` of the new machines, and
        `fresh="strict"` raises `Conflict` in place of making such a copy. To be safe with every program, start what needs
        secrets in the copy.

        Raises `Unsupported` if the server cannot do it; `explore` works everywhere."""
        made = run(self._a.fork(n, ids=ids, branch=branch, exact=exact, history=history, expires_after=expires_after,
                                network=network, fresh=fresh))
        return Forks([Machine(m) for m in made.machines])

    def explore(self, variants: Sequence[Variant]) -> Exploration:
        """Try each variant from the present state, one after another, and undo it again.

        A variant is a command, or a function that gets this machine; its exceptions become outcomes.
        Afterwards the machine is as it was, until `keep` picks a winner."""

        def lift(f: Callable[[Machine], Any]) -> Callable[[AsyncMachine], Any]:
            async def call(_: AsyncMachine) -> Any:
                return f(self)

            return call

        return Exploration(run(self._a.explore([v if isinstance(v, str) else lift(v) for v in variants])))

    def delete(self) -> bool:
        """Delete the machine with all its files and branches. False if it was gone already."""
        return run(self._a.delete())

    def __enter__(self) -> Machine:
        return self

    def __exit__(self, *_: Any) -> None:
        run(self._a.__aexit__())


class Exploration:
    """Outcomes of `Machine.explore`, in the order of the variants. Failed ones hold the exception."""

    #: The variants ran one after another, on one machine.
    parallel = False

    def __init__(self, inner: AsyncExploration) -> None:
        self._a = inner
        self.outcomes: List[Any] = inner.outcomes

    def keep(self, index: int) -> None:
        """Put the machine into the state that this variant left. Valid until the next `explore`."""
        run(self._a.keep(index))


class Forks:
    """Independent machines. Leaving the `with` block deletes all but the kept one."""

    #: Variants run at the same time, each on a machine of its own.
    parallel = True

    def __init__(self, machines: List[Machine]) -> None:
        self.machines = machines

    def __len__(self) -> int:
        return len(self.machines)

    def __iter__(self) -> Iterator[Machine]:
        return iter(self.machines)

    def __getitem__(self, index: int) -> Machine:
        return self.machines[index]

    def run(self, variants: Union[str, Sequence[Variant]]) -> List[Any]:
        """Run one variant on each machine, or one command on all, in parallel. Exceptions are returned."""
        vs: Sequence[Variant] = [variants] * len(self.machines) if isinstance(variants, str) else variants
        if len(vs) != len(self.machines):
            raise ValueError(f"{len(vs)} variants for {len(self.machines)} machines")

        def one(m: Machine, v: Variant) -> Any:
            try:
                return m.exec(v) if isinstance(v, str) else v(m)
            except Exception as e:
                return e

        with ThreadPoolExecutor(max_workers=max(1, len(vs))) as pool:
            return list(pool.map(one, self.machines, vs))

    def keep(self, index: int) -> Machine:
        """Delete the other machines and return this one, which is now yours to delete."""
        m = self.machines.pop(index)
        self.close()
        return m

    def close(self) -> None:
        while self.machines:
            m = self.machines.pop()._a
            run(m._quietly(m.delete()))

    def __enter__(self) -> Forks:
        return self

    def __exit__(self, *_: Any) -> None:
        self.close()


class _BlockingSnowglob(AsyncSnowglob):
    _io = BlockingIO


class Snowglob:
    """Connection to a snowglob server. Threads may share it.

    `url` and `api_key` default to $SNOWGLOB_URL and $SNOWGLOB_API_KEY. `timeout` bounds each request, retries
    included; a command's own time limit is added to it."""

    def __init__(self, url: Optional[str] = None, api_key: Optional[str] = None, *, timeout: float = 60,
                 max_retries: int = 3, ssl_context: Any = None) -> None:
        self._a = _BlockingSnowglob(url, api_key, timeout=timeout, max_retries=max_retries, ssl_context=ssl_context)

    def health(self) -> Health:
        return run(self._a.health())

    def machine(self, id: Optional[str] = None, *, template: Optional[str] = None,
                env: Optional[Env] = None, expires_after: Optional[float] = None,
                network: Optional[Mapping[str, Any]] = None) -> Machine:
        """Create a machine, or open the existing one with this id.

        As a context manager, a machine without an id of yours is deleted at the end of the block; a
        named one stays. `expires_after` deletes it once nobody has used it for this many seconds.
        `network` is what it may reach outside, of what the operator allows: {"allow": [{"preset": "pypi"}]}.
        Without it that is nothing.
        `template`, `env`, `network` and `expires_after` have no effect on a machine that exists."""
        return Machine(run(self._a.machine(id, template=template, env=env, expires_after=expires_after, network=network)))

    def attach(self, id: str) -> Machine:
        """The machine with this id, without asking the server: if there is none, its methods raise
        `NotFound`. Unlike `machine`, this never creates one. Its `template` is empty."""
        return Machine(self._a.attach(id))

    def machines(self, *, prefix: str = "") -> List[MachineInfo]:
        """All machines, or those whose id starts with `prefix`."""
        return run(self._a.machines(prefix=prefix))

    def info(self, id: str) -> MachineInfo:
        return run(self._a.info(id))

    def delete(self, id: str) -> bool:
        """Delete a machine. False if there was none."""
        return run(self._a.delete(id))

    def run(self, code: str, *, template: Optional[str] = None, timeout: float = 30, env: Optional[Env] = None,
            check: bool = False) -> Result:
        """Run Python on a fresh machine that is thrown away afterwards."""
        return run(self._a.run(code, template=template, timeout=timeout, env=env, check=check))

    def templates(self) -> List[Template]:
        return run(self._a.templates())

    def template(self, name: str) -> Template:
        return run(self._a.template(name))

    def build_template(self, name: str, image: str, *, size_mib: Optional[int] = None,
                       username: Optional[str] = None, password: Optional[str] = None, force: bool = False,
                       wait: bool = True, timeout: float = 600) -> Template:
        """Make a template from a linux/amd64 image. Credentials are for the image registry."""
        return run(self._a.build_template(name, image, size_mib=size_mib, username=username, password=password,
                                          force=force, wait=wait, timeout=timeout))

    def delete_template(self, name: str) -> bool:
        """Delete a template. False if there was none. Machines made from it live on."""
        return run(self._a.delete_template(name))

    def close(self) -> None:
        """Close idle connections. Machines stay."""
        run(self._a.close())

    def __enter__(self) -> Snowglob:
        return self

    def __exit__(self, *_: Any) -> None:
        self.close()
