# The clients for the HTTP API

How to use them: [../docs/SDK.md](../docs/SDK.md).

* `python/`, `typescript/`: the SDKs
* `conformance/`: black-box tests that check a server against [HTTP_API.md](../docs/HTTP_API.md), and a fake server to test clients against
* `examples/`: complete programs

## Tests

```sh
cd python && PYTHONPATH=src python3 -m unittest discover -s tests && mypy src
cd typescript && npm test           # every runtime found: Node, Bun, Deno ($DENO), Chromium (playwright)
cd conformance && python3 run.py    # --url URL --key KEY for a real server
python3 run.py --official DIR           # also run the public vers-burst clients, unmodified
```

`python3 run.py --today` and `fake_server.py --today` leave out what is planned.

Without `SNOWGLOB_URL` the tests start `sdk/conformance/fake_server.py`. It implements the whole API, listens on
loopback only and requires a key, but it runs commands **on your computer, without isolation**: `/work` is a
temporary directory, and branches are copies of it. It keeps files, directory, variables and the RPC handler,
not processes. It is a reference for the protocol and nothing else.

The suite only uses HTTP. It makes sessions named `ct-*` and deletes them, and one API key, which it revokes.
What a server does not implement (405) is skipped; run it once with `--demo` and once with a low `--rps`
and `--in-flight` to cover everything. `--official` downloads the clients from PyPI and npm once, checks
pinned hashes, and exercises them as their documentation describes.
