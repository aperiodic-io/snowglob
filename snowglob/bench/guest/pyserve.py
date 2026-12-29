"""Fork from a warm Python parent: one connection = one forked child that runs the code it is sent."""
import json, os, re, signal, socket, sqlite3, sys
sqlite3.connect(":memory:").execute("select 1").fetchone()
signal.signal(signal.SIGCHLD, signal.SIG_IGN)
s = socket.socket(socket.AF_UNIX); s.bind(sys.argv[1]); s.listen(1024)
sys.stdout.write("ready\n"); sys.stdout.flush()
while True:
    c, _ = s.accept()
    if os.fork() == 0:
        s.close(); code = c.recv(65536).decode()
        os.dup2(c.fileno(), 1); c.close()
        exec(code, {"json": json, "re": re, "sqlite3": sqlite3}); sys.stdout.flush(); os._exit(0)
    c.close()
