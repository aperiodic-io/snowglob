// SPDX-License-Identifier: Apache-2.0
/// <reference lib="esnext.disposable" preserve="true" />
import { CommandFailed, SnowglobError, NotFound, RequestTimeout, TransportError } from "./errors.js";
import { parse, sleep, type Http, type Json, type Reply } from "./http.js";
import type {
  Branch, CallOptions, Checkpoint, CommandOptions, ExecOptions, ForkOptions, FreshOptions, Output, Repeats, Result, Service, Status, Undo,
} from "./types.js";

/** Snake case to camel case, all the way down. */
export function camel<T>(v: unknown): T {
  if (Array.isArray(v)) return v.map((x) => camel(x)) as T;
  if (typeof v !== "object" || v === null) return v as T;
  return Object.fromEntries(
    Object.entries(v).map(([k, x]) => [k.replace(/_([a-z])/g, (_, c: string) => c.toUpperCase()), camel(x)]),
  ) as T;
}

export function newId(): string {
  const b = crypto.getRandomValues(new Uint8Array(8));
  return `m-${Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("")}`;
}

export function segment(name: string): string {
  // Dots would be resolved as directories, and an empty name is another endpoint.
  if (typeof name !== "string" || name === "" || name === "." || name === "..") throw new TypeError(`not a valid name: "${name}"`);
  return encodeURIComponent(name);
}

export function limit(ms: number | undefined): number {
  const t = ms ?? 30_000;
  if (!(t > 0)) throw new RangeError("timeoutMs must be positive");
  return Math.max(1, Math.round(t));
}

export function expiry(ms: number | undefined): number | undefined {
  if (ms !== undefined && !(ms > 0 && ms <= 31_536_000_000)) throw new RangeError("expiresAfterMs must be between 0 and a year");
  return ms === undefined ? undefined : Math.ceil(ms / 1000);
}

export function result(reply: Json): Result {
  const r = camel<Partial<Result> & Record<string, number>>(reply["result"] ?? {});
  const ns = (name: string) => r[`${name}Ns`] ?? (r[`${name}Us`] ?? 0) * 1000;
  const exitCode = r.exitCode ?? -1;
  const failed = reply["ok"] !== true;
  return {
    exitCode,
    output: r.output ?? "",
    truncated: r.truncated ?? false,
    ...(failed && { error: String(reply["error"] ?? "the command failed") }),
    success: !failed && exitCode === 0,
    timedOut: failed && exitCode === 124,
    cwd: String(reply["cwd"] ?? "/"),
    summonNs: ns("summon"),
    execNs: ns("exec"),
    vanishNs: ns("vanish"),
    walSyncNs: ns("walSync"),
    icount: r.icount ?? 0,
    ramDeltaKib: r.ramDeltaKib ?? 0,
    diskDeltaKib: r.diskDeltaKib ?? 0,
    ...(typeof reply["checkpoint"] === "number" && { checkpoint: reply["checkpoint"] }),
  };
}

function checked(r: Result, check: boolean | undefined): Result {
  if (check && !r.success) throw new CommandFailed(r);
  return r;
}

function service(raw: unknown, apiHost: string): Service {
  const { tapPort, bindAddr, ...s } = camel<Omit<Service, "address"> & { tapPort: number; bindAddr?: string }>(raw);
  let host = (bindAddr ?? "").replace(/^([^:]*|\[.*\]):\d+$/, "$1").replace(/^\[|\]$/g, ""); // may be "address:port"
  if (host === "" || host === "0.0.0.0" || host === "::") host = apiHost;
  return { ...s, sleepThroughTimers: s.sleepThroughTimers ?? false, address: { host, port: tapPort } };
}

/** Settle like `Promise.allSettled` does. */
export async function settle<T>(work: () => T): Promise<PromiseSettledResult<Awaited<T>>> {
  try {
    return { status: "fulfilled", value: await work() };
  } catch (reason) {
    return { status: "rejected", reason };
  }
}

/** A command, or anything that uses the machine. */
export type Variant = string | ((machine: Machine) => unknown);

/** What became of a variant: a command's `Result`, or what the function returned. */
export type Outcome<V> = PromiseSettledResult<V extends (m: Machine) => infer R ? Awaited<R> : Result>;
export type Outcomes<V extends readonly Variant[]> = { -readonly [K in keyof V]: Outcome<V[K]> };

/** At most this long may `fetch` wait for the head of a reply: Node, Bun and Chromium give up after 300 s. */
const LONGEST_SILENCE = 240_000;

/**
 * A Linux machine on the server. Files, processes, working directory and exported variables stay
 * between calls. Commands sent to one machine run one after another.
 */
export class Machine implements AsyncDisposable {
  private readonly path: string;
  private running = 0;
  private depth = 0;

  /** @internal */
  constructor(
    private readonly http: Http,
    readonly id: string,
    readonly template: string,
    /** False if the machine existed before. */
    readonly created: boolean,
    private owned: boolean,
    /** For a fork: programs known to repeat random numbers in all copies. Without it there may be some all the same: see `fork`. */
    readonly repeatsRandom?: readonly Repeats[] | undefined,
  ) {
    this.path = `/v1/sessions/${segment(id)}`;
  }

  /** Run a shell command and wait for it. */
  async exec(command: string, o: ExecOptions = {}): Promise<Result> {
    const timeoutMs = limit(o.timeoutMs);
    if (timeoutMs > LONGEST_SILENCE) {
      const s = this.stream(command, o);
      const out: string[] = [];
      for await (const p of s) out.push(p.data);
      return checked({ ...s.result, output: out.join("") }, o.check);
    }
    return this.command("exec", { command, env: o.env, label: o.label }, timeoutMs, o);
  }

  /**
   * Run Python in the machine's resident interpreter, which saves starting one.
   *
   * Code gets fresh globals each time. `{ payload }` calls the `handler(payload)` that the last such
   * code, or /work/handler.py, defined.
   */
  async rpc(code: string | { payload: string }, o: ExecOptions = {}): Promise<Result> {
    const what = typeof code === "string" ? { code } : { payload: code.payload };
    return this.command("rpc", { ...what, env: o.env, label: o.label }, limit(o.timeoutMs), o);
  }

  private async command(op: string, json: Json, timeoutMs: number, o: ExecOptions): Promise<Result> {
    const r = await this.guard(() =>
      this.http.json({
        method: "POST", path: `${this.path}/${op}`, json: { ...json, timeout_ms: timeoutMs },
        timeoutMs: timeoutMs + this.http.timeoutMs, signal: o.signal,
      }), o.signal);
    return checked(result(r), o.check);
  }

  /** Run a shell command and iterate over its output as it appears. Leaving the loop early stops the command. */
  stream(command: string, o: CommandOptions = {}): Stream {
    const json = { command, env: o.env, label: o.label, timeout_ms: limit(o.timeoutMs) };
    return new Stream(this.events(json, o.signal));
  }

  private async *events(json: Json, signal: AbortSignal | undefined): AsyncGenerator<Output, Result, void> {
    let running = false;
    let reply: Reply | undefined;
    this.running++;
    let alone = false;
    try {
      signal?.throwIfAborted();
      running = true;
      reply = await this.http.open({
        method: "POST", path: `${this.path}/exec/stream`, json, signal, accept: "application/x-ndjson",
      });
      let done: Result | undefined;
      for await (const line of lines(reply, this.http.timeoutMs)) {
        const e = parse(line);
        if (e["type"] === "exit") {
          running = false;
          if (typeof e["result"] !== "object" || !e["result"]) throw new SnowglobError(String(e["error"] ?? "the command failed"));
          done = result(e);
        } else if (typeof e["data"] === "string") {
          yield { type: e["type"] as Output["type"], data: e["data"] };
        }
      }
      if (!done) {
        running = false;
        throw new TransportError("the stream ended before the command did", { sent: true });
      }
      return done;
    } catch (e) {
      const seen = reply && !(e instanceof SnowglobError) ? reply.explain(e) : e;
      if (!signal?.aborted && !(seen instanceof RequestTimeout)) running = false;
      throw seen;
    } finally {
      reply?.close();
      alone = this.running === 1;
      this.running--;
      if (running && alone) await this.stop();
    }
  }

  /** Runs a command. If we give up on it, it is stopped. */
  private async guard<T>(work: () => Promise<T>, signal: AbortSignal | undefined): Promise<T> {
    signal?.throwIfAborted();
    this.running++;
    let gaveUp = false;
    try {
      return await work();
    } catch (e) {
      gaveUp = !!signal?.aborted || e instanceof RequestTimeout;
      throw e;
    } finally {
      // `interrupt` hits whatever is running, so it must be ours beyond doubt.
      const alone = this.running === 1;
      this.running--;
      if (gaveUp && alone) await this.stop();
    }
  }

  /** Interrupt our command after its caller has gone. The request may still be on its way. */
  private async stop(): Promise<void> {
    try {
      for (const pause of [0, 50, 200]) {
        if (pause) await sleep(pause);
        if (this.running) return; // somebody started another command
        const r = await this.http.json({ method: "POST", path: `${this.path}/interrupt`, json: {}, timeoutMs: 2000 });
        if (r["interrupted"]) return;
      }
    } catch {
      // the caller has an error to report already
    }
  }

  private post(op: string, json: Json, o: CallOptions, retry = false): Promise<Json> {
    return this.http.json({ method: "POST", path: `${this.path}/${op}`, json, retry, signal: o.signal });
  }

  private get(op: string, o: CallOptions): Promise<Json> {
    return this.http.json({ method: "GET", path: `${this.path}/${op}`, retry: true, signal: o.signal });
  }

  /** Write a file below /work, creating directories. Returns its size. */
  async write(path: string, data: string | Uint8Array, o: CallOptions = {}): Promise<number> {
    // Not repeated after a lost reply: each write is a step for `undo`.
    const r = await this.http.json({ method: "PUT", path: this.file(path), bytes: data, signal: o.signal });
    return Number(r["bytes"]);
  }

  /** Read a file below /work. */
  read(path: string, o: CallOptions = {}): Promise<Uint8Array> {
    return this.http.bytes({ method: "GET", path: this.file(path), accept: "*/*", retry: true, signal: o.signal });
  }

  /** Read a UTF-8 file below /work. */
  async readText(path: string, o: CallOptions = {}): Promise<string> {
    return new TextDecoder("utf-8", { ignoreBOM: true }).decode(await this.read(path, o));
  }

  private file(path: string): string {
    return `${this.path}/files?path=${encodeURIComponent(path)}`;
  }

  /** Remember the machine's present state under a name, replacing an earlier one. */
  async branch(name: string, o: CallOptions = {}): Promise<Branch> {
    return camel((await this.post("branch", { name }, o))["branch"]);
  }

  /** Go back to a remembered state. Unsaved changes are lost. */
  async checkout(name: string, o: FreshOptions = {}): Promise<Branch> {
    if (o.fresh !== undefined) await this.http.need("fresh", o);
    return camel((await this.post("checkout", { name, fresh: o.fresh }, o))["branch"]);
  }

  /** Forget a remembered state; there is room for 64. False if there was none. */
  async deleteBranch(name: string, o: CallOptions = {}): Promise<boolean> {
    await this.http.need("delete_branch", o);
    return remove(this.http, `${this.path}/branches/${segment(name)}`, o, /^no branch/);
  }

  /** Take back the last exec, rpc or write; or, with the id of a checkpoint, that step and all since. */
  async undo(o: FreshOptions & { to?: number | undefined } = {}): Promise<Undo> {
    if (o.fresh !== undefined) await this.http.need("fresh", o);
    if (o.to !== undefined) await this.http.need("checkpoints", o);
    return camel((await this.post("undo", { to: o.to, fresh: o.fresh }, o))["undo"]);
  }

  /** What `undo` can go back to, oldest first. */
  async checkpoints(o: CallOptions = {}): Promise<Checkpoint[]> {
    await this.http.need("checkpoints", o);
    return camel((await this.get("checkpoints", o))["checkpoints"]);
  }

  /** Stop the running command, like Ctrl-C. False if there was none. */
  async interrupt(o: CallOptions = {}): Promise<boolean> {
    return (await this.post("interrupt", {}, o))["interrupted"] === true;
  }

  /** Put the machine to sleep, background processes included, until it is used again. */
  async park(o: CallOptions = {}): Promise<boolean> {
    return (await this.post("park", {}, o, true))["parked"] === true;
  }

  async status(o: CallOptions = {}): Promise<Status> {
    return camel((await this.get("status", o))["status"]);
  }

  /** TCP ports the machine listens on. */
  async services(o: CallOptions = {}): Promise<Service[]> {
    return ((await this.get("services", o))["services"] as unknown[]).map((s) => service(s, this.http.hostname));
  }

  /** Wait until the machine listens on a port. */
  async waitForService(port: number, o: CallOptions & { timeoutMs?: number | undefined } = {}): Promise<Service> {
    const give = performance.now() + limit(o.timeoutMs);
    for (let pause = 20; ; pause = Math.min(500, pause * 1.5)) {
      const s = (await this.services(o)).find((s) => s.port === port);
      if (s) return s;
      if (performance.now() + pause > give) throw new RequestTimeout(`nothing listens on port ${port}`, { sent: true });
      await sleep(pause, o.signal);
    }
  }

  /** Choose whether timers may wake the sleeping machine while no client is connected. */
  async configureService(port: number, set: { sleepThroughTimers: boolean }, o: CallOptions = {}): Promise<void> {
    await this.http.json({
      method: "PUT", path: `${this.path}/services/${segment(String(port))}`, retry: true, signal: o.signal,
      json: { sleep_through_timers: set.sleepThroughTimers },
    });
  }

  /** Stop the process behind a port, or behind all of them. Returns how many were stopped. */
  async stopService(port: number | "all", o: CallOptions = {}): Promise<number> {
    const path = `${this.path}/services/${segment(String(port))}`;
    return Number((await this.http.json({ method: "DELETE", path, retry: true, signal: o.signal }))["stopped"] ?? 0);
  }

  /**
   * Make independent machines that start from this one's present state, or from a branch: as many as you say,
   * or one for each id in a list. An id that is taken throws `Conflict`.
   *
   * As many as you say show the same moment and cost little more than one, so ask for several at once.
   * Each gets a random seed of its own, unless `exact`. If one cannot be made, the others are deleted again.
   *
   * A program that was running may repeat random numbers in all copies without anybody noticing, one that uses Rust's `rand`
   * for example. Those that the server knows (Deno, Redis) are in `repeatsRandom` of the new machines, and `fresh: "strict"`
   * throws `Conflict` in place of making such a copy. To be safe with every program, start what needs secrets in the copy.
   *
   * Throws `Unsupported` if the server cannot do it; `explore` works everywhere.
   */
  async fork(n: number | readonly string[] = 1, o: ForkOptions = {}): Promise<Forks> {
    // One request for all, unless the caller names them: the server stores this machine for each request.
    const count = typeof n === "number" && n > 1 ? n : undefined;
    const ids = typeof n === "number" ? Array.from({ length: count ? 1 : n }, newId) : n;
    ids.forEach(segment);
    const json = { count, branch: o.branch, exact: o.exact, history: o.history || undefined, expires_after_s: expiry(o.expiresAfterMs), network: o.network, fresh: o.fresh };
    if (json.fresh !== undefined) await this.http.need("fresh", o);
    if (json.history) await this.http.need("fork_history", o);
    if (json.expires_after_s) await this.http.need("expiry", o);
    if (json.network) await this.http.need("strict_fields", o);
    const made: Machine[] = [];
    try {
      for (const id of ids) {
        const r = await this.post("fork", { session_id: id, ...json }, o);
        for (const s of count ? (r["sessions"] as Record<string, unknown>[]) : [r])
          made.push(new Machine(this.http, String(s["session_id"]), String(s["template"] ?? this.template), true, typeof n === "number", camel(s["repeats_random"])));
      }
    } catch (e) {
      await new Forks(made).close();
      throw e;
    }
    return new Forks(made);
  }

  /**
   * Try each variant from the present state, one after another, and undo it again.
   *
   * Afterwards the machine is as it was, until `keep` picks a winner. Outcomes look like those of
   * `Promise.allSettled`.
   */
  async explore<const V extends readonly Variant[]>(variants: V, o: CallOptions = {}): Promise<Exploration<V>> {
    const tag = `explore/${this.depth++}/`;
    const outcomes: PromiseSettledResult<unknown>[] = [];
    let away = false;
    try {
      await this.branch(`${tag}base`, o);
      away = true;
      for (const [i, v] of variants.entries()) {
        outcomes.push(await settle(() => (typeof v === "string" ? this.exec(v, o) : v(this))));
        o.signal?.throwIfAborted();
        await this.branch(`${tag}${i}`, o);
        await this.checkout(`${tag}base`, o);
      }
      away = false;
    } finally {
      this.depth--;
      if (away) await settle(() => this.checkout(`${tag}base`));
    }
    return new Exploration(this, tag, outcomes as Outcomes<V>);
  }

  /** Delete the machine with all its files and branches. False if it was gone already. */
  async delete(o: CallOptions = {}): Promise<boolean> {
    this.owned = false;
    return remove(this.http, this.path, o);
  }

  /** At the end of an `await using` block, a machine without an id of yours is deleted; a named one stays. */
  async [Symbol.asyncDispose](): Promise<void> {
    if (this.owned) await settle(() => this.delete());
  }
}

export async function remove(http: Http, path: string, o: CallOptions, missing = /^/): Promise<boolean> {
  try {
    await http.json({ method: "DELETE", path, retry: true, signal: o.signal });
    return true;
  } catch (e) {
    if (e instanceof NotFound && missing.test(e.reason)) return false;
    throw e;
  }
}

/** Lines of a reply. The server sends a sign of life every 15 seconds, so only silence is a timeout. */
async function* lines(r: Reply, patienceMs: number): AsyncGenerator<string, void, void> {
  const text = new TextDecoder("utf-8", { ignoreBOM: true });
  let rest: string[] = [];
  for (;;) {
    r.patience(patienceMs);
    const piece = await r.read();
    r.patience(Infinity); // our own reader may take its time
    const parts = (piece ? text.decode(piece, { stream: true }) : text.decode()).split("\n");
    rest.push(parts[0]!);
    for (const next of parts.slice(1)) {
      const line = rest.join("");
      rest = [next];
      if (line.trim()) yield line;
    }
    if (!piece) return;
  }
}

/**
 * Output of a running command: iterate over it, then read `result`. Can be iterated once.
 *
 * To stop the command while waiting for output, abort the signal passed to `stream`.
 */
export class Stream implements AsyncIterableIterator<Output>, AsyncDisposable {
  private end: Result | undefined;
  private started = false;

  /** @internal */
  constructor(private readonly events: AsyncGenerator<Output, Result, void>) {}

  /** Exit code and timing; `output` is empty. Available once the stream has ended. */
  get result(): Result {
    if (!this.end) throw new SnowglobError("the command has not finished; read the stream to its end first");
    return this.end;
  }

  async next(): Promise<IteratorResult<Output, undefined>> {
    this.started = true;
    const n = await this.events.next();
    if (!n.done) return n;
    this.end ??= n.value;
    return { done: true, value: undefined };
  }

  /** Stop the command if it is still running. */
  async return(): Promise<IteratorResult<Output, undefined>> {
    if (this.started) await this.events.return(undefined as unknown as Result);
    return { done: true, value: undefined };
  }

  /** Discard remaining output and return the result. */
  async wait(): Promise<Result> {
    while (!(await this.next()).done);
    return this.result;
  }

  [Symbol.asyncIterator](): this {
    return this;
  }

  async [Symbol.asyncDispose](): Promise<void> {
    await this.return();
  }
}

/** Outcomes of `Machine.explore`, in the order of the variants. */
export class Exploration<V extends readonly Variant[] = readonly Variant[]> {
  /** The variants ran one after another, on one machine. */
  readonly parallel = false;

  /** @internal */
  constructor(private readonly machine: Machine, private readonly tag: string, readonly outcomes: Outcomes<V>) {}

  /** Put the machine into the state that this variant left. Valid until the next `explore`. */
  async keep(index: number, o: CallOptions = {}): Promise<void> {
    if (!(index in this.outcomes)) throw new RangeError(`no variant ${index}`);
    await this.machine.checkout(`${this.tag}${index}`, o);
  }
}

/** Independent machines. Close them, or `keep` one. */
export class Forks implements AsyncDisposable {
  /** Variants run at the same time, each on a machine of its own. */
  readonly parallel = true;

  /** @internal */
  constructor(readonly machines: Machine[]) {}

  /** Run one variant on each machine, or one command on all, in parallel. Settles like `Promise.allSettled`. */
  run(command: string): Promise<PromiseSettledResult<Result>[]>;
  run<const V extends readonly Variant[]>(variants: V): Promise<Outcomes<V>>;
  async run(variants: string | readonly Variant[]): Promise<PromiseSettledResult<unknown>[]> {
    const vs = typeof variants === "string" ? this.machines.map(() => variants) : variants;
    if (vs.length !== this.machines.length) throw new RangeError(`${vs.length} variants for ${this.machines.length} machines`);
    return Promise.all(this.machines.map((m, i) => settle(() => {
      const v = vs[i]!;
      return typeof v === "string" ? m.exec(v) : v(m);
    })));
  }

  /** Delete the other machines and return this one, which is now yours to delete. */
  async keep(index: number): Promise<Machine> {
    if (!(index in this.machines)) throw new RangeError(`no machine ${index}`);
    const [m] = this.machines.splice(index, 1);
    await this.close();
    return m!;
  }

  /** Delete the machines. */
  async close(): Promise<void> {
    await Promise.all(this.machines.splice(0).map((m) => settle(() => m.delete())));
  }

  async [Symbol.asyncDispose](): Promise<void> {
    await this.close();
  }
}
