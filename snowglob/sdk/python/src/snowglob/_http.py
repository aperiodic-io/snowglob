# SPDX-License-Identifier: Apache-2.0
"""A small HTTP/1.1 client, written once as coroutines and driven in two ways.

`AsyncIO` runs on asyncio. `BlockingIO` implements the same methods with blocking sockets; they never
suspend, so `run` can drive a coroutine to its end on the calling thread.
"""
from __future__ import annotations

import asyncio
import select
import socket
import ssl
import time
from typing import Any, AsyncIterator, Awaitable, Coroutine, Dict, List, Optional, Tuple, TypeVar, Union
from urllib.parse import urlsplit

from .errors import RequestTimeout, TransportError

T = TypeVar("T")
MAX_HEAD = 64 << 10
PIECE = 64 << 10
#: Servers drop idle connections after a while; do not race with them.
MAX_IDLE = 30.0


def run(coro: Coroutine[Any, Any, T]) -> T:
    """Drive a coroutine that uses `BlockingIO`."""
    try:
        coro.send(None)
    except StopIteration as e:
        return e.value  # type: ignore[no-any-return]
    raise RuntimeError("a blocking coroutine was suspended")


def left(deadline: float) -> float:
    t = deadline - time.monotonic()
    if t <= 0:
        raise TimeoutError
    return t


class BlockingWire:
    def __init__(self, s: socket.socket) -> None:
        self.s = s

    async def send(self, data: bytes, deadline: float) -> None:
        self.s.settimeout(left(deadline))
        self.s.sendall(data)

    async def recv(self, deadline: float) -> bytes:
        self.s.settimeout(left(deadline))
        return self.s.recv(PIECE)

    def stale(self) -> bool:
        """An idle connection with something to read has been closed by the server."""
        if hasattr(select, "poll"):
            p = select.poll()
            p.register(self.s, select.POLLIN)
            return bool(p.poll(0))
        return bool(select.select([self.s], [], [], 0)[0])

    def close(self) -> None:
        self.s.close()


class BlockingIO:
    async def connect(self, host: str, port: int, tls: Optional[ssl.SSLContext], deadline: float) -> BlockingWire:
        s = socket.create_connection((host, port), left(deadline))
        try:
            s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            return BlockingWire(tls.wrap_socket(s, server_hostname=host) if tls else s)
        except BaseException:
            s.close()
            raise

    async def sleep(self, seconds: float) -> None:
        time.sleep(seconds)

    async def cleanup(self, work: Coroutine[Any, Any, Any]) -> None:
        await work


class AsyncWire:
    def __init__(self, r: asyncio.StreamReader, w: asyncio.StreamWriter) -> None:
        self.r, self.w = r, w

    async def send(self, data: bytes, deadline: float) -> None:
        self.w.write(data)
        await in_time(self.w.drain(), deadline)

    async def recv(self, deadline: float) -> bytes:
        return await in_time(self.r.read(PIECE), deadline)

    def stale(self) -> bool:
        return self.r.at_eof() or self.w.is_closing()

    def close(self) -> None:
        try:
            self.w.close()
        except RuntimeError:
            pass  # its event loop is gone


async def in_time(work: Awaitable[T], deadline: float) -> T:
    try:
        return await asyncio.wait_for(work, max(0.0, deadline - time.monotonic()))
    except asyncio.TimeoutError:
        raise TimeoutError from None  # two different classes before Python 3.11


class AsyncIO:
    async def connect(self, host: str, port: int, tls: Optional[ssl.SSLContext], deadline: float) -> AsyncWire:
        r, w = await in_time(asyncio.open_connection(host, port, ssl=tls), deadline)
        return AsyncWire(r, w)

    async def sleep(self, seconds: float) -> None:
        await asyncio.sleep(seconds)

    async def cleanup(self, work: Coroutine[Any, Any, Any]) -> None:
        """Finish `work` even while the current task is being cancelled."""
        await asyncio.wait({asyncio.ensure_future(work)})


IO = Union[BlockingIO, AsyncIO]
Wire = Union[BlockingWire, AsyncWire]


class Conn:
    """A connection and the bytes received but not used yet."""

    def __init__(self, wire: Wire) -> None:
        self.wire = wire
        self.buf = bytearray()
        self.idle_since = 0.0

    async def fill(self, deadline: float) -> bool:
        data = await self.wire.recv(deadline)
        self.buf += data
        return bool(data)

    async def until(self, mark: bytes, limit: int, deadline: float) -> bytes:
        at = self.buf.find(mark)
        while at < 0:
            if len(self.buf) > limit:
                raise ConnectionError("malformed reply: line too long")
            seen = max(0, len(self.buf) - len(mark) + 1)
            if not await self.fill(deadline):
                raise ConnectionError("the reply was cut off" if self.buf else "the server closed the connection")
            at = self.buf.find(mark, seen)
        out = bytes(self.buf[:at])
        del self.buf[: at + len(mark)]
        return out

    async def some(self, most: int, deadline: float) -> bytes:
        if not self.buf and not await self.fill(deadline):
            return b""
        out = bytes(self.buf[:most])
        del self.buf[:most]
        return out


class Response:
    def __init__(self, pool: Pool, conn: Conn, deadline: float) -> None:
        self.pool, self.conn, self.deadline = pool, conn, deadline
        self.status = 0
        self.headers: Dict[str, str] = {}
        self.finished = False
        #: If set, the time allowed for each wait for data, instead of a deadline for everything.
        self.patience: Optional[float] = None

    def _by(self) -> float:
        return self.deadline if self.patience is None else time.monotonic() + self.patience

    async def head(self) -> None:
        while True:
            lines = (await self.conn.until(b"\r\n\r\n", MAX_HEAD, self.deadline)).decode("latin-1").split("\r\n")
            parts = lines[0].split(" ", 2)
            if len(parts) < 2 or not parts[0].startswith("HTTP/1.") or not parts[1].isdigit():
                raise ConnectionError("malformed reply")
            self.status = int(parts[1])
            self.headers = {k.strip().lower(): v.strip() for k, _, v in (x.partition(":") for x in lines[1:])}
            self.keep = parts[0] == "HTTP/1.1" and "close" not in self.headers.get("connection", "").lower()
            if self.status >= 200:
                return

    async def body(self) -> AsyncIterator[bytes]:
        """Pieces of the body as they arrive. Reading to the end frees the connection for reuse."""
        try:
            if "chunked" in self.headers.get("transfer-encoding", "").lower():
                while True:
                    n = int((await self.conn.until(b"\r\n", 1024, self._by())).split(b";")[0], 16)
                    if n == 0:
                        while await self.conn.until(b"\r\n", MAX_HEAD, self._by()):
                            pass
                        break
                    async for p in self._exactly(n):
                        yield p
                    if await self.conn.until(b"\r\n", 2, self._by()):
                        raise ConnectionError("malformed reply")
            elif "content-length" in self.headers:
                async for p in self._exactly(int(self.headers["content-length"])):
                    yield p
            elif self.status not in (204, 304):
                self.keep = False
                while True:
                    p = await self.conn.some(PIECE, self._by())
                    if not p:
                        break
                    yield p
        except (OSError, ValueError) as e:
            self.close()
            raise broken(e, sent=True) from e
        self.finished = True
        self.pool.give(self.conn, self.keep)

    async def _exactly(self, n: int) -> AsyncIterator[bytes]:
        while n > 0:
            p = await self.conn.some(min(n, PIECE), self._by())
            if not p:
                raise ConnectionError("the reply was cut off")
            n -= len(p)
            yield p

    async def read(self) -> bytes:
        try:
            return b"".join([p async for p in self.body()])
        finally:
            if not self.finished:
                self.close()

    def close(self) -> None:
        """Give up on the rest of the body, and so on the connection."""
        if not self.finished:
            self.finished = True
            self.conn.wire.close()


def broken(e: BaseException, sent: bool) -> TransportError:
    if isinstance(e, TimeoutError):  # includes socket.timeout from 3.10 on
        return RequestTimeout("the request timed out", sent=sent)
    if isinstance(e, socket.timeout):
        return RequestTimeout("the request timed out", sent=sent)
    return TransportError(str(e) or type(e).__name__, sent=sent)


class Pool:
    """Idle connections to one server. List operations are atomic, so threads may share it."""

    def __init__(self, io: IO, url: str, tls: Optional[ssl.SSLContext]) -> None:
        u = urlsplit(url if "://" in url else f"http://{url}")
        if u.scheme not in ("http", "https") or not u.hostname or u.query or u.fragment or u.username:
            raise ValueError(f"not a server URL: {url!r}")
        self.io = io
        self.host: str = u.hostname
        self.port = u.port or (443 if u.scheme == "https" else 80)
        self.prefix = u.path.rstrip("/")
        self.tls = (tls or ssl.create_default_context()) if u.scheme == "https" else None
        name = f"[{self.host}]" if ":" in self.host else self.host
        self.authority = name if u.port is None else f"{name}:{u.port}"
        self.idle: List[Conn] = []
        self.closed = False
        self.opened = 0

    async def take(self, deadline: float) -> Conn:
        while True:
            try:
                c = self.idle.pop()
            except IndexError:
                break
            if time.monotonic() - c.idle_since < MAX_IDLE and not c.buf and not c.wire.stale():
                return c
            c.wire.close()
        self.opened += 1
        return Conn(await self.io.connect(self.host, self.port, self.tls, deadline))

    def give(self, c: Conn, keep: bool) -> None:
        if keep and not c.buf and not self.closed and len(self.idle) < 64:
            c.idle_since = time.monotonic()
            self.idle.append(c)
        else:
            c.wire.close()

    async def send(self, method: str, path: str, headers: List[Tuple[str, str]], body: Optional[bytes],
                   deadline: float) -> Response:
        """Send one request and wait for the head of its reply. Raises `TransportError`."""
        if self.closed:
            raise TransportError("the client is closed", sent=False)
        lines = [f"{method} {self.prefix}{path} HTTP/1.1", f"Host: {self.authority}"]
        lines += [f"{k}: {v}" for k, v in headers]
        if body is not None or method in ("POST", "PUT"):
            lines.append(f"Content-Length: {len(body or b'')}")
        head = "\r\n".join(lines).encode("latin-1") + b"\r\n\r\n"
        try:
            conn = await self.take(deadline)
        except OSError as e:
            raise broken(e, sent=False) from e
        r = Response(self, conn, deadline)
        try:
            unsent: Optional[OSError] = None
            try:
                await conn.wire.send(head + (body or b""), deadline)
            except ConnectionError as e:
                unsent = e  # the server may have refused early; its reply explains why
            try:
                await r.head()
            except ConnectionError:
                if unsent:
                    raise unsent from None
                raise
            r.keep = r.keep and unsent is None
            return r
        except OSError as e:
            r.close()
            raise broken(e, sent=True) from e
        except BaseException:
            r.close()
            raise

    def close(self) -> None:
        self.closed = True
        while self.idle:
            self.idle.pop().wire.close()
