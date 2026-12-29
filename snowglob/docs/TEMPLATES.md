# Templates from a file

A template is a machine that has been booted, filled, warmed and sealed, and is then forked many times. `crates/scene`
builds one from a TOML file. Every step ends in a sealed machine, processes and open databases included, stored under a hash
of its inputs. Adding a migration therefore runs that migration, on a server that is already up.

```sh
cargo run --release -p snowglob-scene --example template -- build crates/scene/templates/postgres/template.toml
#   plan FILE | run FILE CMD... | sql FILE SQL | bench FILE | prune DAYS;  --help is the head of the example
```

## The file

```toml
name = "shop"                     # default: name of the directory
image = "postgres:17-alpine"      # linux/amd64
memory_mib = 1024                 # for processes      disk_mib = 1024   on top of the image      processes = 256
time = "2026-01-01"               # the machine's clock during the build; forks get the present
quiet_ms = 1000                   # settled means: no timer is due for this long
hostname = "snowglob"

[env]                             # for every program, on top of the image's
POSTGRES_PASSWORD = "secret"
POSTGRES_DB = "app"

[postgres]                        # for sql and migrate; the defaults come from POSTGRES_* above
user = "postgres"                 # password, database, port

[[step]]
copy = "seed/"                    # or a list; paths next to the file. A directory stands for its contents
to = "/seed"                      # a trailing / means: into this directory
owner = "postgres"                # default root          mode = "0600"   default 0755 for executables, else 0644

[[step]]
copy = "/usr/local"               # files of another image, with owners, modes and times
from_image = "python:3.12-alpine"
to = "/usr/local"
overwrite = false                 # keep what is already there

[[step]]
run = "make -C /seed"             # a string for sh -c, or a list; must end with status 0
user = "postgres"                 # default: the image's   cwd, env, stdin
timeout = 60                      # seconds of the machine's time; default 300. Allowed in every step

[[step]]
start = []                        # a service. Empty: the image's own command
name = "db"
wait = { port = 5432, sql = "SELECT 1" }    # all must hold; also: file, output, run
reseeds = true                    # see "Random numbers"

[[step]]
migrate = "migrations/*.sql"      # one step per file, 2_x before 10_x      exclude = "*.down.sql"

[[step]]
sql = "VACUUM (ANALYZE)"          # database = "other"

[[distinct]]                      # must differ between two forks, or the build warns
send = "print random()"           # a line for the standard input of a service
to = "worker"
until = "\n"                      # the answer ends with this
```

`name` on a step changes how it is shown; on `start` it names the service, and there it counts as an input.

**SQL** goes statement by statement over a connection that the host injects, from 127.0.0.1, which the official image trusts.
`COPY ... FROM STDIN` with inline data works, so plain `pg_dump` output does. Other psql commands do not; use `run = "psql ..."`.
Statements are not wrapped in a transaction: if one fails, the step does, and the machine it ran on is thrown away.

## What is cached

Key 0 = hash(engine sources, cache secret, image digest, limits, clock). Key *n* = hash(key *n*-1, what step *n* does, contents of
its files). Names, comments and timeouts do not count. A build loads the last step whose key is known and runs the rest.

- **Tags** keep the digest they had when first used, so a cached build needs no network. `--pull` asks again.
- **Engine sources** are those of `mem`, `cpu`, `fs`, `kernel`, `oci` and `template`. Any change starts from nothing.
- **A step file** holds the pages that no earlier step has, and the rest of the machine in full. Everything is checked
  against SHA-256 when read; a damaged file is built again. `prune` deletes what no build used for some days.
- **Commands must not depend on the outside.** There is no network, random bytes and the clock's start are inputs.

**Two builds from nothing are not the same bit for bit.** Programs run natively, on several CPUs and with time that passes, so process
numbers, addresses and the order of rows can differ. What a key stands for is the recipe and its inputs, and a step is run once. (Until
December 2026 an interpreter ran the programs, and `verify` compared two builds; both are gone.)

**Secrets.** Bytes that the guest calls random during a build derive from `CACHE/secret`. Keys made in a build are thus
the same in all forks and in all builds with this cache, but cannot be computed from the template file. Whoever can read the
cache can read everything in it, passwords in `[env]` included; files have mode 0600.

## Settling

After each step the machine runs until nothing is due for `quiet_ms`, skipping idle time. Then it is sealed. A machine that never
gets there (a timer every 100 ms, a busy loop) is sealed after a minute of its time, or 5 s without a pause, with a warning.

After SQL the builder opens one more session. Postgres deletes `pg_internal.init` when catalogs change, and the next session makes
a new one. Without this, that would be the first session of every fork.

`[[warm]]` is refused: it prepared translated code, and there is none any more. For effects that forks should have (caches filled, hint
bits set), use a step.

## Random numbers

`Machine::instantiate` gives each fork its own `getrandom`. It cannot reach a generator that a program seeded before the seal: all
forks repeat its output. The build looks for this in two ways.

1. Our kernel says who asked for random bytes (`Machine::watch_random`), and the build warns about programs that read random bytes and are still running at the end,
   with pid, amount and library. Such a read may be harmless. If the program is known to seed again in each fork, say
   `reseeds = true`. Ignored: up to 8 bytes at once (allocators), and Python's secret for hashing strings, which forks do share.
   Not seen: numbers that a program draws from the processor itself (`rdrand`).
2. It asks two forks with different seeds the same question and warns if the answers agree. For databases it does so by itself.
   `[[distinct]]` adds questions. This is proof, but only for what was asked.

| program | what forks share |
|---|---|
| `postgres:17-alpine` | **The cancel key of the next connection.** The postmaster makes it before it forks the session. It matters only if clients of one fork can reach another. `gen_random_uuid()` and `random()` on new connections differ, because OpenSSL seeds again in a new process. A session open since before the seal has not been tested |
| resident Python | `random`, unless it calls `random.seed()` after the fork, as `files/worker.py` does. `uuid4`, `secrets` and `os.urandom` differ |

## Failures

```
error: shop/template.toml:30: step 6 of 6, migrations/010_x.sql: migrations/010_x.sql:4: column "nope" does not exist (SQLSTATE 42703)
--- statement near
    SELECT nope;
--- last output of the service "postgres"
    2026-01-01 00:00:24.697 UTC [59] ERROR:  column "nope" does not exist at character 8
    2026-01-01 00:00:24.697 UTC [59] STATEMENT:  SELECT nope
--- processes in the machine
        2 postgres
       48 postgres
       ...
```
Also reported: exit status or signal with the end of the output, a service that ended, and a machine in which everybody waits
and no timer is set, at once instead of after a timeout. Steps before the failed one stay cached.

## Shipped templates

| `crates/scene/templates/` | content |
|---|---|
| `python` | Python 3.12 with a resident interpreter, bash, git, compiled standard library |
| `postgres` | Postgres 17 with `snowglob.conf`, an example schema and data |
| `both` | the two in one machine; `db.query()` in Python talks to the server |

## Measured

Native engine, release build, VM with 4 CPUs, 25 December 2026, other work on the machine. `bench FILE` prints these.

| | python | postgres | both |
|---|---|---|---|
| build from nothing (image already downloaded) | 5.9 s | 4.1 s | 6.0 s |
| load from the cache | 46 ms | 189 ms | 227 ms |
| first answer of a fork | 1.5 ms | 18 ms | 18 ms |
| fork, p50 (p99) | 3.8 (11) µs | 11 (36) µs | 9.8 (29) µs |
| fork, connect, `SELECT 1`, p50 (p99) | | 19 (28) ms | 19 (22) ms |
| fork, resident Python answers, p50 (p99) | 9.4 (15) ms | | 9.6 (11) ms |
| fork, `sh -c 'echo hi'`, p50 (p99) | 1.7 (2.6) ms | 1.7 (2.5) ms | 1.7 (2.1) ms |

A fork itself takes microseconds; its first answer pays for the processes that take over its memory. The interpreter with translated code
answered faster here (Python 1.5 ms, `echo hi` 0.4 to 1.0 ms, on another day and so not to be compared exactly) and built 3 to 5 times slower.

## Proposal: an `agent` template

From measurements of `pytest -q` in [../python/README.md](../python/README.md), by effect:

1. **Compile everything**, site-packages included, with `compileall --invalidation-mode unchecked-hash`, and run `pytest` once in a step, since it compiles its
   plugins in its own way. (Measured with the engine of that time: 7,200 M instructions became 1,120 M.) The shipped `python` template leaves out site-packages.
2. **Freeze an interpreter** after its imports: 1,120 M become about 280 M. Needs the kernel patch there; a ready recipe is `python/template/template.toml`.
3. Set `HOME`; `git config --global` fails without. Do not set `PYTHONDONTWRITEBYTECODE`: agents' own modules would be compiled again in each run.

## Limits

- No network in a build, hence no `pip install` or `apk add`. Copy wheels in, or take files from another image.
- The database client sends no encrypted passwords. It relies on `trust` for 127.0.0.1.
- Every fork starts with the same Python hash secret, `boot_id`, and data created in the build.
- Which program read random bytes is certain; through which library is a guess from its stack.
- `snowglob-base-server` does not use this yet; it still builds templates from an image name.
