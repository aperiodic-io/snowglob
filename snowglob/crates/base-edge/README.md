# snowglob-base-edge: what a client talks to

Everything a client sends is hostile input. This crate is where it is read and checked, once, and turned into types that can't be
wrong; behind it, the server only gets those types. It has no machine, no engine and no Linux of ours in it, and depends on none
of their crates.

* [`json`](src/json.rs): JSON values. Parsing refuses what readers take differently and nests at most 64 levels.
* [`api`](src/api/mod.rs): the door of the HTTP API and of the Unix socket. `route` turns a method and a path into a `Route`, a
  closed enum with one variant per endpoint; each route has a file with the check of its body (`sessions`, `exec`, `fork`,
  `files`, `versions`, `services`, `templates`, `console`, `socket`), which returns a type that only that check makes (`Name`,
  `Env`, `WorkPath`, `Call`, `LimitAsk`, ...) or the refusal the client gets. Nothing in it looks anything up. Where the server
  looks something up before a check (a session that isn't there is a 404 before its body is read), it calls the check after its
  lookup; a check whose field only counts in some cases (`template` where no machine is made) keeps its refusal inside the type
  until the server asks for it.
* [`http`](src/http.rs) and [`door`](src/door.rs): snowglob's own HTTP/1.1 parser and the pool of threads that serve connections, with
  bounded heads, headers and bodies; the door keeps idle connections without a thread and gives a connection to the pool only once
  a whole request is there.
* [`auth`](src/auth.rs): what a request shows for its sender (a bearer key, a cookie, or a sign-in), and the mark of a key file.
  [`keys`](src/keys.rs): what the keys of one tenant are and may do (rate, requests in flight, expiry), from bytes it is given; the
  key file itself, its lock and its atomic write stay in the server's `auth.rs`.
* [`front`](src/front.rs): which tenant a connection of a server with several tenants is for, from the tenants' key files and the
  tags of cookies. Handing the connection over and starting and confining the workers is the server's `front.rs`, which passes
  `Tenants::route` a closure for it: this crate opens no Unix socket and receives no descriptor (`verify/edges/places.py` checks).

## What it depends on

`snowglob-dome`, for `foreign` (a client's connection, whose bytes only a thread with the filter can read) and `guest_thread`, which gives a thread that filter; through it, `snowglob-flake`
without features, for its switches only. `snowglob-glint` for lines of the log, `aws-lc-rs` for hashes, HMAC and randomness of keys,
`libc` for epoll, `serde` for JSON. Not the server, not `snowglob-storage`: `util::lock` is a copy of the server's three lines.
