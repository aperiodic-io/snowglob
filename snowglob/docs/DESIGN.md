# How snowglob works, and why

For whoever changes snowglob or wants to judge how it is built. To use it, begin with [INSTALL.md](INSTALL.md).

Hardware VMs start slowly because their state lives in kernel objects and page tables that must be
built, faulted in and torn down. Snowglob moves the MMU into software. A machine becomes an ordinary
immutable value: registers, a page map, a filesystem and process tables, all copy-on-write.

* **Boot, fork, branch, undo, checkpoint** are one operation: clone the value (O(1)).
* **Idle costs nothing.** A machine waiting for a model, a client or a timer is data, not a thread.
* **Guest programs run natively**, in confined processes of the host. Guests are unmodified `linux/amd64` OCI images. Hosts are amd64 with
  Linux and need no KVM and no root.
* **Two walls.** A confined process can touch only the memory our kernel gave it, and every system call of a guest ends in our kernel instead
  of the host's; the host process itself sits under seccomp.
* **No exact repetition.** Programs see the real clock and run in parallel. What is stored is states, not inputs.

Until December 2026 snowglob ran RISC-V programs through an
interpreter and a compiler of its own and could repeat a run exactly; those went in December 2026.

Headline workload: **serverless Postgres** (`postgres:17-alpine`, unmodified), asleep as a value,
woken by a TCP connection. Second: the Burst HTTP API (python/sh sandboxes for agents).

## Crates

What each part is called and how a request passes through them: [NAMES.md](NAMES.md).

| crate | job |
|---|---|
| `flake` | frame arena, persistent `PageMap` |
| `flurry` | `Regs`, the table of what a guest may touch, confined processes and entering them |
| `dome` | the confinement of those processes: filters, Landlock, the rights given up |
| `fs` | persistent in-memory POSIX filesystem |
| `crystal` | processes, threads, signals, address spaces, syscalls, sockets: `Machine` |
| `mold` | pull + unpack images into `fs` |
| `net` | outbound network: policy, names, limits, audit, secrets ([NETWORK_DESIGN.md](NETWORK_DESIGN.md)) |
| `storage` | the stores behind `--store` ([STORAGE_CONTRACT.md](STORAGE_CONTRACT.md), [STORE.md](STORE.md)) |
| `base-server`, `base-edge`, `base-sched` | HTTP API, sessions, templates, console, CLI; the front; the scheduling |

## Invariants
1. **Clone = snapshot.** Everything in `Machine` is `Clone` in O(1) or O(live processes). No host
   handles (fds, threads, Instants) inside a `Machine`. It is `Send`.
2. **What a confined process may write.** After cloning any `PageMap` reachable from a running address space, take away the right to write
   its pages. The kernel does this on fork and before a machine is copied.
3. **Shared mappings.** `MAP_SHARED` memory (file, or anonymous via an unlinked inode) lives in the
   inode's `PageMap` in `fs`, never in the address space. All processes of a machine therefore see
   one copy, and cloning the machine forks shared memory correctly.
4. **Private mappings.** Reads of untouched private file pages use the inode's frame directly
   (read-only TLB entry); the first write copies into the address space's private `PageMap`.
5. **Reused places.** A confined process that goes from one address space to another is emptied first; a place that could not be emptied is
   not used again.
6. **Time and randomness** come from the kernel: guest time is the host's plus what the machine has slept, and randomness is a ChaCha stream
   in the machine, seeded anew in every copy.
7. **Isolation.** The code treats the guest as hostile. What 1.0 claims is less, isolation for your own code: [LIMITS.md](LIMITS.md#whose-code). No guest input may panic the host; panics in `Machine::run`
   are caught by the server and kill only that machine. All guest pointers go through checked copies.
   Resource limits (frames, processes, fds, inodes, pipe buffers) return `ENOMEM`/`EMFILE`/etc.

## Interfaces
`snowglob-fs` (persistent; `Clone` O(1); no paths to the host):

```rust
pub struct Fs; pub type Ino = u64; pub struct Errno(pub i32);
Fs::new() -> Fs                       // just "/"
fs.resolve(cwd: Ino, path: &[u8], follow_last: bool, cred: &Cred) -> Result<Ino, Errno>
fs.resolve_parent(cwd, path, &cred) -> Result<(Ino, Vec<u8>), Errno>
fs.create(dir, name, mode, uid, gid) / mkdir / symlink / mknod(kind) / link / unlink / rmdir / rename(flags)
fs.stat(ino) -> &Stat; chmod, chown, utimens; readlink; xattrs may return ENOTSUP
fs.readdir(dir, cookie: u64) -> iterator of (cookie, name, ino, kind)     // stable under mutation
fs.read_at(ino, off, &mut [u8]) -> usize; fs.write_at(ino, off, &[u8]) -> Result<usize, Errno>; truncate
fs.pages(ino) -> Option<&PageMap>; fs.pages_mut(ino) -> Option<&mut PageMap>       // for mmap
fs.anon_inode() -> Ino                // unlinked, for MAP_SHARED|MAP_ANONYMOUS and memfd
fs.incref(ino) / decref(ino)          // open-file and mapping references keep unlinked inodes alive
fs.set_time(ns)                       // kernel supplies mtime; fs never reads a host clock
fs.freeze()                           // seal as template: inode table and page maps become shared base layers
fs.set_limits(Limits { bytes, inodes }); fs.usage()
fs.changes_since(&old) -> Vec<(Ino, Change)>   // for incremental checkpoints
fs.encode(&mut dyn Write) / Fs::decode(&mut dyn Read)  // full image, used to cache templates on disk
```

`snowglob-crystal`:

```rust
#[derive(Clone)] pub struct Machine;
Machine::new(fs: Fs, cfg: Config { hostname, mem_limit_frames, max_procs, seed: [u8;32], wall_ns: u64 })
m.spawn(Spawn { argv, env, cwd, uid, gid, groups, stdin: Io, stdout: Io, stderr: Io, tty: bool }) -> Result<Pid, Errno>
        // enum Io { Null, Pipe }  Pipe ends are held by the host, addressed by (Pid, fd)
m.run(&mut Cpu, &mut dyn Engine, budget: u64, stop: &AtomicBool) -> Run
        // enum Run { Idle { wake_at: Option<u64> }, Budget, Stopped, Event }   Idle: nothing runnable
m.events() -> Vec<Event>  // Output { pid, fd, data }, Exit { pid, status, cwd }, Listen { port }, Unlisten { port },
                          // Accepted{conn}, ConnData { conn, data }, ConnClosed { conn }, Sync (guest fsync; server decides on durability)
m.write_stdin(pid, &[u8]) -> usize; m.close_stdin(pid); m.kill(pid_or_group, sig)
m.connect(port, peer: SocketAddr) -> Result<ConnId, Errno>; m.conn_send(conn, &[u8]) -> usize (0 = full); m.conn_shutdown(conn)
m.listening() -> Vec<u16>;  m.set_wall(ns);  m.reseed([u8; 32]);  m.fs() / m.fs_mut();  m.usage() -> Usage;  m.seal() // freeze into template
```
A sketch of the shape; the crate's own documentation is right where they differ. `smp::Cpus` runs a machine on several CPUs.

## Postgres policy
Run the stock `postgres:17-alpine` image first. Forking or patching Postgres is allowed, but only
where a measurement shows stock Postgres limiting wake latency, `fsync` cost or query speed. Try
configuration before patches; keep any patch as a small series with before/after numbers.

## Changes after the prior-art review (docs/RESEARCH.md)
* **Closest systems:** Picobox (deterministic, journalled, CoW-branching OCI machines; needs KVM) and
  Risky (in-process RV64 Linux sandbox without KVM; single process). Claim only what differs: a
  whole multi-process Linux machine as one persistent value, unprivileged, without KVM. Even this is "not found in our search", not "first".
* **One host process per tenant.** Hiding timers does not stop Spectre. Machines of different tenants
  never share an address space.
* **States, not journals.** Logs name the layout of the states in them; a server with another layout refuses them.
* **Seal templates after warm-up** (interpreter imported, server listening), not at first boot.
* **Benchmark honestly.** Always publish clone time together with time to first useful output, and
  total time for work of increasing length, including the crossover where KVM's CPU speed wins.
