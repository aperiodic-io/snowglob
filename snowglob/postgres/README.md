# Serverless Postgres on snowglob

*A report from before the engines for RISC-V programs were taken out of snowglob in December 2026 ([removal.md](../docs/lab/removal.md)). Its figures for snowglob, and programs it names that ran on them, belong to commit f9de542c and earlier.*

Measurements and preparation for running `postgres:17-alpine` (linux/riscv64) asleep as data. **Measured on snowglob: `forks.md`.**
All other numbers here come from qemu-user and native PostgreSQL on a development machine.

**In short**, fork of a sealed machine + new connection + `SELECT 1`, JIT, median: stock 3.8 ms (trust) and 4.4 ms (SCRAM), patched 0.73 and
0.89 ms. The lower bounds calculated in `wake.md` were lower, for reasons explained in `forks.md`.

| file | content |
|---|---|
| `syscalls.md` | kernel checklist: every syscall, flag, signal, path and IPC primitive, with counts per role |
| `wake.md` | cost of connect, query, commit and idling; where the time goes; lower bounds; advice for host and engine |
| `snowglob.conf` | settings for the stock image, each marked safe or trade-off |
| `snowglob-patched.conf` | further settings for a server built with `patches/` |
| `patches/` | eight patches on PostgreSQL 17.12, in order |
| `build.sh` | cross-compiles base or patched for riscv64 musl |
| `forks.md` | forks of a seeded database on snowglob: new-connection latency, 50 in parallel, what they share |
| `image.sh`, `bench/` | layer directories for stock and patched; the harness for `forks.md`, also serves a machine on a TCP port |
| `lab.md` | everything tried, with number and verdict; test results |
| `acceptance/run.py` | acceptance suite for any TCP endpoint; `pgwire.py` is its client |
| `tools/` | `regress-layer.sh` and `regress-guest.sh` (regression tests inside the machine), `motecount.c` (qemu plugin), `mc.py` (its reader), `wake.py`, `idle.py`, `sweep.py`, `native.py`, `faultcal.c`, `mem.py`, `spare-test.py`, `rootfs.sh`, `marks.sh`, `trace-demand.sh`, `analyze.py` |

## Acceptance suite

```sh
acceptance/run.py --host H --port P --user postgres --password PW \
    --kill-cmd 'command that kills the machine without warning and brings it back' --idle 10
```

22 checks, one line each with pass or fail and timings; exit status 0 only if none failed. It needs Python 3 and nothing else;
`--pgbench PATH` uses the real pgbench instead of the built-in equivalent. `--list` shows the checks, `--only a,b` selects some.
Without `--kill-cmd` the recovery check is skipped, and says so. `--idle` should be longer than the machine takes to go to sleep.

## Patches

1. Leave child processes with `_exit()` after PostgreSQL's own cleanup: disconnect 4.7 ms to 0.04 ms.
2. Random bytes from `getrandom()`: correct after cloning a snapshot, and cheaper.
3. Read `pg_internal.init` with one `read()`: 172 syscalls less per connection.
4. Initialize OpenSSL's hashes before forking: needed because of 2, saves more than before.
5. `spare_backends`: backends that have connected to a database before their client arrives. Off by default.
6. `quiet_when_idle`: no periodic wake-ups in an idle server. Off by default.
7. Less work at the start of a session, mostly in spares: 192 k to 74 k instructions (trust).
8. `spare_backend_tables`: spares load the definitions of user tables: first `UPDATE` 953 k to 649 k instructions. Off by default.

```sh
APK=... APK_KEYS=... ./build.sh /tmp/pg snowglob          # `postgres` alone replaces the image's /usr/local/bin/postgres
```

## Reproducing

```sh
skopeo copy --override-arch riscv64 --override-os linux docker://docker.io/library/postgres:17-alpine oci:pg:17
umoci unpack --image pg:17 bundle                      # rootfs in bundle/rootfs
# qemu 9.2.4: configure --target-list=riscv64-linux-user --enable-plugins --disable-system; open logs with "a", not "w"
tools/rootfs.sh bundle/rootfs qemu-build               # needs root: chroot, binfmt_misc
gcc -O2 -shared -fPIC -o bundle/rootfs/opt/qemu/motecount.so tools/motecount.c -Iqemu/include/qemu $(pkg-config --cflags glib-2.0)
tools/marks.sh bundle/rootfs/usr/local/bin/postgres > bundle/rootfs/opt/qemu/marks
tools/trace-demand.sh "$PWD/bundle/rootfs" out         # about 3 minutes
python3 tools/analyze.py bundle/rootfs/trace/mc bundle/rootfs/opt/qemu/marks
```

The other tools need the same rootfs and a stopped cluster with a superuser `trusty` (trust), user `postgres` (password `secret`)
and a table `kv(id int primary key, v int)` with 10,000 rows:

```sh
python3 tools/wake.py --root bundle/rootfs --data cluster --conf snowglob.conf --profile 5
python3 tools/idle.py --root bundle/rootfs --data cluster --conf snowglob.conf
```
