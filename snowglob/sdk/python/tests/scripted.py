"""A server that follows a script, to provoke what a healthy server never does."""
import json
import socket
import threading
import time


def reply(status=200, body=None, headers=(), chunks=None):
    out = [f"HTTP/1.1 {status} X"]
    out += [f"{k}: {v}" for k, v in headers]
    if chunks is not None:
        out.append("Transfer-Encoding: chunked")
        data = b"".join(b"%x\r\n%s\r\n" % (len(c), c) for c in chunks) + b"0\r\n\r\n"
    else:
        data = body if isinstance(body, bytes) else json.dumps(body if body is not None else {"ok": True}).encode()
        out.append(f"Content-Length: {len(data)}")
    return "\r\n".join(out).encode() + b"\r\n\r\n" + data


def created(id="m"):
    return reply(body={"ok": True, "session_id": id, "cwd": "/work", "template": "default", "created": True})


def result(output="", code=0, **more):
    return {"ok": True, "cwd": "/work", "result": {"exit_code": code, "output": output}, **more}


class Request:
    def __init__(self, method, path, headers, body, conn):
        self.method, self.path, self.headers, self.body, self.conn = method, path, headers, body, conn

    @property
    def json(self):
        return json.loads(self.body)

    def __repr__(self):
        return f"{self.method} {self.path}"


class Scripted:
    """Each step answers one request: bytes to send, None to hang up, a number to stay silent for that
    many seconds, or a list of these. After the last step every request gets `{"ok": true}`.
    Interrupts are recorded and answered apart from the script."""

    def __init__(self, *steps):
        self.steps, self.requests, self.interrupts = list(steps), [], 0
        self.lock, self.conns, self.open = threading.Lock(), 0, []
        self.stop = threading.Event()
        self.s = socket.create_server(("127.0.0.1", 0))
        self.url = "http://127.0.0.1:%d" % self.s.getsockname()[1]
        threading.Thread(target=self._accept, daemon=True).start()

    def _accept(self):
        while True:
            try:
                c, _ = self.s.accept()
            except OSError:
                return
            self.conns += 1
            self.open.append(c)
            threading.Thread(target=self._serve, args=(c, self.conns), daemon=True).start()

    def _serve(self, c, n):
        f = c.makefile("rb")
        try:
            while True:
                line = f.readline()
                if not line:
                    return
                method, path, _ = line.decode().split()
                headers = {}
                while True:
                    h = f.readline().decode().strip()
                    if not h:
                        break
                    k, _, v = h.partition(":")
                    headers[k.lower()] = v.strip()
                body = f.read(int(headers.get("content-length", 0)))
                with self.lock:
                    if path.endswith("/interrupt"):
                        self.interrupts += 1
                        step = reply(body={"ok": True, "interrupted": True})
                    else:
                        self.requests.append(Request(method, path, headers, body, n))
                        step = self.steps.pop(0) if self.steps else reply()
                for part in step if isinstance(step, list) else [step]:
                    if part is None:
                        return
                    if isinstance(part, (int, float)):
                        self.stop.wait(part)
                    else:
                        c.sendall(part)
        except OSError:
            pass
        finally:
            f.close()
            try:
                c.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            c.close()

    def settled(self, check, within=2.0):
        """Wait for something the client does in the background or just before returning."""
        end = time.monotonic() + within
        while not check() and time.monotonic() < end:
            time.sleep(0.005)
        return check()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.stop.set()
        self.s.close()
        for c in self.open:
            try:
                c.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
