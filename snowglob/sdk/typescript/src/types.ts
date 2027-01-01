// SPDX-License-Identifier: Apache-2.0
/** What a command did. Times are measured by the server, in nanoseconds. */
export interface Result {
  exitCode: number;
  /** stdout and stderr, interleaved. Empty for streams, which deliver it piece by piece. */
  output: string;
  /** Set when the server cut the output to its limit; `output` holds the first part. */
  truncated: boolean;
  /** Set when the command did not run to its end, for example because of its time limit. */
  error?: string;
  /** Exit code 0 and no error. */
  success: boolean;
  /** The command was stopped by its time limit. */
  timedOut: boolean;
  /** Working directory of the next command. */
  cwd: string;
  /** Request to first guest instruction. */
  summonNs: number;
  execNs: number;
  /** Putting the machine away. */
  vanishNs: number;
  /** Waiting for the log to reach the disk. */
  walSyncNs: number;
  /** Guest instructions executed. */
  icount: number;
  ramDeltaKib: number;
  diskDeltaKib: number;
  /** Id of the state before this step, for `undo({ to })`. Missing if the server has no such ids. */
  checkpoint?: number;
}

/** A piece of output from a running command. */
export interface Output {
  type: "stdout" | "stderr";
  data: string;
}

/** A program that hands out the same random numbers in every copy of the machine. */
export interface Repeats {
  pid: number;
  program: string;
}

export interface Branch {
  name: string;
  cwd: string;
  elapsedNs: number;
  durableFs: boolean;
  /** Programs known to repeat random numbers after this. Without it there may be some all the same: see `Machine.fork`. */
  repeatsRandom?: Repeats[] | undefined;
}

export interface Undo {
  /** False when there was nothing to undo. */
  reverted: boolean;
  checkpointsRemaining: number;
  cwd: string;
  elapsedNs: number;
  /** The checkpoint gone back to, if the server has ids for them; null if there was nothing to undo. */
  to?: number | null;
  /** Programs known to repeat random numbers after this. Without it there may be some all the same: see `Machine.fork`. */
  repeatsRandom?: Repeats[] | undefined;
}

/** The state before one exec, rpc or write. */
export interface Checkpoint {
  id: number;
  op: "exec" | "rpc" | "write";
  /** The label given with the step, or the beginning of the command, the code or the path. */
  label: string;
  atUnixMs: number;
}

export interface Status {
  mode: string;
  cwd: string;
  envVars: number;
  checkpoints: number;
  branches: string[];
  diskDeltaKib: number;
  ramDeltaKib: number;
  servicesCount: number;
  vmsAlive: number;
}

export interface MachineInfo {
  sessionId: string;
  template: string;
  cwd: string;
  mode: string;
  ageS: number;
  idleSecs: number;
  expiresAfterS?: number | null;
  ramDeltaKib: number;
  diskDeltaKib: number;
}

/** A TCP port the machine listens on. */
export interface Service {
  port: number;
  /** Where the server exposes it. Connecting wakes the machine. */
  address: { host: string; port: number };
  label: string;
  ramKib: number;
  diskKib: number;
  wakeCount: number;
  lastWakeUs: number;
  lastSleepUs: number;
  /** Timers do not wake the machine while no client is connected. */
  sleepThroughTimers: boolean;
}

export interface Template {
  name: string;
  image: string | null;
  status: "building" | "ready" | "failed";
  error?: string;
  sizeMib: number;
  builtIn: boolean;
}

export interface Health {
  status: string;
  activeSessions: number;
  version: string;
  /** What this server has beyond the first version of the API. */
  features?: string[];
}

/** Options that every call takes. */
export interface CallOptions {
  /** Aborts the call, which then rejects with the signal's reason. A command that was running is stopped. */
  signal?: AbortSignal | undefined;
}

export interface FreshOptions extends CallOptions {
  /** "strict": throw `Conflict` instead if a program is known to repeat random numbers in the copy. */
  fresh?: "strict" | undefined;
}

export interface ForkOptions extends FreshOptions {
  /** Start from this remembered state instead of the present one. */
  branch?: string | undefined;
  /** Repeat this machine's random numbers. */
  exact?: boolean | undefined;
  /** Let the forks undo and check out what this machine can. */
  history?: boolean | undefined;
  /** Delete a fork once nobody has used it for this long. */
  expiresAfterMs?: number | undefined;
  /** Narrows what the forks may reach outside. `exact` ones reach nothing without it. */
  network?: Network | undefined;
}

/** What a machine may reach outside, for example `{ allow: [{ preset: "pypi" }] }`. All forms: docs/NETWORK.md. */
export interface Network {
  allow: readonly Readonly<Record<string, unknown>>[];
  [more: string]: unknown;
}

export interface CommandOptions extends CallOptions {
  /** Time limit for the command, at most an hour. Default 30 000. */
  timeoutMs?: number | undefined;
  /** Variables for this command only. */
  env?: Readonly<Record<string, string>> | undefined;
  /** What `checkpoints` calls this step, instead of the command. */
  label?: string | undefined;
}

export interface ExecOptions extends CommandOptions {
  /** Throw `CommandFailed` unless the exit code is 0. */
  check?: boolean | undefined;
}
