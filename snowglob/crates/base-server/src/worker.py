def _serve():
    import os, sys, json, random, traceback
    for m in ("re", "math", "time", "datetime", "sqlite3", "subprocess", "pathlib", "collections", "itertools",
              "functools", "hashlib", "io", "csv", "urllib.parse", "urllib.request", "string", "tempfile", "shutil",
              "decimal", "statistics", "uuid", "base64", "typing", "dataclasses", "importlib.util", "linecache"):
        try:
            __import__(m)
        except Exception:
            pass
    # Requests come in on a private descriptor; user code sees an empty stdin.
    req = os.fdopen(os.dup(0), "rb", 1 << 16)
    null = os.open(os.devnull, os.O_RDONLY)
    os.dup2(null, 0)
    os.close(null)
    sys.argv = ["-c"]
    if "" not in sys.path:
        sys.path.insert(0, "")
    owner = handler = None
    exec(compile("pass", "<rpc>", "exec"), {})
    json.loads("{}")
    while True:
        line = req.readline()
        if not line:
            os._exit(0)
        q = json.loads(line)
        if q["sid"] != owner:
            # A clone of the template: do not share random state with its siblings.
            owner = q["sid"]
            random.seed()
        code = 0
        try:
            if os.environ != q["env"]:
                os.environ.clear()
                os.environ.update(q["env"])
            try:
                os.chdir(q["cwd"])
            except OSError:
                os.chdir("/")
            if "code" in q:
                space = {"__name__": "__main__", "__builtins__": __builtins__}
                exec(compile(q["code"], "<rpc>", "exec"), space)
                if callable(space.get("handler")):
                    handler = space["handler"]
            else:
                if handler is None:
                    import importlib.util
                    spec = importlib.util.spec_from_file_location("handler", "/work/handler.py")
                    mod = importlib.util.module_from_spec(spec)
                    spec.loader.exec_module(mod)
                    handler = mod.handler
                r = handler(q["payload"])
                if r is not None:
                    print(r if isinstance(r, str) else json.dumps(r))
        except SystemExit as e:
            if e.code is None:
                code = 0
            elif isinstance(e.code, int):
                code = e.code & 255
            else:
                print(e.code, file=sys.__stderr__)
                code = 1
        except KeyboardInterrupt:
            code = 130
        except BaseException as e:
            tb = e.__traceback__
            while tb and tb.tb_frame.f_code.co_filename == "<string>":
                tb = tb.tb_next
            traceback.print_exception(type(e), e, tb, file=sys.__stderr__)
            code = 1
        for f in {sys.stdout, sys.stderr, sys.__stdout__, sys.__stderr__}:
            try:
                f.flush()
            except Exception:
                pass
        sys.stdout, sys.stderr = sys.__stdout__, sys.__stderr__
        try:
            cwd = os.getcwd()
        except OSError:
            cwd = "/"
        # The end of the call. Its number (q["n"], new for each call) keeps output that only looks like this from ending it. The
        # code of the call can read the number (its frame is the caller's), and so end its own call early, with a status and a
        # directory of its choice: what it could do anyway with sys.exit, os.chdir and a thread or a child that goes on running.
        os.write(2, ("\0%s %d %s\n" % (q["n"], code, cwd)).encode())


_serve()
