# snowglob

snowglob runs whole Linux programs in small machines that can be copied while they run, with files, memory and programs:
in about 20 ms, with a running Postgres in 0.1 to 0.2 s. It needs no KVM and no root.

It is for two things:

* **Sandboxes of AI agents.** Each agent gets a Linux machine. Try three ways at once in three copies, keep the best, take back a bad step.
* **Tests that begin at a prepared state.** Start the database and load the data once; each test gets a running copy of its own.

```python
from snowglob import Snowglob

with Snowglob() as snowglob, snowglob.machine() as m:
    m.exec("pip list > before.txt").check()
    with m.fork(3) as copies:                       # three machines that go on from here
        print(copies.run(["python -V", "ls", "rm -rf /usr; ls /usr"]))
    print(m.exec("ls").output)                      # and this one knows nothing of it
```

| You want to | read |
|---|---|
| install it and run the first commands, in a few minutes | [docs/INSTALL.md](docs/INSTALL.md) |
| know what it can't do, before you begin | [docs/LIMITS.md](docs/LIMITS.md) |
| use it from Python or TypeScript | [docs/SDK.md](docs/SDK.md), [sdk/examples](sdk/examples) |
| use it over HTTP | [docs/HTTP_API.md](docs/HTTP_API.md) |
| keep a server running: updates, backups, a full disk | [docs/OPERATING.md](docs/OPERATING.md) |
| build and release it | [docs/RELEASE.md](docs/RELEASE.md) |
| know how it works and why | [docs/lab/recommendation.md](docs/lab/recommendation.md); the names of its parts: [docs/NAMES.md](docs/NAMES.md) |
| change it | [CONTRIBUTING.md](../CONTRIBUTING.md) |

**State:** before the first private beta, for teams that run their own code. There is no public download yet; build it with
`packaging/release.sh --quick`, which puts everything into `target/dist`.
