# SPDX-License-Identifier: Apache-2.0
"""MCP, without a transport: one JSON-RPC message in, at most one out.

Speaks revision 2026-07-28, in which every request stands alone, and the older revisions that begin with
`initialize`. Only tools are offered. Nothing is remembered about a connection.
"""
from __future__ import annotations

import asyncio
import sys
import time
from typing import Any, Awaitable, Callable, Dict, Optional

from . import __version__
from .tools import Toolbox

MODERN = ["2026-07-28"]
LEGACY = ["2025-11-25", "2025-06-18"]
META = "io.modelcontextprotocol/"
INFO = {"name": "snowglob", "title": "snowglob machine", "version": __version__}
PARSE, INVALID, NO_METHOD, PARAMS, INTERNAL = -32700, -32600, -32601, -32602, -32603
MISMATCH, VERSION = -32020, -32022
#: Seconds between signs of life for a client that asked for progress.
PULSE = 5.0
DAY = 86_400_000

Json = Dict[str, Any]
Notify = Callable[[Json], Awaitable[None]]


class Refusal(Exception):
    """A JSON-RPC error. `malformed` distinguishes a broken request from a handler's complaint."""

    def __init__(self, code: int, message: str, data: Any = None, malformed: bool = True) -> None:
        super().__init__(message)
        self.code, self.message, self.data, self.malformed = code, message, data, malformed

    @property
    def status(self) -> int:
        """For HTTP."""
        return 404 if self.code == NO_METHOD else 400 if self.malformed and self.code != INTERNAL else 200

    def reply(self, id: Any) -> Json:
        error: Json = {"code": self.code, "message": self.message}
        if self.data is not None:
            error["data"] = self.data
        return {"jsonrpc": "2.0", **({} if id is None else {"id": id}), "error": error}


class Reply(Dict[str, Any]):
    #: HTTP status for a client that speaks a current revision.
    status = 200


def request_id(msg: Any) -> Any:
    id = msg.get("id") if isinstance(msg, dict) else None
    return id if isinstance(id, (str, int)) and not isinstance(id, bool) else None


def envelope(msg: Any) -> bool:
    """Check the JSON-RPC frame. True for a request, False for a notification."""
    if not isinstance(msg, dict) or msg.get("jsonrpc") != "2.0" or not isinstance(msg.get("method"), str):
        raise Refusal(INVALID, "expected one JSON-RPC 2.0 request or notification")
    if not isinstance(msg.get("params", {}), dict):
        raise Refusal(PARAMS, "'params' must be an object")
    if "id" in msg and request_id(msg) is None:
        raise Refusal(INVALID, "'id' must be a string or an integer")
    return "id" in msg


def version_of(msg: Json) -> Optional[str]:
    """The revision a modern request declares, or None for one from before 2026-07-28."""
    meta = msg.get("params", {}).get("_meta")
    v = meta.get(META + "protocolVersion") if isinstance(meta, dict) else None
    return v if isinstance(v, str) else None


class Server:
    def __init__(self, box: Toolbox, log: bool = False) -> None:
        self.box, self.log = box, log
        self._slots: Dict[str, asyncio.Semaphore] = {}

    async def handle(self, msg: Json, owner: str, machine: str, notify: Notify, handshake: bool) -> Reply:
        """Answer a request that passed `envelope`. `handshake`: the client is one of those that begin with
        `initialize`, so its requests carry no metadata."""
        id, method, params = msg["id"], msg["method"], msg.get("params", {})
        try:
            version = version_of(msg)
            if version is None and (method == "initialize" or handshake):
                return Reply(jsonrpc="2.0", id=id, result=await self.legacy(method, params, owner, machine, notify))
            meta = params.get("_meta")
            if version is None or not isinstance(meta, dict) or not isinstance(meta.get(META + "clientCapabilities"), dict):
                raise Refusal(PARAMS, f"every request must carry {META}protocolVersion and {META}clientCapabilities in _meta")
            if version not in MODERN:
                raise Refusal(VERSION, "Unsupported protocol version", {"supported": MODERN, "requested": version})
            result = await self.modern(id, method, params, owner, machine, notify)
            result = {"resultType": "complete", **result, "_meta": {**result.get("_meta", {}), META + "serverInfo": INFO}}
            return Reply(jsonrpc="2.0", id=id, result=result)
        except Refusal as e:
            reply = Reply(e.reply(id))
            reply.status = e.status
            return reply
        except Exception as e:  # a bug here; the model gets no details, the log does
            print(f"snowglob-mcp: {method}: {type(e).__name__}: {e}", file=sys.stderr, flush=True)
            return Reply(Refusal(INTERNAL, "internal error in the MCP server").reply(id))

    async def modern(self, id: Any, method: str, params: Json, owner: str, machine: str, notify: Notify) -> Json:
        cache = {"ttlMs": DAY, "cacheScope": "private"}
        if method == "server/discover":
            return {"supportedVersions": MODERN, "capabilities": {"tools": {}},
                    "instructions": self.box.instructions, **cache}
        if method == "tools/list":
            return {**self.list(params), **cache}
        if method == "tools/call":
            return await self.call(params, owner, machine, notify)
        if method == "subscriptions/listen":
            # Nothing here ever changes, so there is nothing to wait for either.
            if not isinstance(params.get("notifications"), dict):
                raise Refusal(PARAMS, "'notifications' must be an object")
            sub = {"_meta": {META + "subscriptionId": id}}
            await notify({"jsonrpc": "2.0", "method": "notifications/subscriptions/acknowledged",
                          "params": {**sub, "notifications": {}}})
            return sub
        raise Refusal(NO_METHOD, f"Method not found: {method}")

    async def legacy(self, method: str, params: Json, owner: str, machine: str, notify: Notify) -> Json:
        if method == "initialize":
            v = params.get("protocolVersion")
            return {"protocolVersion": v if v in LEGACY else LEGACY[0], "capabilities": {"tools": {}},
                    "serverInfo": INFO, "instructions": self.box.instructions}
        if method == "ping":
            return {}
        if method == "tools/list":
            return self.list(params)
        if method == "tools/call":
            return await self.call(params, owner, machine, notify)
        raise Refusal(NO_METHOD, f"Method not found: {method}")

    def list(self, params: Json) -> Json:
        if params.get("cursor") is not None:
            raise Refusal(PARAMS, "unknown cursor: the list has one page", malformed=False)
        return {"tools": self.box.listing()}

    async def call(self, params: Json, owner: str, machine: str, notify: Notify) -> Json:
        name, args, meta = params.get("name"), params.get("arguments"), params.get("_meta") or {}
        if not isinstance(name, str) or not isinstance({} if args is None else args, dict):
            raise Refusal(PARAMS, "'name' must be a string and 'arguments' an object")
        if name not in self.box.tools:
            raise Refusal(PARAMS, f"Unknown tool: {name}", malformed=False)
        token = meta.get("progressToken") if isinstance(meta, dict) else None
        t0 = time.monotonic()
        pulse = None
        if isinstance(token, (str, int)) and not isinstance(token, bool):
            pulse = asyncio.ensure_future(self.pulse(token, name, t0, notify))
        try:
            if len(self._slots) > 1000:
                self._slots = {k: s for k, s in self._slots.items() if s.locked()}
            async with self._slots.setdefault(owner, asyncio.Semaphore(16)):
                text, failed = await self.box.call(owner, machine, name, dict(args or {}))
        finally:
            if pulse:
                pulse.cancel()
                await asyncio.gather(pulse, return_exceptions=True)  # nothing may follow the response
            if self.log:
                print(f"snowglob-mcp: {owner} {name} {1000 * (time.monotonic() - t0):.0f} ms", file=sys.stderr, flush=True)
        # UTF-16 halves from a client's JSON cannot be sent back.
        return {"content": [{"type": "text", "text": text.encode("utf-8", "replace").decode()}], "isError": failed}

    async def pulse(self, token: Any, name: str, t0: float, notify: Notify) -> None:
        while True:
            await asyncio.sleep(PULSE)
            s = round(time.monotonic() - t0, 1)
            await notify({"jsonrpc": "2.0", "method": "notifications/progress",
                          "params": {"progressToken": token, "progress": s, "message": f"{name}: {s:.0f} s"}})
