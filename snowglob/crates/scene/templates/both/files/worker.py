"""A Python that has already started. It stays resident in the template; each fork finds it ready.

One request per line on stdin: {"code": "...", "cwd": "/work", "env": {...}}. Output goes to stdout and
stderr as the code writes it, then stdout gets NUL, the exit status, newline.
"""


def serve():
    import builtins, json, os, random, sys, traceback

    for m in ("collections", "contextlib", "csv", "dataclasses", "datetime", "decimal", "functools", "glob", "hashlib", "io",
              "itertools", "linecache", "math", "operator", "pathlib", "re", "shutil", "sqlite3", "statistics", "string",
              "subprocess", "tempfile", "textwrap", "time", "typing", "urllib.parse", "uuid"):
        __import__(m)
    requests = os.fdopen(os.dup(0), "rb")
    null = os.open(os.devnull, os.O_RDONLY)
    os.dup2(null, 0)
    os.close(null)
    sys.argv = [""]
    while True:
        line = requests.readline()
        if not line:
            os._exit(0)
        # The template's generator is the same in every fork. This makes `reseeds = true` right.
        random.seed()
        status = 0
        try:
            q = json.loads(line)
            os.environ.update(q.get("env", {}))
            os.chdir(q.get("cwd", "."))
            exec(compile(q["code"], "<request>", "exec"), {"__name__": "__main__", "__builtins__": builtins})
        except SystemExit as e:
            if isinstance(e.code, str):
                print(e.code, file=sys.stderr)
            status = e.code if isinstance(e.code, int) else int(e.code is not None)
        except BaseException:
            traceback.print_exc()
            status = 1
        for f in (sys.stdout, sys.stderr):
            try:
                f.flush()
            except Exception:
                pass
        os.write(1, b"\0%d\n" % (status & 255))


serve()
