# SPDX-License-Identifier: Apache-2.0
"""One message per line on stdin and stdout."""
from __future__ import annotations

import asyncio
import functools
import json
import os
import sys
import threading
from typing import Any, Dict, Optional

from .protocol import INVALID, PARSE, Json, Refusal, Server, envelope, request_id

MAX_LINE = 16 << 20


def lines(fd: int, loop: asyncio.AbstractEventLoop) -> asyncio.Queue[Optional[bytes]]:
    """Read lines in a thread, which works for every kind of stdin. None marks the end; an empty line that is
    not one stands for a line that was too long."""
    q: asyncio.Queue[Optional[bytes]] = asyncio.Queue()

    def put(x: Optional[bytes]) -> bool:
        try:
            loop.call_soon_threadsafe(q.put_nowait, x)
            return True
        except RuntimeError:
            return False  # the loop has gone

    def go() -> None:
        buf, skip = bytearray(), False
        while True:
            try:
                piece = os.read(fd, 1 << 16)
            except OSError:
                piece = b""
            if not piece:
                put(None)
                return
            *whole, rest = piece.split(b"\n")
            for w in whole:
                line, buf = bytes(buf) + w, bytearray()
                if not skip and line.strip() and not put(line):
                    return
                skip = False
            buf += rest
            if len(buf) > MAX_LINE:
                put(b"")
                buf, skip = bytearray(), True
            elif skip:
                buf = bytearray()

    threading.Thread(target=go, daemon=True).start()
    return q


async def serve(server: Server, owner: str, machine: str) -> None:
    loop = asyncio.get_running_loop()
    # Anything else that prints must not get into the protocol.
    out = os.dup(1)
    os.dup2(2, 1)
    incoming = lines(0, loop)
    outgoing: asyncio.Queue[Optional[bytes]] = asyncio.Queue()
    running: Dict[Any, asyncio.Task[None]] = {}
    handshake = False

    def write(data: bytes) -> None:
        view = memoryview(data)
        while view:
            view = view[os.write(out, view):]

    async def writer() -> None:
        # In a thread, because the client may read slowly and must still be heard.
        while (data := await outgoing.get()) is not None:
            await loop.run_in_executor(None, write, data)

    async def send(msg: Json) -> None:
        outgoing.put_nowait(json.dumps(msg, ensure_ascii=False, separators=(",", ":")).encode("utf-8", "replace") + b"\n")

    def forget(id: Any, _: object) -> None:
        running.pop(id, None)

    async def answer(msg: Json) -> None:
        await send(await server.handle(msg, owner, machine, send, handshake))

    writing = asyncio.ensure_future(writer())
    try:
        while True:
            next_line = asyncio.ensure_future(incoming.get())
            await asyncio.wait([next_line, writing], return_when=asyncio.FIRST_COMPLETED)
            if not next_line.done():
                next_line.cancel()  # nobody reads our answers any more
                break
            line = next_line.result()
            if line is None:
                break
            msg = None
            try:
                if not line:
                    raise Refusal(INVALID, f"a message can have at most {MAX_LINE >> 20} MiB")
                try:
                    msg = json.loads(line)
                except (ValueError, RecursionError):
                    raise Refusal(PARSE, "not valid JSON") from None
                if envelope(msg):
                    id = msg["id"]
                    if id in running:
                        raise Refusal(INVALID, "a request with this id is still running")
                    handshake = handshake or msg["method"] == "initialize"
                    task = running[id] = asyncio.ensure_future(answer(msg))
                    task.add_done_callback(functools.partial(forget, id))
                elif msg["method"] == "notifications/cancelled":
                    victim = running.get(request_id({"id": msg.get("params", {}).get("requestId")}))
                    if victim:
                        victim.cancel()
            except Refusal as e:
                await send(e.reply(request_id(msg)))
    finally:
        # Stop what is running in the machine, too.
        tasks = list(running.values())
        for t in tasks:
            t.cancel()
        if tasks:
            await asyncio.wait(tasks, timeout=5)
        outgoing.put_nowait(None)
        await asyncio.wait([writing], timeout=2)
