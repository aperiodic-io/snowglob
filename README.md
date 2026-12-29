# snowglob

snowglob runs whole Linux programs in small machines that can be copied while they run, with files, memory and programs: in about 20 ms, with a running Postgres in 0.1 to 0.2 s. It needs no KVM and no root. It is for the sandboxes of AI agents and for tests that branch from a prepared state.

## Quick start

See [snowglob/docs/INSTALL.md](snowglob/docs/INSTALL.md) to install it and run the first commands in a few minutes. The short version, from a release archive:

```sh
tar xzf snowglob-*-x86_64-linux.tar.gz
cd snowglob-*-x86_64-linux
./snowglob check    # what this host lacks, if anything
./snowglob serve
```

## Licence

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE). Contributions are under the DCO: every commit carries a `Signed-off-by:` line.

## More

| You want to | read |
|---|---|
| use it from Python or TypeScript | [snowglob/docs/SDK.md](snowglob/docs/SDK.md) |
| use it over HTTP | [snowglob/docs/HTTP_API.md](snowglob/docs/HTTP_API.md) |
| keep a server running | [snowglob/docs/OPERATING.md](snowglob/docs/OPERATING.md) |
| know what it can't do | [snowglob/docs/LIMITS.md](snowglob/docs/LIMITS.md) |
| know how it works and why | [snowglob/docs/lab/recommendation.md](snowglob/docs/lab/recommendation.md) |
| change it | [AGENTS.md](AGENTS.md) |
| report a security issue | [SECURITY.md](SECURITY.md) |
