"""What a seccomp filter answers, as a formula: the translation that the proof rests on. kernel.py compares it with the host kernel."""
import z3

W = 32
bv = lambda v: z3.BitVecVal(v, W)
# struct seccomp_data: number, architecture, instruction pointer, six arguments.
NR, ARCH, IP = z3.BitVec("nr", 32), z3.BitVec("arch", 32), z3.BitVec("ip", 64)
ARGS = [z3.BitVec(f"a{i}", 64) for i in range(6)]
LOW, HIGH = lambda x: z3.Extract(31, 0, x), lambda x: z3.Extract(63, 32, x)
DATA = [NR, ARCH] + [h(x) for x in [IP, *ARGS] for h in (LOW, HIGH)]


def answer(prog):
    """The 32 bits that `prog`, a list of (code, jt, jf, k), returns. Jumps only go forward, so each instruction is looked at once:
    under which condition it is reached, and what is in A, X and the scratch words then."""
    n = len(prog)
    reached = [[] for _ in range(n)]
    reached[0] = [(z3.BoolVal(True), bv(0), bv(0), {})]
    out = []

    def go(at, state):
        assert at < n, "a jump behind the end"
        reached[at].append(state)

    for i, (code, jt, jf, k) in enumerate(prog):
        if not reached[i]:
            continue
        cond, a, x, mem = reached[i][0]
        for c, a2, x2, m2 in reached[i][1:]:
            same = lambda p, q: p if p.eq(q) else z3.If(c, q, p)
            # A scratch word that only one way has written is refused by the host if it is read; here it is an error, too.
            mem = {j: same(mem[j], m2[j]) for j in mem.keys() & m2.keys()}
            cond, a, x = z3.simplify(z3.Or(cond, c)), same(a, a2), same(x, x2)
        cls = code & 7
        if cls == 0x06:  # RET
            assert code in (0x06, 0x16), hex(code)
            out.append((cond, bv(k) if code == 0x06 else a))
            continue
        if cls == 0x05:  # JMP
            op, right = code & 0xF0, x if code & 8 else bv(k)
            if op == 0x00:
                go(i + 1 + k, (cond, a, x, mem))
                continue
            t = {0x10: a == right, 0x20: z3.UGT(a, right), 0x30: z3.UGE(a, right), 0x40: a & right != 0}[op]
            go(i + 1 + jt, (z3.And(cond, t), a, x, mem))
            go(i + 1 + jf, (z3.And(cond, z3.Not(t)), a, x, mem))
            continue
        if code == 0x20:  # LD W ABS
            assert k % 4 == 0 and k < 64
            a = DATA[k // 4]
        elif code == 0x00:
            a = bv(k)
        elif code == 0x01:
            x = bv(k)
        elif code == 0x60:
            a = mem[k]
        elif code == 0x61:
            x = mem[k]
        elif code == 0x02:
            mem = {**mem, k: a}
        elif code == 0x03:
            mem = {**mem, k: x}
        elif code == 0x07:
            x = a
        elif code == 0x87:
            a = x
        elif cls == 0x04 and code & 0xF0 in (0x00, 0x10, 0x40, 0x50, 0xA0):
            right = x if code & 8 else bv(k)
            a = {0x00: a + right, 0x10: a - right, 0x40: a | right, 0x50: a & right, 0xA0: a ^ right}[code & 0xF0]
        else:
            raise SystemExit(f"instruction {i}: {code:#x} is not translated")
        go(i + 1, (cond, a, x, mem))
    r = out[-1][1]
    for c, v in reversed(out[:-1]):
        r = z3.If(c, v, r)
    return r


ACTION = 0xFFFF0000


def together(answers):
    """Of several filters, the newest first as the host runs them: the least action, as a signed number, and of equal ones the newest."""
    r = answers[0]
    for a in answers[1:]:
        r = z3.If((a & ACTION) < (r & ACTION), a, r)
    return r
