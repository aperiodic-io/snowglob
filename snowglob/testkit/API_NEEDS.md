# What the testkit needs from the API and the SDKs

Fork over HTTP works, and the testkit passes its tests on the real server. This is what it has to work around, most useful first.

## API

1. **A lease: `expires_s` on `POST /v1/sessions` and `.../fork`**, and a way to extend it (`PUT /v1/sessions/:id {expires_s}`). The server deletes the session when it runs out.
   Only this cleans up after a client whose computer is gone. *Now:* the session's name carries computer, process number and start time of its owner. Another
   client on that computer deletes it if the process is gone; anybody else after 24 idle hours. A CI machine that is thrown away in the middle of a run
   leaves its forks for a day.
2. **Forking should count as use of the parent.** `idle_secs` of a seed goes on growing however often it is forked (checked: 1021 before, 1023 two seconds and one fork later),
   so the least recently used seed cannot be told. *Now:* `exec ":"` in the seed once an hour, which also changes it, so that the next fork has to store it again.
3. **`labels` on sessions, and `GET /v1/sessions?prefix=`.** Project, owner and purpose are packed into names of at most 64 characters, and cleaning up lists every session
   of the tenant at the start and end of each process.
4. **Guarantee in HTTP_API.md that a fork to a taken name gives 409 and that exactly one of several concurrent ones succeeds.** Publishing a finished seed relies on
   it. The server does it (30 rounds of 8 at once), but the document promises only the 409.

## Postgres on snowglob

5. **Connecting is now the largest part of a test on snowglob**: 12 ms, and 8 ms for the first `UPDATE`, against 1.4 ms for the fork (stock image, over TCP). For small databases
   this is why template databases win (16 against 24 ms per test, README.md). postgres/forks.md reports 0.7 ms with the patched image; please offer that as a ready-made template.
6. **Bulk loading**: a million rows with an index take 20 to 28 s, against 1.5 to 1.8 s in plain Postgres. It happens once per schema version, but people meet it first.

## SDK (Python and TypeScript)

7. **`fork` should accept the new machines' names**: `m.fork(ids=["a", "b"])`, or `m.fork(1, id="a")`. It always makes up its own, so a fork can neither be published under a known name nor
   carry its owner. *Now:* the testkit sends the request itself through internals (`snowglob._a._core.json`, `snowglob.http.json`), in one function per language, marked with a comment.
8. **`fork` should return `services`**, as the reply does. Without them each fork needs another request before anybody can connect.
9. **`fork(n)` should send `count`** instead of n requests. The copies then show the same moment, and it is all or none.
10. **The fake server** ignores `count` and does not return `services`, so neither can be tested against it. `devserver/servers.py` adds `services` and a real Postgres for each machine;
    parts of it could move there.
