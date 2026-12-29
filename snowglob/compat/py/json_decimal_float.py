"""json round trips, decimal contexts, float formatting and rounding, fractions, big integers"""
import json, math, struct, sys
from decimal import *
from fractions import Fraction
d = {"b": [1, 2.5, None, True, "h\u00e9\n\"q\""], "a": {"x": 1e100, "y": -0.0, "z": 1e-7}, "big": 2**70}
s = json.dumps(d, sort_keys=True)
print(s, json.loads(s) == d)
print(json.dumps(d, indent=1, ensure_ascii=False, separators=(",", ": ")))
for bad in ("[1,]", '{"a":1', "nan", '"\n"', ""):
    try: json.loads(bad)
    except json.JSONDecodeError as e: print(repr(bad), e)
print(json.dumps([math.inf, -math.inf, math.nan]), json.loads("NaN"))
for x in (0.1, 1/3, 1e16, 1e15, 123456789012345680.0, 5e-324, 1.7976931348623157e308, 2.5, 3.5, -0.0, 1e22, 1e23, 0.1 + 0.2, 100.0):
    print(repr(x), f"{x:.3f}"[:40], f"{x:g}", f"{x:.10e}", x.hex(), round(x, 1) if abs(x) < 1e15 else "")
print(f"{1234567.891:,.2f} {0.5:%} {255:#x} {255:08b} {3.14159:+.2f} {42:>6}|{42:<6}|{42:^6}| {1e6:_.0f}")
print(float("1e400"), float("-inf"), float("0x1p-2") if False else float.fromhex("0x1.8p-2"), math.fsum([0.1] * 10), sum([0.1] * 10))
print(math.sqrt(2), math.sin(1), math.exp(1), math.log(10), math.pow(2, 0.5), math.gamma(5.5), math.atan2(1, -1), math.fmod(-7, 3), -7 % 3.0, math.nextafter(1, 2), math.ulp(1.0))
print(struct.pack("<dfe", 1.1, 1.1, 1.1).hex(), struct.unpack("<f", b"\xcd\xcc\x8c\x3f"))
getcontext().prec = 50
print(Decimal(1) / 7, Decimal(2).sqrt(), Decimal("1.10") + Decimal("2.2"), Decimal(0.1), Decimal("NaN"), Decimal(1).exp(), sep="\n")
for r in (ROUND_HALF_EVEN, ROUND_HALF_UP, ROUND_DOWN, ROUND_CEILING, ROUND_FLOOR): print(r, [str(Decimal(v).quantize(Decimal("1"), r)) for v in ("0.5", "1.5", "2.5", "-0.5", "-1.1")])
try: Decimal(1) / 0
except DivisionByZero as e: print("DivisionByZero", e)
print(Fraction(3, 9) + Fraction("0.25"), Fraction(0.1), Fraction(math.pi).limit_denominator(1000))
print(3**200, (3**200) % 10**9, pow(7, 10**6, 998244353), int("9" * 40) // 7, math.factorial(30), math.isqrt(10**40), sys.float_info.dig)
