// SPDX-License-Identifier: Apache-2.0
import {
  apiError, APIError, SnowglobError, RateLimited, RequestTimeout, ServerError, TransportError, Unsupported,
} from "./errors.js";

export type Json = Record<string, unknown>;

export interface ClientOptions {
  /** Default: $SNOWGLOB_URL, or http://127.0.0.1:8787. In a browser: the page's own origin. */
  url?: string | undefined;
  /** Default: $SNOWGLOB_API_KEY. */
  apiKey?: string | undefined;
  /** Bounds each request, retries included; a command's own time limit is added to it. Default 60 000. */
  timeoutMs?: number | undefined;
  /** Default 3. */
  maxRetries?: number | undefined;
  /** Replaces the global `fetch`. */
  fetch?: typeof fetch | undefined;
}

export interface Call {
  method: string;
  path: string;
  json?: Json | undefined;
  bytes?: Uint8Array | string | undefined;
  accept?: string;
  /** Repeating the request does no harm. */
  retry?: boolean;
  timeoutMs?: number;
  signal?: AbortSignal | undefined;
}

/** A successful reply whose body is still arriving. */
export interface Reply {
  /** The next piece of the body, or undefined at its end. */
  read(): Promise<Uint8Array | undefined>;
  /** Restart the clock: time out this many milliseconds from now, or never if `Infinity`. */
  patience(ms: number): void;
  /** Turn whatever reading the body threw into the error the caller should see. */
  explain(e: unknown): unknown;
  /** Must be called in the end. Unless the body was read to its end, this drops the connection. */
  close(): void;
}

const RETRY_CAP = 2000;
const LONGEST_TIMER = 2 ** 31 - 1;
/** Failures to connect, as Node, Bun and Deno report them. Browsers do not tell. */
const NOT_CONNECTED = /ECONNREFUSED|ENOTFOUND|EAI_AGAIN|EHOSTUNREACH|ENETUNREACH|UND_ERR_CONNECT_TIMEOUT|ConnectionRefused|connection refused|dns error/i;

function environment(name: string): string | undefined {
  try {
    const g = globalThis as { process?: { env?: Record<string, string | undefined> } };
    return g.process?.env?.[name] || undefined;
  } catch {
    return undefined; // Deno without permission
  }
}

function unsent(e: unknown): boolean {
  for (let x = e as { code?: unknown; message?: unknown; cause?: unknown; errors?: unknown[] } | undefined, n = 0;
    x && n < 5; x = (x.cause ?? x.errors?.[0]) as typeof x, n++) {
    if (NOT_CONNECTED.test(`${x.code} ${x.message}`)) return true;
  }
  return false;
}

/** Wait, unless aborted: then throw the reason. */
export function sleep(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal?.aborted) return reject(signal.reason);
    const stop = () => {
      clearTimeout(timer);
      reject(signal?.reason);
    };
    const timer = setTimeout(() => {
      signal?.removeEventListener("abort", stop);
      resolve();
    }, ms);
    signal?.addEventListener("abort", stop, { once: true });
  });
}

/** Requests, authentication and retries. */
export class Http {
  readonly base: string;
  readonly hostname: string;
  readonly timeoutMs: number;
  private readonly maxRetries: number;
  private readonly fetch: typeof fetch;
  private readonly headers: Record<string, string> = {};
  private features: readonly string[] = [];

  constructor(o: ClientOptions) {
    const page = (globalThis as { location?: { origin?: string } }).location?.origin;
    const given = o.url ?? environment("SNOWGLOB_URL") ?? (page?.startsWith("http") ? page : "http://127.0.0.1:8787");
    const u = new URL(given.includes("://") ? given : `http://${given}`);
    if (!/^https?:$/.test(u.protocol) || u.search || u.hash || u.username) throw new TypeError(`not a server URL: ${given}`);
    this.base = u.origin + u.pathname.replace(/\/+$/, "");
    this.hostname = u.hostname.replace(/^\[|\]$/g, "");
    this.timeoutMs = o.timeoutMs ?? 60_000;
    this.maxRetries = o.maxRetries ?? 3;
    this.fetch = o.fetch ?? ((...a) => globalThis.fetch(...a)); // browsers insist on `this`
    const key = o.apiKey ?? environment("SNOWGLOB_API_KEY");
    if (key) {
      if (!/^[!-~]+$/.test(key)) throw new TypeError("the API key contains spaces, line breaks or non-ASCII characters");
      this.headers["Authorization"] = `Bearer ${key}`;
    }
  }

  /**
   * Throw `Unsupported` unless the server announces a feature. A server that lacks it would ignore the
   * argument that asks for it, and for example undo one step instead of many.
   */
  async need(feature: string, o: { signal?: AbortSignal | undefined }): Promise<void> {
    if (!this.features.includes(feature)) {
      const r = await this.json({ method: "GET", path: "/healthz", retry: true, signal: o.signal });
      this.features = (r["features"] as string[] | undefined) ?? [];
    }
    if (!this.features.includes(feature)) throw new Unsupported(501, `this server does not have "${feature}"`);
  }

  /**
   * Send a request until it is answered with success.
   *
   * A 429 or 421 is refused before anything has happened, so any request may be sent again; the same
   * goes for connections that could not be opened. Everything else is repeated only if `retry` is set.
   */
  async open(c: Call): Promise<Reply> {
    const give = performance.now() + (c.timeoutMs ?? this.timeoutMs);
    for (let attempt = 0; ; attempt++) {
      let err: unknown;
      try {
        return await this.once(c, give - performance.now());
      } catch (e) {
        err = e;
      }
      const again =
        err instanceof APIError
          ? err instanceof RateLimited || err.status === 421 || (c.retry && err instanceof ServerError)
          : err instanceof TransportError && !(err instanceof RequestTimeout) && (c.retry || !err.sent);
      const backoff = (0.5 + Math.random() / 2) * Math.min(RETRY_CAP, 100 * 2 ** attempt);
      const wait = Math.max(backoff, (err instanceof APIError && err.retryAfterMs) || 0);
      if (!again || attempt >= this.maxRetries || performance.now() + wait >= give) throw err;
      await sleep(wait, c.signal);
    }
  }

  private async once(c: Call, timeoutMs: number): Promise<Reply> {
    c.signal?.throwIfAborted();
    const stop = new AbortController();
    let late = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const clock = (ms: number) => {
      clearTimeout(timer);
      if (ms === Infinity) return;
      timer = setTimeout(() => {
        late = true;
        stop.abort();
      }, Math.min(Math.max(ms, 0), LONGEST_TIMER));
    };
    const abort = () => stop.abort(c.signal?.reason);
    // Deno now and then forgets to pass an abort on to a pending read, so do not wait for that.
    let give: ((e: unknown) => void) | undefined;
    stop.signal.addEventListener("abort", () => give?.(stop.signal.reason), { once: true });
    const cut = <T>(work: Promise<T>) => new Promise<T>((yes, no) => {
      if (stop.signal.aborted) no(stop.signal.reason);
      give = no;
      work.then(yes, no);
    });
    let reader: ReadableStreamDefaultReader<Uint8Array> | undefined;
    const close = () => {
      clearTimeout(timer);
      c.signal?.removeEventListener("abort", abort);
      stop.abort();
      reader?.cancel().catch(() => {});
    };
    const explain = (e: unknown): unknown => {
      if (c.signal?.aborted) return c.signal.reason;
      if (late) return new RequestTimeout("the request timed out", { sent: true, cause: e });
      if (e instanceof SnowglobError) return e;
      const why = (e as { cause?: { message?: string } })?.cause?.message || (e as Error)?.message || String(e);
      return new TransportError(why, { sent: !unsent(e), cause: e });
    };
    clock(timeoutMs);
    c.signal?.addEventListener("abort", abort, { once: true });
    try {
      const headers: Record<string, string> = { ...this.headers, Accept: c.accept ?? "application/json" };
      const body = c.json ? JSON.stringify(c.json) : c.bytes;
      if (body !== undefined) headers["Content-Type"] = c.json ? "application/json" : "application/octet-stream";
      const r = await cut(this.fetch(this.base + c.path, {
        method: c.method,
        headers,
        body: (body ?? null) as BodyInit | null,
        signal: stop.signal,
        redirect: "manual", // a redirect is an error, but with "error" Node repeats a POST without its body after a 421
        cache: "no-store",
        // Pages of the console are signed in by a cookie; a key must not be mixed up with it.
        credentials: this.headers["Authorization"] ? "omit" : "same-origin",
      }));
      if (!r.ok) throw refusal(r, await cut(r.text()), c.json);
      reader = r.body?.getReader();
      const read = async () => reader && (await cut(reader.read())).value;
      return { read, patience: clock, explain, close };
    } catch (e) {
      const seen = explain(e);
      close();
      throw seen;
    }
  }

  async bytes(c: Call): Promise<Uint8Array> {
    const give = performance.now() + (c.timeoutMs ?? this.timeoutMs);
    for (let attempt = 0; ; attempt++) {
      const r = await this.open({ ...c, timeoutMs: give - performance.now() });
      try {
        const parts: BlobPart[] = [];
        for (let p; (p = await r.read()); ) parts.push(p as BlobPart);
        return new Uint8Array(await new Blob(parts).arrayBuffer());
      } catch (e) {
        const seen = r.explain(e);
        if (!c.retry || !(seen instanceof TransportError) || seen instanceof RequestTimeout || attempt >= this.maxRetries) throw seen;
      } finally {
        r.close();
      }
    }
  }

  async json(c: Call): Promise<Json> {
    return parse(new TextDecoder().decode(await this.bytes(c)));
  }
}

export function parse(text: string): Json {
  let j: unknown;
  try {
    j = JSON.parse(text);
  } catch {
    // reported below
  }
  if (typeof j !== "object" || j === null || Array.isArray(j)) {
    throw new SnowglobError(`the server did not answer with a JSON object: ${text.slice(0, 200)}`);
  }
  return j as Json;
}

/** The field of our request that an older server does not know, if that is why it refused. */
function unsupported(reason: string, sent: Json): string | undefined {
  if (!/unknown field/i.test(reason)) return undefined;
  const names = Object.entries(sent).flatMap(([k, v]) =>
    [k, ...(typeof v === "object" && v && !Array.isArray(v) ? Object.keys(v).map((x) => `${k}.${x}`) : [])]);
  return names.find((n) => ["'", '"', "`"].some((q) => reason.includes(q + n + q)));
}

function refusal(r: Response, text: string, sent?: Json): APIError {
  let body: Json = {};
  try {
    body = parse(text);
  } catch {
    // a proxy's error page
  }
  const reason = String(body["error"] ?? "") || text.slice(0, 200).trim() || (r.status < 400 ? "unexpected redirect" : "no explanation");
  const field = r.status === 400 && sent ? unsupported(reason, sent) : undefined;
  if (field) return new Unsupported(400, `this server does not support "${field}"`);
  const after = [r.headers.get("retry-after"), body["retry_after_s"]]
    .map((v) => (v === null || v === undefined || v === "" ? NaN : Number(v)))
    .find((v) => v >= 0);
  return apiError(r.status, reason, after === undefined ? undefined : after * 1000);
}
