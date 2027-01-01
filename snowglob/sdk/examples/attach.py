"""Run a program in a machine with your terminal attached to it: a shell, an editor, an agent's screen.

    python3 attach.py                               # a shell in a machine that is thrown away
    python3 attach.py -s dev                        # in the machine `dev`, which stays
    python3 attach.py -s dev --allow npm -- claude  # a program, with a network the server permits

The API has no terminal, so this starts a small relay in the machine, on a port that the server publishes,
and connects to it. The machine's image needs python3. Only the client that knows a token made for this
run is served, but the connection is not encrypted: use it on the server's own host or on a network you trust.
"""
import argparse
import fcntl
import os
import secrets
import shlex
import signal
import socket
import struct
import sys
import termios
import threading
import tty

from snowglob import Snowglob

# Runs in the machine. Both directions carry frames of one byte of kind, four of length, and the payload:
# `d` terminal data, `w` the window's size (to the relay), `x` the exit status (from it).
RELAY = r'''
import fcntl, hmac, os, pty, select, signal, socket, struct, sys, termios

def frame(kind, data):
    return kind + struct.pack(">I", len(data)) + data

port, command = int(sys.argv[1]), sys.argv[2:]
token = os.environ.pop("ATTACH_TOKEN").encode()
server = socket.create_server(("0.0.0.0", port))
server.settimeout(60)
while True:
    conn = server.accept()[0]
    conn.settimeout(10)
    got = b""
    try:
        while len(got) < len(token):
            more = conn.recv(len(token) - len(got))
            if not more:
                break
            got += more
    except OSError:
        pass
    if hmac.compare_digest(got, token):
        break
    conn.close()
server.close()
conn.settimeout(None)

buf = b""
def frames(data):
    global buf
    buf += data
    while len(buf) >= 5 and len(buf) >= 5 + (n := struct.unpack(">I", buf[1:5])[0]):
        yield buf[:1], buf[5:5 + n]
        buf = buf[5 + n:]

# The first frame is the window's size, so that the program starts with it.
first = []
while not first:
    data = conn.recv(65536)
    if not data:
        sys.exit(1)
    first = list(frames(data))

pid, fd = pty.fork()
if pid == 0:
    # A command that was started in the background under nohup ignores these, and would pass that on.
    for s in (signal.SIGINT, signal.SIGQUIT, signal.SIGHUP):
        signal.signal(s, signal.SIG_DFL)
    fcntl.ioctl(0, termios.TIOCSWINSZ, first[0][1])
    try:
        os.execvp(command[0], command)
    except OSError as e:
        print(f"{command[0]}: {e.strerror}", file=sys.stderr)
        os._exit(127)

def handle(found):
    for kind, data in found:
        if kind == b"w":
            fcntl.ioctl(fd, termios.TIOCSWINSZ, data)
        else:
            while data:
                data = data[os.write(fd, data):]

handle(first[1:])
try:
    while True:
        ready = select.select([conn, fd], [], [], 1)[0]
        if conn in ready:
            data = conn.recv(65536)
            if not data:
                raise ConnectionError  # the client left
            handle(frames(data))
        if fd in ready:
            try:
                data = os.read(fd, 65536)
            except OSError:
                break
            if not data:
                break
            conn.sendall(frame(b"d", data))
        elif not ready and os.waitpid(pid, os.WNOHANG)[0]:
            # The program ended, and what it left behind keeps the terminal open.
            conn.sendall(frame(b"x", b"\0"))
            sys.exit(0)
    code = os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1])
    conn.sendall(frame(b"x", bytes([code % 256 if code >= 0 else 128 - code])))
except OSError:
    try:
        os.killpg(pid, signal.SIGHUP)
    except OSError:
        pass
'''


def frame(kind, data):
    return kind + struct.pack(">I", len(data)) + data


def window(fd):
    try:
        return fcntl.ioctl(fd, termios.TIOCGWINSZ, bytes(8))
    except OSError:
        return struct.pack("HHHH", 24, 80, 0, 0)


def relay(sock):
    """Terminal to socket and back, until the program in the machine ends. Returns its exit status."""
    lock = threading.Lock()

    def send(kind, data):
        with lock:
            sock.sendall(frame(kind, data))

    def keys():
        try:
            while data := os.read(0, 65536):
                send(b"d", data)
        except OSError:
            pass

    stdin = sys.stdin.fileno()
    saved = termios.tcgetattr(stdin) if os.isatty(stdin) else None
    send(b"w", window(1))
    try:
        if saved:
            tty.setraw(stdin, termios.TCSADRAIN)  # keeps what was typed already
        # A thread of its own: sending the size from the signal handler could otherwise cut a frame in two.
        signal.signal(signal.SIGWINCH, lambda *_: threading.Thread(target=send, args=(b"w", window(1))).start())
        threading.Thread(target=keys, daemon=True).start()
        with sock.makefile("rb") as incoming:
            while len(head := incoming.read(5)) == 5:
                data = incoming.read(struct.unpack(">I", head[1:])[0])
                if head[:1] == b"x":
                    return data[0]
                while data:
                    data = data[os.write(1, data):]
        print("\r\nattach: the connection to the machine ended", end="\r\n", file=sys.stderr)
        return 255
    finally:
        if saved:
            termios.tcsetattr(stdin, termios.TCSADRAIN, saved)


def main():
    p = argparse.ArgumentParser(description="Run a program in a machine with this terminal attached.")
    p.add_argument("-s", "--session", help="the machine's name; it is made if there is none, and stays")
    p.add_argument("--allow", action="append", default=[], metavar="HOST|PRESET", help="a host or preset the new machine may reach")
    p.add_argument("--secret", action="append", default=[], metavar="NAME", help="a secret of the server's rules for the new machine")
    p.add_argument("command", nargs="*", default=["sh"], help="after --; default: sh")
    args = p.parse_args()

    network = None
    if args.allow or args.secret:
        allow = [{"host": a} if "." in a else {"preset": a} for a in args.allow]
        network = {"allow": allow, **({"secrets": args.secret} if args.secret else {})}

    with Snowglob() as snowglob, snowglob.machine(args.session, network=network) as m:
        port = 20000 + secrets.randbelow(20000)
        token = secrets.token_hex(16)
        m.write(".attach.py", RELAY)
        term = os.environ.get("TERM", "xterm-256color")
        command = " ".join(shlex.quote(c) for c in args.command)
        # In the background, so that the machine takes other commands while the terminal is attached.
        m.exec(f"TERM={shlex.quote(term)} ATTACH_TOKEN={token} nohup python3 /work/.attach.py {port} {command} "
               f"> /tmp/attach-{port}.log 2>&1 &", check=True)
        try:
            address = m.wait_for_service(port, timeout=30).address
        except Exception:
            print(m.exec(f"cat /tmp/attach-{port}.log").output, file=sys.stderr)
            raise
        with socket.create_connection(address, timeout=10) as sock:
            sock.settimeout(None)
            sock.sendall(token.encode())
            return relay(sock)


if __name__ == "__main__":
    sys.exit(main())
