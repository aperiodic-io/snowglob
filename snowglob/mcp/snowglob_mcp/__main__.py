# SPDX-License-Identifier: Apache-2.0
"""Command line. Settings for the snowglob server come from SNOWGLOB_URL and SNOWGLOB_API_KEY, as in the SDK."""
from __future__ import annotations

import argparse
import asyncio
import os
import secrets
import signal
import sys

from snowglob import AsyncSnowglob, SnowglobError

from . import __version__
from .http import HTTP, Tokens
from .protocol import Server
from .stdio import serve
from .tools import Toolbox
from .workspace import Config, Spaces

SECRET = "SNOWGLOB_MCP_SECRET"


def parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="snowglob-mcp", description="MCP server that gives an agent a Linux machine it can rewind and branch.")
    p.add_argument("--version", action="version", version=__version__)
    sub = p.add_subparsers(dest="cmd", required=True)
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument("--template", action="append", default=[], metavar="NAME",
                        help="template of new machines; if given several times, the model chooses, and the first is the default")
    common.add_argument("--from", dest="source", metavar="SESSION",
                        help="start machines as forks of this session, for example one with a running Postgres and test data")
    common.add_argument("--fresh", action="store_true",
                        help="refuse branches in which a program is known to repeat its random numbers, such as Deno or Redis; not all can be known")
    common.add_argument("--max-machines", type=int, default=100, metavar="N", help="machines per caller (default 100)")
    common.add_argument("--max-branches", type=int, default=16, metavar="N", help="branches per machine (default 16)")
    common.add_argument("--expire-hours", type=float, default=72, metavar="H",
                        help="delete a caller's machines that were not used for so long when it starts another (default 72)")
    common.add_argument("--verbose", action="store_true", help="log each call's name and duration to stderr")
    s = sub.add_parser("stdio", parents=[common], help="serve one client on stdin and stdout")
    s.add_argument("--machine", metavar="NAME", help="work on this one machine only; the tools then need no machine id")
    h = sub.add_parser("http", parents=[common], help=f"serve Streamable HTTP; needs {SECRET} for tokens that outlive a restart")
    h.add_argument("--host", default="127.0.0.1")
    h.add_argument("--port", type=int, default=8790)
    h.add_argument("--one-machine", action="store_true", help="one machine per token; the tools then need no machine id")
    h.add_argument("--allow-host", action="append", default=[], metavar="NAME", help="accept requests for this host name (behind a proxy)")
    h.add_argument("--allow-origin", action="append", default=[], metavar="ORIGIN", help="accept requests from web pages of this origin")
    h.add_argument("--max-connections", type=int, default=100, metavar="N",
                   help="connections per caller, and of all who have not shown a token yet (default 100)")
    t = sub.add_parser("token", help=f"print a token for a caller, signed with {SECRET}")
    t.add_argument("name", help="who will use it; callers with different names cannot reach each other's machines")
    t.add_argument("--days", type=float, default=30)
    return p


async def main(a: argparse.Namespace) -> None:
    this = asyncio.current_task()
    assert this
    try:
        asyncio.get_running_loop().add_signal_handler(signal.SIGTERM, this.cancel)
    except NotImplementedError:  # Windows
        pass
    config = Config(template=a.template[0] if a.template else None, source=a.source, max_machines=a.max_machines,
                    max_branches=a.max_branches, expire_hours=a.expire_hours, fresh=a.fresh)
    async with AsyncSnowglob() as snowglob:
        one = a.one_machine if a.cmd == "http" else a.machine is not None
        server = Server(Toolbox(Spaces(snowglob, config), one, a.template if len(a.template) > 1 else None), a.verbose)
        if a.cmd == "stdio":
            return await serve(server, "named" if one else "local", a.machine or "")
        secret = os.environ.get(SECRET)
        tokens = Tokens(secret or secrets.token_hex(32))
        hosts = {"127.0.0.1", "localhost", "[::1]", a.host.lower(), *(h.lower() for h in a.allow_host)}
        listener = await HTTP(server, tokens, hosts, set(a.allow_origin), most=a.max_connections).listen(a.host, a.port)
        port = listener.sockets[0].getsockname()[1]
        print(f"snowglob-mcp: http://{a.host}:{port}/mcp", file=sys.stderr)
        if not secret:
            if sys.stderr.isatty():
                print(f"snowglob-mcp: {SECRET} is not set; this token works until the server stops: {tokens.make('local', 30)}", file=sys.stderr)
            else:
                print(f"snowglob-mcp: {SECRET} is not set; no token printed (stderr is not a terminal). Set {SECRET} and make one with 'snowglob-mcp token NAME'.", file=sys.stderr)
        sys.stderr.flush()
        async with listener:
            await listener.serve_forever()


def run() -> None:
    a = parser().parse_args()
    try:
        if a.cmd == "token":
            secret = os.environ.get(SECRET)
            if not secret:
                raise ValueError(f"set {SECRET} to the secret that the server uses (at least 32 characters)")
            print(Tokens(secret).make(a.name, a.days))
            return
        if a.source and a.template:
            raise ValueError("use either --template or --from")
        if not os.environ.get("SNOWGLOB_API_KEY"):
            raise ValueError("set SNOWGLOB_API_KEY, and SNOWGLOB_URL unless the server is http://127.0.0.1:8787")
        asyncio.run(main(a))
    except (KeyboardInterrupt, asyncio.CancelledError):
        pass
    except (ValueError, OSError, SnowglobError) as e:
        sys.exit(f"snowglob-mcp: {e}")


if __name__ == "__main__":
    run()
