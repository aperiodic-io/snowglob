"""with-fork: run any command with a database of its own."""
from __future__ import annotations

import argparse
import os
import signal
import subprocess
import sys
from typing import Any, List, Optional

from ._base import TestkitError
from ._config import load
from ._kit import Testkit

EPILOG = """The command finds its database in DATABASE_URL and in PGHOST, PGPORT, PGUSER, PGPASSWORD and PGDATABASE. The
database is deleted when the command ends, and with-fork ends with the command's status. Status 125 means that
with-fork itself failed. Settings come from snowglob-testkit.json or [tool.snowglob-testkit] in pyproject.toml."""


def parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(prog="with-fork", usage="with-fork [options] -- COMMAND...", description=__doc__, epilog=EPILOG)
    p.add_argument("--seed", metavar="CMD", help="shell command that fills the database, once per version of the inputs")
    p.add_argument("--inputs", metavar="PATTERN", action="append", help="files the seed depends on; may be repeated")
    p.add_argument("--backend", choices=["auto", "snowglob", "template"])
    p.add_argument("--url", metavar="FORMAT", help="such as 'postgresql+psycopg://{user}:{password}@{host}:{port}/{database}'")
    p.add_argument("--env", metavar="NAME", action="append", help="variable for the address, instead of DATABASE_URL")
    p.add_argument("--reseed", action="store_true", help="build the seed again even if nothing has changed")
    p.add_argument("--keep", action="store_true", help="keep the database and print its address")
    p.add_argument("--clean", action="store_true", help="delete this project's seeds, kept databases, and leftovers of crashed runs")
    return p


def main(argv: Optional[List[str]] = None) -> int:
    argv = sys.argv[1:] if argv is None else argv
    at = argv.index("--") if "--" in argv else len(argv)
    p = parser()
    o, stray = p.parse_known_args(argv[:at])
    command = argv[at + 1:]
    if stray:
        p.error(f"unknown: {' '.join(stray)}. The command goes after --, as in: with-fork -- npm test")
    if bool(command) == o.clean:
        p.error("--clean runs no command" if o.clean else "say what to run, as in: with-fork -- npm test")
    try:
        kit = Testkit(load(seed=o.seed, inputs=o.inputs, backend=o.backend, url=o.url, env=o.env))
        try:
            if o.clean:
                n = kit.clean()
                print(f"{n} database{'' if n == 1 else 's'} deleted")
                return 0
            return run(kit, command, o)
        finally:
            kit.close()
    except TestkitError as e:
        print(f"with-fork: {e}", file=sys.stderr)
        return 125
    except KeyboardInterrupt:
        return 130


def run(kit: Testkit, command: List[str], o: argparse.Namespace) -> int:
    child: List["subprocess.Popen[bytes]"] = []
    early: List[int] = []

    def forward(sig: int, _: Any) -> None:
        # Ctrl-C reaches the command by itself, being in the same process group. We only have to outlive it.
        if not child:
            early.append(sig)
            raise KeyboardInterrupt
        if sig != signal.SIGINT and child[0].poll() is None:
            child[0].send_signal(sig)

    sigs = [signal.SIGINT, signal.SIGTERM] + ([signal.SIGHUP, signal.SIGQUIT] if os.name == "posix" else [])
    before = {s: signal.signal(s, forward) for s in sigs}
    fork = None
    try:
        kit.reap()
        if o.reseed:
            kit.seed(rebuild=True)
        fork = kit.fork(o.keep)
        try:
            child.append(subprocess.Popen(command, env={**os.environ, **fork.env}))
        except OSError as e:
            print(f"with-fork: cannot run {command[0]}: {e.strerror}", file=sys.stderr)
            return 127 if isinstance(e, FileNotFoundError) else 126
        status = child[0].wait()
        return 128 - status if status < 0 else status
    except KeyboardInterrupt:
        return 128 + (early or [signal.SIGINT])[0]
    finally:
        for s in sigs:
            signal.signal(s, signal.SIG_IGN)
        if fork and o.keep:
            print(f"with-fork: kept {fork.url}", file=sys.stderr)
        elif fork:
            kit.drop(fork)
        for s, h in before.items():
            signal.signal(s, h)


if __name__ == "__main__":
    sys.exit(main())
