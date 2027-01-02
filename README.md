# snowglob

snowglob runs Linux programs in small machines that you can copy while they run. A copy has the files, the memory and the running programs of the original, and goes its own way from there.

Copying an idle machine takes about 20 ms; one with a running Postgres, 0.1 to 0.2 s ([measured how](snowglob/docs/LIMITS.md#speed)). It is one static program for Linux on x86-64, and it needs no KVM, no root and no container engine.

**Run your own code in it, not strangers'.** For now, 1.0 claims isolation for your own code only ([why](#what-it-is-not)).

```python
from snowglob import Snowglob

with Snowglob() as snowglob, snowglob.machine() as m:
    m.exec("echo prepared > state").check()
    with m.fork(3) as copies:                       # three machines that go on from here
        for r in copies.run(["cat state", "echo changed > state; cat state", "rm -rf /usr; ls /usr"]):
            print(r.output, end="")
    print(m.exec("cat state; ls -d /usr").output)   # the original knows nothing of it
```

```
prepared
changed
ls: /usr: No such file or directory
prepared
/usr
```

A program that keeps a random number generator in its memory draws the same keys and tokens in every copy: [SECRETS_IN_COPIES.md](snowglob/docs/SECRETS_IN_COPIES.md) says which do, and what to do.

## What it is for

* **Sandboxes for AI agents.** An agent gets a Linux machine, tries three fixes at once in three copies, keeps the best one, and takes back a bad step with `undo`.
* **Tests that start from a prepared state.** Start the database and load the data once. Each test then gets a running copy of its own, to commit to, migrate or break.

## What it is not

* **Not for strangers' code.** For now, 1.0 claims isolation for your own code only. A guest program is confined by seccomp, Landlock and a kernel of our own, but a single fault in the host's kernel or in ours may let a hostile program out, and nobody outside the project has reviewed it. Run your own code in it.
* **Not for a database under load.** Saving a commit takes 9 to 16 times as long as in Docker.
* **Not for macOS, Windows or ARM,** and so far tried on Intel processors only.
* **Not on the network by default.** `pip install` and `git clone` fail in a machine until [you allow the hosts they need](snowglob/docs/INSTALL.md#machines-that-may-reach-the-internet).

All of it, with numbers: [LIMITS.md](snowglob/docs/LIMITS.md).

## Try it

No release is published yet, so you build the archive first. You need git, [rustup](https://rustup.rs), Python 3 and a C compiler for musl.

```sh
sudo apt-get install musl-tools python3             # Debian, Ubuntu
git clone https://github.com/leader0-hq/snowglob
cd snowglob/snowglob
packaging/release.sh --quick                        # the archive, a Debian package and an image, in target/dist
cd target/dist
tar xzf snowglob-*-x86_64-linux.tar.gz
cd snowglob-*-x86_64-linux
```

Then, as an ordinary user, ask whether this host can run it, and run a program from a Docker Hub image:

```sh
./snowglob check
./snowglob run python:3.12-alpine -- python3 -c 'print("hello from a machine")'
```

`check` ends with `snowglob runs here.`, or says what is missing. `run` says how it confined itself, pulls the image the first time, and runs the program:

```
pulling python:3.12-alpine
pulled in 1.3 s; starting
hello from a machine
python exited with status 0
```

Copies need the server, `./snowglob serve`. [INSTALL.md](snowglob/docs/INSTALL.md#try-it-as-an-ordinary-user) goes on from here: the server, a key, the Python example above, an agent, and a test suite with Postgres.

## Read on

| You want to | read |
|---|---|
| install it, also as a service or a container | [INSTALL.md](snowglob/docs/INSTALL.md) |
| know what it can't do | [LIMITS.md](snowglob/docs/LIMITS.md) |
| use it from Python or TypeScript | [SDK.md](snowglob/docs/SDK.md), [examples](snowglob/sdk/examples) |
| use it over HTTP | [HTTP_API.md](snowglob/docs/HTTP_API.md) |
| give it to an agent that speaks MCP | [mcp/README.md](snowglob/mcp/README.md) |
| let machines reach the internet | [NETWORK.md](snowglob/docs/NETWORK.md) |
| keep a server running: updates, backups, a full disk | [OPERATING.md](snowglob/docs/OPERATING.md) |
| judge its security | [what is promised](SECURITY.md), [what holds a guest in](snowglob/docs/DESIGN.md), [what was found](snowglob/docs/SECURITY_FINDINGS.md), [what is proven](snowglob/verify/README.md) |
| report a security issue | [SECURITY.md](SECURITY.md), privately |
| change it | [CONTRIBUTING.md](CONTRIBUTING.md) |
| find anything else | [all documents](snowglob/docs/README.md) |

Apache-2.0, see [LICENSE](LICENSE) and [NOTICE](NOTICE).
