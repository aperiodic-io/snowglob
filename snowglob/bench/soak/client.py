"""What the workers of soak.py share: the HTTP client, the ledger of machines, and a machine whose state is known."""
import collections, hashlib, http.client, json, socket, struct, threading, time


class Wrong(Exception):
    """An answer that differs from the known one."""


class Gone(Exception):
    """The connection broke, or nobody listens."""


class Refused(Exception):
    """The server said no: status and text."""

    def __init__(self, status, text):
        super().__init__(f"{status} {text}")
        self.status, self.text = status, text


class Ledger:
    """Which machines should exist. `may` holds those whose creation or deletion has not been answered."""

    def __init__(self):
        self.m, self.here, self.may = threading.Lock(), set(), set()

    def ask(self, *names):
        with self.m:
            self.may.update(names)

    def made(self, *names):
        with self.m:
            self.here.update(names)
            self.may.difference_update(names)

    def gone(self, *names):
        with self.m:
            self.here.difference_update(names)
            self.may.difference_update(names)

    def both(self):
        with self.m:
            return set(self.here), set(self.may)


class Client:
    """Counts what it does in `stats`; one connection for each thread."""

    def __init__(self, port, key, ledger, stats):
        self.port, self.key, self.ledger, self.stats, self.tls = port, key, ledger, stats, threading.local()

    def head(self):
        return {"Authorization": "Bearer " + self.key}

    def call(self, method, path, body=None, raw=None, timeout=180):
        """(status, answer), without an opinion about the status."""
        c = getattr(self.tls, "c", None)
        fresh = c is None or c.sock is None or time.monotonic() - self.tls.used > 60
        if fresh:
            if c:
                c.close()
            c = self.tls.c = http.client.HTTPConnection("127.0.0.1", self.port)
        c.timeout = timeout
        try:
            if c.sock:
                c.sock.settimeout(timeout)
            c.request(method, path, raw if raw is not None else json.dumps(body or {}), self.head())
            r = c.getresponse()
            data = r.read()
        except TimeoutError:
            c.close()
            raise Wrong(f"{method} {path}: no answer after {timeout} s")
        except (OSError, http.client.HTTPException) as e:
            c.close()
            raise Gone(f"{method} {path}: {e!r}")
        self.tls.used = time.monotonic()
        self.stats["requests"] += 1
        if (r.getheader("Content-Type") or "").startswith("application/json"):
            data = json.loads(data)
        return r.status, data

    def ok(self, method, path, body=None, raw=None, timeout=180):
        s, j = self.call(method, path, body, raw, timeout)
        if s >= 400:
            raise Refused(s, j.get("error", "") if isinstance(j, dict) else repr(j[:200]))
        return j

    def create(self, name, template="default"):
        self.ledger.ask(name)
        j = self.ok("POST", "/v1/sessions", {"session_id": name, "template": template})
        if j["created"] is not True:
            raise Wrong(f"{name} existed before it was made")
        self.ledger.made(name)
        self.stats["made"] += 1

    def fork(self, parent, name, count):
        names = [f"{name}-{i}" for i in range(1, count + 1)]
        self.ledger.ask(*names)
        j = self.ok("POST", f"/v1/sessions/{parent}/fork", {"session_id": name, "count": count})
        got = [s["session_id"] for s in j["sessions"]]
        if got != names:
            raise Wrong(f"copies {got}, wanted {names}")
        self.ledger.made(*names)
        self.stats["copies"] += count
        return j["sessions"]

    def delete(self, name):
        """Whatever its state: afterwards it is not there. The server may be away in between."""
        self.ledger.ask(name)
        for _ in range(60):
            try:
                s, j = self.call("DELETE", f"/v1/sessions/{name}")
            except Gone:
                time.sleep(1)
                continue
            if s in (200, 404):
                self.ledger.gone(name)
                self.stats["deleted"] += 1
                return s
            time.sleep(0.5)
        raise Wrong(f"DELETE {name}: {s} {j}")


class Box:
    """A machine and what we know about it: `n` is the number of the last command that was answered, `hist` those before."""

    def __init__(self, c, name, make=None, cwd="/work", template="default", tolerant=False):
        self.c, self.name, self.p, self.cwd, self.n, self.hist, self.tolerant = c, name, f"/v1/sessions/{name}", cwd, 0, [], tolerant
        self.other, self.unknown = 0, False  # where an unanswered request would lead; a copy whose number we have not asked for
        if make is None:
            c.create(name, template)

    def ex(self, cmd, want=None, code=0, timeout_ms=60_000, count=True):
        """Run and check: `want` is the output without the last newline, or a function that says whether it is right."""
        n = self.n + 1
        self.other = n if count else self.n
        if count:
            cmd = f"cd {self.cwd}; {cmd}\n__r=$?; echo {n} > /tmp/.n; (exit $__r)"
        j = self.c.ok("POST", self.p + "/exec", {"command": cmd, "timeout_ms": timeout_ms}, timeout=timeout_ms / 1000 + 120)
        r = j["result"]
        out = r["output"].rstrip()
        self.hist.append(self.n)
        if count:
            self.n = n
        if j["ok"] is not True or r["exit_code"] != code:
            if self.tolerant and r["exit_code"] != 0:
                raise Refused(0, f"in the guest: {r['exit_code']} {out[-200:]!r}")
            raise Wrong(f"{self.name}: {cmd[:300]!r}: code {r['exit_code']}, wanted {code}, {j.get('error')} {out[-600:]!r}")
        if want is not None and not (want(out) if callable(want) else out == want):
            raise Wrong(f"{self.name}: {cmd[:300]!r}: {out[-600:]!r}, wanted {want if isinstance(want, str) else 'another answer'!r}")
        self.c.stats["commands"] += 1
        return out

    def learn(self):
        """A copy goes on counting where its parent was."""
        self.n, self.hist, self.unknown = int(self.ex("cat /tmp/.n", count=False)), [], False

    def rpc(self, code, want):
        r = self.c.ok("POST", self.p + "/rpc", {"code": code})["result"]
        self.hist.append(self.n)
        if r["exit_code"] != 0 or r["output"].rstrip("\n") != want:
            raise Wrong(f"{self.name}: rpc {code[:200]!r}: {r['exit_code']} {r['output'][-400:]!r}, wanted {want!r}")
        self.c.stats["commands"] += 1

    def put(self, path, data):
        """Files of any size; the API takes 1 MiB at once."""
        parts = range(0, max(len(data), 1), 1 << 20)
        for i, at in enumerate(parts):
            self.c.ok("PUT", f"{self.p}/files?path=/work/{path}.{i:03}", raw=data[at : at + (1 << 20)])
            self.hist.append(self.n)
        self.ex(f"cat /work/{path}.[0-9]* > /work/{path} && rm /work/{path}.[0-9]* && sha256sum < /work/{path}", hashlib.sha256(data).hexdigest() + "  -")

    def get(self, path, want):
        got = self.c.ok("GET", f"{self.p}/files?path=/work/{path}")
        if got != want:
            raise Wrong(f"{self.name}: file {path}: {len(got)} bytes differ from the {len(want)} written")

    def undo(self):
        self.other = self.hist[-1]
        u = self.c.ok("POST", self.p + "/undo")["undo"]
        if u["reverted"] is not True:
            raise Wrong(f"{self.name}: nothing to undo, {self.hist}")
        self.n = self.hist.pop()

    def branch(self, name):
        self.c.ok("POST", self.p + "/branch", {"name": name})
        return self.n

    def checkout(self, name, n):
        self.other = n
        self.c.ok("POST", self.p + "/checkout", {"name": name})
        self.n = n

    def ports(self):
        return {s["port"]: s["tap_port"] for s in self.c.ok("GET", self.p + "/services")["services"]}

    def after_crash(self):
        """What was answered must be there. The command that was not answered may be, too."""
        out = self.c.ok("POST", self.p + "/exec", {"command": "cat /tmp/.n 2>/dev/null || echo 0"})["result"]["output"].strip()
        if not self.unknown and out not in (str(self.n), str(self.other)):
            raise Wrong(f"{self.name}: at command {out} after the crash, {self.n} was answered, {self.other} perhaps begun")
        self.c.stats["checked after a crash"] += 1

    def delete(self):
        return self.c.delete(self.name)


def http_get(port, path, timeout=60):
    """One request to a service of a machine."""
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=timeout)
    try:
        c.request("GET", path)
        r = c.getresponse()
        return r.status, r.read().decode().strip()
    except TimeoutError:
        raise Wrong(f"service {port}{path}: no answer after {timeout} s")
    except (OSError, http.client.HTTPException) as e:
        raise Gone(f"service {port}{path}: {e!r}")
    finally:
        c.close()


class Pg:
    """As much of Postgres' protocol as a simple query needs, for a server that trusts us."""

    def __init__(self, port):
        try:
            self.k = socket.create_connection(("127.0.0.1", port), timeout=60)
            self.f = self.k.makefile("rb")
            p = struct.pack("!I", 196608) + b"user\0postgres\0\0"
            self.k.sendall(struct.pack("!I", len(p) + 4) + p)
            self.until_ready()
        except (OSError, struct.error) as e:
            raise Gone(f"postgres {port}: {e!r}")

    def until_ready(self):
        rows, err = [], None
        while True:
            t, n = struct.unpack("!cI", self.f.read(5))
            m = self.f.read(n - 4)
            if t == b"D":
                at, row = 2, []
                for _ in range(struct.unpack("!H", m[:2])[0]):
                    l = struct.unpack("!i", m[at : at + 4])[0]
                    row.append(None if l < 0 else m[at + 4 : at + 4 + l].decode())
                    at += 4 + max(l, 0)
                rows.append("|".join("" if v is None else v for v in row))
            elif t == b"E":
                err = m.replace(b"\0", b" ").decode()
            elif t == b"Z":
                return f"error {err}" if err else "\n".join(rows)

    def q(self, sql, want=None):
        try:
            b = sql.encode() + b"\0"
            self.k.sendall(b"Q" + struct.pack("!I", len(b) + 4) + b)
            r = self.until_ready()
        except (OSError, struct.error) as e:
            raise Gone(f"postgres: {e!r}")
        if want is not None and r != want:
            raise Wrong(f"postgres: {sql!r}: {r!r}, wanted {want!r}")
        return r

    def close(self):
        self.f.close()
        self.k.close()


def stats():
    return collections.Counter()
