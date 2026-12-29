# Fetching and unpacking an image in a process of its own

The design of pull request 101, moved here from the root of the branch. Where a review of it found the text wrong, the old text
stays and a correction follows it, marked as such; the measurements and what was not tested are in
the report.

A thread of a tenant's server fetches archives made by strangers and writes their entries into a
filesystem. This moves that work into a helper process that lives for one image, and says what the
server does with what comes back: nothing of it counts before it has been checked.

## 1. What runs where

    front ──starter──> worker (server, confined, may not exec)
                          │
                          └─pull link──> pull starter (confined, Landlock only)
                                            └─fork/exec `/proc/self/exe pull-helper`  (per image)
                                                 └─ self-confined: Landlock v6, no exec,
                                                    no signals, no listening, no other files

> **Corrected after a review (26 December 2026).** The helper reads the request before its walls, because the request names their paths, under the starter's rules.
> Then it gives up root and every capability (user 65534 where the server is root), and puts up Landlock and the filter of a
> confined server, in a process group of its own, ending with the starter (PDEATHSIG). The starter is not "Landlock only":
> see below.

**What the helper may do before its own walls.** The starter's rules are inherited, and Landlock
layers narrow: a helper can never open more than its starter allows, and between its `exec` and its
own walls it is confined by the starter's rules only, while it reads the request. The starter is
therefore given exactly the three places a pull works in — the page-file directory and the blob
cache written, the loaded images read — and not the data directory, which holds the sessions and
templates of every tenant beside them (`sandbox::tests::the_image_helper_keeps_to_its_own` shows a
session read before the walls, and the same read with the whole data directory as the starter's
rule, which is the control). One image at a time: a pull is heavy, there is one disk, and
`tmpl::Hub::build` already builds one template at a time.

**How the server starts it without a new hole (point 5).** A confined server cannot call `execve`:
`crates/server/src/sandbox.rs` installs an allowlist that ends the process for any call it does not
name, and `execve` is not in it. The server therefore does what it already does for its own workers:
before it confines itself it forks one more process whose only task is to start things — a second
*starter*, one per server, forked in `main.rs` (`serve`) and `run.rs` before `serve::confine`. It is
confined the way the existing starter is: Landlock file rules only, no seccomp allowlist, because a
filter cannot be loosened and what it starts installs its own.

> **Corrected after a review (26 December 2026).** Confined that way, the starter of a root server and every helper it started kept every capability of root
> (`CapEff 0x1fffeffffff`, `sethostname` worked: finding A). Now it has a role of its own, `Role::Helpers`: at its start it
> gives up the bounding set, every group and root (user and group 65534, which own nothing); it has no capability; its file
> rules are its program, the three places of a pull and the host's files, `/proc` whole because a rule for `/proc/self` would
> name the starter's own number; and it installs a filter that allows what a helper does until its own filter is up, and
> forking, starting and ending helpers, and nothing else. Filters only narrow, so the helper's own is the one that decides
> for it. The directories a helper writes in belong to root and the group 65534 with mode 02770 for a root server, and are
> 0700 otherwise (`pull::share`), so that the server, root without capabilities, reads, removes and trims what the helper wrote.
> Not covered: another service of the host that runs as 65534 can reach what a helper writes, while it writes it.


No new hole, because what the server can make it do is a constant: one program
(`/proc/self/exe`), one argument (`pull-helper`), an empty environment, and a socket. The image
name, the registry login, the limits and every path travel *inside* that socket, so no text a client
can influence is ever an argument or an environment word: a bug in the server that turns data into
a command cannot become `exec /bin/sh`. The pipe of the front's starter carries a tenant name and
nothing else; this one carries not even that.

**Why Landlock alone confines the helper (point 2).** The helper confines itself at start, before it
reads one byte from the socket, with `mote_net::walls::Lock` — the same mechanism as the broker:

> **Corrected after a review (26 December 2026).** It reads the request first, as said above: the paths of its walls are in it.


* `files`: `READ|WRITE_FILE|MAKE_FILE` on the directory of the page file, `READ|WRITE|MAKE|REMOVE|
  TRUNCATE` on the blob cache, `READ` on the directory that holds `local:` images, and `READ` on
  `/etc`, `/usr`, `/lib`, `/lib64`, `/sys`, `/dev/null`, `/proc/self` and the few files of `/proc`.
  No `EXECUTE` anywhere, so it cannot start a program. Everything else — the server's sessions,
  other tenants' directories — is unopenable.
* `listen: true, connect: false`, `others: true`: `Lock` names the rights that are **taken away**, so
  these three say "no port to listen on, no signal to another process, no socket of theirs that has
  a name and no file", and the registry stays reachable because `connect` is not named. (From
  Landlock ABI 6, Linux 6.12, for the last; before it the helper keeps its signals, as the broker
  does, and `mote check` reports the version.)

No seccomp list is invented for it. A wrong allowlist here either breaks TLS (a silent failure that
looks like a registry fault) or allows a call nobody thought about; the four promises above are
exactly Landlock's rights, and Landlock is the wall the broker's own modules are proven against.

> **Corrected after a review (26 December 2026).** Landlock does not stop a process from starting another one, which keeps its rights and outlives it: a helper
> taken over by its archive forked, the child outlived the server's kill, wrote in `unpack/` where the next page file
> appears, and reached 127.0.0.1 (finding B1). The helper now installs, after Landlock, the filter of a confined server, under
> which servers pulled images in their own process before this work, TLS included: threads but no other process (`clone`
> without `CLONE_THREAD`, `fork` and `vfork` end it), no `execve`, no `setsid` or `setpgid`, no code mapped after its libraries.
> The starter ends its group and then it (`pull::end`); helper and starter end with their parent (PDEATHSIG); and the server
> ends the helper before it opens the page file, so that nothing of the helper can change the file once it is read.
> `RLIMIT_NPROC` is not used: it counts every process of the user, the server's neighbours too.
 If
the kernel has no Landlock the helper refuses to run, as the broker does; the server only starts it
when its own confinement succeeded (or when the operator passed `--allow-no-landlock`, which is the
same choice, already theirs).

## 2. How the result is handed over

Three ways were weighed.

**(a) A self-contained file in the server's format** (`mote_fs::Fs::encode`, checksummed chunks).
Simplest to validate — one decoder that already "trusts nothing" — but every byte of every file is
written a second time: 1 GiB of contents is 1 GiB of extra disk and 1 GiB of extra writing, and for
a small image it is still a full extra copy through memory.

**(b) The descriptor of the page file, plus the index** — the helper's unpacking sink *is* the
result. Contents are written once, where they already go when an image is spilled; the helper
returns only metadata: the page index (offset and checksum per page) and the `Fs` metadata with
page numbers. Nothing is copied, nothing is in memory twice.

**(c) A stream of records over the socket.** No temporary file at all, and validation can stop at
the first bad record — but every byte goes through a 64 KiB pipe into the server's memory, which is
the copy that (b) does not make, and the server holds a half-built filesystem when the helper dies
half way.

**Chosen: (b).** Contents are written where they already have to be written and are read lazily by
whoever looks at them, so the peak is `max(helper, server)` instead of `helper + server`: the helper
exits (and its memory goes) before the server builds a single frame. It is also the only one of the
three that gives point 6 for free, while (a) and (c) have to earn it back by tuning.

The page file is **named** (`<data>/unpack/<nonce>`, 32 hex digits, `O_CREAT|O_EXCL`, mode 0600) (corrected after a review: 0604
now, in a directory that only the server and the helper may enter; where the server is root the helper is another user, and
the server reads the file as one of the others) and the helper
returns that name, because a name is what lets the server read the pages *after* the helper is gone
without a descriptor dance — and because a name is something a helper can get wrong, which is worth
a test: the server accepts the name it issued and nothing else, and opens it with `O_NOFOLLOW`, as a
regular file, of this user, below the directory it opened. `../x` and a symlink to `/etc/shadow` are
refused, and each has a control that shows what happens without the check.

Below `image::IN_MEMORY` the server reads the pages back into memory at once (verifying each
checksum) and unlinks the file: the result is then exactly what the server makes today, with memory
frames. Above it the pages stay on the disk and are read as they are looked at, as templates already
are.

> **Corrected after a review (26 December 2026).** Each page read later was held only to its mark, a sum that anybody can compute and invert: whoever still held
> the file changed a page after `adopt` and kept its mark, and the machine read contents the helper never wrote (finding B2).
> Above `IN_MEMORY` the server now copies the page file, when it takes the image, into a file without a name (`O_TMPFILE`) that
> only its own process holds, and reads the pages from there; the marks still find a page damaged before or while it was
> copied. Of the two sound ways, a key the helper never sees or a copy, the copy is the smaller; it costs a pass over the
> contents and room for a second copy while it is made.
 Nothing of the file stays behind either way: it is unlinked in every path of the server, and
`tmpl::tidy` removes what a killed server left.

## 3. What the server checks (point 3)

Everything the helper says is read with a length that the reader pays for before it allocates, and
then:

| What | Checked |
|---|---|
| the file name | equals the 32 hex digits of the nonce the server made |
| the file | opened `O_NOFOLLOW|O_NONBLOCK` (a FIFO cannot hold the server), regular, owned by the user of the directory, size ≤ `max_unpacked_bytes + 4 KiB` |
| the owner, corrected after a review | the user of the directory, or 65534 for a server that is root (`Bounds::owner`) |
| sizes | `pages ≤ max_unpacked_bytes/4096`; `at + 4096 ≤ size`; each checksum verified on read |
| numbers | every page number `Fs::decode` asks for is `< pages`; counts are bounded and paid for |
| kinds, paths, links | `Fs::decode_pages(None, …)` — the full consistency check: one tree, entries match their targets, link counts exact |
| the result's size | recomputed from the decoded `Fs` (`usage()`), not taken from the helper, and refused above `max_unpacked_bytes` or `max_entries` |
| the config | ≤ 8 MiB, JSON, platform matches, `sha256` equal to the config digest the helper names |
| digests | both parsed as `Digest`, the reference parsed, `ref_digest` equal to `digest` when the reference pinned one |

The layer digests are checked in the helper against the manifest, as today; the server cannot
re-check them without fetching the layers again. That is stated in the report rather than hidden.

## 4. Limits (point 4)

The limits users know are unchanged, with the same words: `image is N bytes compressed, the limit is
M`, `more than N files`, `image decompresses to more than allowed`, `the time for the pull is over`,
`the disk is full: there was no room left in …`. They are enforced in the helper by the same code
that enforces them today, and the server holds a second set of bounds on what comes back (the table
above), so a helper that ignores its limits cannot make the server hold more than the server allows.

Two smaller differences, stated rather than hidden: the check that there is room on the disk *before*
the first byte of an image is written is not in the helper, so a full disk is reported when the write
fails (`the disk is full: …`, the message users know for that case) instead of before it starts; and
the page file is removed as soon as it has been read, so a pull needs room for one copy of the
contents and not for two. (Corrected after a review: not above `IN_MEMORY` any more, where the private copy needs room
for a second one while it is made.)

As a backstop the starter sets `RLIMIT_CPU` on the helper (the pull timeout plus a minute), and the
server kills it at the deadline and waits for it; a helper that ends by a signal is reported as the
limit whose backstop it was. **Not** `RLIMIT_AS` and **not** `RLIMIT_FSIZE`, though a helper should be
bounded in memory and on disk: the frames of `mote_mem` reserve 512 GiB of address space and truncate
a memfd to as much, so a limit on the address space makes the arena shrink and say so on every pull,
and a limit on file size kills the helper with SIGXFSZ before it writes a byte of the image (both
measured, Linux 6.18). Memory and bytes on disk stay bounded where they are used — `max_bytes`,
`max_unpacked_bytes`, `max_entries`, and the free space the sink asks for — each with an error that
names it, which is what the brief asks for and what users know.

## 5. Lifecycle

`pull()` in `tmpl.rs` is the one caller. When a starter is there it takes one link from it, sends
the request, reads the answer, checks it, and the starter waits for the helper and reports how it
ended. The link is closed, the helper is gone, the page file is read and unlinked. A helper that
never ends is killed at the deadline; a helper that answers nonsense or cuts off fails the pull with
the error it would have failed with; the descriptor of the link, the image name and the login live
only in memory of the two processes.

Without a starter (`mote pull`, the tests, `--no-sandbox`) `pull()` runs in the caller's process as
it does today, so the same code is the reference the helper is measured against, and the images that
the acceptance tests use do not need a confined server to be pulled. `mote pull --helper` is the
confined way without a server, for an operator and for the measurement.

Which of the two it is, is decided once, before the pull: a server that has a starter never falls
back to pulling in its own process, and a starter that dies or stops answering makes pulls fail with
a message that says so (`the process that starts image helpers is gone`). A pull that had to wait for
another one does not spend its deadline waiting: the time is counted from when the helper starts.

> **Corrected after a review (26 December 2026).** The other way round now. The timeout of the link bounded each read and not the answer: a helper that sent a
> byte a second held a pull of 2 s for 60 s, and with it the lock that every pull of the server waits for (finding B3). Now
> one deadline, counted from the call, bounds the wait for the starter (taken with `try_lock` until then), the request and
> the whole answer: every read and write of the link may take only what is left of it. Nobody waits behind a slow helper
> longer than their own deadline, and a pull that waited has less of its own time left. And the helper is ended before its
> page file is read, not after (B1 above).


## 6. What it costs (point 6)

Measured with `scripts/pull-perf.py`, both ways in turn on the same machine (figures in
the report): for a cached and for a fetched image of up to `image::IN_MEMORY` the new way is not
slower — 6 % to 41 % sooner and 5–7 MiB lighter — because its contents are written once and read back
only as they are looked at.

For an image **above** 1 GiB it is **17.9 % slower** and needs **1021 MiB less**: today such an image
lives in the server's memory up to 1 GiB and only the excess goes to disk; here every byte crosses to
the server through the page file, and that pass is the difference. Any handover between two processes
costs one pass; the alternatives (a stream of records, a copy into the server's memory) cost the same
pass and keep the memory. I chose memory: it is the thing the server has less of, and an image is
pulled once and looked at many times.

> **Corrected after a review (26 December 2026).** Above 1 GiB the private copy of finding B2 adds one more pass over the contents: 17 % slower than before (4.81 s
> against 4.11 s at p50 for `python:3.12`), now slower than the server's own process for such an image; figures in the report.

