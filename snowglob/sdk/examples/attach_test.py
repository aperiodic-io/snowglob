"""attach.py gives the terminal it runs in to a program in a machine. Needs a real server:
SNOWGLOB_URL and SNOWGLOB_API_KEY, and a template with sh and python3.

    python3 attach_test.py
"""
import fcntl
import os
import pty
import select
import signal
import struct
import sys
import termios
import time

ATTACH = os.path.join(os.path.dirname(os.path.abspath(__file__)), "attach.py")


def size(fd, rows, cols):
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))


def until(fd, seen, text, timeout=60):
    end = time.monotonic() + timeout
    while text not in seen:
        if time.monotonic() > end or not select.select([fd], [], [], end - time.monotonic())[0]:
            raise AssertionError(f"no {text!r} in {bytes(seen[-2000:])!r}")
        try:
            data = os.read(fd, 65536)
        except OSError:
            data = b""
        if not data:
            raise AssertionError(f"ended without {text!r}: {bytes(seen[-2000:])!r}")
        seen += data
    del seen[: seen.index(text) + len(text)]


def main():
    pid, fd = pty.fork()
    if pid == 0:
        size(0, 33, 101)
        os.execv(sys.executable, [sys.executable, ATTACH, "--", "sh"])
    seen = bytearray()

    def type_(line):
        os.write(fd, line.encode() + b"\r")

    # Quotes split the words, so that the echo of what is typed doesn't pass for the answer.
    type_("echo at''tached; tty; stty size")
    until(fd, seen, b"attached\r\n")
    until(fd, seen, b"/dev/pts/")
    until(fd, seen, b"33 101")

    size(fd, 40, 120)
    os.kill(pid, signal.SIGWINCH)
    time.sleep(0.5)
    type_("stty size")
    until(fd, seen, b"40 120")

    # Ctrl-C ends the program in the machine, not the client.
    type_("sleep 100; echo not-re''ached")
    time.sleep(0.5)
    os.write(fd, b"\x03")
    type_("echo al''ive")
    until(fd, seen, b"alive\r\n")

    type_("exit 7")
    end = time.monotonic() + 30
    while True:
        try:
            if select.select([fd], [], [], 1)[0] and not os.read(fd, 65536):
                break
        except OSError:
            break
        assert time.monotonic() < end, "the client did not end"
    status = os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1])
    assert status == 7, f"exit status {status}"
    print("ok")


main()
