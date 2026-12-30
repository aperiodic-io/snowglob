# Outbound networking

Status: works in the server, off unless the operator gives rules. Not reviewed by anybody but its author yet. See "In the server" and
"State and gaps" at the end.

Goal: `pip install`, `git clone` and HTTPS APIs work inside a machine, to hosts the operator allows, and nothing else does.
This note continues the design from the runtime study; "Changes from the first design" at the end lists what moved and why.

## Decisions

1. **Off by default.** A session without a `network` policy behaves exactly as today.
2. **Sockets, not packets.** The guest kernel ends TCP itself and reports "guest wants to connect". The host opens an
   ordinary socket. No TAP device, no root, and no packet made by a guest ever reaches a host interface.
3. **A separate broker process**, one per tenant, owns policy, name resolution, limits, host sockets, the audit log and
   the secrets. The worker, which runs guests, gets no outbound socket and never sees a secret.
4. **Names are the unit of policy.** The guest's resolver gives out made-up addresses, each standing for one name. The
   broker is told the name, never a real address, and resolves, checks and connects in one step.
5. **What enters the machine is stored with it**, before anybody outside sees an answer to it. (First designed for exact replay, which is gone since
   December 2026 with the engines that could do it; what follows about replay and hashes is history.)
6. **Connections do not rewind and do not fork.** One line of history keeps them; everywhere else they are reset.

## Threat model

The guest is hostile. It must not reach the host, private networks, cloud metadata or other tenants, learn internal names
or addresses, relay spam or scans, exhaust the host, act without trace, or read an operator's secret. The remote server
may be hostile too, and may work together with the guest. So may whoever controls the DNS of an allowed name.

The worker may be compromised (SECURITY_REVIEW.md, section 1: the guest kernel is host code). The broker then still
enforces the **tenant's maximum**, which it reads from the operator's file itself. It cannot enforce the narrower policy of
one *session*, because only the worker says which session is asking. Operators who need a hard line between two
policies put them in two tenants.

Not solved, and to be said to every operator:

* **An allowed host is a way out for data.** Whoever may reach `github.com` can push to a repository of their own there.
  An allowlist limits where data goes, not what it is.
* **A shared CDN is wider than its name.** Inside TLS a guest can ask an allowed CDN address for another customer's site
  (`Host` header, or an encrypted ClientHello). We check the visible server name only. Whether it works is up to the CDN.
* **A package index is a way in for code.** `pypi` lets the guest run anything anyone uploaded there.

## Parts

```
guest ── connect/send ──▶ kernel ── Event ──▶ worker ══ unix socket ══▶ broker ──▶ Internet
              ▲                                 │ names (DNS stub)        policy, resolver, address check,
              └──────────── Input ◀── log ──────┘ ◀═══════════════════     limits, audit, secrets
```

* **Kernel**: three events, `Dial { conn, addr }`, `Datagram { id, to, data }` (DNS only) and `ConnGone { conn }` (closed for reading too, which
  `ConnClosed` does not say), and four inputs, `dialed(conn, errno)`, `reply(id, data)`, `conn_sent(conn, n)` (the server's side took `n` bytes) and `conn_reset(conn)`. Data uses the events and
  inputs that connections from outside use already. A dialled socket holds at most 64 KiB that the network has not taken, so a slow server blocks the process that writes to it and nothing else.
* **Worker**: answers DNS from a table (below), forwards everything else to the broker, writes inputs to the log.
* **Broker**: relays bytes. It does not hand sockets to the worker, or limits and audit would depend on the process we do not
  trust. That costs one copy and one wake-up per chunk, small against a WAN round trip.

The broker is a program, `snowglob-broker [--user UID[:GID]] OPERATOR.json STATE-DIR`, with the link on its standard input. It refuses to run as root. Started by root it reads the operator's file and
the secrets, becomes the given user, and then confines itself: a list of system calls (no `execve`, no new processes, no Unix sockets, no memory both writable and executable; anything else kills it), Landlock
with the state directory as the only place it may write, no core dumps, no tracing by others. The state directory holds the audit log, the counters and the certificate authority. As a second layer, give that uid
nftables rules that drop the blocked ranges. The broker's first message, `Hello`, carries the certificate and the operator's file without the keys, so that the worker need not open either.

## Policy

The operator's file, readable by the broker and not writable by the worker, sets the tenant's maximum:

```jsonc
{
  "allow": [
    { "host": "pypi.org" },                          // port 443, TLS
    { "host": "*.example-cdn.com", "ports": [443] },    // exactly one extra label
    { "host": "github.com", "ports": [22], "plain": true }, // not TLS: nothing is checked after connecting
    { "cidr": "203.0.113.7/32", "ports": [5432] },   // literal addresses; always plain
    { "preset": "npm" }
  ],
  "deny": ["198.51.100.7/32"],                       // refused whatever a name resolves to: put the host's NAT address here
  "permit_private": ["10.1.2.0/24"],                 // the only way to reach a private range; never this host
  "permit_host": ["10.1.2.3:5000"],                  // the only way to reach this host: address and port of one service
  "limits": { "bytes_in": 1073741824 },              // most a session can have
  "total": { "conns": 512 },                         // the tenant's sessions together
  "hosts": { "git.internal.example": ["10.1.2.9"] }, // instead of DNS; the addresses are checked like any other
  "audit": { "file_bytes": 67108864, "files": 20 },  // rotation; without "files" nothing is ever removed. "again_ms": see below
  "secrets": [ /* see below */ ]
}
```

A session asks for a policy of the same form when it is created (`"network"` in `POST /v1/sessions` or in the template), without `deny`,
`permit_private`, `permit_host` or secret values. What applies is the **intersection** of the two, for hosts, ports and limits. Forks and branches inherit it
and can only narrow it. The guest can neither see nor change it. A policy is at most 64 KiB of JSON; a session whose policies, its ancestors'
included, would not fit in one message to the broker (1 MiB) is refused with 400.

* Names are compared as lower-case ASCII (A-labels) without the trailing dot. Unicode, empty labels, and names that look like addresses
  (`127.1`, `0x7f000001`) are refused when the policy is loaded and again when a guest asks. No regular expressions.
* A wildcard needs a suffix of at least two labels, so `*.com` is refused; `*.co.uk` cannot be told apart and is the operator's care.
* Ports 25, 465 and 587 are refused in any rule. A rule without `plain` requires TLS with the right server name.
* Unknown fields are errors. A policy that does not load means no network, not a default.
* Presets: `pypi` = pypi.org, files.pythonhosted.org; `npm` = registry.npmjs.org; `github` = github.com, codeload.github.com,
  objects.githubusercontent.com, release-assets.githubusercontent.com; `rise` = pypi.riseproject.dev plus `github`, because that riscv64 wheel
  index points to GitHub release files. Upload hosts such as upload.pypi.org are separate names and stay out.
* **Redirects need no rule of their own.** The client makes a new connection, and that is checked like any other.

## Names

`/etc/resolv.conf` in the guest says `nameserver 10.0.2.3`. If the image has a link there, as Ubuntu's do, the file takes its place; an image with a directory
there is refused. The worker answers, from the policy alone:

| query | answer |
|---|---|
| A, name allowed | one address in 198.18.0.0/15 that stands for this name, TTL 60 |
| AAAA, HTTPS, SVCB or other type, name allowed | no data |
| name not allowed, or not a valid name | NXDOMAIN |
| anything malformed, or not one question of class IN | no answer, or FORMERR if it has a header |

* **No DNS query ever leaves because of a guest's lookup**, allowed or not, so lookups cannot carry data out. The broker resolves only when
  the guest connects. The price: an allowed name that does not exist fails at `connect` with `EHOSTUNREACH`, not at the lookup.
  With a wildcard rule, the zone's owner still sees the label of each *connection*.
* The table from address to name is a plain value that belongs to the machine: cloned, rewound and logged with it. A guest that cached an address
  before a fork or a rewind can go on using it. It holds at most 4,096 names; after that, new names get SERVFAIL.
* `NXDOMAIN` and not `REFUSED`: a refusal makes resolvers try again and report a temporary failure.
* An address in 198.18.0.0/15 that stands for nothing is refused. Any other address is a literal and needs a `cidr` rule.
* glibc connects a UDP socket to each address it got, to sort them. That must succeed and cause no traffic. All other UDP, ICMP, raw sockets and IPv6
  give `ENETUNREACH`, so QUIC clients fall back to TCP.

## From name to connection

For each `open`, the broker, in this order:

1. checks the name and port against the policy;
2. checks the limits;
3. resolves the name itself, as an absolute name, so that no search domain of the host applies;
4. drops every address that is blocked; if none is left, refuses;
5. writes the audit line and waits until it is on disk; if that fails, refuses;
6. connects to **one of the addresses just checked**, not to the name, and compares the socket's peer address;
7. for a TLS rule, holds back the guest's first bytes until they form a complete ClientHello (at most 16 KiB, 10 s) whose server name is
   the name asked for. Otherwise it resets the connection, and the server never receives a byte.

Between check and use there is no second lookup, so DNS that changes its answer (rebinding) gains nothing: each connection checks the address it uses.

### Blocked addresses

Never reachable, whatever is permitted: 0.0.0.0/8; link-local 169.254.0.0/16 and fe80::/10; multicast and 240.0.0.0/4; and the metadata services outside
those ranges: 100.100.100.200 (Alibaba), 168.63.129.16 (Azure, looks public), 192.0.0.192 (Oracle), fd00:ec2::254 (AWS).

Blocked unless the operator permits the range:

* IPv4: 10/8, 100.64/10, 127/8, 172.16/12, 192.0.0/24, 192.0.2/24, 192.88.99/24, 192.168/16, 198.18/15, 198.51.100/24, 203.0.113/24.
* IPv6: everything outside 2000::/3, and 2001::/23, 2001:db8::/32, 2002::/16, 3fff::/20.
* The operator's `deny` list, which wins over everything. A cloud host behind NAT does not know its public address; the operator must name it here.

**The host's own addresses**, public ones and all of 127/8 included, are blocked even inside a range of `permit_private`: who opens a network for the guests
doesn't mean the services on this host, snowglob's own API among them. `permit_host` opens one service by its address and port. An address without a port, one that
nothing opens (`169.254.169.254` and its like) and the port where snowglob itself listens are errors at the start; the start prints each service that is open.
What is ours is asked anew for each connection. In a container that is the container's own address: the machine around it counts as any private host, blocked
unless a range opens it. A range of `permit_private` inside 127/8 is an error at the start.

IPv4 inside IPv6 (::ffff:0:0/96 and 64:ff9b::/96) is judged as the IPv4 address; other embedded forms are blocked. The NAT64 prefix for local use, 64:ff9b:1::/48, is one that nothing opens, `::/0` included: where its IPv4 address is depends on the
length of prefix the translator was given.

## What the guest sees

| case | result |
|---|---|
| no policy | `ENETUNREACH`, as today |
| name not allowed | "Name or service not known", at once |
| port or literal address not allowed, or the name resolves only to blocked addresses | `EACCES` |
| allowed name does not exist | `EHOSTUNREACH` |
| server refuses, does not answer | `ECONNREFUSED`, `ETIMEDOUT` |
| wrong or missing TLS server name | `ECONNRESET` |
| limit: new connection, open connection | `EADDRNOTAVAIL`, as if the machine had no port left, `ECONNRESET` |

"Permission denied" tells an agent not to retry, and differs from a dead server. It does not say *which* address a name had. The reply to
`exec` should list what was refused, so that people can fix a policy.

## Rewind, fork and replay

A server cannot be rewound, and a TLS connection continued by two machines would reuse keys and record numbers. So each open connection
belongs to exactly one line of history:

| operation | who keeps the connections | who gets resets |
|---|---|---|
| `fork`, also with `exact` | the original | the new session |
| `branch` | the current line | the saved copy, when it is checked out |
| `undo`, `checkout` | nobody | the restored machine; the old line's connections are cut |
| crash recovery, move to another host | nobody | the recovered machine |
| sleep and wake | the machine | nobody; the broker holds the connection and buffers up to its window |

The reset is the first input of the restored or new machine, before any guest instruction. For the guest it looks like a peer that sent RST:

| the guest was | it now sees |
|---|---|
| connected, with received bytes not yet read | it can read those bytes, then as below |
| blocked in `read`, or reads later | `ECONNRESET` once, then end of file |
| blocked in `write`, or writes later | `ECONNRESET` once, then `EPIPE` and `SIGPIPE` |
| in `poll` or `epoll` | `IN`, `OUT`, `ERR`, `HUP`, `RDHUP`; `SO_ERROR` is `ECONNRESET` |
| in `connect`, not finished | `ECONNRESET` |
| waiting for a DNS answer | nothing, as when a datagram is lost: the resolver asks again |
| holding a cached address | it still works |

Then the guest may connect again at once, under the same policy. Programs see what they see when a NAT box restarts: `pip` and `npm` retry, `git clone` fails and
must be run again. A connection nobody used in between, such as a pooled keep-alive, usually goes unnoticed because clients replace it.

What does *not* come back:

* **Undo does not undo the world.** What a server received stays received, and a command that runs again after `undo` sends its `POST` twice. The replies to
  `undo` and `checkout` should state how many bytes left since the restored point.
* **Limits are not refunded.** They count in the broker, outside the machine. A fork starts with counters of its own, so only the tenant's totals
  bound someone who forks in a loop.
* **The audit log is not rewound.** It gets a line for the rewind itself.

Rules for the implementation:

* **Never identify a connection to the broker by `ConnId`.** The counter is machine state, so after a rewind the guest's next connection gets a number that was
  used before, and late bytes for the old one would reach the new one. The broker's tokens are never reused, and the server maps one to the other.
* The old line's sockets are closed with RST, not FIN. A server must not take half an upload for a whole one.
* **Seeds.** A clone gets its fresh seed before it runs. Programs that seeded themselves earlier (OpenSSL, Python's `random`) still repeat their random numbers in each
  fork, so two forks can offer the same TLS key share. The server's share differs, so keys do, but forward secrecy is weaker. `exact` forks repeat all of it
  and get no network unless the caller asks for it.
* **Output commit.** Before bytes leave the host, all inputs before them must be durable. Otherwise a crash brings back a machine that has forgotten a `POST` the server has seen.
  Today only output after a guest `fsync` waits for the log. For outbound connections *all* output must: one group commit per flight, against a round trip of 10 ms or more.
* **Log what was delivered, as delivered.** Chunk sizes and order change what `read` and `epoll` return. Everything else the guest can see of a connection (ports, `TCP_INFO`, buffer
  sizes) is constant or machine state.
* **On replay** no broker is attached: `Dial`, `Datagram` and data events are dropped, and inputs come from the log. Outbound bytes are not logged, because the guest
  makes them again; the log holds their length and hash per connection, and a mismatch stops the replay.
* **The log grows by every byte received.** Checkpoint after large downloads, cut the log there, and count it against the session's quota.
* **Logs are secrets.** Seed plus ciphertext gives the TLS keys of the *guest's* connections to anyone who can replay it. (Operator secrets are not in there.)
* **Sleep.** `deep` in `base-server/src/session.rs` lets a machine sleep past its timers when no client is connected. Outbound connections, pending ones too, must count as connected,
  or a 30 s timeout may never fire. The kernel itself never skips time.

Networked machines can time themselves against outside clocks, so machines of different tenants never share a process (RESEARCH.md, section 8).

## Limits

Enforced in the broker, but for the questions to the DNS server: the worker answers those itself. A session can only lower them.

The broker also limits what the worker, which runs guests, can make it keep: 100,000 sessions, and 64 MiB of labels and policies of all
sessions together. What is beyond has no network, and the server's log says why (`the broker refuses a session`). While 4 MiB of answers
wait for the worker, the broker reads nothing from it. It makes 256 connections at once, and one session has at most 64 of those
whatever its limits, so that the tenant's other sessions keep room.

| limit | field | default per session |
|---|---|---|
| open connections, pending ones included | `conns` | 64 |
| new connections per second, burst | `rate`, `burst` | 10, 50 |
| questions to the DNS server per second; five times that at once | `names` | 50 |
| bytes from / to the network in 24 h | `bytes_in`, `bytes_out` | 2 GiB / 256 MiB |
| connect timeout, all addresses together | `connect_ms` | 10 s |
| idle connection | `idle_ms` | 5 min |
| data the guest has not taken, per connection | | 1 MiB, then the broker stops reading |
| different destinations (name, address, port) and different requests with a secret in a minute, refused ones included | `different` | 300; what is more is refused |

The tenant has totals of the same kind, by default four times a session's. A connection that reaches a byte limit is reset, because a clean end would make a cut file
look whole.

Nothing is looked up for a question, but every answer is written to the worker's log, so without a limit a machine could fill the disk with them. A question too many gets no
answer, and the server's output says so once a minute. Neither going back nor a fork refunds any to the tenant.

The byte counters survive the broker, also `kill -9`: it books a portion ahead on disk (1/64 of the limit, between 256 KiB and 16 MiB) before it uses it, so a crash can cost a session the rest of a portion and never
refunds one. A clean end writes the exact numbers. Counters belong to the session's label and go when the session is deleted, not when it sleeps.

## Audit log

One JSON object per line, written by the broker, separate from the replay log:

`seq, time_ms, session, kind, name, ip, port, rule, policy, method, path, status, bytes_in, bytes_out, ms, error, more, first_ms, last_ms, prev`; each kind has those that apply.

* `kind`: `open`, `deny`, `close`, `limit`, `request` (secrets only), `rewind`, `removed` (old files, by rotation), `stop` (a clean end), `start` (the end before was not clean).
* **What is the same within a minute is one entry**, and nothing is left out: the first gets its line at once. What a session does after it with the same kind, name, address, port and result is counted, and gets
  one line when the minute is over: `more` is how many, `first_ms` and `last_ms` when, and `bytes_in`, `bytes_out` and `ms` are their sums. So the number of connections is the number of `open` lines without `more`
  plus the sum of `more`. `"audit": {"again_ms": 0}` gives a line for each, as much as a guest likes.
* **What limits the log is what causes it**: `different`, above. A connection beyond is refused with `EADDRNOTAVAIL`, and those are one entry (`too many different destinations in a minute`) with a count. 400
  connections to one place cost 1.3 KB (218 KB with a line for each). The most a session can cause, 300 places a minute with the longest names, is by calculation below 0.7 MB in a minute, for all sessions of a
  tenant four times that. That is still 1 GB in a day: set `files`.
* If the broker is killed, the counts of its last minute are missing (the first lines are there). The next one says so with `start`. If the broker is 16,384 messages behind, the server leaves out
  names that were asked for and refused, and rewinds; connections fail then.
* `open` is on disk *before* the socket connects, once for each address tried. No log, no network: a full disk stops it, and so does one with less than a tenth
  free (at most 512 MiB), also for places the guest has been to a moment ago. snowglob's commands stop at half of that, so the log can't take their room.
* `policy` is a hash of the policy that decided. `prev` is the SHA-256 of the previous line. That shows accidents and careless edits. It does not stop somebody who can rewrite the whole file or cut its
  end; ship the lines to another machine for that.
* A full file is put away as `audit.NNNNNNNNNNNN.jsonl`, named after its first line, and the chain goes on in the next. `snowglob-broker verify STATE-DIR/audit.jsonl` checks all of them.
* No payload. Names can be sensitive by themselves: access is for the tenant's admin only. The guest chooses the names it asks for, so they are escaped and cut to 253 bytes.

## Secrets that never enter the machine

The operator stores a key for a host. The broker adds it to allowed requests to that host. Guest code can use the key and cannot read it: it is not in the machine's memory, files,
environment, snapshots, forks or logs, and not in the worker.

```jsonc
"secrets": [{
  "name": "openai",
  "host": "api.openai.com",             // exact name, no wildcard
  "file": "/etc/snowglob/secrets/openai",      // never inline
  "header": "authorization",
  "format": "Bearer {}",                 // or "basic": "x-access-token" for git over HTTPS
  "port": 443,                          // the default
  "methods": ["POST"],                   // default: any but CONNECT and TRACE
  "paths": ["/v1/chat/completions"]         // exact path, or a prefix if it ends in "/"; default: any
}]
```

A session opts in by name: `"secrets": ["openai"]`. That also allows the host, on port 443 and, for the variant below, port 80. For such a session *every* connection to the host goes this way, so a rule for the same host cannot be used to get
around `methods` and `paths`.

### TLS

A header can only be added where the request is readable, so the broker ends the guest's TLS and opens its own:

```
guest ══ TLS, certificate from the tenant's own CA ══▶ broker ══ TLS, checked against public roots ══▶ api.openai.com
```

* Each tenant has a CA whose key stays with the broker. The guest gets the certificate only. It is used for hosts with a secret and nothing else; all other TLS passes
  through untouched and is not readable for us.
* The broker checks the server's certificate itself, because the guest no longer can. It never sends a secret without TLS or to an unverified server.
* Only HTTP/1.1. A client that insists on HTTP/2 (gRPC) or pins certificates fails; it does not fall back to something weaker.
* The guest has to trust the CA. The server writes the image's own roots and it to `/etc/ssl/certs/snowglob.pem` (not through a link either) and sets the variables that tools with a bundle of their own read: `SSL_CERT_FILE`, `REQUESTS_CA_BUNDLE`,
  `CURL_CA_BUNDLE`, `PIP_CERT`, `NODE_EXTRA_CA_CERTS`, `GIT_SSL_CAINFO`, `CARGO_HTTP_CAINFO`, `AWS_CA_BUNDLE`, `DENO_CERT`. Java keystores are not covered.
* **Without a CA:** the guest uses `http://api.openai.com/...`. The unencrypted part never leaves the host; the broker speaks TLS to the server as above. This suits
  any client with a configurable base URL.

### What the guest sees

* No key. Clients that refuse to start without one get a placeholder, `OPENAI_API_KEY=provided-by-snowglob`. The broker removes whatever the guest put into that header.
* A certificate issued by "snowglob", if it looks.
* One request per connection: each response says `Connection: close`.
* `403` with a one-line reason if method, path or form of the request is not allowed; `502` if the real server cannot be reached or verified.
* No `Set-Cookie`, no trailers, and uncompressed responses: `Accept-Encoding: identity` is asked for, and a server that compresses all the same gives `502`.
* Whole answers: `Range` is removed from the request, and a `206` gives `502`, since two parts could each hold a part of the key.
* A chunked answer with other chunks than the server sent, and nothing after the end that its head announced. An answer that stops before it resets the connection.

### How it could be abused, and what we do

| attack | answer |
|---|---|
| Use the key for something else on the host: delete data, spend money, **create another key and read it in the reply** | `methods` and `paths`, and above all a key with few rights. *We cannot recognise a minted token.* Never store a key that can make keys |
| Make the host repeat the header (debug endpoints, `TRACE`, error pages) | `TRACE` refused; heads and bodies of responses are searched for the key and for what was sent, across chunks and packets, each character plain or as `%2F`, `%2f`, `\/`, `\u002f`, `\x2f`, `\57`, `&#47;`, `&#x2f;` or `&amp;` (also `&AMP;`), with zeros in front, or written so twice (`%252F`); for `basic`, also its base64 in the URL-safe alphabet; the connection is cut when it appears. What can't be searched (compressed, a part, unknown framing) doesn't pass. A net with holes: a host that encodes it otherwise (base64, reversed) or shows it in two answers gets past. An answer that pauses after what could be the start of the key arrives without these few bytes until it goes on: who controls the host and the time could tell a start that way. Do not store keys for hosts that echo requests |
| Send the key elsewhere: redirect, `Host` header, absolute URL, other server name | added only on connections the broker opened to that verified host, with exactly that `Host`; a redirect is a new connection without the key |
| Get DNS to point the name at another server | the certificate check fails, and nothing is sent |
| Ask for a placeholder to be filled in elsewhere, such as in a body stored under the guest's account | there is no substitution: one fixed header, nowhere else |
| Request smuggling past `methods` and `paths` | the request is parsed strictly and *written anew*; both lengths, bare LF, folded lines, odd chunking are refused; one request per upstream connection |
| Path tricks (`/v1/x/../admin`, `%2e`, `//`) | refused whenever `paths` is set |
| Headers with which some servers take another method or path (`X-HTTP-Method-Override`, `X-Original-URL`, `X-Rewrite-URL`, also with `_` for `-`) | refused whenever `methods` or `paths` is set |
| Name the header in `Connection:` so that a proxy drops it, or send a look-alike (`X_Api_Key`) | hop-by-hop headers and look-alikes are removed |
| Switch protocols (`Upgrade`, WebSocket) to leave the checked format | refused |
| Session cookies as a second credential | `Set-Cookie` removed |
| Take a copy to a fork | forks use the same policy; there is nothing to copy. The operator can withdraw a secret for all of them by removing it |
| Use the host as a drop for data under *the guest's own* key | the guest's header is overwritten, so requests are always the operator's |

Remaining: whoever controls the guest acts with the key's rights for as long as the session has it. "Never read" protects the key after the session, not the account during it. Each use is in the audit
log: `open` has the secret's name as its rule, `request` the method and the path without the query, `close` the status.

Not covered: request signing (AWS SigV4), client certificates, SSH keys, keys in the query string. Each needs its own mechanism on the broker's side.

Keep the state directory: with `ca.key` and `ca.crt` gone, the next broker makes new ones, new machines trust those, and older machines no longer reach hosts with a secret by TLS. The log says so.

## Package mirror (later)

A read-only HTTP service at a fixed guest name, for example `PIP_INDEX_URL=http://mirror.snowglob.internal/pypi/simple`. The broker fetches over HTTPS, checks the index's hashes, caches by content and serves plain HTTP
inside the host. The log then says "chunk = blob H, range R", so a 100 MB install costs a few KB of log, repeated installs cost no traffic, and policy can work on package names.

## What clients need from the kernel

From the traces of the `net = true` tests in `runtimes/smoke.toml`: non-blocking `connect` with `EINPROGRESS`, `EPOLLOUT` and `SO_ERROR`; `getsockname` and `getpeername`; `TCP_NODELAY` and keep-alive options; `sendmmsg` and `recvmsg` on the
DNS socket; `IP_RECVERR`; UDP `connect` that may be repeated and undone with `AF_UNSPEC` (broken today for IPv6 sockets, see `runtimes/kernel-fixes.patch`).

Sizes seen there, through a proxy: a small npm install read 0.35 MB over 3 connections, a shallow git clone 1.4 MB over one.

## Steps

1. `crates/net`: policy, addresses, DNS stub, ClientHello check, limits, audit, secrets, broker. A test for every refusal above.
2. Kernel: `kernel.patch`, for the kernel's owner to take, change or reject, and on top of it `conn-sent.patch`, the send window per connection. Tested with a scripted host.
   Steps 1 and 2 are done as far as this repository can go without the kernel's owner.
3. Server: `network` in the API, a broker per tenant, output gate, resets on fork, undo and recovery, replay with hashes, CA and `resolv.conf` in the guest.
4. `smoke.py --net` on snowglob, and once more with an empty policy: every test must fail quickly, and a packet capture must show nothing.
5. `kill -9` during uploads: after recovery, no server may have seen bytes that the machine does not remember.

## Hooks in the server (step 3, not begun)

Waits until the architecture is settled. All code goes into a new file, `crates/base-server/src/outbound.rs`; existing files get only this:

1. `Cargo.toml`: the dependency on `snowglob-net`.
2. `main.rs`: the subcommand `net-broker`, which calls `snowglob_net::process::main`; the options `--network PATH` (the operator's file, or a directory with `TENANT.json`), `--network-state DIR`,
   `--network-user UID[:GID]`. The front passes such options to its workers already.
3. `serve.rs`: one call before `confine`, because the worker cannot `exec` afterwards. It starts a small launcher that can start a dead broker again. Without a file for the tenant it starts nothing.
4. `hub.rs`: one field on `Hub`, empty without a policy file; the log's waker also wakes the outbound queue; `create` and `fork` take the session's policies and log them; the number in `STATE` goes up.
5. `session.rs`: `outbound` as a child module; a record type for the policies; one field on `State` (dialled connections and the table of names, copied, encoded and decoded with it) and one on `Core`; one variant of
   `Msg`; one call each in `take_events`, `drive` (next to `pump`), `restore`, `go_live`, replay, `Msg::Fork` and `Msg::Delete`.
6. `vm.rs`: five variants of `Input` with their encoding: `Network`, `Dialed`, `Reply`, `Sent`, `Reset`.
7. `api.rs`: `"network"` as a known field in the bodies of create and fork only. Not for a one-off `exec`, which answers 400.

What must hold:

* A session without `"network"`: no message to a broker, outbound off in the kernel, no `resolv.conf`, `connect` gives `ENETUNREACH`. A tenant without a policy file: no broker process either.
* A fork inherits and can only narrow. An `exact` fork gets no network unless asked.
* Undo, checkout, fork, a crash and recovery reset connections. Outbound connections, pending ones too, keep `deep` from skipping timers.
* Every byte to the broker waits until the log is durable.
* The operator's file and the broker's state lie outside the data directory, because the worker may write there.

## In the server

```sh
snowglob serve --network RULES.json --network-user 54321      # the second only if the server is root
snowglob serve --multi --network DIRECTORY ...                 # DIRECTORY/TENANT.json for each tenant that may have a network
curl .../v1/sessions -d '{"session_id":"a","network":{"allow":[{"preset":"pypi"}]}}'
```

* **Processes.** Before the server confines itself it starts a *launcher*, which starts the broker, and another one if that dies. The launcher gives up new rights and can write
  only in the state directory (with `--multi` it is under the starter's rules besides); it needs the right to become the broker's user and to read the keys. It reads one byte at a time from the server, which
  only means "start another", and takes no path, name or argument from it. It starts five at once and then one every 10 s, since each has fresh limits per second. Log, counters and CA are in `DATA.network`, or `ROOT/network/TENANT`, outside
  what the server of a tenant may write. A broker holds a lock on that directory, so that a new one does not count beside an old one.
* **Order.** The server marks a machine as stored whenever it dials, sends or closes, and hands these to the broker after that state is durable. Whatever moment the server dies at, no machine has forgotten a request that
  somebody outside has seen (`a_crash_forgets_no_request`). With `--durability off` nothing is promised and nothing waits. With `--durability acked`
  nothing waits either: after a crash a machine may have forgotten a request that somebody outside has seen.
  Each connection has a line of its own, so one machine's wait for the disk holds up nobody else, and a reset waits for nothing. If a state turns out not to fit on the disk, what hangs on it isn't said and the connection is reset,
  also if the machine has closed it since (`packaging/outside.py`).
* **Stored with the session**: what it asked for, as text. The operator's file is read again at every start, of the server or of a broker alone, so a rule taken away there holds for old sessions too; they then have no network.
* **Copies.** A fork inherits the policy and may only narrow it. An `exact` fork gets none unless it asks, as it would repeat its parent's random numbers, and with them the keys of its connections. Connections stay with the parent; the copy, a
  machine after undo or checkout, and one after a restart see `ECONNRESET`, and the server outside sees a reset where the machine went back.
* **A closed connection** still sends what was written before. If a secret was added, its answer is read and thrown away.
* Deep sleep is off while a machine has such connections, since a timeout for an answer has to fire. Their traffic does not count as use of the session.

### Known limits

* **A slow server outside stops the whole machine.** The kernel cannot make one writer wait yet (`crates/net/conn-sent.patch`), so once 4 MiB of a connection wait, or 8 MiB of all
  connections of the machine, it stops until a quarter of that, or half, is gone. What waits for the disk counts too. Once 128 MiB wait for all machines of a
  tenant, those stop that have more than 64 KiB.
* **Every exchange waits for the disk.** The price of the order above, see the table.
* A machine with 8 MiB waiting, or 1,024 connections that wait for the disk, gets no new ones (`EADDRNOTAVAIL`). If the broker is 256 lines behind with one machine, further refused names are left out of the log of connections; the
  server's own log says so.
* The SDKs have no field for `network` yet; templates cannot set one.

### What it costs

Same program in a machine and natively against a server on the same host, medians of 7 alternating rounds, 4 CPUs of a shared virtual machine (`arch/engine/out-cost.py`, which checks the answers). Preliminary: one run each.

| | round trip p50 | p99 | connect p50 | up | down |
|---|---|---|---|---|---|
| natively | 54 µs | 241 µs | 30 µs | 593 MB/s | 1,367 MB/s |
| native engine, `delta` (`fsync` of this disk about 3 ms) | 3,464 µs | 6,119 µs | 11,049 µs | 73 MB/s | 145 MB/s |
| JIT engine (gone since), `off` | 241 µs | 685 µs | 1,905 µs | 313 MB/s | 412 MB/s |

The native engine with `off` had round trips of 175 to 280 µs. There about every other upload of 64 MB hung after 256 KiB: the kernel lost a program whose time slice ended just while too much output waited
(`next` in `crates/flurry/src/smp.rs`; fixed). On the joined kernel 10 of 40 uploads hung without the fix and 0 of 40 with it. With `delta` it was not seen in 40. The table is from before the kernels were joined.

### Tried

`crates/base-server/tests/real.rs`: rules, refused addresses, forks, undo, crash, deletion, a broker that is killed, tenants with rules of their own. Real package managers against the real registries
(`crates/base-server/tests/packages.py`, native engine, amd64 images; from this machine through an HTTPS proxy):

| | installed and run | time |
|---|---|---|
| pip | requests, numpy | 8.9 s |
| npm | express | 10.5 s |
| git | shallow clone from github.com | 1.1 s |
| apt | jq from deb.debian.org over HTTPS | 5.7 s |
| cargo | itoa from crates.io, compiled | 1.5 s |

## State and gaps

Tried before December 2026, with an engine that is gone and unmodified riscv64 images on the patched kernel, joined to the confined broker by the example in `crates/net/guest-demo.patch` (a release build; a debug build checks all translated code again and again, and is
too slow for npm and apt):

| image | done in the guest | result |
|---|---|---|
| `python:3.12-alpine` | `pip install six` from PyPI; a request with a secret to a local TLS server, through the CA and through `http://` | works |
| `alpine/git` | over HTTPS from a local server: clone of 21 MB, `git fsck`, push of 3 MB | works, 9 s in all |
| `python:3.12-alpine` | `apk add npm`, `npm install express@4` (68 packages, 16 connections) | works, 54 s in all; see below for apk |
| `debian:trixie-slim` | `apt-get update`, `apt-get install python3-pip`, `pip install requests`, a request with it | works, 82 s in all |

Unlisted names, ports, literal, private and metadata addresses were refused, as were a path outside `paths` and a reply that repeated the key. A `git clone` from a public host was not tried; the server above is ours.

```sh
git apply snowglob/crates/net/{kernel,conn-sent,guest-demo}.patch   # in this order, at the top of the repository
cd snowglob
cargo build --release -p snowglob-net -p snowglob-crystal --bins --example net
# as root: the broker gets a user of its own. -j translates code instead of interpreting it
target/release/examples/net -j target/release/snowglob-broker OPERATOR.json SESSION.json STATE-DIR LAYER-DIR pip install six
cargo run -p snowglob-net --example proxy -- OPERATOR.json SESSION.json STATE-DIR   # the policy alone, with clients on the host
```

What is missing:

* apk 3 installs packages but ends with "failed to write database: No such file or directory". It is not the network: in this kernel a file opened with `O_TMPFILE` cannot be linked through `/proc/self/fd/N`
  (`ENOENT`), which is how such files get a name.
* The search for a key in replies finds it plain, as sent, and split over reads; not when the server encodes it in another way. The end of a reply that looks like the start of
  the key is held back until more arrives or the server closes.
* After a HelloRetryRequest the client sends a second ClientHello, and its server name is not compared. TLS 1.3 forbids changing it and servers may refuse, but we do not check.
* On a kernel without Landlock only the broker's uid would protect other files. It doesn't start there, unless the server was told `--allow-no-landlock`; then it says so.
* It loads the C library's modules for looking up names (`hosts:` in `/etc/nsswitch.conf`) before it confines itself, and no code after that. A module that itself loads others later on finds nothing.
* Two live sessions with one label would share counters; the server must keep labels unique.

## Changes from the first design

* The DNS table belongs to the machine, not to the broker, where it would have been wrong after a fork, a rewind or a restart. Answering needs no lookup, so guests cannot use DNS as a channel at all.
* A compromised worker gets the tenant's maximum, not the session's policy. The first design left this open.
* Tokens instead of `ConnId` between server and broker, RST instead of FIN for cut connections, and the exact guest view after a rewind.
* Metadata addresses cannot be permitted by configuration. The NAT address of a cloud host has to be named by the operator.
* The hash chain of the audit log promises less.
* The kernel does not skip idle time; the server's deep sleep is what needs care.
* Secrets, which were left for later, are designed here.
