"""The sessions of docs/lab/agent-workload.md, on Django. Nothing here calls a model; the commands are fixed.

A session is a function that gets `s` and calls:
  s.x(cls, command)          run it; cls: read edit git search list python test pip sql http
  s.start / s.stop(name)     a long-lived process
  s.checkpoint(name, needs), s.rewind(name), s.branch(names, f): f(copy, i) on copies, in parallel
"""
import random

RUN = "cd tests && python3 runtests.py --parallel 1 %s 2>&1 | tail -%d"
TEXT = "django/utils/text.py"


def test(labels, n=6):
    return RUN % (labels, n)


def py(code):
    return f"python3 - <<'EOF'\n{code}\nEOF"


SETUP = "import django\nfrom django.conf import settings\nsettings.configure()\ndjango.setup()\n"
BIG = "utils_tests forms_tests queries model_forms template_tests aggregation annotations"


def fix(s):
    """36 calls: find a bug in slugify, fix it, add a test, run more and more tests."""
    s.x("list", "ls")
    s.x("git", "git log --format=%s | head -5")
    s.x("search", "grep -rn 'def slugify' django | sort | head")
    s.x("read", f"sed -n '475,502p' {TEXT}")
    s.x("test", test("utils_tests.test_text", 40))
    s.x("search", "grep -n 'slugify' -A 32 tests/utils_tests/test_text.py | head -60")
    s.x("git", "git show --format=%s -- " + TEXT)
    s.x("python", py(SETUP + "from django.utils.text import slugify\nfor v in ['__a b__', '-x-', ' Hello, World ', '_ -m _-']: print(repr(slugify(v)))"))
    s.x("read", f"sed -n '1,60p' {TEXT}")
    s.x("search", "grep -rln 'slugify' django tests | sort")
    s.x("list", "ls django/utils tests/utils_tests | head -80")
    s.x("edit", f"sed -i '500s/strip(\"-\")/strip(\"_-\")/' {TEXT} && sed -n '500p' {TEXT}")
    s.x("test", test("utils_tests.test_text"))
    s.x("read", "sed -n '1,45p' django/template/defaultfilters.py")
    s.x("python", py(SETUP + "from django.utils.text import slugify\nprint([slugify(v) for v in ['__a b__', '-x-', '_ -m _-']], slugify('Ünï cödé', allow_unicode=True) == 'ünï-cödé')"))
    s.x("edit", f"sed -i '487s/.*/    underscores, or hyphens. Convert to lowercase. Also strip leading and/' {TEXT} && git diff --stat")
    s.x("search", "grep -n 'strip' " + TEXT)
    s.x("edit", "cat > tests/utils_tests/test_slugify_edges.py <<'EOF'\nfrom django.test import SimpleTestCase\nfrom django.utils.text import slugify\n\n\nclass SlugifyEdgeTests(SimpleTestCase):\n"
                "    def test_edges(self):\n        for value, output in [('__a__', 'a'), ('-_-', ''), ('a_b', 'a_b'), (' - x - ', 'x')]:\n"
                "            with self.subTest(value=value):\n                self.assertEqual(slugify(value), output)\nEOF\nwc -l tests/utils_tests/test_slugify_edges.py")
    s.x("test", test("utils_tests.test_slugify_edges"))
    s.x("read", "sed -n '1,40p' tests/utils_tests/test_slugify_edges.py")
    s.x("read", "sed -n '1,80p' tests/utils_tests/test_text.py")
    s.x("edit", "sed -i \"s/(' - x - ', 'x')/(' - x - ', 'x'), ('', '')/\" tests/utils_tests/test_slugify_edges.py && grep -c \"''\" tests/utils_tests/test_slugify_edges.py")
    s.x("python", "python3 -m py_compile tests/utils_tests/test_slugify_edges.py && echo compiled")
    s.x("list", "find django/utils -name '*.py' | sort | wc -l")
    s.x("edit", "mkdir -p notes && printf 'slugify strips dashes and underscores again.\\n' > notes/change.txt && cat notes/change.txt")
    s.x("read", "head -c 3000 docs/ref/utils.txt | tail -c 1200")
    s.x("search", "grep -rn 'slugify' docs | sort | head -12")
    s.x("edit", "sed -i '1s/^/Fixed: /' notes/change.txt && cat notes/change.txt")
    s.x("edit", f"sed -i '500s/strip(\"_-\")/strip(\"-_\")/' {TEXT} && git diff -- {TEXT}")
    s.x("test", test(BIG, 12))
    s.x("python", py("import ast, pathlib\nn = 0\nfor p in sorted(pathlib.Path('django').rglob('*.py')):\n    n += sum(isinstance(x, ast.FunctionDef) for x in ast.walk(ast.parse(p.read_text())))\nprint(n)"))
    s.x("edit", "rm -r notes && git status --short")
    s.x("git", "git add -A && git commit -qm 'Strip underscores in slugify again' && git log --format=%s | head -2")
    s.x("read", f"sed -n '483,500p' {TEXT}")
    s.x("test", test("utils_tests.test_text"))
    s.x("git", "git show --stat --format=%s | cat")


WAIT_PG = "until psql -Xqc '' 2>/dev/null; do sleep 0.02; done; echo up"
WAIT_WEB = "until wget -qO- http://127.0.0.1:8000/ready 2>/dev/null; do sleep 0.02; done"
POSTGRES = "exec su postgres -c 'exec postgres -D /var/lib/postgresql/data'"
WEB = "cd app && exec python3 manage.py runserver --noreload 127.0.0.1:8000"
get = lambda p: f"wget -qO- http://127.0.0.1:8000/{p}"


def app(s):
    """Postgres and a web server run; a migration, requests, tests on Postgres; a mistake in files, rows and processes."""
    s.start("postgres", POSTGRES)
    s.x("service", WAIT_PG)
    s.start("web", WEB)
    s.x("service", WAIT_WEB)
    s.x("list", "ls -R app | grep -v pyc")
    s.x("read", "cat app/shop/models.py app/shop/views.py")
    s.x("http", get("summary"))
    s.x("sql", "psql -XAtc 'select status, count(*) from shop_order group by 1 order by 1'")
    s.x("edit", "sed -i 's/    status = .*/&\\n    note = models.CharField(max_length=50, default=\"\")/' app/shop/models.py && git diff --stat")
    s.x("python", "cd app && python3 manage.py makemigrations shop -n note 2>&1 | grep -v '^$'")
    s.x("sql", "cd app && python3 manage.py migrate 2>&1 | tail -2")
    s.x("sql", "psql -XqAtc \"update shop_order set note = 'big' where cents > 100000\" -c \"select note, count(*) from shop_order group by 1 order by 1\"")
    s.stop("web")
    s.start("web", WEB)
    s.x("service", WAIT_WEB)
    s.x("http", get("top"))
    s.x("test", "cd app && python3 manage.py test 2>&1 | tail -4")
    for i in range(3):
        s.x("http", get("hit"))
    s.x("git", "git add -A && git commit -qm 'Note on orders' && git status --short")
    s.checkpoint("good", ["files", "rows", "processes"])
    s.x("mistake", "rm -rf app/shop/migrations app/shop/views.py && psql -Xqc 'delete from shop_order' && echo done")
    s.stop("web")
    s.x("mistake", "ls app/shop | grep -v pyc; psql -XAtc 'select count(*) from shop_order'; " + get("summary") + " 2>&1 | tail -1")
    s.rewind("good")
    s.x("service", WAIT_WEB)
    s.x("http", get("hit"), memory=True)  # 4 if the process and its memory came back, 1 if it was only started again
    s.x("git", "git status --short; ls app/shop | grep -v pyc")
    s.x("sql", "psql -XAtc 'select note, count(*), sum(cents) from shop_order group by 1 order by 1'")
    s.x("http", get("summary"))
    s.x("edit", "sed -i 's/\\[:5\\]/[:3]/' app/shop/views.py && git diff --stat")
    s.x("test", "cd app && python3 manage.py test 2>&1 | tail -4")
    s.stop("web")
    s.start("web", WEB)
    s.x("service", WAIT_WEB)
    s.x("http", get("top"))
    s.stop("web")
    s.stop("postgres")


def candidate(i):
    """An edit that differs per step, so that no state equals another."""
    chars = ['"-"', '"_"', '"-_"', '" "', '"-_ "'][i % 5]
    return (f"sed -i '500s/strip(.*/strip({chars})  # try {i}/' {TEXT} && mkdir -p tries && echo {i} > tries/{i} && ls tries | wc -l && sed -n '500p' {TEXT}")


def search(s, steps=30, wide=16):
    """Tree search: a checkpoint before each step, a rewind after almost every one, then many branches at once."""
    r = random.Random(3)
    s.x("test", test("utils_tests.test_text"))
    s.checkpoint("c0", ["files"])
    names, rewinds, last = ["c0"], round(steps * 28 / 30), "c0"
    for i in range(1, steps + 1):
        s.x("edit", candidate(i))
        s.x("test", test("utils_tests.test_text", 3))
        if i <= round(steps * 26 / 30):
            s.checkpoint(f"c{i}", ["files"])
            names.append(f"c{i}")
        if i <= rewinds:
            last = r.choice(names)
            s.rewind(last)
            s.x("list", f"ls tries 2>/dev/null | wc -l; sed -n '500p' {TEXT}")

    def attempt(b, i):
        b.x("edit", candidate(100 + i))
        b.x("test", test("utils_tests model_forms", 3))
    s.branch(wide, attempt)
    s.x("list", f"sed -n '500p' {TEXT}")


CELLS = [
    "import csv, collections, statistics\nrows = list(csv.DictReader(open('/data/sales.csv')))\nprint(len(rows), rows[0])",
    "for r in rows:\n    r['units'] = int(r['units']); r['cents'] = int(r['cents'])\nprint(sum(r['units'] * r['cents'] for r in rows))",
    "by = collections.defaultdict(int)\nfor r in rows:\n    by[r['region'], r['day'][:7]] += r['units'] * r['cents']\nprint(sorted(by.items())[:4], len(by))",
    "print(statistics.median(r['cents'] for r in rows), round(statistics.pstdev([r['cents'] for r in rows]), 6))",
    "top = collections.Counter()\nfor r in rows:\n    top[r['product']] += r['units']\nprint(top.most_common(5))",
    "print(frame.head())",
    "import numpy as np\nu = np.array([r['units'] for r in rows]); c = np.array([r['cents'] for r in rows])\nprint(u.shape, int((u * c).sum()))",
    "h, e = np.histogram(c, bins=20)\nprint(h.tolist(), [int(x) for x in e])",
    "A = np.stack([np.ones(len(u)), u], 1); k = np.linalg.lstsq(A, c.astype(float), rcond=None)[0]\nprint([round(float(x), 4) for x in k])",
    "m = np.zeros((12, 4), dtype=np.int64); R = {x: i for i, x in enumerate(['north', 'south', 'east', 'west'])}\nfor r in rows:\n    m[int(r['day'][5:7]) - 1, R[r['region']]] += r['units'] * r['cents']\nprint(m.sum(0).tolist())",
    "pts = [(i * 60, 400 - int(v) * 300 // int(m.sum(1).max())) for i, v in enumerate(m.sum(1))]\nsvg = '<svg><polyline points=\"' + ' '.join(f'{x},{y}' for x, y in pts) + '\"/></svg>'\nopen('/tmp/plot.svg', 'w').write(svg); print(len(svg), svg[:80])",
    "s = sorted(rows, key=lambda r: (r['product'], r['day'], -r['cents']))\nprint(s[0], s[-1], len({r['product'] for r in s}))",
]


def data(s):
    """A code interpreter: twelve cells in one Python that stays alive."""
    s.start("repl", "exec python3 /bench/real/repl.py")
    s.x("service", "until [ -p /tmp/repl.out ]; do sleep 0.02; done; echo up")
    for i, c in enumerate(CELLS):
        s.x("python", f"cat > /tmp/cell{i}.py <<'EOF'\n{c}\nEOF\necho /tmp/cell{i}.py > /tmp/repl.in; cat /tmp/repl.out")
    s.stop("repl")


FILES = ["django/db/models/query.py", "django/db/models/sql/compiler.py", "django/forms/forms.py", "django/template/base.py", "django/utils/html.py", "django/http/request.py",
         "django/core/validators.py", "django/contrib/admin/options.py", "django/urls/resolvers.py", "django/views/generic/edit.py"]
SMALL = ["utils_tests.test_text", "model_forms", "validation", "basic", "aggregation", "annotations", "utils_tests", "forms_tests"]
# The spec asked for single calls of up to 60 s that carry 85% of the time. With those (admin_views 31 s, auth_tests 47 s) the session took over
# 4 minutes natively and half an hour or more on the slowest backend. Here no call is longer than about 10 s, and these eight carry 45%.
HEAVY = {20: BIG, 45: "queries admin_changelist", 70: "forms_tests template_tests", 95: "queries admin_changelist", 115: BIG, 135: "queries admin_changelist", 155: "queries admin_changelist", 172: "forms_tests template_tests"}


def long(s):
    """176 calls in the mix of `fix`, one pip install from a local index, and heavy test runs."""
    r = random.Random(11)
    kinds = ["read"] * 7 + ["edit"] * 8 + ["git"] * 4 + ["search"] * 5 + ["list"] * 3 + ["python"] * 4 + ["test"] * 5
    for i in range(176):
        f, k = r.choice(FILES), r.choice(kinds)
        if i in HEAVY:
            s.x("test", test(HEAVY[i], 3))
        elif i == 60:
            s.x("pip", "pip install -q --root-user-action=ignore --break-system-packages --no-index --find-links /srv/index --target /tmp/lib sqlparse asgiref 2>&1 | grep -v notice; ls /tmp/lib | sort")
        elif k == "read":
            a = r.randrange(1, 300)
            s.x("read", f"sed -n '{a},{a + 80}p' {f}")
        elif k == "edit":
            s.x("edit", f"echo '# note {i}' >> {f} && tail -n 1 {f}" if r.random() < .6 else f"cat > notes{i}.py <<'EOF'\nVALUES = {[r.randrange(1000) for _ in range(20)]}\nEOF\nwc -c notes{i}.py")
        elif k == "git":
            s.x("git", r.choice(["git status --short", "git diff --stat | cat", f"git add -A && git commit -qm 'step {i}' --allow-empty && git log --format=%s | head -3", f"git log --format=%s -- {f} | head"]))
        elif k == "search":
            s.x("search", r.choice(["grep -rn 'def %s' django | sort | head -20" % r.choice(["get_queryset", "clean", "render", "save"]), "grep -rlE '%s' tests | sort | wc -l" % r.choice(["assertRaises", "F\\(", "TestCase"])]))
        elif k == "list":
            s.x("list", r.choice([f"ls {f.rsplit('/', 1)[0]}", "find django -name '*.py' | wc -l"]))
        elif k == "python":
            s.x("python", r.choice([py(SETUP + f"from django.utils.html import escape\nprint(escape('<{i}>'))"), f"python3 -c 'import ast; print(len(ast.dump(ast.parse(open(\"{f}\").read()))) > 1000)'"]))
        else:
            s.x("test", test(r.choice(SMALL), 3))


WEIGHTS = {"fix": .40, "long": .20, "data": .15, "app": .15, "search": .10}
QUICK = {"fix": fix, "app": app, "search": lambda s: search(s, 5, 4)}
FULL = {"fix": fix, "long": long, "data": data, "app": app, "search": search}
