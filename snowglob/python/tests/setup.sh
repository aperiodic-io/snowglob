# Before every program: a small project with a failing test, and scripts that shadow modules.
mkdir -p /work/bill; cd /work/bill
cat > bill.py <<'EOF'
"""Split a bill between people. Amounts are in cents."""


def split(total: int, people: int) -> list[int]:
    """Shares for each person."""
    if people < 1:
        raise ValueError("nobody to pay")
    share = round(total / people)
    return [share] * people


def receipt(total: int, names: list[str]) -> str:
    shares = split(total, len(names))
    return "\n".join(f"{n}: {s / 100:.2f}" for n, s in zip(names, shares))
EOF
cat > test_bill.py <<'EOF'
import pytest

from bill import receipt, split


def test_even():
    assert split(900, 3) == [300, 300, 300]


def test_nothing_is_lost():
    assert sum(split(1000, 3)) == 1000


def test_receipt():
    assert receipt(500, ["Ann", "Bo"]) == "Ann: 2.50\nBo: 2.50"


def test_nobody():
    with pytest.raises(ValueError):
        split(100, 0)
EOF
EMPTY= XY=1
mkdir -p /tmp/pp/pkg /tmp/pp/d; echo 'import sys; print(sys.argv, sys.path[0], __file__, __spec__, __loader__.__class__, __name__); import helper; 1/0' > /tmp/pp/s.py; echo > /tmp/pp/helper.py; echo 'X="local"' > /tmp/pp/json.py; echo 'MINE=1' > /tmp/pp/code.py; echo 'import json; print(json.X)' > /tmp/pp/uses_json.py; echo 'print("dir")' > /tmp/pp/d/__main__.py; echo > /tmp/pp/pkg/__init__.py; echo 'import sys; print(sys.argv[1:], __package__, __spec__.name, sys.path[0])' > /tmp/pp/pkg/mod.py; printf '#!/usr/bin/env python\nimport sys; print(sys.argv, __file__)' > /tmp/pp/exe; chmod +x /tmp/pp/exe
