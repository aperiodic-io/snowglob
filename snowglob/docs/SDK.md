# Client SDKs

`sdk/python` (3.9+) and `sdk/typescript` (Node 20+, Bun, Deno, browsers) speak the API in
[HTTP_API.md](HTTP_API.md). Neither has dependencies. `sdk/conformance` checks a server against that
document, `sdk/examples` has complete programs. Nothing is published; use the packages from this directory.

```sh
pip install ./sdk/python
cd sdk/typescript && npm run build      # needs tsc; writes dist/esm and dist/cjs
export SNOWGLOB_URL=http://127.0.0.1:8787 SNOWGLOB_API_KEY=mote_...
```

## Use

```python
from snowglob import Snowglob

with Snowglob() as snowglob, snowglob.machine() as m:          # a machine without a name is deleted at the end
    m.write("app.py", "print('hi')")
    r = m.exec("python3 app.py", timeout=10)       # r.output, r.exit_code, r.error, r.exec_ns, ...
    r.check()                                      # raise CommandFailed unless it succeeded

    with m.stream("make") as s:                    # leaving the block early stops the command
        for o in s:
            print(o.type, o.data, end="")
    print(s.result.exit_code)

    m.rpc("def handler(p): return p.upper()")      # resident Python, no process to start
    m.rpc(payload="hi").output

    m.branch("clean"); m.exec("rm -rf /work"); m.checkout("clean")
    m.undo()                                       # take back the last exec, rpc or write
    r = m.exec("make", label="build"); m.undo(to=r.checkpoint)   # that step and all since (see "Ahead of the server")

net = snowglob.machine(network={"allow": [{"preset": "pypi"}]})   # reaches that and nothing else, if the operator allows it (`snowglob serve --network`)

db = snowglob.machine("my-db", template="postgres")    # named: created once, found again later
host, port = db.wait_for_service(5432).address     # the port is open; a server that still starts may refuse
db.park()                                          # asleep until somebody connects
snowglob.attach("my-db").exec("true")                  # no request to open it; NotFound if there is none
```

`AsyncSnowglob` has the same methods as coroutines. In TypeScript:

```ts
import { Snowglob } from "snowglob-sdk";

const snowglob = new Snowglob();
await using m = await snowglob.machine();              // or: await snowglob.withMachine(async (m) => { ... })
const r = await m.exec("make", { timeoutMs: 60_000, check: true, signal });
for await (const { type, data } of m.stream("make test")) process.stdout.write(data);
```

### Try several things, keep one

```python
x = m.explore(["patch -p1 < a.diff && make test", "patch -p1 < b.diff && make test", some_function])
x.keep(0)                                          # the machine takes the state that variant 0 left

with m.fork(3) as forks:                           # independent machines, in parallel
    results = forks.run(["make -j1", "make -j4", some_function])
    best = forks.keep(1)                           # the others are deleted
```

To name the forks yourself: `m.fork(ids=["job-7.a", "job-7.b"])`, in TypeScript `m.fork(["job-7.a", "job-7.b"])`.

`explore` uses branch and checkout on one machine, one variant after another. `fork` clones the machine.
Their results say which it was: `parallel` is false for `explore` and true for `fork`.
Exceptions become outcomes; in TypeScript outcomes look like those of `Promise.allSettled`, typed per variant.

**Secrets in copies.** A program that was running can repeat its random numbers in every copy, unnoticed if it uses Rust's `rand` for example. The ones that
the server knows (Deno, Redis) are in `repeats_random` of the new machines and of the results of `undo` and `checkout`, and `fresh="strict"` raises `Conflict` in place of
such a copy; in TypeScript `repeatsRandom` and `{ fresh: "strict" }`. The remedy for every program: [SECRETS_IN_COPIES.md](SECRETS_IN_COPIES.md).

## Ahead of the server

The section "Planned" of [HTTP_API.md](HTTP_API.md) is in the SDKs already: `checkpoints()`, `undo(to=)`, `Result.checkpoint`, `delete_branch()`,
`fork(history=, expires_after=, fresh=)`, `machine(expires_after=)`. On a server that does not announce the feature they raise `Unsupported` before
anything has happened. `Result.checkpoint` is `None` there; `machines(prefix=)` works everywhere.

Servers that announce `strict_fields` refuse options they do not know. That, too, becomes `Unsupported` ("this server does not support 'label'"), with status 400,
and nothing has happened. Other servers ignore them, `label=` for example. The SDKs send an option only if the caller has set it, except for the time limit of a command.

## What happens when something goes wrong

| | |
|---|---|
| Exit code other than 0 | A normal `Result`. `check` turns it into `CommandFailed` |
| Command ran into its own `timeout` | A `Result` with exit code 124, `timed_out` and the partial output |
| Server refused | `APIError`: `BadRequest`, `AuthError`, `NotFound`, `Unsupported`, `Conflict`, `TooLarge`, `RateLimited`, `ServerError` |
| No complete reply | `TransportError`; `.sent` tells whether the server may have acted |
| No reply in time | `RequestTimeout`, also a `TransportError` (in Python a `TimeoutError` too) |

**Retries.** Up to 3, with growing random pauses, all within the request's deadline.

* 429 and 421 are refused before anything has happened, so every request is repeated. `Retry-After` is
  honoured; if it reaches beyond the deadline, the error is raised at once.
* The same goes for connections that could not be opened (browsers do not tell, so not there).
* After a lost reply or a 5xx only harmless requests are repeated: reads, deletes, `park`, service settings
  and creating a machine, whose id the client chooses. `exec`, `rpc`, `write`, `branch`, `checkout`, `undo`
  and `fork` may have happened, and are not.

**Time.** The client's `timeout` (60 s) bounds each request with its retries. For `exec` and `rpc` the
command's own limit (30 s, at most an hour) is added. For a stream it bounds silence, not length: the server
gives a sign of life every 15 s. A command waiting behind another on the same machine uses up this time.

**Cancelling.** Cancelling the task, aborting the signal, Ctrl-C, a client-side timeout and leaving a stream
early all drop the connection and then stop the command with `interrupt`. Since that hits whatever is
running, it is only sent if this object has no other command on the machine.

**Connections** are kept and reused. The Python clients do not read proxy settings. Share one `Snowglob` between
threads; use one `AsyncSnowglob` per event loop.

**TypeScript** goes through `fetch`. `exec` with a limit above 4 minutes uses the stream endpoint, because
`fetch` gives up when no headers arrive for 5; `rpc` has no such way out. The server sends no CORS headers, so
a page must come from the server itself or from a proxy in front of it, and a key in a page is a public key.

## Tests

```sh
cd sdk/python && PYTHONPATH=src python3 -m unittest discover -s tests && mypy src
cd sdk/typescript && npm test           # every runtime found: Node, Bun, Deno ($DENO), Chromium (playwright)
cd sdk/conformance && python3 run.py    # --url URL --key KEY for a real server
python3 run.py --official DIR           # also run the public vers-burst clients, unmodified
```

`python3 run.py --today` and `fake_server.py --today` leave out what is planned.

Without `SNOWGLOB_URL` the tests start `sdk/conformance/fake_server.py`. It implements the whole API, listens on
loopback only and requires a key, but it runs commands **on your computer, without isolation**: `/work` is a
temporary directory, and branches are copies of it. It keeps files, directory, variables and the RPC handler,
not processes. It is a reference for the protocol and nothing else.

The suite only uses HTTP. It makes sessions named `ct-*` and deletes them, and one API key, which it revokes.
What a server does not implement (405) is skipped; run it once with `--demo` and once with a low `--rps`
and `--in-flight` to cover everything. `--official` downloads the clients from PyPI and npm once, checks
pinned hashes, and exercises them as their documentation describes.

## Examples

| | |
|---|---|
| `agent.py` | Tool loop with a scripted model: bash, write_file, undo |
| `explore.mjs` | Three candidate fixes, in parallel if the server can fork; keep the fastest that is right |
| `untrusted.py` | Unknown code on throwaway machines, with limits on time, output and memory |
| `postgres_tests/` | A pytest suite in which each test gets a copy of a prepared, running Postgres |
| `postgres.py`, `postgres.mjs` | Stock Postgres that sleeps between connections; take back a migration with `checkout`. Need `psycopg` and `pg`, and a real server |
