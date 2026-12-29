import os
import signal

from conftest import eventually

SELECT = """
import os, psycopg, pytest, time
def q(url, sql):
    with psycopg.connect(url) as c:
        r = c.execute(sql)
        return r.fetchone()[0] if r.description else None
"""


def test_each_test_has_its_own_database(project):
    project.write("test_it.py", SELECT + """
@pytest.mark.parametrize("i", range(5))
def test_x(database_url, db_fork, i):
    assert os.environ["DATABASE_URL"] == database_url == db_fork.url
    assert os.environ["PGPORT"] == str(db_fork.port)
    q(database_url, "create role someone_%s" % db_fork.name)
    assert q(database_url, "select count(*) from t") == 100
    q(database_url, "delete from t; create table only_here()")
def test_without():
    assert "ask-for-the-database_url-fixture" in os.environ["DATABASE_URL"]
""")
    # Whatever the shell names must never be reached.
    project.pytest(DATABASE_URL="postgresql://production/db")
    assert project.seeds == 1 and not project.names()


def test_changed_inputs_make_a_new_seed(project):
    project.write("test_it.py", SELECT + "def test_x(database_url): assert q(database_url, 'select count(*) from t') == int(os.environ['N'])")
    project.pytest(N="100")
    project.pytest(N="100")
    assert project.seeds == 1
    project.write("schema.sql", "create table t as select 1 id")
    project.pytest(N="1")
    assert project.seeds == 2
    project.write("schema.sql", "create table t as select g id from generate_series(1, 100) g;")
    project.pytest(N="100")
    assert project.seeds == 2, "the first seed is still there"
    project.pytest("--reseed-db", N="100")
    assert project.seeds == 3


def test_nothing_happens_unless_asked(project):
    project.write("test_it.py", "def test_x(): pass")
    project.pytest(TESTKIT_PG_URL="postgresql://127.0.0.1:1/x", SNOWGLOB_URL="http://127.0.0.1:1")
    assert project.seeds == 0


def test_parallel_workers_seed_once(project):
    project.write("test_it.py", SELECT + """
@pytest.mark.parametrize("i", range(24))
def test_x(database_url, i):
    assert q(database_url, "select count(*) from t") == 100
    q(database_url, "delete from t")
""")
    out = project.pytest("-n", "4")
    assert "24 passed" in out and project.seeds == 1 and not project.names()


WORKER = SELECT + """
@pytest.mark.parametrize("i", range(12))
def test_x(database_url, worker_database, i):
    import app
    assert app.URL == database_url == os.environ["DATABASE_URL"]
    assert q(database_url, "select count(*) from t") == 100
    with open("urls.log", "a") as f: f.write(database_url + "\\n")
"""


def test_worker_scope_is_there_before_the_application_is_imported(project):
    project.settings(scope="worker")
    project.write("app.py", "import os; URL = os.environ['DATABASE_URL']")
    project.write("conftest.py", "import app, pytest\n@pytest.fixture\ndef worker_database(worker_db_fork, db_fork): assert worker_db_fork is db_fork")
    project.write("test_it.py", WORKER)
    project.pytest(PYTHONPATH=".")
    urls = (project.dir / "urls.log").read_text().split()
    assert len(urls) == 12 and len(set(urls)) == 1
    project.pytest("-n", "3", PYTHONPATH=".")
    assert len(set((project.dir / "urls.log").read_text().split())) == 4
    assert project.seeds == 1 and not project.names()
    project.pytest("--collect-only", PYTHONPATH=".", TESTKIT_PG_URL="postgresql://127.0.0.1:1/x", SNOWGLOB_URL="http://127.0.0.1:1")


def test_a_failing_seed_is_explained(project):
    project.write("schema.sql", "select 1;\nselect nope;")
    project.write("test_it.py", "def test_1(database_url): pass\ndef test_2(database_url): pass")
    out = project.pytest(status=1)
    assert "failed with exit code 3" in out and 'column "nope" does not exist' in out and "Traceback" not in out
    assert project.seeds == 1, "tried once, not for each test"
    assert not project.names()
    project.settings(scope="worker")
    out = project.pytest("-n", "2", status=4)
    assert out.count('column "nope" does not exist') == 1
    # The mistake is corrected; nothing of the failed attempt is reused.
    project.write("schema.sql", "select 1")
    project.pytest()


def test_crashed_worker(project):
    project.write("test_it.py", SELECT + """
@pytest.mark.parametrize("i", range(8))
def test_x(database_url, i):
    if i == 3: os._exit(1)
    assert q(database_url, "select count(*) from t") == 100
""")
    out = project.pytest("-n", "2", status=1)
    assert "crashed" in out and "7 passed" in out
    assert not project.names(), "the fork of the crashed worker is deleted at the end of the run"


SLEEP = SELECT + """
def test_x(database_url):
    c = psycopg.connect(database_url); c.execute("delete from t")
    open("ready." + os.environ.get("PYTEST_XDIST_WORKER", "main"), "w").close()
    time.sleep(60)
def test_y(database_url): test_x(database_url)
"""


def test_ctrl_c(project):
    project.write("test_it.py", SLEEP)
    for args, n in ((), 1), (("-n", "2"), 2):
        p = project.start("pytest", "-q", *args)
        eventually(lambda: len(list(project.dir.glob("ready.*"))) == n)
        os.killpg(p.pid, signal.SIGINT)
        out, _ = p.communicate(timeout=30)
        assert p.returncode == 2, out
        # Interrupted workers may be cut off; the controller waits for them and tidies up.
        assert not project.names(), out
        [f.unlink() for f in project.dir.glob("ready.*")]


def test_killed_run_is_cleaned_up_by_the_next_and_live_ones_are_spared(project):
    project.write("test_it.py", SLEEP)
    project.write("test_quick.py", "def test_x(database_url): pass")
    dead = project.start("pytest", "-q", "-n", "2", "test_it.py")
    eventually(lambda: len(list(project.dir.glob("ready.*"))) == 2)
    left = project.names()
    assert len(left) == 2
    os.killpg(dead.pid, signal.SIGKILL)
    dead.communicate()
    live = project.start("pytest", "-q", "test_it.py")
    eventually(lambda: (project.dir / "ready.main").exists())
    running = [n for n in project.names() if n not in left]
    assert len(running) == 1
    project.pytest("test_quick.py")
    assert eventually(lambda: project.pytest("test_quick.py") and project.names() == running)
    os.killpg(live.pid, signal.SIGKILL)
    live.communicate()
    eventually(lambda: project.pytest("test_quick.py") and not project.names())


def test_killed_while_seeding(project):
    project.settings(seed="echo seeded >> seeds.log && psql -Xqf schema.sql && touch half && sleep ${NAP:-0} && psql -Xqc 'create table whole()'")
    project.write("test_it.py", SELECT + "def test_x(database_url): q(database_url, 'select count(*) from whole')")
    p = project.start("pytest", "-q", NAP="60")
    eventually((project.dir / "half").exists)
    os.killpg(p.pid, signal.SIGKILL)
    p.communicate()
    assert len(project.names("tkb_")) == 1
    project.pytest()
    assert project.seeds == 2 and not project.names()


def test_keep_db(project):
    project.write("test_it.py", SELECT + """
def test_good(database_url): pass
def test_bad(database_url):
    q(database_url, "create table evidence()"); assert 0
""")
    out = project.pytest("--keep-db", status=1)
    url = next(line for line in out.splitlines() if line.startswith("postgresql://"))
    assert "database, kept" in out and len(project.names()) == 1
    assert project.run("psql", "-Atc", "select count(*) from evidence", url) == "0\n"
    project.pytest(status=1)
    assert len(project.names()) == 1, "kept by later runs"


def test_seed_deleted_during_a_run(project):
    project.write("test_it.py", """
import subprocess
def test_1(database_url): subprocess.run(["with-fork", "--clean"], check=True)
def test_2(database_url): pass
""")
    project.pytest()
    assert project.seeds == 2


def test_pyproject_url_format_and_subdirectory(project):
    (project.dir / "snowglob-testkit.json").unlink()
    project.write("pyproject.toml", f"""
[tool.snowglob-testkit]
seed = "psql -Xqf schema.sql"
inputs = ["schema.sql"]
project = "{project.dir.name}{project.kind}"
env = ["APP_DB", "OTHER"]
url = "postgresql+psycopg://{{user}}:{{password}}@{{host}}:{{port}}/{{database}}?application_name=x"
""")
    project.write("sub/test_it.py", """
import os
def test_x(database_url):
    assert database_url.startswith("postgresql+psycopg://") and database_url.endswith("?application_name=x")
    assert os.environ["APP_DB"] == os.environ["OTHER"] == database_url and "DATABASE_URL" not in os.environ
""")
    project.pytest("sub")
