# SPDX-License-Identifier: Apache-2.0
"""The client. `_sync.py` puts a blocking face on it."""
from __future__ import annotations

import asyncio
import json
import math
import os
import random
import re
import secrets
import ssl
import time
from types import TracebackType
from typing import Any, AsyncIterator, Awaitable, Callable, Dict, Iterator, List, Literal, Mapping, Optional, Sequence, Type, Union
from urllib.parse import quote, urlencode

from ._http import IO, AsyncIO, Pool, Response
from .errors import (APIError, SnowglobError, NotFound, RateLimited, RequestTimeout, ServerError, TransportError,
                     Unsupported, api_error)
from .types import (Branch, Checkpoint, Health, MachineInfo, Output, Repeats, Result, Service, Status, Template, Undo, make)

Env = Mapping[str, str]
Data = Union[bytes, bytearray, memoryview, str]
#: A command, or anything that uses the machine and returns a value.
Variant = Union[str, Callable[["AsyncMachine"], Awaitable[Any]]]
VERSION = "0.1.0"
RETRY_CAP = 2.0


def drop_none(**kw: Any) -> Dict[str, Any]:
    return {k: v for k, v in kw.items() if v is not None}


def repeats(j: Mapping[str, Any]) -> Optional[List[Repeats]]:
    l = j.get("repeats_random")
    return None if l is None else [make(Repeats, p) for p in l]


def millis(timeout: float) -> int:
    if not timeout > 0:
        raise ValueError("timeout must be positive")
    return max(1, round(timeout * 1000))


def expiry(seconds: Optional[float]) -> Optional[int]:
    if seconds is not None and not 0 < seconds <= 31_536_000:
        raise ValueError("expires_after must be between 0 seconds and a year")
    return None if seconds is None else math.ceil(seconds)


def segment(name: str) -> str:
    # Dots would be resolved as directories by proxies, and an empty name is another endpoint.
    if name in ("", ".", ".."):
        raise ValueError(f"not a valid name: {name!r}")
    return quote(name, safe="")


class Core:
    """Requests, authentication and retries."""

    def __init__(self, io: IO, url: Optional[str], api_key: Optional[str], timeout: float, max_retries: int,
                 ssl_context: Optional[ssl.SSLContext]) -> None:
        url = url or os.environ.get("SNOWGLOB_URL") or "http://127.0.0.1:8787"
        key = api_key if api_key is not None else os.environ.get("SNOWGLOB_API_KEY")
        self.io, self.timeout, self.max_retries = io, timeout, max_retries
        self.pool = Pool(io, url, ssl_context)
        self.features: Sequence[str] = ()
        self.headers = [("User-Agent", f"snowglob-python/{VERSION}")]
        if key:
            if not re.fullmatch(r"[!-~]+", key):
                raise ValueError("the API key contains spaces, line breaks or non-ASCII characters")
            self.headers.append(("Authorization", f"Bearer {key}"))

    async def open(self, method: str, path: str, body: Optional[bytes] = None, *, retry: bool,
                   deadline: float, kind: str = "application/json", accept: str = "application/json",
                   first: int = 0) -> Response:
        """Send a request until it is answered with success. `retry` says that repeating it is harmless.

        A 429 or 421 is refused before anything has happened, so any request may be sent again; the
        same goes for connections that could not be opened."""
        headers = [*self.headers, ("Accept", accept)]
        if body is not None:
            headers.append(("Content-Type", kind))
        attempt = first
        while True:
            err: SnowglobError
            try:
                r = await self.pool.send(method, path, headers, body, deadline)
                if r.status < 300:
                    return r
                err = refusal(r, await r.read(), body if kind == "application/json" else None)
            except TransportError as e:
                err = e
            if attempt >= self.max_retries:
                raise err
            wait = random.uniform(0.5, 1) * min(RETRY_CAP, 0.1 * 2**attempt)
            if isinstance(err, RateLimited):
                wait = max(wait, err.retry_after or 0)
            elif isinstance(err, APIError):
                if err.status != 421 and not (retry and isinstance(err, ServerError)):
                    raise err
                wait = max(wait, err.retry_after or 0)
            elif isinstance(err, RequestTimeout) or not (retry or not getattr(err, "sent", True)):
                raise err
            if time.monotonic() + wait >= deadline:
                raise err
            await self.io.sleep(wait)
            attempt += 1

    async def raw(self, method: str, path: str, body: Optional[bytes] = None, *, retry: bool = False,
                  timeout: Optional[float] = None, kind: str = "application/json") -> bytes:
        deadline = time.monotonic() + (self.timeout if timeout is None else timeout)
        attempt = 0
        while True:
            r = await self.open(method, path, body, retry=retry, deadline=deadline, kind=kind, first=attempt)
            try:
                return await r.read()
            except TransportError as e:
                attempt += 1
                if not retry or isinstance(e, RequestTimeout) or attempt > self.max_retries:
                    raise

    async def need(self, feature: str) -> None:
        """Raise `Unsupported` unless the server announces a feature. A server that lacks it may ignore the
        argument that asks for it, and for example undo one step instead of many."""
        if feature not in self.features:
            self.features = (await self.json("GET", "/healthz", retry=True)).get("features") or ()
        if feature not in self.features:
            raise Unsupported(501, f"this server does not have {feature!r}")

    async def json(self, method: str, path: str, body: Optional[Mapping[str, Any]] = None, *, retry: bool = False,
                   timeout: Optional[float] = None) -> Dict[str, Any]:
        data = None if body is None else json.dumps(body, separators=(",", ":")).encode()
        return parse(await self.raw(method, path, data, retry=retry, timeout=timeout))


def parse(raw: bytes) -> Dict[str, Any]:
    try:
        j = json.loads(raw)
    except ValueError:
        j = None
    if not isinstance(j, dict):
        raise SnowglobError(f"the server did not answer with a JSON object: {raw[:200]!r}")
    return j


def unsupported(message: str, sent: Optional[bytes]) -> Optional[str]:
    """The field of our request that an older server does not know, if that is why it refused."""
    if not sent or "unknown field" not in message.lower():
        return None
    body = json.loads(sent)
    names = [*body, *(f"{k}.{x}" for k, v in body.items() if isinstance(v, dict) for x in v)]
    return next((n for n in names if re.search(rf"['\"`]{re.escape(n)}['\"`]", message)), None)


def refusal(r: Response, raw: bytes, sent: Optional[bytes] = None) -> APIError:
    body: Dict[str, Any] = {}
    try:
        body = parse(raw)
    except SnowglobError:
        pass
    message = body.get("error") or raw[:200].decode("utf-8", "replace").strip() or "no explanation"
    field = unsupported(str(message), sent) if r.status == 400 else None
    if field:
        return Unsupported(400, f"this server does not support {field!r}")
    after: Optional[float] = None
    for v in (r.headers.get("retry-after"), body.get("retry_after_s")):
        try:
            after = max(0.0, float(v))  # type: ignore[arg-type]
            break
        except (TypeError, ValueError):
            pass
    return api_error(r.status, str(message), after)


class AsyncStream:
    """Output of a running command: iterate over it, then read `result`.

    Leaving the `with` block early stops the command."""

    def __init__(self, machine: AsyncMachine, open_: Callable[[], Awaitable[Response]]) -> None:
        self._m, self._open = machine, open_
        self._events: Optional[AsyncIterator[Output]] = None
        self._r: Optional[Response] = None
        self._running = False
        self._result: Optional[Result] = None

    @property
    def result(self) -> Result:
        """Exit code and timing; `output` is empty. Available once the stream has ended."""
        if self._result is None:
            raise SnowglobError("the command has not finished; read the stream to its end first")
        return self._result

    async def _read(self) -> AsyncIterator[Output]:
        try:
            async with self._m._command():
                self._running = True
                self._r = r = await self._open()
                # The server enforces the time limit and sends a sign of life every 15 seconds.
                r.patience = self._m._c.timeout
                buf = bytearray()
                async for piece in r.body():
                    cut = piece.rfind(b"\n")
                    whole = len(buf) + cut
                    buf += piece
                    if cut < 0:
                        continue
                    lines = bytes(buf[:whole]).split(b"\n")
                    del buf[: whole + 1]
                    for line in lines:
                        if line.strip():
                            e = parse(line)
                            if e.get("type") == "exit":
                                self._finish(e)
                            elif isinstance(e.get("data"), str):
                                yield Output(str(e.get("type")), e["data"])
                if self._result is None:
                    raise TransportError("the stream ended before the command did")
        except GeneratorExit:
            raise  # `close` stops the command
        except BaseException:
            self._running = False
            if self._r:
                self._r.close()
            raise

    def _finish(self, e: Dict[str, Any]) -> None:
        if not isinstance(e.get("result"), dict):
            raise SnowglobError(str(e.get("error") or "the command failed"))
        self._result = Result.parse(e)
        self._running = False

    def __aiter__(self) -> AsyncIterator[Output]:
        return self

    async def __anext__(self) -> Output:
        if self._events is None:
            self._events = self._read()
        return await self._events.__anext__()

    async def wait(self) -> Result:
        """Discard remaining output and return the result."""
        async for _ in self:
            pass
        return self.result

    async def close(self) -> None:
        running, self._running = self._running, False
        if self._r:
            self._r.close()
        if self._events is not None:
            await self._events.aclose()  # type: ignore[attr-defined]
        if running and not self._m._running:
            await self._m._stop()

    async def __aenter__(self) -> AsyncStream:
        return self

    async def __aexit__(self, *_: Any) -> None:
        await self._m._io.cleanup(self.close())


class InFlight:
    """Counts a machine's commands, and stops ours if we give up on it."""

    def __init__(self, m: AsyncMachine) -> None:
        self.m = m

    async def __aenter__(self) -> None:
        self.m._running += 1

    async def __aexit__(self, kind: Optional[Type[BaseException]], e: Optional[BaseException],
                        tb: Optional[TracebackType]) -> None:
        alone = self.m._running == 1
        self.m._running -= 1
        # `interrupt` hits whatever is running, so it must be ours beyond doubt.
        gave_up = isinstance(e, (asyncio.CancelledError, KeyboardInterrupt))
        if alone and (gave_up or isinstance(e, RequestTimeout) and e.sent):
            await self.m._io.cleanup(self.m._stop())


class AsyncMachine:
    """A Linux machine on the server. Files, processes, working directory and exported variables stay
    between calls. Commands sent to one machine run one after another."""

    def __init__(self, client: AsyncSnowglob, id: str, template: str, created: bool, owned: bool) -> None:
        self.id, self.template = id, template
        #: False if the machine existed before.
        self.created = created
        #: For a fork: programs known to repeat random numbers in all copies. None says nothing: see `fork`.
        self.repeats_random: Optional[Sequence[Repeats]] = None
        self._c, self._io = client._core, client._core.io
        self._client, self._owned = client, owned
        self._path = f"/v1/sessions/{segment(id)}"
        self._running = 0
        self._depth = 0

    def __repr__(self) -> str:
        return f"<{type(self).__name__} {self.id}>"

    def _command(self) -> InFlight:
        return InFlight(self)

    async def _stop(self) -> None:
        """Interrupt our command after its caller has gone. The request may still be on its way."""
        try:
            for pause in (0, 0.05, 0.2):
                await self._io.sleep(pause)
                if self._running:
                    return  # somebody started another command
                r = await self._c.json("POST", f"{self._path}/interrupt", {}, timeout=2)
                if r.get("interrupted"):
                    return
        except SnowglobError:
            pass

    async def _run(self, op: str, body: Dict[str, Any], timeout: float) -> Result:
        async with self._command():
            body["timeout_ms"] = millis(timeout)
            r = await self._c.json("POST", f"{self._path}/{op}", body, timeout=timeout + self._c.timeout)
            return Result.parse(r)

    async def exec(self, command: str, *, timeout: float = 30, env: Optional[Env] = None,
                   check: bool = False, label: Optional[str] = None) -> Result:
        """Run a shell command and wait for it. `env` applies to this command only. `label` is what
        `checkpoints` calls this step, instead of the command; older servers ignore it or raise `Unsupported`."""
        r = await self._run("exec", drop_none(command=command, env=env and dict(env), label=label), timeout)
        return r.check() if check else r

    def stream(self, command: str, *, timeout: float = 30, env: Optional[Env] = None,
               label: Optional[str] = None) -> AsyncStream:
        """Run a shell command and iterate over its output as it appears."""
        body = json.dumps(drop_none(command=command, timeout_ms=millis(timeout), env=env and dict(env),
                                    label=label)).encode()

        def go() -> Awaitable[Response]:
            return self._c.open("POST", f"{self._path}/exec/stream", body, retry=False,
                                deadline=time.monotonic() + self._c.timeout, accept="application/x-ndjson")

        return AsyncStream(self, go)

    async def rpc(self, code: Optional[str] = None, *, payload: Optional[str] = None, timeout: float = 30,
                  env: Optional[Env] = None, check: bool = False, label: Optional[str] = None) -> Result:
        """Run Python in the machine's resident interpreter, which saves starting one.

        `code` gets fresh globals each time. `payload` calls the `handler(payload)` that the last such
        code, or /work/handler.py, defined."""
        if (code is None) == (payload is None):
            raise ValueError("pass either code or payload")
        r = await self._run("rpc", drop_none(code=code, payload=payload, env=env and dict(env), label=label), timeout)
        return r.check() if check else r

    async def write(self, path: str, data: Data) -> int:
        """Write a file below /work, creating directories. Returns its size."""
        raw = data.encode() if isinstance(data, str) else bytes(data)
        # Not repeated after a lost reply: each write is a step for `undo`.
        r = parse(await self._c.raw("PUT", self._file(path), raw, kind="application/octet-stream"))
        return int(r.get("bytes", len(raw)))

    async def read(self, path: str) -> bytes:
        """Read a file below /work."""
        return await self._c.raw("GET", self._file(path), retry=True)

    def _file(self, path: str) -> str:
        return f"{self._path}/files?{urlencode({'path': path})}"

    async def branch(self, name: str) -> Branch:
        """Remember the machine's present state under a name, replacing an earlier one."""
        return make(Branch, (await self._c.json("POST", f"{self._path}/branch", {"name": name}))["branch"])

    async def checkout(self, name: str, *, fresh: Optional[Literal["strict"]] = None) -> Branch:
        """Go back to a remembered state. Unsaved changes are lost.
        `fresh="strict"` raises `Conflict` instead if a program is known to repeat random numbers."""
        if fresh is not None:
            await self._c.need("fresh")
        j = (await self._c.json("POST", f"{self._path}/checkout", drop_none(name=name, fresh=fresh)))["branch"]
        return make(Branch, j, repeats_random=repeats(j))

    async def delete_branch(self, name: str) -> bool:
        """Forget a remembered state; there is room for 64. False if there was none."""
        await self._c.need("delete_branch")
        try:
            await self._c.json("DELETE", f"{self._path}/branches/{segment(name)}", retry=True)
            return True
        except NotFound as e:
            if e.message.startswith("no branch"):
                return False
            raise  # the machine is gone

    async def undo(self, *, to: Optional[int] = None, fresh: Optional[Literal["strict"]] = None) -> Undo:
        """Take back the last exec, rpc or write; or, with the id of a checkpoint, that step and all since.
        `fresh="strict"` raises `Conflict` instead if a program is known to repeat random numbers."""
        if fresh is not None:
            await self._c.need("fresh")
        if to is not None:
            await self._c.need("checkpoints")
        j = (await self._c.json("POST", f"{self._path}/undo", drop_none(to=to, fresh=fresh)))["undo"]
        return make(Undo, j, repeats_random=repeats(j))

    async def checkpoints(self) -> List[Checkpoint]:
        """What `undo` can go back to, oldest first."""
        await self._c.need("checkpoints")
        r = await self._c.json("GET", f"{self._path}/checkpoints", retry=True)
        return [make(Checkpoint, c) for c in r["checkpoints"]]

    async def interrupt(self) -> bool:
        """Stop the running command, like Ctrl-C. False if there was none."""
        return bool((await self._c.json("POST", f"{self._path}/interrupt", {})).get("interrupted"))

    async def park(self) -> bool:
        """Put the machine to sleep, background processes included, until it is used again."""
        return bool((await self._c.json("POST", f"{self._path}/park", {}, retry=True)).get("parked"))

    async def status(self) -> Status:
        return make(Status, (await self._c.json("GET", f"{self._path}/status", retry=True))["status"])

    async def services(self) -> List[Service]:
        """TCP ports the machine listens on."""
        r = await self._c.json("GET", f"{self._path}/services", retry=True)
        return [Service.parse(s, self._c.pool.host) for s in r["services"]]

    async def wait_for_service(self, port: int, *, timeout: float = 30) -> Service:
        """Wait until the machine listens on a port."""
        deadline = time.monotonic() + timeout
        pause = 0.02
        while True:
            for s in await self.services():
                if s.port == port:
                    return s
            if time.monotonic() + pause > deadline:
                raise RequestTimeout(f"nothing listens on port {port}")
            await self._io.sleep(pause)
            pause = min(0.5, pause * 1.5)

    async def configure_service(self, port: int, *, sleep_through_timers: bool) -> None:
        """Choose whether timers may wake the sleeping machine while no client is connected."""
        await self._c.json("PUT", f"{self._path}/services/{int(port)}",
                           {"sleep_through_timers": sleep_through_timers}, retry=True)

    async def stop_service(self, port: Optional[int] = None) -> int:
        """Stop the process behind a port, or behind all of them. Returns how many were stopped."""
        r = await self._c.json("DELETE", f"{self._path}/services/{'all' if port is None else int(port)}", retry=True)
        return int(r.get("stopped", 0))

    async def fork(self, n: int = 1, *, ids: Optional[Sequence[str]] = None, branch: Optional[str] = None,
                   exact: bool = False, history: bool = False, expires_after: Optional[float] = None,
                   network: Optional[Mapping[str, Any]] = None, fresh: Optional[Literal["strict"]] = None) -> AsyncForks:
        """Make `n` independent machines that start from this one's present state, or from a branch.

        All `n` show the same moment and cost little more than one, so ask for several at once.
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
        if isinstance(ids, str) or ids is not None and n not in (1, len(ids)):
            raise ValueError("`ids` must be a list with one id for each fork")
        # One request for all, unless the caller names them: the server stores this machine for each request.
        several = ids is None and n > 1
        names = [new_id() for _ in range(1 if several else n)] if ids is None else list(ids)
        for name in names:
            segment(name)
        expires = expiry(expires_after)
        for feature, wanted in (("fork_history", history), ("expiry", expires is not None), ("strict_fields", network is not None),
                                ("fresh", fresh is not None)):
            if wanted:
                await self._c.need(feature)
        made: List[AsyncMachine] = []
        try:
            for name in names:
                body = drop_none(session_id=name, count=n if several else None, branch=branch, exact=exact or None, history=history or None,
                                 expires_after_s=expires, network=network, fresh=fresh)
                r = await self._c.json("POST", f"{self._path}/fork", body)
                for s in r["sessions"] if several else [r]:
                    template = str(s.get("template") or self.template)
                    made.append(AsyncMachine(self._client, s["session_id"], template, True, ids is None))
                    made[-1].repeats_random = repeats(s)
        except BaseException:
            await self._io.cleanup(AsyncForks(made).close())
            raise
        return AsyncForks(made)

    async def explore(self, variants: Sequence[Variant]) -> AsyncExploration:
        """Try each variant from the present state, one after another, and undo it again.

        A variant is a command, or a function that gets this machine; its exceptions become outcomes.
        Afterwards the machine is as it was, until `keep` picks a winner."""
        tag = f"explore/{self._depth}/"
        self._depth += 1
        outcomes: List[Any] = []
        await self.branch(f"{tag}base")
        try:
            for i, v in enumerate(variants):
                try:
                    outcomes.append(await (self.exec(v) if isinstance(v, str) else v(self)))
                except Exception as e:
                    outcomes.append(e)
                await self.branch(f"{tag}{i}")
                await self.checkout(f"{tag}base")
        except BaseException:
            await self._io.cleanup(self._quietly(self.checkout(f"{tag}base")))
            raise
        finally:
            self._depth -= 1
        return AsyncExploration(self, tag, outcomes)

    async def _quietly(self, work: Awaitable[Any]) -> None:
        try:
            await work
        except SnowglobError:
            pass

    async def delete(self) -> bool:
        """Delete the machine with all its files and branches. False if it was gone already."""
        self._owned = False
        try:
            await self._c.json("DELETE", self._path, retry=True)
            return True
        except NotFound:
            return False

    async def __aenter__(self) -> AsyncMachine:
        return self

    async def __aexit__(self, *_: Any) -> None:
        if self._owned:
            await self._io.cleanup(self._quietly(self.delete()))


class AsyncExploration:
    """Outcomes of `AsyncMachine.explore`, in the order of the variants. Failed ones hold the exception."""

    #: The variants ran one after another, on one machine.
    parallel = False

    def __init__(self, machine: AsyncMachine, tag: str, outcomes: List[Any]) -> None:
        self._m, self._tag, self.outcomes = machine, tag, outcomes

    async def keep(self, index: int) -> None:
        """Put the machine into the state that this variant left. Valid until the next `explore`."""
        await self._m.checkout(f"{self._tag}{range(len(self.outcomes))[index]}")


class AsyncForks:
    """Independent machines. Leaving the `with` block deletes all but the kept one."""

    #: Variants run at the same time, each on a machine of its own.
    parallel = True

    def __init__(self, machines: List[AsyncMachine]) -> None:
        self.machines = machines

    def __len__(self) -> int:
        return len(self.machines)

    def __iter__(self) -> Iterator[AsyncMachine]:
        return iter(self.machines)

    def __getitem__(self, index: int) -> AsyncMachine:
        return self.machines[index]

    async def run(self, variants: Union[str, Sequence[Variant]]) -> List[Any]:
        """Run one variant on each machine, or one command on all, in parallel. Exceptions are returned."""
        vs: Sequence[Variant] = [variants] * len(self.machines) if isinstance(variants, str) else variants
        if len(vs) != len(self.machines):
            raise ValueError(f"{len(vs)} variants for {len(self.machines)} machines")
        work = [m.exec(v) if isinstance(v, str) else v(m) for m, v in zip(self.machines, vs)]
        out: List[Any] = await asyncio.gather(*work, return_exceptions=True)
        return out

    async def keep(self, index: int) -> AsyncMachine:
        """Delete the other machines and return this one, which is now yours to delete."""
        m = self.machines.pop(index)
        await self.close()
        return m

    async def close(self) -> None:
        while self.machines:
            m = self.machines.pop()
            await m._quietly(m.delete())

    async def __aenter__(self) -> AsyncForks:
        return self

    async def __aexit__(self, *_: Any) -> None:
        if self.machines:
            await self.machines[0]._io.cleanup(self.close())


def new_id() -> str:
    return f"m-{secrets.token_hex(8)}"


class AsyncSnowglob:
    """Connection to a snowglob server.

    `url` and `api_key` default to $SNOWGLOB_URL and $SNOWGLOB_API_KEY. `timeout` bounds each request, retries
    included; a command's own time limit is added to it. Use one client per event loop."""

    _io: Type[Any] = AsyncIO

    def __init__(self, url: Optional[str] = None, api_key: Optional[str] = None, *, timeout: float = 60,
                 max_retries: int = 3, ssl_context: Optional[ssl.SSLContext] = None) -> None:
        self._core = Core(self._io(), url, api_key, timeout, max_retries, ssl_context)

    async def health(self) -> Health:
        return make(Health, await self._core.json("GET", "/healthz", retry=True))

    async def machine(self, id: Optional[str] = None, *, template: Optional[str] = None,
                      env: Optional[Env] = None, expires_after: Optional[float] = None,
                      network: Optional[Mapping[str, Any]] = None) -> AsyncMachine:
        """Create a machine, or open the existing one with this id.

        As a context manager, a machine without an id of yours is deleted at the end of the block; a
        named one stays. `expires_after` deletes it once nobody has used it for this many seconds.
        `network` is what it may reach outside, of what the operator allows: {"allow": [{"preset": "pypi"}]}.
        Without it that is nothing.
        `template`, `env`, `network` and `expires_after` have no effect on a machine that exists."""
        expires = expiry(expires_after)
        # An id chosen here makes the request safe to repeat.
        body = drop_none(session_id=id if id is not None else new_id(), template=template, env=env and dict(env),
                         expires_after_s=expires, network=network)
        segment(body["session_id"])
        if expires is not None:
            await self._core.need("expiry")
        if network is not None:
            await self._core.need("strict_fields")  # others would leave it out without a word
        r = await self._core.json("POST", "/v1/sessions", body, retry=True)
        return AsyncMachine(self, r["session_id"], str(r.get("template") or template or "default"),
                            bool(r.get("created", True)), id is None)

    def attach(self, id: str) -> AsyncMachine:
        """The machine with this id, without asking the server: if there is none, its methods raise
        `NotFound`. Unlike `machine`, this never creates one. Its `template` is empty."""
        return AsyncMachine(self, id, "", False, False)

    async def machines(self, *, prefix: str = "") -> List[MachineInfo]:
        """All machines, or those whose id starts with `prefix`."""
        path = f"/v1/sessions?{urlencode({'prefix': prefix})}" if prefix else "/v1/sessions"
        found = (await self._core.json("GET", path, retry=True))["sessions"]
        # Servers without `list_prefix` send all of them.
        return [make(MachineInfo, s) for s in found if s["session_id"].startswith(prefix)]

    async def info(self, id: str) -> MachineInfo:
        r = await self._core.json("GET", f"/v1/sessions/{segment(id)}", retry=True)
        return make(MachineInfo, r["session"])

    async def delete(self, id: str) -> bool:
        """Delete a machine. False if there was none."""
        try:
            await self._core.json("DELETE", f"/v1/sessions/{segment(id)}", retry=True)
            return True
        except NotFound:
            return False

    async def run(self, code: str, *, template: Optional[str] = None, timeout: float = 30,
                  env: Optional[Env] = None, check: bool = False) -> Result:
        """Run Python on a fresh machine that is thrown away afterwards."""
        body = drop_none(code=code, ephemeral=True, template=template, env=env and dict(env),
                         timeout_ms=millis(timeout))
        r = Result.parse(await self._core.json("POST", f"/v1/sessions/{new_id()}/rpc", body,
                                               timeout=timeout + self._core.timeout))
        return r.check() if check else r

    async def templates(self) -> List[Template]:
        return [make(Template, t) for t in (await self._core.json("GET", "/v1/templates", retry=True))["templates"]]

    async def template(self, name: str) -> Template:
        return make(Template, (await self._core.json("GET", f"/v1/templates/{segment(name)}", retry=True))["template"])

    async def build_template(self, name: str, image: str, *, size_mib: Optional[int] = None,
                             username: Optional[str] = None, password: Optional[str] = None, force: bool = False,
                             wait: bool = True, timeout: float = 600) -> Template:
        """Make a template from a linux/amd64 image. Credentials are for the image registry."""
        auth = {"username": username, "password": password or ""} if username is not None else None
        body = drop_none(name=name, image=image, size_mib=size_mib, auth=auth, force_rebuild=force or None)
        t = make(Template, (await self._core.json("POST", "/v1/templates", body))["template"])
        deadline = time.monotonic() + timeout
        while wait and t.status == "building":
            if time.monotonic() > deadline:
                raise RequestTimeout(f"template {name!r} is still being built")
            await self._core.io.sleep(0.25)
            t = await self.template(name)
        if wait and t.status != "ready":
            raise SnowglobError(f"template {name!r} could not be built: {t.error or t.status}")
        return t

    async def delete_template(self, name: str) -> bool:
        """Delete a template. False if there was none. Machines made from it live on."""
        try:
            await self._core.json("DELETE", f"/v1/templates/{segment(name)}", retry=True)
            return True
        except NotFound:
            return False

    async def close(self) -> None:
        """Close idle connections. Machines stay."""
        self._core.pool.close()

    async def __aenter__(self) -> AsyncSnowglob:
        return self

    async def __aexit__(self, *_: Any) -> None:
        await self.close()

