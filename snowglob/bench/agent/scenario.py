"""One scripted agent session. No model is called: the script is what a model would have typed.

Every backend runs the same commands and must give the same output; `expected.json` holds the outputs of the native run.
"""
import re

PYTEST = "python3 -m pytest -q 2>&1 | tail -12"
CANDIDATE = '''cat > shop/pricing.py <<'EOF'
TIERS = [(100_000, 15), (50_000, 10), (10_000, 5)]


def discount_percent(total):
    %s


def price(total):
    return %s
EOF
'''
RIGHT = "return next((p for limit, p in TIERS if total >= limit), 0)"
# (name, class, command)
BEFORE = [
    ("look", "files", "ls -R shop tests tools && git status --short && git log --format=%s | head -3"),
    ("grep", "files", "grep -n 'def ' shop/*.py tests/*.py tools/*.py"),
    ("read", "files", "cat shop/pricing.py tests/test_pricing.py"),
    ("test, fails", "tests", PYTEST),
    ("sql group", "sql", "psql -XAtc 'select status, count(*), sum(cents) from orders group by 1 order by 1'"),
    ("sql join", "sql", "psql -XAtc 'select c.name, sum(o.cents) from orders o join customers c on c.id = o.customer group by 1 order by 2 desc, 1 limit 5'"),
    ("python -c", "python", "python3 -c 'print(6 * 7)'"),
    ("python report", "python", "python3 tools/report.py"),
    ("edit, sed", "files", "sed -i 's/^\"\"\"Prices.*/\"\"\"All prices are integers, in cents.\"\"\"/' shop/pricing.py && git diff --stat"),
    ("edit, write", "files", "cat > shop/tax.py <<'EOF'\nRATE = 19\n\n\ndef tax(cents):\n    return cents * RATE // 100\nEOF\nwc -l shop/tax.py"),
    ("sql migration", "sql", "psql -XqAt -v ON_ERROR_STOP=1 -c 'begin; alter table orders add column net int; update orders set net = cents - cents / 10; "
                             "alter table orders alter net set not null; commit' -c 'select sum(net) from orders'"),
    ("git commit", "git", "git add -A && git commit -qm wip && git log --format=%s"),
    ("log search", "files", "grep ' 500 ' data/access.log | awk '{ c[$2]++ } END { for (h in c) print c[h], h }' | sort -rn | head -3"),
]
MISTAKE = [
    ("mistake", "files", "rm -rf shop tests && psql -Xqc 'drop table orders cascade' && echo cleaned up"),
    ("notice it", "files", "ls shop; psql -XAtc 'select count(*) from orders'"),
]
VERIFY = ("verify rewind", "files", "ls shop && git status --short && psql -XAtc 'select count(*), sum(net) from orders'")
# Three ideas, tried at the same time. The last one is right and is kept.
BRANCHES = [[
    ("branch: edit", "files", CANDIDATE % (body, price) + "md5sum shop/pricing.py"),
    ("branch: sql", "sql", f"psql -XqAt -c 'update orders set net = cents - cents / {div}' -c 'select sum(net) from orders'"),
    ("branch: test", "tests", PYTEST),
] for body, price, div in [
    ("return max(p for limit, p in TIERS if total >= limit)", "total - total * discount_percent(total) // 100", 20),
    (RIGHT, "round(total * (100 - discount_percent(total)) / 100) - 1", 15),
    (RIGHT, "total - total * discount_percent(total) // 100", 12)]]
AFTER = [
    ("verify branch", "files", "ls shop && md5sum shop/pricing.py && psql -XAtc 'select count(*), sum(net) from orders'"),
    ("test, passes", "tests", PYTEST),
    ("cpu: python", "cpu", "python3 tools/cpu.py 1000000"),
    ("cpu: sort, gzip", "cpu", "sort -k3 data/access.log | gzip -6 | wc -c"),
    ("git commit", "git", "git add -A && git commit -qm 'fix tiers' && git show --stat --format=%s | cat"),
]


def normal(out):
    """Drop what may differ between two correct runs: elapsed times, memory addresses, and the directory in front of a
    test's file (branches made by hand live in /branches/N, with byte code compiled in /work)."""
    out = out.replace("/work/tests/", "tests/")
    return re.sub(r"0x[0-9a-f]+", "0x", re.sub(r"in \d+\.\d+s", "in _s", out)).strip()
