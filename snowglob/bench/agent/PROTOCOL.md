# Plug in a prototype

`real` talks to every backend, ours included, through one program per backend that reads requests from stdin and writes answers
to stdout, one JSON object per line. Use any language. Try it: `./real.py run ./example_adapter.py --quick`.

Every request has `id` and `op`; the answer repeats `id` and has `"ok": true`, or `"ok": false` and `error`. **Answers may come in
any order, and requests come before earlier ones are answered** (branches and fleets run in parallel): serve them in threads. Write each
answer as one line and flush. stderr goes to the log. When stdin closes, stop everything you started and exit.

| op | request | answer | meaning |
|---|---|---|---|
| `hello` | `root_x86_64`, `root_riscv64`, `env` | `name`, `rewinds` | First, once. Prepare whatever you share between sessions; this is not timed. `rewinds`: what comes back in a rewind, a list out of `files`, `rows`, `processes`, `memory` |
| `create` | `session` | | New session with the content of the root |
| `exec` | `session`, `command`, `timeout_s` | `code`, `output` | `/bin/sh -c command` in `/work`, as root, with `env`. stdout and stderr together. Ends when the shell ends |
| `start` | `session`, `name`, `command` | | A process that outlives the call. Output to `/tmp/NAME.log` |
| `stop` | `session`, `name` | | End it and its children |
| `checkpoint` | `session`, `checkpoint`, `needs` | | Remember the state under this name. No command is running. `needs` says what the session has changed (`files`, `rows`, `processes`); you may ignore it |
| `rewind` | `session`, `checkpoint` | | Go back. The same checkpoint can be used again and again |
| `branch` | `session`, `to`: list of names | | Independent copies of the present state, as new sessions. The original goes on |
| `destroy` | `session` | | Forget it and its checkpoints |
| `stats` | | `cpu_s`, `memory_bytes`, `written_bytes` | Totals since the start for everything you run: processor seconds, memory now without the page cache of files, bytes sent to disk. `null` if unknown: processor time and memory are then measured from outside, by cgroup |

**Roots.** A directory with everything in it: Alpine 3.25, Python 3.14, git, Postgres 17, and Django with history in `/work`. The x86-64 root is ready to use. The
riscv64 root is the same, but its database directory is missing: run `sh /bench/real/initdb.sh` in it once. `$PGDATA` is
`/var/lib/postgresql/data`. Do not change the roots; copy them or put an overlay on top. `/dev`, `/proc` and `/dev/shm` are yours to provide, and
`/tmp` must be writable. Postgres refuses to run as root, so uid 70 must exist.

**What is compared.** Every output with that of the native run. `python3` starts, reads the clock and binds to 127.0.0.1:8000 and to Unix sockets in
`app`; `data` keeps one Python alive and talks to it through two FIFOs. No session needs the network.

**Say so if you do not run the commands as given.** Anything that answers a command without running it afresh (a Python kept warm with Django imported, cached
results) goes into `tricks` in the answer to `hello`, a list such as `["warm python"]`. Such a backend gets a table of its own.

**What a prototype may leave out.** Answer `{"ok": false, "error": "unsupported: ..."}` and the session counts as not run, not as wrong.
`./real.py run ./my_adapter.py -s fix` runs a single session. Without Postgres use `-s fix,data,search`.
