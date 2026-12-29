"""Enough of a Postgres client for a template without network access. For real work copy a wheel of
psycopg or pg8000 into the template and install it with `pip install --no-index`.
"""
import os
import socket
import struct


def query(sql, database=None):
    """Rows of the last statement in `sql`, as lists of str or None."""
    user = os.environ.get("PGUSER", "postgres")
    s = socket.socket(socket.AF_UNIX)
    s.connect(os.environ.get("PGHOST", "/run/postgresql") + "/.s.PGSQL.5432")
    with s, s.makefile("rb") as f:
        body = b"\0\3\0\0" + b"".join(x.encode() + b"\0" for x in ("user", user, "database", database or os.environ.get("PGDATABASE", user))) + b"\0"
        s.sendall(struct.pack("!I", len(body) + 4) + body)
        rows, error, asked = [], None, False
        while True:
            kind, n = struct.unpack("!cI", f.read(5))
            body = f.read(n - 4)
            if kind == b"T":
                rows = []
            elif kind == b"D":
                row, at = [], 2
                while at < len(body):
                    (n,) = struct.unpack_from("!i", body, at)
                    at += 4
                    row.append(None if n < 0 else body[at : at + n].decode())
                    at += max(n, 0)
                rows.append(row)
            elif kind == b"R" and body[:4] != b"\0\0\0\0":
                raise RuntimeError("the server wants a password")
            elif kind == b"E":
                error = next(x[1:].decode() for x in body.split(b"\0") if x[:1] == b"M")
                if not asked:
                    raise RuntimeError(error)
            elif kind == b"Z":
                if asked:
                    s.sendall(b"X\0\0\0\4")
                    if error:
                        raise RuntimeError(error)
                    return rows
                asked = True
                q = sql.encode() + b"\0"
                s.sendall(b"Q" + struct.pack("!I", len(q) + 4) + q)
