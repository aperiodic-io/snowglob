"""A small PostgreSQL protocol 3.0 client using only the standard library.

It exists so that the acceptance suite and the wake-path measurements control every byte and packet:
no driver sends extra queries, and each network round trip is visible in the code."""
import base64, hashlib, hmac, os, socket, struct


class PgError(Exception):
    def __init__(self, fields):
        self.fields = fields
        self.code = fields.get("C", "")
        super().__init__(f"{fields.get('S')} {self.code}: {fields.get('M')}")


class Disconnected(Exception):
    pass


class Result:
    def __init__(self):
        self.columns, self.rows, self.tag, self.copy = [], [], None, []


def msg(kind, body=b""):
    return kind + struct.pack("!I", len(body) + 4) + body


def cstr(s):
    return (s if isinstance(s, bytes) else str(s).encode()) + b"\0"


class Conn:
    def __init__(self, host="127.0.0.1", port=5432, user="postgres", password=None, database=None, timeout=30, **params):
        self.addr, self.notices, self.notifies, self.params = (host, port), [], [], {}
        self.password, self.user, self.buf, self.auth = password, user, bytearray(), "trust"
        self.sock = socket.create_connection((host, port), timeout) if not host.startswith("/") else self._unix(host, port, timeout)
        if self.sock.family != socket.AF_UNIX:
            self.sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        body = struct.pack("!I", 196608)
        for k, v in dict(user=user, database=database or user, **params).items():
            body += cstr(k) + cstr(v)
        self.sock.sendall(struct.pack("!I", len(body) + 5) + body + b"\0")
        self._authenticate()
        while True:
            k, b = self.recv()
            if k == b"K":
                self.pid, self.key = struct.unpack("!II", b)
            elif k == b"Z":
                self.status = b.decode()
                return

    def _unix(self, host, port, timeout):
        s = socket.socket(socket.AF_UNIX)
        s.settimeout(timeout)
        s.connect(f"{host}/.s.PGSQL.{port}")
        return s

    # --- framing
    def _fill(self, n):
        while len(self.buf) < n:
            d = self.sock.recv(1 << 18)
            if not d:
                raise Disconnected("server closed the connection")
            self.buf += d

    def recv_raw(self):
        self._fill(5)
        n = struct.unpack_from("!I", self.buf, 1)[0] + 1
        self._fill(n)
        k, b = bytes(self.buf[:1]), bytes(self.buf[5:n])
        del self.buf[:n]
        return k, b

    def recv(self):
        """Next message; collects asynchronous ones and raises on errors."""
        while True:
            k, b = self.recv_raw()
            if k == b"E":
                raise PgError(self._fields(b))
            if k == b"N":
                self.notices.append(self._fields(b))
            elif k == b"S":
                name, val = b.split(b"\0")[:2]
                self.params[name.decode()] = val.decode()
            elif k == b"A":
                chan, payload = b[4:].split(b"\0")[:2]
                self.notifies.append((struct.unpack("!I", b[:4])[0], chan.decode(), payload.decode()))
                if self._want_notify:
                    return k, b
            else:
                return k, b
    _want_notify = False

    @staticmethod
    def _fields(b):
        return {f[:1].decode(): f[1:].decode(errors="replace") for f in b.split(b"\0") if f}

    def send(self, *msgs):
        self.sock.sendall(b"".join(msgs))

    # --- authentication
    def _authenticate(self):
        while True:
            k, b = self.recv()
            if k != b"R":
                raise PgError({"M": f"unexpected message {k} during authentication"})
            code = struct.unpack_from("!I", b)[0]
            if code == 0:
                return
            pw = (self.password or "").encode()
            if code == 3:
                self.auth = "password"
                self.send(msg(b"p", cstr(pw)))
            elif code == 5:
                self.auth = "md5"
                inner = hashlib.md5(pw + self.user.encode()).hexdigest().encode()
                self.send(msg(b"p", cstr(b"md5" + hashlib.md5(inner + b[4:8]).hexdigest().encode())))
            elif code == 10:
                self.auth = "scram-sha-256"
                self._scram(pw)
            else:
                raise PgError({"M": f"authentication method {code} not supported by this client"})

    def _scram(self, pw):
        nonce = base64.b64encode(os.urandom(18)).decode()
        first = f"n=,r={nonce}"
        data = ("n,," + first).encode()
        self.send(msg(b"p", cstr("SCRAM-SHA-256") + struct.pack("!I", len(data)) + data))
        server_first = self.recv()[1][4:].decode()
        f = dict(p.split("=", 1) for p in server_first.split(","))
        assert f["r"].startswith(nonce), "server nonce does not extend ours"
        self.iterations = int(f["i"])
        salted = hashlib.pbkdf2_hmac("sha256", pw, base64.b64decode(f["s"]), self.iterations)
        h = lambda key, m: hmac.new(key, m, "sha256").digest()
        client_key = h(salted, b"Client Key")
        final = f"c=biws,r={f['r']}"
        auth = f"{first},{server_first},{final}".encode()
        sig = h(hashlib.sha256(client_key).digest(), auth)
        proof = base64.b64encode(bytes(a ^ b for a, b in zip(client_key, sig))).decode()
        self.send(msg(b"p", f"{final},p={proof}".encode()))
        want = base64.b64encode(h(h(salted, b"Server Key"), auth)).decode()
        assert self.recv()[1][4:].decode() == "v=" + want, "server signature is wrong"

    # --- queries
    def collect(self, copy_in=None):
        """Read to ReadyForQuery; returns the list of results, raising the first error after it."""
        out, cur, err = [], Result(), None
        while True:
            try:
                k, b = self.recv()
            except PgError as e:
                err = err or e
                if e.fields.get("S") in ("FATAL", "PANIC"):
                    raise
                continue
            if k == b"T":
                n, p = struct.unpack_from("!H", b)[0], 2
                for _ in range(n):
                    e = b.index(b"\0", p)
                    cur.columns.append((b[p:e].decode(), struct.unpack_from("!I", b, e + 7)[0]))
                    p = e + 19
            elif k == b"D":
                row, p = [], 2
                for _ in range(struct.unpack_from("!H", b)[0]):
                    n = struct.unpack_from("!i", b, p)[0]
                    p += 4
                    row.append(None if n < 0 else b[p:p + n])
                    p += max(n, 0)
                cur.rows.append(row)
            elif k == b"G":
                for chunk in copy_in or []:
                    self.send(msg(b"d", chunk))
                self.send(msg(b"c"))
            elif k == b"d":
                cur.copy.append(b)
            elif k in (b"C", b"I", b"s"):
                cur.tag = b[:-1].decode() if k == b"C" else ""
                out.append(cur)
                cur = Result()
            elif k == b"Z":
                self.status = b.decode()
                if err:
                    raise err
                return out

    def query(self, sql, copy_in=None):
        """Simple protocol; returns the last result."""
        self.send(msg(b"Q", cstr(sql)))
        out = self.collect(copy_in)
        return out[-1] if out else Result()

    def value(self, sql):
        v = self.query(sql).rows[0][0]
        return None if v is None else v.decode()

    @staticmethod
    def parse(sql, name="", types=()):
        return msg(b"P", cstr(name) + cstr(sql) + struct.pack(f"!H{len(types)}I", len(types), *types))

    @staticmethod
    def bind(args=(), name="", portal="", binary_args=False, binary_result=False):
        body = cstr(portal) + cstr(name) + struct.pack("!HHH", 1, int(binary_args), len(args))
        for a in args:
            if a is None:
                body += struct.pack("!i", -1)
            else:
                a = a if isinstance(a, bytes) else str(a).encode()
                body += struct.pack("!i", len(a)) + a
        return msg(b"B", body + struct.pack("!HH", 1, int(binary_result)))

    @staticmethod
    def describe(what=b"P", name=""):
        return msg(b"D", what + cstr(name))

    @staticmethod
    def execute(portal="", limit=0):
        return msg(b"E", cstr(portal) + struct.pack("!I", limit))
    SYNC = msg(b"S")

    def extended(self, sql, args=(), **kw):
        self.send(self.parse(sql), self.bind(args, **kw), self.describe(), self.execute(), self.SYNC)
        return self.collect()[-1]

    def wait_notify(self, timeout):
        """Block until a NOTIFY arrives, without sending anything."""
        if not self.notifies:
            old = self.sock.gettimeout()
            self.sock.settimeout(timeout)
            self._want_notify = True
            try:
                self.recv()
            finally:
                self._want_notify = False
                self.sock.settimeout(old)
        return self.notifies.pop(0)

    def cancel(self):
        with socket.create_connection(self.addr, 10) as s:
            s.sendall(struct.pack("!IIII", 16, 80877102, self.pid, self.key))
            s.recv(1)

    def close(self):
        try:
            self.send(msg(b"X"))
        except OSError:
            pass
        self.sock.close()

    def __enter__(self): return self
    def __exit__(self, *a): self.close()
