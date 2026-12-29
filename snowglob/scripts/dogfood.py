#!/usr/bin/env python3
"""snowglob's own build and tests, run in a snowglob machine: the CI job `dogfood`.

    dogfood.py run    URL KEY COMMAND [--session NAME] [--timeout S]   one command, its output streamed; exits with its code
    dogfood.py fork   URL KEY SESSION COUNT                             COUNT copies of the same moment: SESSION-1 ...
    dogfood.py shards URL KEY SESSION SHARDS...                         SHARDS[i] runs in SESSION-(i+1), all at once

While shards run, the server's own view is taken every 2 s from the console (`serve --console`) and the host's free memory from
/proc/meminfo, one line `dogfood: stats ...` each: whoever waits for a copy to begin can then say why (memory line, the disk, CPU).

The key comes from the environment as SNOWGLOB_API_KEY when KEY is `-`. Each command's wall time and the server's own figures
(summon, exec) are printed as one line `dogfood: ...`, for the report. Standard library only: it runs on a bare runner.
"""
import json
import os
import sys
import threading
import time
import urllib.error
import urllib.request


def call(url, key, method, path, body=None, timeout=60):
    data = None if body is None else json.dumps(body).encode()
    req = urllib.request.Request(url + path, data=data, method=method)
    req.add_header("Authorization", "Bearer " + key)
    if data is not None:
        req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status, json.loads(r.read() or b"{}")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"{}")


def stats(url, key, stop, out, every=2.0):
    """The console's stats and the host's available memory, every EVERY s until STOP is set."""
    req = urllib.request.Request(url + "/api/console/login", data=json.dumps({"token": key}).encode(), method="POST")
    req.add_header("Content-Type", "application/json")
    try:
        with urllib.request.urlopen(req, timeout=10) as r:
            cookie = r.headers.get("Set-Cookie", "").split(";")[0]
    except (urllib.error.URLError, OSError) as e:
        out.write(f"dogfood: stats: no console ({e}); `serve --console` gives them\n")
        return
    t0 = time.monotonic()
    while not stop.wait(every):
        req = urllib.request.Request(url + "/api/console/stats")
        req.add_header("Cookie", cookie)
        try:
            with urllib.request.urlopen(req, timeout=10) as r:
                j = json.loads(r.read())
        except (urllib.error.URLError, OSError, ValueError) as e:
            out.write(f"dogfood: stats: {e}\n")
            continue
        try:
            with open("/proc/meminfo") as f:
                avail = next(int(l.split()[1]) for l in f if l.startswith("MemAvailable:")) >> 10
        except (OSError, StopIteration, ValueError):
            avail = "?"
        p, left = j.get("pause") or {}, j.get("memory_left_kib")
        out.write(
            f"dogfood: stats {time.monotonic() - t0:.0f} s: running {j.get('machines_running')}, in line {p.get('in_line')}, "
            f"to the disk {p.get('sent')} ({(p.get('sent_kib') or 0) >> 10} MiB), back {p.get('back')}, ended {p.get('ended')}, "
            f"left {'-' if left is None else left >> 10} MiB, frames {(j.get('live_frames_kib') or 0) >> 10} MiB, host available {avail} MiB\n"
        )
        out.flush()


def run(url, key, session, command, timeout_s, prefix="", out=sys.stdout):
    """One command in SESSION, its output streamed as it comes. Returns (exit code or None, wall seconds, result)."""
    body = json.dumps({"command": command, "timeout_ms": int(timeout_s * 1000)}).encode()
    req = urllib.request.Request(f"{url}/v1/sessions/{session}/exec/stream", data=body, method="POST")
    req.add_header("Authorization", "Bearer " + key)
    req.add_header("Content-Type", "application/json")
    t0 = time.monotonic()
    result, err = None, None
    try:
        with urllib.request.urlopen(req, timeout=timeout_s + 120) as r:
            part = ""
            for line in r:
                if not line.strip():
                    continue  # kept alive
                ev = json.loads(line)
                if ev.get("type") in ("stdout", "stderr"):
                    part += ev.get("data", "")
                    *whole, part = part.split("\n")
                    for w in whole:
                        out.write(prefix + w + "\n")
                    out.flush()
                elif ev.get("type") == "exit":
                    result = ev.get("result") or {}
                    err = ev.get("error")
                    if not ev.get("ok", False) and err is None:
                        err = json.dumps(ev)
            if part:
                out.write(prefix + part + "\n")
    except urllib.error.HTTPError as e:
        err = f"HTTP {e.code}: {e.read()[:2000]!r}"
    wall = time.monotonic() - t0
    if err:
        out.write(f"{prefix}dogfood: error from the server: {err}\n")
    code = None if result is None else result.get("exit_code")
    us = lambda k: (result or {}).get(k, 0) / 1e6
    out.write(f"{prefix}dogfood: exit {code}, wall {wall:.1f} s, summon {us('summon_us'):.3f} s, exec {us('exec_us'):.1f} s\n")
    out.flush()
    return code, wall, result


def main(argv):
    if len(argv) < 4:
        sys.exit(__doc__)
    what, url, key = argv[1], argv[2].rstrip("/"), argv[3]
    if key == "-":
        key = os.environ["SNOWGLOB_API_KEY"]
    rest = argv[4:]
    if what == "run":
        session, timeout = "dogfood", 3000.0
        if "--session" in rest:
            i = rest.index("--session")
            session = rest[i + 1]
            del rest[i : i + 2]
        if "--timeout" in rest:
            i = rest.index("--timeout")
            timeout = float(rest[i + 1])
            del rest[i : i + 2]
        st, j = call(url, key, "GET", f"/v1/sessions/{session}")
        if st == 404:
            st, j = call(url, key, "POST", "/v1/sessions", {"session_id": session}, timeout=600)
            if st >= 300:
                sys.exit(f"dogfood: the session was not made: {st} {j}")
        code, _, _ = run(url, key, session, " ".join(rest), timeout)
        sys.exit(1 if code is None else min(code, 255))
    if what == "fork":
        session, count = rest[0], int(rest[1])
        t0 = time.monotonic()
        st, j = call(url, key, "POST", f"/v1/sessions/{session}/fork", {"session_id": session, "count": count}, timeout=600)
        print(f"dogfood: fork of {session} into {count}: {st}, {time.monotonic() - t0:.2f} s")
        if st >= 300:
            sys.exit(f"dogfood: the fork failed: {j}")
        return
    if what == "shards":
        session, shards = rest[0], rest[1:]
        codes = [None] * len(shards)

        class Lines:
            # Whole lines from several threads, not mixed within a line.
            lock = threading.Lock()

            def write(self, s):
                with self.lock:
                    sys.stdout.write(s)

            def flush(self):
                with self.lock:
                    sys.stdout.flush()

        def one(i):
            codes[i], _, _ = run(url, key, f"{session}-{i + 1}", shards[i], 3000.0, prefix=f"[{i + 1}] ", out=Lines())

        stop = threading.Event()
        watch = threading.Thread(target=stats, args=(url, key, stop, Lines()), daemon=True)
        watch.start()
        t0 = time.monotonic()
        ts = [threading.Thread(target=one, args=(i,)) for i in range(len(shards))]
        for t in ts:
            t.start()
        for t in ts:
            t.join()
        stop.set()
        watch.join(15)
        print(f"dogfood: {len(shards)} shards, wall {time.monotonic() - t0:.1f} s, exits {codes}")
        sys.exit(0 if all(c == 0 for c in codes) else 1)
    sys.exit(__doc__)


if __name__ == "__main__":
    main(sys.argv)
