# SPDX-License-Identifier: Apache-2.0
"""Everything this package raises derives from `SnowglobError`."""
from __future__ import annotations

from typing import TYPE_CHECKING, Optional

if TYPE_CHECKING:
    from .types import Result


class SnowglobError(Exception):
    """Base class."""


class TransportError(SnowglobError):
    """No complete reply arrived. `sent` tells whether the server may have acted on the request."""

    def __init__(self, message: str, *, sent: bool = True) -> None:
        super().__init__(message)
        self.sent = sent


class RequestTimeout(TransportError, TimeoutError):
    """No complete reply arrived in time. A command that ran into its own limit is not an error:
    see `Result.timed_out`."""


class CommandFailed(SnowglobError):
    """Raised by `Result.check()`."""

    def __init__(self, result: Result) -> None:
        why = result.error or f"exit code {result.exit_code}"
        tail = result.output.strip()[-500:]
        super().__init__(f"{why}: {tail}" if tail else why)
        self.result = result


class APIError(SnowglobError):
    """The server refused the request. `status` is the HTTP status."""

    def __init__(self, status: int, message: str, retry_after: Optional[float] = None) -> None:
        super().__init__(f"{message} (HTTP {status})")
        self.status = status
        self.message = message
        self.retry_after = retry_after


class BadRequest(APIError):
    """400: an argument is invalid."""


class AuthError(APIError):
    """401 or 403."""


class NotFound(APIError):
    """404: no such machine, branch, file or template."""


class Unsupported(APIError):
    """This server does not have the operation (405 or 501), or does not know one of the arguments (400).
    Nothing has happened."""


class Conflict(APIError):
    """409: a limit on the number of branches, keys or templates."""


class TooLarge(APIError):
    """413."""


class RateLimited(APIError):
    """429, after the retries are used up. `retry_after` is in seconds."""


class ServerError(APIError):
    """5xx. For 503, `retry_after` is the server's requested delay in seconds when it supplies one."""


def api_error(status: int, message: str, retry_after: Optional[float]) -> APIError:
    kinds = {400: BadRequest, 401: AuthError, 403: AuthError, 404: NotFound, 405: Unsupported,
             409: Conflict, 413: TooLarge, 429: RateLimited, 501: Unsupported}
    kind = kinds.get(status, ServerError if status >= 500 else APIError)
    return kind(status, message, retry_after)
