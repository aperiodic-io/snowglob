# Secrets in copies of a machine

A copy (`fork`, `undo`, `checkout`) continues programs in the middle of their work. A program that keeps a random number generator in its own memory
then draws **the same** keys, tokens and ids in every copy, and nobody notices: not the server, and usually not the program. One that uses Rust's
`rand` is an example. [HTTP_API.md](HTTP_API.md#random-numbers-in-copies) lists what we have tried.

## What works for every program

**Start what needs secrets after the copy, not before.** A new process asks the system for its seed, and the system's numbers differ in each copy.

1. Prepare everything else first: install, load data, build, warm up files. Leave the program stopped.
2. Copy.
3. Start the program in each copy.

```python
m.exec("mkdir -p data && cp seed.rdb data/dump.rdb", check=True)      # prepared, nothing runs yet
with m.fork(3, fresh="strict") as forks:
    forks.run("(redis-server --dir data > /dev/null 2>&1 &)")
```

**It has to be running already?** Stop it and start it again in each copy, before anything uses it. Tried with Redis and Deno: three copies and the original all
drew different numbers, which they did not before.

**Files count too.** What was drawn before the copy is in every copy: `/etc/machine-id`, the host keys of sshd, the secret in a configuration file, cookies in a database, and
the key with which a running nginx seals its session tickets. If the copies serve different people, make these again in each, and start the program that read them again.

**`boot_id` stays, too.** `/proc/sys/kernel/random/boot_id` is the same in a copy as in the machine it came from, and after `undo`, `checkout` and the return after a crash:
the copy goes on with the same processes, files and clocks, and no boot happened in between, as in a virtual machine restored from a snapshot on Linux. It is not a secret
and not a name for one copy. A machine made anew has its own, drawn from its own seed, so the number tells another machine nothing but that it came from the same one.
`/proc/sys/kernel/random/uuid` and `getrandom` are new in each copy, and `/dev/sysgenid` says that a copy was made (below).

## What the server can tell

* `repeats_random` in the answer names running programs that are **known** to repeat: Deno, `redis-server`, and a Node or Bun started without our module.
  An answer without it does not say that the others are fine. Nobody can see that a program uses Rust's `rand`, or Java's DRBG, or has another name.
* `"fresh":"strict"` refuses a copy with one of these, with 409 and the name; nothing has happened then. In Python and TypeScript it is an option `fresh` of `fork`, `undo` and
  `checkout`, in the MCP server the switch `--fresh`, for new branches.
* Both are the server's work and hold for every client, one that speaks plain HTTP included. Who may change files as root inside a machine can still deceive them, about that
  machine and all copies of it: a forged library keeps its old numbers. So a template or a session is as trustworthy as those who could write in it, for this as for everything else in it.
* Our module for Node and Bun belongs to root, in a folder of root's, `/etc/snowglob`. If an image lets everybody write to `/etc` or `/`, any user in the machine can put another folder in
  its place. That gives nobody anything new: the same user could replace `/etc/passwd` or `/etc/ld.so.preload`, and is root in that machine with or without us.
* A program of your own can look at `/dev/sysgenid` and draw again when the number there changes.

## Proposed, not built

`fork {"restart":["redis-server"]}`: the server ends the processes of that name in the copy and starts each again with its arguments, environment, user and directory. Open: what it does to
open connections and to children, who starts a program that a supervisor watches, and what the answer is if it doesn't come up. Until then a command in the copy does the same.
