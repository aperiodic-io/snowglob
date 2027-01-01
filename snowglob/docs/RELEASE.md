# Releasing snowglob

Everything here runs on our own machines and stays there: no script uploads anything.

## Build
`cargo build --release -p snowglob-base-server` builds the program `snowglob` as `target/release/snowglob`. With `--target x86_64-unknown-linux-musl` (needs
`musl-tools`) it is static and runs on hosts with an older C library than the build machine's. snowglob is for amd64 only ([PORTING.md](PORTING.md)).

Installing is in [INSTALL.md](INSTALL.md), running it in [OPERATING.md](OPERATING.md). Hosts and
other targets: [PORTING.md](PORTING.md).

## What 1.0 promises
`--store files`, the default, is what [STORAGE_CONTRACT.md](STORAGE_CONTRACT.md) promises for 1.0. `--store tree` is experimental (the owner's decision of 30 December 2026): outside of
those promises, it may be removed in a later version, and the server says so at the start. The notes of a release say so while it is there.

## Versions
`snowglob version` prints the engine version, `snowglob-PACKAGE/native-FINGERPRINT` with a hash over the sources of the mem, cpu, fs and kernel crates,
then the build. It is written into every log, to say who wrote it. **It is no wall:** a server goes on with what another version stored as long
as both lay a machine out in the same way.

The **guest version** (`GUEST_VERSION` in `crates/crystal/src/lib.rs`) is a number raised by hand when guests are meant to see something else.
`snowglob version` prints it (`guest snowglob-PACKAGE/N`), and `release.sh` reads it from the commit it builds and refuses a program
whose line says another one.

Whether machines move to another version depends on the layout of the stored state, the line `data` of `snowglob version` (also in
`MANIFEST.json`): the same line reads the other's machines, in both directions, another one refuses them. The notes of a release must say
which it is. What an operator does is in [OPERATING.md](OPERATING.md#update).

Checkpoints carry the name of their layout, `state/N/HASH`. The hash is over the stored fields with their types and the
functions that write them (`crates/base-server/layout.rs`): each one called `encode` or `enc` in `fs`, `kernel`, `net` and `server`, and each
use of `Enc` in the server, so a new writer counts by itself; comments, checks, tests and readers do not. The records of the store below
(`crates/storage/src/tree.rs`) count too. Raise N in
`crates/base-server/src/hub.rs` when a stored value gets another meaning. A server given another layout does not start and changes
no file. If the text of a writer changes but not one byte of what it writes, `SAME` in `layout.rs` keeps the old name; show that with
`crates/base-server/tests/upgrade.py OLD NEW DIR`, which stores with one program and goes on with the other, in both directions.

**From a version with the RISC-V engines** (until December 2026: `--engine jit` or `interp`, the default then): its sessions hold programs for
another processor and can't be taken over. The new server refuses the data directory, names the reason and changes nothing. Fetch files out
of the sessions with the old version, and start the new one with another directory.

**From any version before the fourth train** (906fdedf, 25 December 2026), those with `--engine native` too: more of a machine is stored now
(threads that are traced, waiting connections, what of a session was never stored, limits), so its layout has another name. The new server
doesn't start on an older directory, says so and changes nothing in it; the old version goes on with it. An older server refuses a new
directory in the same way. To take work along, fetch the files with the old version and start the new one with another directory.

**No way back from images of more than 4 GiB** (after f9de542c). Copies of sessions are stored in a way older versions can't read, and so are images of
more than 4 GiB. Older versions don't start on a directory that has one of them ("written as state/large-..."), and change nothing in it. In a
directory without them they start as before; with `--store tree` one copy made is enough, also when it is deleted again. This version reads the
directories of older ones with the same layout. **Not marked:** directories written by builds between those two, which nobody was given.

**From before the shares of the disk** (`data` line `state/8/...`, and the log has another first line), 906fdedf included: stored machines of older versions are refused
and left alone, by the new server as by older ones the other way round. The way out is the same as above; templates are pulled again.

**From before gifts were removed** (26 December 2026, after dea16571): a list that only they used is no longer stored with a machine, so the layout has another name again. The same way out.

**From before the mark of a memfd was stored** (31 December 2026, issue #226): a memfd made before a store runs after it, as on Linux, because the mark of its own descriptor is stored with the machine; the layout has another name again. The same way out.

**From before signal-driven I/O** (31 December 2026, issue #221): which files have it on, and who set the owner of a file, are stored with the machine; the layout has another name again. The same way out.

**From before mq_notify with SIGEV_THREAD** (January 2027, issue #224): the notification of a POSIX message queue is stored in another way (a signal, nothing, or a cookie for a netlink socket), so the layout has another name again. The same way out.

## Making a release
```
scripts/check.sh release
packaging/release.sh --verify            # artifacts in target/dist
packaging/try.sh                         # installs them as their README says, and uses them
packaging/update.sh OLD NEW              # for each version in use, with its snowglob
```
`check.sh release` is `full` with nothing left out. It fails unless every test in `scripts/release-tests.txt` passed, and on an
ignored known issue, a line "skipped", a test that is not in the list and an advisory database that is older than 30 days or could
not be updated. After adding or renaming tests, `scripts/release-tests.py write scripts/release-tests.txt` writes the list anew.

`release.sh` builds from an export of the commit, never from the working tree. The toolchain is pinned in
`packaging/toolchain`, dependencies in `Cargo.lock`; build paths are mapped away and all times are the
commit's, so the same commit gives the same bytes. `--verify` builds and packs twice in different directories
and compares every artifact, MANIFEST.json and SHA256SUMS. Anyone can check a published binary by running it on the commit in `MANIFEST.json`.

| artifact (per processor) | contents |
|---|---|
| `snowglob-V-ARCH-linux.tar.gz` | static program, Python wheels, examples, systemd files, SBOM, licences, and INSTALL (as README), OPERATING, LIMITS, HTTP_API and SDK |
| `….image.tar` | container image, OCI layout |
| `….deb` | the same program, unit and user for Debian and Ubuntu |
| `….sbom.cdx.json` | CycloneDX 1.5: crates with checksums, Rust's library, musl, fonts |
| `….debug.gz` | debug symbols of the stripped program |
| `MANIFEST.json`, `SHA256SUMS` | versions, commit, toolchain, checksums |

`SHA256SUMS` proves nothing about origin. Signing needs a key only the owner should hold, for example
`ssh-keygen -Y sign -n snowglob -f KEY SHA256SUMS`.

## What a release still needs from the owner
Everything else is built and tried here; these are decisions or need an account.

1. A **signing key**, and a place where its public half can be found.
2. **Where to get it**: a download page, a container registry, package sites for `snowglob-sdk` and `snowglob-mcp` (Python) and `snowglob-sdk` (npm). The names
   there have not been checked.
3. Whether reports of security holes stay with GitHub's private vulnerability reporting, which [SECURITY.md](../../SECURITY.md) names and which is on,
   and questions with the issues.

## Open before a release
The list of December 2026 was made with the engines for RISC-V. `scripts/check.sh full` as a whole has not been run since they are gone.

## Licences
`packaging/deny.toml` allows permissive licences only, with one exception: `imbl` and `imbl-sized-chunks`
are MPL-2.0. That does not affect our own code, but recipients must be told where to get the source of those
two crates, and any patch to them must be published. `THIRD-PARTY.txt` carries the notice and every licence
text; `inventory.py` fails if a crate comes without one (texts missing from crates are in
`packaging/licences/`). The console's fonts are under the OFL-1.1.

snowglob itself is under Apache-2.0; see `LICENSE` and `NOTICE` at the root of the repository.

`packaging/advisories.sh` matches `Cargo.lock` against a local copy of the RustSec database, so the list
of dependencies is not sent anywhere.
