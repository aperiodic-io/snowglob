// SPDX-License-Identifier: Apache-2.0
import { CommandFailed, SnowglobError, RequestTimeout } from "./errors.js";
import { Http, sleep, type ClientOptions, type Json } from "./http.js";
import { camel, expiry, limit, Machine, newId, remove, result, segment } from "./machine.js";
import type { CallOptions, ExecOptions, Health, MachineInfo, Network, Result, Template } from "./types.js";

export interface MachineOptions extends CallOptions {
  /** Opens the existing machine with this id, if there is one. */
  id?: string | undefined;
  /** Default "default". No effect on a machine that exists. */
  template?: string | undefined;
  /** Variables for all commands. No effect on a machine that exists. */
  env?: Readonly<Record<string, string>> | undefined;
  /** Delete the machine once nobody has used it for this long. No effect on a machine that exists. */
  expiresAfterMs?: number | undefined;
  /** What it may reach outside, of what the operator allows. Without it nothing. No effect on a machine that exists. */
  network?: Network | undefined;
}

export interface BuildOptions extends CallOptions {
  name: string;
  /** A linux/amd64 image. */
  image: string;
  sizeMib?: number | undefined;
  /** For the image registry. */
  auth?: { username: string; password: string } | undefined;
  force?: boolean | undefined;
  /** Return at once and poll `template()` instead. Default true. */
  wait?: boolean | undefined;
  /** How long to wait. Default 600 000. */
  timeoutMs?: number | undefined;
}

/** Connection to a snowglob server. */
export class Snowglob {
  private readonly http: Http;

  constructor(options: ClientOptions = {}) {
    this.http = new Http(options);
  }

  async health(o: CallOptions = {}): Promise<Health> {
    return camel(await this.get("/healthz", o));
  }

  /**
   * Create a machine, or open the existing one with this id.
   *
   * With `await using`, a machine without an id of yours is deleted at the end of the block.
   */
  async machine(o: MachineOptions = {}): Promise<Machine> {
    // An id chosen here makes the request safe to repeat.
    const id = o.id ?? newId();
    segment(id);
    const expires = expiry(o.expiresAfterMs);
    if (expires) await this.http.need("expiry", o);
    if (o.network) await this.http.need("strict_fields", o); // others would leave it out without a word
    const r = await this.http.json({
      method: "POST", path: "/v1/sessions", retry: true, signal: o.signal,
      json: { session_id: id, template: o.template, env: o.env, expires_after_s: expires, network: o.network },
    });
    const template = String(r["template"] ?? o.template ?? "default");
    return new Machine(this.http, String(r["session_id"]), template, r["created"] !== false, o.id === undefined);
  }

  /** Create a machine, use it, and delete it, for runtimes without `await using`. */
  async withMachine<T>(use: (machine: Machine) => Promise<T> | T, o: Omit<MachineOptions, "id"> = {}): Promise<T> {
    const m = await this.machine({ ...o, id: undefined });
    try {
      return await use(m);
    } finally {
      await m[Symbol.asyncDispose]();
    }
  }

  /**
   * The machine with this id, without asking the server: if there is none, its methods throw `NotFound`.
   * Unlike `machine`, this never creates one. Its `template` is empty.
   */
  attach(id: string): Machine {
    return new Machine(this.http, id, "", false, false);
  }

  /** All machines, or those whose id starts with `prefix`. */
  async machines(o: CallOptions & { prefix?: string | undefined } = {}): Promise<MachineInfo[]> {
    const p = o.prefix ?? "";
    const all = camel<MachineInfo[]>((await this.get(p ? `/v1/sessions?prefix=${encodeURIComponent(p)}` : "/v1/sessions", o))["sessions"]);
    return all.filter((s) => s.sessionId.startsWith(p)); // servers without `list_prefix` send all of them
  }

  async info(id: string, o: CallOptions = {}): Promise<MachineInfo> {
    return camel((await this.get(`/v1/sessions/${segment(id)}`, o))["session"]);
  }

  /** Delete a machine. False if there was none. */
  delete(id: string, o: CallOptions = {}): Promise<boolean> {
    return remove(this.http, `/v1/sessions/${segment(id)}`, o);
  }

  /** Run Python on a fresh machine that is thrown away afterwards. */
  async run(code: string, o: ExecOptions & { template?: string | undefined } = {}): Promise<Result> {
    const timeoutMs = limit(o.timeoutMs);
    const r = result(await this.http.json({
      method: "POST", path: `/v1/sessions/${newId()}/rpc`, signal: o.signal, timeoutMs: timeoutMs + this.http.timeoutMs,
      json: { code, ephemeral: true, template: o.template, env: o.env, timeout_ms: timeoutMs },
    }));
    if (o.check && !r.success) throw new CommandFailed(r);
    return r;
  }

  async templates(o: CallOptions = {}): Promise<Template[]> {
    return camel((await this.get("/v1/templates", o))["templates"]);
  }

  async template(name: string, o: CallOptions = {}): Promise<Template> {
    return camel((await this.get(`/v1/templates/${segment(name)}`, o))["template"]);
  }

  /** Make a template from a container image and wait until it is ready. */
  async buildTemplate(o: BuildOptions): Promise<Template> {
    const give = performance.now() + (o.timeoutMs ?? 600_000);
    const json = { name: o.name, image: o.image, size_mib: o.sizeMib, auth: o.auth, force_rebuild: o.force || undefined };
    const r = await this.http.json({ method: "POST", path: "/v1/templates", json, signal: o.signal });
    let t = camel<Template>(r["template"]);
    if (o.wait === false) return t;
    while (t.status === "building") {
      if (performance.now() > give) throw new RequestTimeout(`template "${o.name}" is still being built`, { sent: true });
      await sleep(250, o.signal);
      t = await this.template(o.name, o);
    }
    if (t.status !== "ready") throw new SnowglobError(`template "${o.name}" could not be built: ${t.error ?? t.status}`);
    return t;
  }

  /** Delete a template. False if there was none. Machines made from it live on. */
  deleteTemplate(name: string, o: CallOptions = {}): Promise<boolean> {
    return remove(this.http, `/v1/templates/${segment(name)}`, o);
  }

  private get(path: string, o: CallOptions): Promise<Json> {
    return this.http.json({ method: "GET", path, retry: true, signal: o.signal });
  }
}
