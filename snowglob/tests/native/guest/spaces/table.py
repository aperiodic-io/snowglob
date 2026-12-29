# table.py LINUX HERE: the output of `socks table` on both. Prints what we refuse and Linux takes; fails if it is ever the other way round.
import sys, collections
def load(p):
    d = {}
    for l in open(p):
        w = l.split()
        if len(w) == 7: d[tuple(w[:4])] = tuple(map(int, w[4:]))
    return d
a, b = load(sys.argv[1]), load(sys.argv[2]); bad = 0; no = collections.defaultdict(set); n = 0
SIZES = {('1', '7'), ('1', '8'), ('1', '32'), ('1', '33')}  # sizes of buffers are Linux's own arithmetic
OWN = {('6', '10'), ('6', '2'), ('1', '18'), ('6', '9'), ('6', '13')}  # clamped to its buffers, rounded to its timers, the host's default; 57 is the socket's own number
for k, x in a.items():
    if k not in b: print('missing', k); bad += 1; continue
    y = b[k]; n += 1
    if y[0] == 0 and x[0] != 0: print('YES where Linux says no', k, x, y); bad += 1
    elif y[0] == 0 and y[2] == -92: no[k[0], k[1], 'get'].add(int(k[2]))
    elif y[0] == 0 and x != y and k[1:3] not in SIZES | OWN | {('1', '57')} and k[1:3] != ('6', '11'): print('another value', k, x, y); bad += 1
    elif y[0] != 0 and x[0] == 0: no[k[0], k[1], 'get' if k[3] == 'get' else 'set'].add(int(k[2]))
    elif y[0] != x[0] and y[0] not in (-92, -95): print('another error', k, x, y); bad += 1
for k in sorted(no): print('refused here:', *k, sorted(no[k]))
print(n, 'compared,', bad, 'wrong'); sys.exit(bad > 0)
