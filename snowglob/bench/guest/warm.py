"""A warm interpreter: imports done, "ready" printed, then blocked until it is handed one line of code to run.
argv[1] is "-" (the line comes from stdin: gVisor, QEMU, snowglob) or a path to poll for (CRIU)."""
import json, os, re, sqlite3, sys, time
json.loads("[1]"); re.compile("a+b"); sqlite3.connect(":memory:").execute("select 1").fetchone()
sys.stdout.write("ready\n"); sys.stdout.flush()
if sys.argv[1] == "-":
    code = os.read(0, 4096).decode()
else:
    while not os.path.exists(sys.argv[1]):
        time.sleep(5e-5)
    code = open(sys.argv[1]).read()
exec(code, {"json": json, "re": re, "sqlite3": sqlite3})
sys.stdout.flush(); os._exit(0)
