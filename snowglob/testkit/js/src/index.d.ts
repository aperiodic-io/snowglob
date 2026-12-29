export class TestkitError extends Error {}

export interface Options {
  /** Where to look for the settings, upwards. Default: the current directory. */
  cwd?: string;
  backend?: "auto" | "snowglob" | "template";
  seed?: string;
  inputs?: string | string[];
  url?: string;
  env?: string | string[];
  project?: string;
  keep_seeds?: number;
  image?: string;
}

/** A database of one's own. */
export interface Fork extends AsyncDisposable {
  readonly name: string;
  readonly host: string;
  readonly port: number;
  readonly user: string;
  readonly password: string;
  readonly database: string;
  /** In the format of the setting `url`. */
  readonly url: string;
  /** DATABASE_URL (or what the setting `env` names) and the PG* variables that libpq reads. */
  readonly env: Readonly<Record<string, string>>;
  /** The address in another format: "postgres://{user}:{password}@{host}:{port}/{database}?x=y". */
  format(template: string): string;
  /** Delete it, closing connections that are still open. */
  drop(): Promise<unknown>;
}

export class Testkit {
  private constructor();
  static open(options?: Options): Promise<Testkit>;
  /** Name of the seed for the present schema, built now if there is none yet. */
  seed(): Promise<string>;
  /** A new database. With `keep` it outlives this process until `with-fork --clean`. */
  fork(options?: { keep?: boolean }): Promise<Fork>;
  /** Delete the forks of processes that are gone. */
  reap(): Promise<number>;
  close(): Promise<void>;
}

type Hook = (work: () => unknown) => unknown;

/**
 * A fork for each test, for any runner with these hooks (default: the global ones). Read the properties inside a
 * test. DATABASE_URL names it too, so tests of one file must not run at the same time.
 */
export function useFork(options?: Options & { beforeAll?: Hook; beforeEach?: Hook; afterEach?: Hook; afterAll?: Hook }): Fork;
