// SPDX-License-Identifier: Apache-2.0
import type { Result } from "./types.js";

/** Everything this package throws, apart from `TypeError` and `RangeError` for impossible arguments. */
export class SnowglobError extends Error {
  override name = "SnowglobError";
}

/** No complete reply arrived. */
export class TransportError extends SnowglobError {
  override name = "TransportError";
  /** Whether the server may have acted on the request. */
  readonly sent: boolean;

  constructor(message: string, options: { sent: boolean; cause?: unknown }) {
    super(message, { cause: options.cause });
    this.sent = options.sent;
  }
}

/** No complete reply arrived in time. A command that ran into its own limit is not an error: see `Result.timedOut`. */
export class RequestTimeout extends TransportError {
  override name = "RequestTimeout";
}

/** A command failed and `check` was set. */
export class CommandFailed extends SnowglobError {
  override name = "CommandFailed";
  readonly result: Result;

  constructor(result: Result) {
    const why = result.error ?? `exit code ${result.exitCode}`;
    const tail = result.output.trim().slice(-500);
    super(tail ? `${why}: ${tail}` : why);
    this.result = result;
  }
}

/** The server refused the request. */
export class APIError extends SnowglobError {
  override name = "APIError";
  /** The HTTP status. */
  readonly status: number;
  /** The server's explanation. */
  readonly reason: string;
  /** How long the server asks to wait before trying again. */
  readonly retryAfterMs: number | undefined;

  constructor(status: number, reason: string, retryAfterMs?: number) {
    super(`${reason} (HTTP ${status})`);
    this.status = status;
    this.reason = reason;
    this.retryAfterMs = retryAfterMs;
  }
}

/** 400: an argument is invalid. */
export class BadRequest extends APIError {
  override name = "BadRequest";
}
/** 401 or 403. */
export class AuthError extends APIError {
  override name = "AuthError";
}
/** 404: no such machine, branch, file or template. */
export class NotFound extends APIError {
  override name = "NotFound";
}
/** This server does not have the operation (405 or 501), or does not know one of the options (400). Nothing has happened. */
export class Unsupported extends APIError {
  override name = "Unsupported";
}
/** 409: a limit on the number of branches, keys or templates. */
export class Conflict extends APIError {
  override name = "Conflict";
}
/** 413. */
export class TooLarge extends APIError {
  override name = "TooLarge";
}
/** 429, after the retries are used up. `retryAfterMs` is the requested delay. */
export class RateLimited extends APIError {
  override name = "RateLimited";
}
/** 5xx. For 503, `retryAfterMs` is the requested delay when the server supplies one. */
export class ServerError extends APIError {
  override name = "ServerError";
}

const KINDS: Record<number, typeof APIError> = {
  400: BadRequest,
  401: AuthError,
  403: AuthError,
  404: NotFound,
  405: Unsupported,
  409: Conflict,
  413: TooLarge,
  429: RateLimited,
  501: Unsupported,
};

/** @internal */
export function apiError(status: number, reason: string, retryAfterMs?: number): APIError {
  return new (KINDS[status] ?? (status >= 500 ? ServerError : APIError))(status, reason, retryAfterMs);
}
