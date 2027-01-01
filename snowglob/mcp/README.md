# MCP server for snowglob

Gives an agent a Linux machine that it can rewind and branch. Python 3.9+, no dependencies besides
[our SDK](../sdk/python). Speaks MCP revision
[2026-07-28](https://modelcontextprotocol.io/specification/2026-07-28) and, for older clients, 2025-11-25 and 2025-06-18.
Not published; run it from this directory.

```sh
export SNOWGLOB_URL=http://127.0.0.1:8787 SNOWGLOB_API_KEY=sg_...
./snowglob-mcp stdio                          # the client starts this itself
./snowglob-mcp http --port 8790               # shows a token on a terminal if SNOWGLOB_MCP_SECRET is not set; a pipe or file gets no token
```

```json
{"mcpServers": {"snowglob": {"command": "/path/to/snowglob/mcp/snowglob-mcp", "args": ["stdio"],
                         "env": {"SNOWGLOB_URL": "http://127.0.0.1:8787", "SNOWGLOB_API_KEY": "sg_..."}}}}
```

| option | |
|---|---|
| `--machine NAME` (stdio), `--one-machine` (HTTP, one per token) | Work on one fixed machine. `start` and the `machine` argument disappear. Best when one process or token serves one task |
| `--from SESSION` | New machines are forks of a prepared session, such as one with Postgres running and test data loaded. The session itself is never changed |
| `--fresh` | Refuse new branches while a program runs that is known to repeat its random numbers in all of them (Deno, Redis). Many can't be known, such as one that uses Rust's `rand`: see [SECRETS_IN_COPIES.md](../docs/SECRETS_IN_COPIES.md). Without the switch, the answers of `branch` and `rewind` name them |
| `--template NAME` | Template of new machines. Given several times, the model may choose |
| `--max-machines`, `--max-branches`, `--expire-hours` | 100 per caller, 16 per machine, 72 h without use. Expired machines are deleted when their owner starts another; those of `--machine` and `--one-machine` never |
| `--allow-host`, `--allow-origin` (HTTP) | Needed behind a proxy, and for web pages. TLS is the proxy's job |
| `--max-connections` (HTTP) | 100 per caller, and as many for all who have not shown a token yet: of those the oldest is closed for a new one. Host, origin and token are checked before a request's body is read, and one caller's bodies take 64 MiB at a time |

For several callers over HTTP, set `SNOWGLOB_MCP_SECRET` (32 characters or more) and hand out `./snowglob-mcp token NAME --days 30`.
Changing the secret is the only way to revoke tokens before they expire.

## Tools

| tool | |
|---|---|
| `start` | A new machine; returns its id |
| `run` | Shell command: exit code and output |
| `read_file`, `write_file` | Text below `/work`. Reads pages of 400 lines, and the rest of long outputs. With `replaces`, a write is an edit |
| `sql` | Postgres in the machine, through its own `psql`; CSV |
| `checkpoint`, `rewind` | Name a state; go back to it, or to the state before any of the last 64 steps |
| `branch`, `compare`, `keep` | Independent copies; their differences in files, schema and rows; choose one and delete the others |

```
> run {"command": "pytest -q", "branch": "fix-a"}
[exit 1 after 2.3 s on fix-a; undo: #17]
Shown: lines 1-31 and 5214-5290 of 5290. Rest: read_file path="out:3fa81c" offset=32. Or filter in the command (grep, tail).
...
> rewind {"to": "#17", "branch": "fix-a"}
[fix-a is back at before `pytest -q`, 1 step taken back. To return: rewind to="before-rewind"]
```

## Why it is like this

* **State is named, never implied.** The protocol has no sessions since 2026-07-28, and one stdio process may serve several
  conversations. Hence the machine id, and hence no "current branch": with one branch the argument can be left out, with several
  it is required. A forgotten argument costs one harmless error instead of a change in the wrong place.
* **Every change can be taken back.** The server records a step before each `run`, `sql` and `write_file`; we give the step an id
  and put it on the first line of the result. Rewinding saves the present state first. `start` always exists, and so does the
  moment of branching (`branched`, or `start` on servers without `fork_history`).
  The exception is `keep`: what it deletes is gone.
* **One current directory.** File tools resolve relative paths like the shell does, since test output names files that way, and answer with the full path.
* **Short results.** At most 8,000 characters of output (beginning and end), 16,000 for a page of a file, 12,000 for a comparison. Colours and progress
  bars are removed. Results are text only: many clients would show the model `structuredContent` as well, and charge it twice.
  The tool definitions take about 10,000 characters, 8,500 with a fixed machine.
* **Our remarks come before the machine's output,** so a program cannot append text that looks like ours. Programs can still
  print instructions aimed at the model; that is for the client to guard against.
* **An exit code other than 0 is not an error** of the call; a timeout, a refused argument and failed SQL are. Error texts say whether anything was done
  and what to try next.
* **45 s is the default limit,** because many clients give up after 60. Clients that ask for progress get a sign of life every 5 s.
* **Pipes do not hide failures.** `pytest | tail -3` exits with 0 when tests fail, and `&& git commit` goes ahead. `sh` has no `PIPESTATUS`, so `run` makes
  the programs before a `|` report their status, and the result says `Hidden by a pipe: ... ended with exit 1`. Commands with substitutions, subshells,
  loops or here-documents run as they are, without this check (`snowglob_mcp/shell.py`).
* **`run`, `write_file` and `sql` take several `branches`**, work on them at the same time, and answer in one part for each. They fail separately.
* **Comparing leaves no trace.** It works on two throwaway forks. Row contents are compared by hash, so it reads every table;
  after 30 s it says that rows were not compared.

## Walls between callers

The session ids of a machine start with a hash of the caller (the token's name; over stdio a constant) and the machine id.
Branch names cannot contain dots, so nothing the model writes can point outside this prefix. Machine ids have 96 random bits;
an id seen by another caller does not work for them. Ids of sessions are removed from error texts.

* The MCP server's API key can still reach every session of its tenant. A bug here would not be stopped by the server until it has `key_prefix`; see below.
* Over stdio, processes with the same API key are the same caller. Only the random id separates their machines.
* **HTTP tokens are for operators who run both ends:** the MCP server and the clients that connect to it. They are signed bearer tokens of our own, handed out by hand.
  There is no OAuth: no sign-in, no discovery, no scopes, no revoking of a single token. Clients that insist on OAuth cannot connect, and
  this is not a way to offer the server to the public.
* Isolation of the guest is snowglob's business. The security review is still open, so do not run untrusted code yet.
* A fork copies secrets that are in the machine's memory or files, and can repeat those that a running program draws later: see `--fresh`.

## What we need

The section "Planned" of [HTTP_API.md](../docs/HTTP_API.md) specifies it, the fake server and the SDK have it, and we use it as soon as the server
announces it in `/healthz` (restart the MCP server after an update). Until then we do without:

| feature | without it |
|---|---|
| `checkpoints` | We count steps ourselves and send up to 64 single undos. Labels are lost when the MCP server restarts, and only one MCP server at a time can serve a machine |
| `fork_history` | A new branch has no earlier checkpoints, so after `keep` one cannot go back beyond the moment of branching |
| `key_prefix` | Only our code separates callers. With it, give the MCP server a key limited to `mcp-`, and name the session for `--from` accordingly |
| `expiry` | Copies for `compare` that a crash leaves behind (`mcp-*._*`) stay |
| `list_prefix` | We receive the list of all sessions of the tenant when we first meet a machine |

`delete_branch` we do not use yet. `expiry` is no replacement for `--expire-hours`: a machine is several sessions, and an unused branch must not
disappear while another one is in use.

Besides: `fork`, `undo` and `checkout` must go on leaving a running Postgres intact, with its connections over the Unix socket. This works today
(`tests/real.py`), and `compare` and `sql` rely on it. Templates with Postgres already running would make `--from` unnecessary for most uses.

## Example

`examples/fix_test.py` plays a coding agent on a real server: a test fails in a git repository, two fixes are tried in branches with pytest, compared,
one is kept and committed, and one slip is taken back. It prints every call and its time. On a development machine with 4 cores (2026-12-24, three runs):
18 calls in 11 to 14 s, almost all of it pytest, 2 to 4 s each time, which natively takes 0.4 s. `rewind` and `keep` took 2 to 8 ms, edits 3 to 8, `branch` into two 88 to 130, `compare` 111 to 127, `start`
134 to 190 (the machine holds a Debian with 1.6 GB of files). With `branches` it is 15 calls. A later server of the same day (24d0464) was slower: 22 to 28 s, pytest 3 to 8 s,
`branch` 480 to 570 ms. [../python](../python/README.md) is about making pytest faster. The model would read and write 5,600 characters, besides the tool definitions.

## Tests

`tests/run.py` runs everything twice, with the API as planned and as it is today. It starts the fake server of `sdk/conformance`, the MCP server, and a scripted client on both transports; no model and no
key are involved. `sql` is tested with a native Postgres, if there is one. The fake server cannot copy a running Postgres,
so there the two branches use different databases.

`SNOWGLOB_URL=... SNOWGLOB_API_KEY=... tests/real.py [--from SESSION]` runs a short session against a real server: processes that survive rewind and
branch, compare, keep; and, if the session runs Postgres, a branched database and a query that is running during the fork. All steps passed on
2026-12-24 with a server built from this branch, with `python:3.12-alpine` and with `postgres:16-alpine`.

`npx @modelcontextprotocol/conformance@0.2.0 server` (through a proxy that adds the token) passes every check that applies to a server with tools only:
`server-initialize`, `ping`, `tools-list`, `http-header-validation`, `dns-rebinding-protection` (with `--allow-origin`), and
`server-stateless`, `caching` and `http-custom-header-server-validation` except for checks that need the suite's own demo tools, or prompts and resources,
which we do not have. The official Python client 2.4.1 works on both transports, in current and in legacy mode. Both were run by hand on 2026-12-24.

Known gaps: cancelling does not work for old clients over HTTP (the command runs until its time limit), and JSON-RPC batches of revision 2025-03-26 are not supported.
