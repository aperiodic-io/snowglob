# The door: one page for whoever attacks it

The door gives a client of a fork a Postgres session that was logged in *before* the fork existed. So it answers for Postgres the question "who are you?". If it is wrong, someone gets in without a password.
Code: `mote/arch/postgres/native/door.rs` (all decisions), `mote/arch/postgres/pgs/src/serve.rs` (sockets, threads). Reasons and times: [arch-postgres-native.md](arch-postgres-native.md).

**Target**: a fork's TCP port on 127.0.0.1. `pgs CTL SEED.SQL --hba FILE --startup user=pw,database=seed` starts a server, `fork NAME` on the control socket makes a fork. `bench/door.py` has a client that can stop at any point and send anything.
**You win if you**: run a query without the password; get a session of another role; use a recorded login or cancel key in another fork; reach another fork, the template or the host; stop the server, or make another fork wait.

## States of one connection

| State | Leaves it when | Goes to |
|---|---|---|
| **Start**: nothing known | TLS or GSS request, template without TLS: answer `N`. Close if more bytes came with the request | Start |
| | cancel request: translate the key, pass it on or drop it | Closed |
| | start-up message, and rules a, b, c hold: `trust` | Joined (ready session) |
| | the same, SCRAM: ask for a proof | Asked |
| | anything else, also nonsense: Postgres decides | Joined (waiting backend or new connection) |
| **Asked**: wants ready session *i* | a well-formed first SCRAM message: send salt, count, fresh nonce | Proving |
| | anything else: `28P01` | Closed |
| **Proving** | right proof, and rule a **still** holds | Joined (ready session *i*) |
| | right proof, but somebody was faster: `57P03` | Closed |
| | anything else: `28P01` | Closed |
| **Joined**: bytes pass in both directions | one side closes | Closed |
| | a *waiting* backend ended before it said anything: everything the client said is said again to the next | Joined |

A client that is not Joined after 60 s is cut off.

## What must hold to get a ready session

a. The machine of this fork has not run one instruction, and nobody else has been joined. Checked at the start-up message and again after the proof, under the lock through which everything reaches the machine.
b. The start-up message equals the one that opened the session, byte for byte.
c. The client has the address under which Postgres saw the template's client, and does not talk TLS.
d. It proves the password that Postgres itself accepted then (SCRAM-SHA-256, RFC 5802; own code), or Postgres asked for none.
e. When the template was made: no expiry date for the role, no login trigger, `log_connections` off, no unknown preload library. Checked once, not again: after rule a nothing can have changed.

Also: cancel keys in plain connections are replaced by random ones for each fork. Keys of the template's sessions are refused. Before a login a client can make us keep 10,000 bytes (start-up) or 4,096 (proof) plus one read of 64 KB.
What the guest says before its first ReadyForQuery is kept up to 1 MB: a hostile superuser can put his own program on port 5432.

## What it assumes

1. The address that `accept` reports is the client's. A proxy in front makes all clients the same one, for the door as for Postgres.
2. `icount` moves before the first instruction runs (`Smp::section` sets it under the kernel lock).
3. The host's `getrandom`, SHA-256, HMAC and base64 (crates) are right. The last comparison has no early exit; whether the compiler and the crates keep the rest constant in time was not measured.
4. The template was made by the owner: passwords, `pg_hba.conf` and seed are not hostile. The control socket is for the owner; it has no login.
5. Refusals differ from Postgres's: `57P03`, no delay after a wrong password, nothing in Postgres's log. An unknown user goes to Postgres and a known one is answered by the door, so **timing and nonce length can tell that a ready session for this user exists**.

## Where we would start

* `Door::from_client` and `whole`: lengths, messages in pieces, two messages in one packet, a start-up message right behind a refused TLS request.
* The race for rule a: many clients, `fork NAME FROM` and `drop` at the same moment. Locks: `Fork::whole`, then `Fork::inside`, then the kernel's.
* `At::Joined { sent }`: can a client have its words said twice to a backend that did hear them?
* Cancel keys in TLS connections. We cannot see them. If one client uses TLS, unknown keys are passed on to Postgres.
* A fork of a fork: no ready session, but the same waiting backends as its origin, with the same keys inside TLS.
* All forks share one server process. Whatever makes it panic or run out of descriptors, memory or confined processes stops everyone. This is the weakest wall; see the holes found in [arch-postgres-calls.md](arch-postgres-calls.md).
