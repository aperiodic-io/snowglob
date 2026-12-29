"""One Python that stays alive, as a code interpreter does. A cell is a file name on /tmp/repl.in; the answer goes to /tmp/repl.out."""
import contextlib
import io
import os
import traceback

space = {"__name__": "__main__"}
for p in ("/tmp/repl.in", "/tmp/repl.out"):
    if not os.path.exists(p):
        os.mkfifo(p)
while True:
    with open("/tmp/repl.in") as f:
        cell = f.read().strip()
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        try:
            exec(compile(open(cell).read(), "<cell>", "exec"), space)
        except Exception as e:
            print("".join(traceback.format_exception_only(e)).strip())
    with open("/tmp/repl.out", "w") as f:
        f.write(out.getvalue())
