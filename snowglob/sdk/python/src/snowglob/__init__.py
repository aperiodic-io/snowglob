# SPDX-License-Identifier: Apache-2.0
"""Linux machines you can branch, undo and fork like values.

    from snowglob import Snowglob
    with Snowglob() as snowglob, snowglob.machine() as m:
        print(m.exec("uname -a").output)
"""
from ._async import VERSION as __version__
from ._async import AsyncExploration, AsyncForks, AsyncMachine, AsyncSnowglob, AsyncStream
from ._sync import Exploration, Forks, Machine, Snowglob, Stream
from .errors import (APIError, AuthError, BadRequest, CommandFailed, Conflict, SnowglobError, NotFound, RateLimited,
                     RequestTimeout, ServerError, TooLarge, TransportError, Unsupported)
from .types import Branch, Checkpoint, Health, MachineInfo, Output, Repeats, Result, Service, Status, Template, Undo

__all__ = [
    "APIError", "AsyncExploration", "AsyncForks", "AsyncMachine", "AsyncSnowglob", "AsyncStream", "AuthError",
    "BadRequest", "Branch", "Checkpoint", "CommandFailed", "Conflict", "Exploration", "Forks", "Health", "Machine",
    "MachineInfo", "Snowglob", "SnowglobError", "NotFound", "Output", "RateLimited", "Repeats", "RequestTimeout", "Result",
    "ServerError", "Service", "Status", "Stream", "Template", "TooLarge", "TransportError", "Undo",
    "Unsupported", "__version__",
]
