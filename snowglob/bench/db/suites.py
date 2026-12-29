#!/usr/bin/env python3
"""suites.py [django,sqlalchemy,migrations]: real test suites and real migrations, on native Postgres 17 and on forks of one snowglob machine.

Sources come from PyPI (pinned below): Django's and SQLAlchemy's own tests against PostgreSQL, unmodified, and the 44 migrations of
procrastinate, a job queue. The suites run in four processes with fixed shares of the tests, each on its own server address
(snowglob: one fork each; native: one cluster, one database name each, as the suites do themselves). Writes results/suites.json."""
import hashlib, json, os, pathlib, re, subprocess, sys, tarfile, time, urllib.request
import lab

SRC = lab.WORK / "src"
FILES = "https://files.pythonhosted.org/packages/"
SDISTS = {
    "django": ("24/ee/343918ea09635e6971a2ade48e3d5faf44a2fc26d5b2afc83aa818b66ecd/django-6.1.4.tar.gz", "15426d60693e8d1cdeb73cbbb776a2222a6953cf9e16de32e303bd9581e3cbef"),
    "sqlalchemy": ("a2/bb/5779a9a9a8557567a51728bcc402c14adbc5fff9d5fdfef4e47224a1d214/sqlalchemy-2.1.10.tar.gz", "fea5643722303be9cd9a9bb18924fb451046522d3a83d9b1dea118411575b182"),
    "procrastinate": ("df/c5/7b4a498fbfcca14218dbcfea8fce2890c56066d66fbe7e4c05543645a43e/procrastinate-3.12.0.tar.gz", "7dc95c31fb5fa9e6d2d5d6dd9f94b54d069d7f788f6ac14f70d95348fd0ca2dc"),
}
VENV = lab.WORK / "venv/bin"


def source(name):
    url, sha = SDISTS[name]
    d = SRC / name
    if not d.exists():
        b = urllib.request.urlopen(FILES + url).read()
        assert hashlib.sha256(b).hexdigest() == sha, name
        SRC.mkdir(exist_ok=True)
        (SRC / f"{name}.tgz").write_bytes(b)
        with tarfile.open(SRC / f"{name}.tgz") as t:
            t.extractall(d, filter="data")
    return next(d.iterdir())


def par(cmds):
    """Run commands at once; returns seconds, CPU seconds of the whole machine, and outputs."""
    ticks = lambda: sum(int(x) for i, x in enumerate(open("/proc/stat").readline().split()[1:9]) if i in (0, 1, 2, 5, 6)) / os.sysconf("SC_CLK_TCK")
    c0, t0 = ticks(), time.time()
    ps = [subprocess.Popen([str(x) for x in c], cwd=d, env={**os.environ, **e}, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True) for c, d, e in cmds]
    outs = []
    import threading
    ts = [threading.Thread(target=lambda p=p: outs.append(p.communicate()[0])) for p in ps]
    [t.start() for t in ts]; [t.join() for t in ts]
    return round(time.time() - t0, 2), round(ticks() - c0, 1), outs


DJANGO = ["queries aggregation lookup basic defer", "expressions postgres_tests model_fields constraints update", "schema migrations transactions select_for_update bulk_create",
          "annotations db_functions prefetch_related introspection indexes get_or_create"]
SA = ["test/dialect/postgresql/test_types.py", "test/dialect/postgresql/test_reflection.py", "test/dialect/postgresql/test_query.py test/dialect/postgresql/test_on_conflict.py test/dialect/postgresql/test_dialect.py",
      "test/engine/test_reflection.py test/engine/test_transaction.py test/sql/test_query.py"]


def django(ports, tag):
    root = source("django")
    s = lab.WORK / "settings"
    s.mkdir(exist_ok=True)
    (s / "dbbench_settings.py").write_text(
        "import os\nd = dict(ENGINE='django.db.backends.postgresql', HOST='127.0.0.1', PORT=os.environ['P'], USER='postgres')\n"
        "DATABASES = {'default': {**d, 'NAME': 'dj' + os.environ['K']}, 'other': {**d, 'NAME': 'djo' + os.environ['K']}}\n"
        "SECRET_KEY = 'x'\nPASSWORD_HASHERS = ['django.contrib.auth.hashers.MD5PasswordHasher']\nUSE_TZ = False\nDEFAULT_AUTO_FIELD = 'django.db.models.AutoField'\n")
    t, cpu, outs = par([([VENV / "python", "runtests.py", "--settings=dbbench_settings", "--parallel=1", "-v0", "--noinput", *g.split()], root / "tests",
                         {"P": str(p), "K": f"{tag}{i}", "PYTHONPATH": f"{s}:{root}"}) for i, (g, p) in enumerate(zip(DJANGO, ports))])
    ran = sum(int(m) for o in outs for m in re.findall(r"^Ran (\d+) tests", o, re.M))
    bad = sorted({l for o in outs for l in re.findall(r"^(?:FAIL|ERROR): .*", o, re.M)})
    (lab.WORK / f"django-{tag}.log").write_text("\n=====\n".join(outs))
    return {"wall_s": t, "cpu_s": cpu, "tests": ran, "failures": bad[:20], "failure_count": len(bad)}


def sqlalchemy(ports, tag):
    root = source("sqlalchemy")
    t, cpu, outs = par([([VENV / "python", "-m", "pytest", "-q", "-p", "no:cacheprovider", "--dburi", f"postgresql+psycopg://postgres@127.0.0.1:{p}/sa{i}", *g.split()], root,
                         {"PYTHONPATH": str(root / "lib")}) for i, (g, p) in enumerate(zip(SA, ports))])
    (lab.WORK / f"sqlalchemy-{tag}.log").write_text("\n=====\n".join(outs))
    n = lambda w: sum(int(m) for o in outs for m in re.findall(rf"(\d+) {w}", o.strip().splitlines()[-1] if o.strip() else ""))
    bad = sorted({l for o in outs for l in re.findall(r"^(?:FAILED|ERROR) \S+", o, re.M)})
    return {"wall_s": t, "cpu_s": cpu, "tests": n("passed"), "failure_count": n("failed") + n("error"), "failures": bad[:20]}


def migrations_script():
    """Every test takes the whole chain of 44 migrations, one file per round trip, then uses the queue."""
    d = source("procrastinate") / "procrastinate/sql/migrations"
    out = lab.WORK / "procrastinate.sql"
    s = [p.read_text().strip() for p in sorted(d.glob("*.sql"))]
    out.write_text(";;\n".join([*(x.rstrip(";") for x in s),
        "INSERT INTO procrastinate_jobs(queue_name, task_name, lock, args) SELECT 'q' || i % 3, 'task', 'l' || i, jsonb_build_object('n', i) FROM generate_series(1, 200) i",
        "--check\nSELECT count(*), min(status::text) FROM procrastinate_jobs",
        "--check\nSELECT count(*) FROM pg_proc WHERE proname LIKE 'procrastinate%'"]) + ";;\n")
    return out, len(s)


def main():
    pick = sys.argv[1].split(",") if len(sys.argv) > 1 else ["migrations", "django", "sqlalchemy"]
    lab.mounts()
    path = lab.HERE / "results/suites.json"
    res = json.loads(path.read_text()) if path.exists() else {}
    res["host"] = lab.machine()
    def rec(suite, who, r):
        res.setdefault(suite, {}).setdefault(who, []).append(r)
        path.write_text(json.dumps(res, indent=1) + "\n")
        print(suite, who, json.dumps(r)[:700], flush=True)
    for s in pick:
        res.pop(s, None)
    suites = {"django": django, "sqlalchemy": sqlalchemy}
    n = lab.Cluster("ram", 5506).seed("10")
    try:
        for s in pick:
            for rep in range(2):
                if s == "migrations":
                    f, k = migrations_script()
                    rec(s, "template-file-ram", {"files": k, **lab.drive("template", f, n=50, first=rep * 100, port=5506, strategy="FILE_COPY")})
                    continue
                for i in range(4):
                    if s == "sqlalchemy" and not rep:
                        prepare_sa(5506, i)
                rec(s, "native", suites[s]([5506] * 4, f"n{rep}"))
    finally:
        n.remove()
    for label, b in (("snowglob", None), ("snowglob-netfix", os.environ.get("SNOWGLOB_NETFIX_BIN"))):
        if label != "snowglob" and not b:
            continue
        m = lab.Snowglob(port=18790, bin=b, memory=1500).seed("10")
        try:
            if "sqlalchemy" in pick:
                for i in range(4):
                    prepare_sa(m.port("seed"), i)
            for s in pick:
                for rep in range(2):
                    if s == "migrations":
                        rec(s, label, {"files": k, **lab.drive("snowglob", migrations_script()[0], n=50, first=rep * 100, snowglob=m.addr, key=m.key, parent="seed")})
                        continue
                    names = [f"{s}{rep}{i}" for i in range(4)]
                    for x in names:
                        m.call("POST", "/v1/sessions/seed/fork", {"session_id": x})
                    rec(s, label, suites[s]([m.port(x) for x in names], f"{label}{rep}"))
                    for x in names:
                        m.call("DELETE", f"/v1/sessions/{x}")
        finally:
            m.remove()


def prepare_sa(port, i):
    """What SQLAlchemy's README.unittests asks for."""
    lab.psql(port, "postgres", f"CREATE DATABASE sa{i}")
    lab.psql(port, f"sa{i}", "CREATE SCHEMA test_schema; CREATE SCHEMA test_schema_2; CREATE EXTENSION hstore; CREATE EXTENSION citext")


main()
