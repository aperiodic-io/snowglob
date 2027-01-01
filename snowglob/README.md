# The source of snowglob

What snowglob is, and how to try it, is in the [README](../README.md) of the repository. This folder has all of the code.

| Folder | Contents |
|---|---|
| [crates/](crates) | the program: kernel, engine, confinement, storage, server ([what each part does](docs/NAMES.md)) |
| [docs/](docs/README.md) | the documents, listed by reader |
| [sdk/](sdk/README.md) | the Python and TypeScript clients, their tests, examples |
| [mcp/](mcp/README.md), [testkit/](testkit/README.md) | for agents that speak MCP; for test suites |
| [console/](console) | the web console |
| [packaging/](packaging) | building and trying a release ([RELEASE.md](docs/RELEASE.md)) |
| [verify/](verify/README.md), [tests/](tests), [fuzz/](fuzz) | proofs, tests, fuzzing |
| [bench/](bench/README.md), [postgres/](postgres/README.md), [python/](python/README.md), [runtimes/](runtimes/README.md), [compat/](compat/README.md) | measurements and studies |

How to build, test and send a change: [CONTRIBUTING.md](../CONTRIBUTING.md).
