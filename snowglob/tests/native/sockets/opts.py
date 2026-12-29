#!/usr/bin/env python3
"""opts.py LINUX SNOWGLOB: the answers of opts.c to every option, Linux's and snowglob's, compared. Prints each kind of difference once, with the options that have it.
Options that neither has are left out; numbers that are different by nature (a cookie) too."""
import re, sys
def load(f):
    d = {}
    for l in open(f):
        k, v = l.rstrip("\n").split(": ", 1)
        if k.split()[1:] == ["1", "57"]: v = re.sub(r"8:[0-9a-f]{16}", "8:cookie", v)
        # Refused to set and to read, whatever the number: not there.
        if re.match(r"E(92|95) 0=E(92|95) 1=E(92|95) ", v): continue
        d[k] = v.split()
    return d
def main():
    a, b = load(sys.argv[1]), load(sys.argv[2]); g = {}
    for k in dict.fromkeys(list(a) + list(b)):
        if a.get(k) == b.get(k): continue
        d = "  ".join(f"{x} / {y}" for x, y in zip(a[k], b[k]) if x != y) if k in a and k in b else "not in snowglob" if k in a else "only in snowglob"
        g.setdefault(d, []).append(k)
    for d, ks in g.items():
        by = {}
        for k in ks: s, l, n = k.split(); by.setdefault(f"{s} {l}", []).append(n)
        print("; ".join(f"{h}: {' '.join(v)}" for h, v in by.items()), "=>", d)
if __name__ == "__main__": main()
