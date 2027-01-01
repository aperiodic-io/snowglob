# SPDX-License-Identifier: Apache-2.0
"""Values the API returns. Fields a server does not send keep their defaults."""
from __future__ import annotations

from dataclasses import dataclass, field, fields
from typing import Any, Dict, List, Mapping, Optional, Sequence, Tuple, Type, TypeVar

T = TypeVar("T")


def make(cls: Type[T], data: Mapping[str, Any], **extra: Any) -> T:
    """Build a dataclass from JSON, ignoring keys it does not know."""
    known = {f.name for f in fields(cls)}  # type: ignore[arg-type]
    return cls(**{k: v for k, v in {**data, **extra}.items() if k in known})


@dataclass(frozen=True)
class Result:
    """What a command did. Times are measured by the server, in nanoseconds."""

    exit_code: int = -1
    #: stdout and stderr, interleaved. Empty for streams, which deliver it piece by piece.
    output: str = ""
    #: Set when the server cut the output to its limit; `output` holds the first part.
    truncated: bool = False
    #: Set when the command did not run to its end, for example because of its time limit.
    error: Optional[str] = None
    cwd: str = "/"
    #: Request to first guest instruction.
    summon_ns: int = 0
    exec_ns: int = 0
    #: Putting the machine away.
    vanish_ns: int = 0
    #: Waiting for the log to reach the disk.
    wal_sync_ns: int = 0
    #: Guest instructions executed.
    icount: int = 0
    ram_delta_kib: int = 0
    disk_delta_kib: int = 0
    #: Id of the state before this step, for `undo(to=...)`. None if the server has no such ids.
    checkpoint: Optional[int] = None
    raw: Dict[str, Any] = field(default_factory=dict, repr=False, compare=False)

    @property
    def success(self) -> bool:
        return self.error is None and self.exit_code == 0

    @property
    def timed_out(self) -> bool:
        return self.error is not None and self.exit_code == 124

    def check(self) -> Result:
        """Return self, or raise `CommandFailed` unless the exit code is 0."""
        if self.success:
            return self
        from .errors import CommandFailed

        raise CommandFailed(self)

    @classmethod
    def parse(cls, reply: Mapping[str, Any]) -> Result:
        r = dict(reply.get("result") or {})
        for k in ("summon", "exec", "vanish", "wal_sync"):
            r.setdefault(f"{k}_ns", int(r.get(f"{k}_us", 0)) * 1000)
        error = None if reply.get("ok") else str(reply.get("error") or "the command failed")
        return make(cls, r, error=error, cwd=reply.get("cwd") or "/",
                    checkpoint=reply.get("checkpoint"), raw=dict(reply))


@dataclass(frozen=True)
class Output:
    """A piece of output from a running command."""

    #: "stdout" or "stderr".
    type: str
    data: str


@dataclass(frozen=True)
class Repeats:
    """A program that hands out the same random numbers in every copy of the machine."""

    pid: int
    program: str


@dataclass(frozen=True)
class Branch:
    name: str
    cwd: str = "/"
    elapsed_ns: int = 0
    durable_fs: bool = False
    #: Programs known to repeat random numbers after this. None doesn't mean that there are none: see `Machine.fork`.
    repeats_random: Optional[Sequence[Repeats]] = None


@dataclass(frozen=True)
class Undo:
    #: False when there was nothing to undo.
    reverted: bool
    checkpoints_remaining: int = 0
    cwd: str = "/"
    elapsed_ns: int = 0
    #: The checkpoint gone back to, if the server has ids for them.
    to: Optional[int] = None
    #: Programs known to repeat random numbers after this. None doesn't mean that there are none: see `Machine.fork`.
    repeats_random: Optional[Sequence[Repeats]] = None


@dataclass(frozen=True)
class Checkpoint:
    """The state before one exec, rpc or write."""

    id: int
    #: "exec", "rpc" or "write".
    op: str = ""
    #: The label given with the step, or the beginning of the command, the code or the path.
    label: str = ""
    at_unix_ms: int = 0


@dataclass(frozen=True)
class Status:
    mode: str = ""
    cwd: str = "/"
    env_vars: int = 0
    checkpoints: int = 0
    branches: List[str] = field(default_factory=list)
    disk_delta_kib: int = 0
    ram_delta_kib: int = 0
    services_count: int = 0
    vms_alive: int = 0


@dataclass(frozen=True)
class MachineInfo:
    session_id: str
    template: str = "default"
    cwd: str = "/"
    mode: str = ""
    age_s: int = 0
    idle_secs: int = 0
    expires_after_s: Optional[int] = None
    ram_delta_kib: int = 0
    disk_delta_kib: int = 0


@dataclass(frozen=True)
class Service:
    """A TCP port the machine listens on. Connecting to `address` wakes the machine."""

    port: int
    #: Where the server exposes it.
    address: Tuple[str, int] = ("", 0)
    label: str = ""
    ram_kib: int = 0
    disk_kib: int = 0
    wake_count: int = 0
    last_wake_us: int = 0
    last_sleep_us: int = 0
    #: Timers do not wake the machine while no client is connected.
    sleep_through_timers: bool = False

    @classmethod
    def parse(cls, d: Mapping[str, Any], api_host: str) -> Service:
        host = str(d.get("bind_addr") or "")
        port = int(d.get("tap_port") or 0)
        head, sep, tail = host.rpartition(":")
        if sep and tail.isdigit() and ":" not in head.strip("[]"):
            host = head  # "address:port"
        if host in ("", "0.0.0.0", "::"):
            host = api_host
        return make(cls, d, address=(host.strip("[]"), port))


@dataclass(frozen=True)
class Template:
    name: str
    image: Optional[str] = None
    #: "building", "ready" or "failed".
    status: str = ""
    error: Optional[str] = None
    size_mib: int = 0
    built_in: bool = False


@dataclass(frozen=True)
class Health:
    status: str = ""
    active_sessions: int = 0
    version: str = ""
    #: What this server has beyond the first version of the API.
    features: List[str] = field(default_factory=list)
