import os
import signal
import sys

import pytest
from conftest import eventually

from snowglob_testkit import load


def test_runs_a_command_with_a_database(project):
    out = project.run("with-fork", "--", "psql", "-Atc", "select count(*) from t; delete from t")
    assert out == "100\nDELETE 100\n"
    assert "goes after --" in project.run("with-fork", "psql", "-Atc", "select 1", status=2)
    out = project.run("with-fork", "--env", "A", "--env", "B", "--url", "x://{host}:{port}/{database}", "--", "sh", "-c", "echo $A $B $DATABASE_URL")
    a, b = out.split()
    assert a == b and a.startswith("x://")
    assert project.seeds == 1 and not project.names()


def test_status(project):
    assert project.run("with-fork", "--", "sh", "-c", "exit 7", status=7) == ""
    project.run("with-fork", "--", "sh", "-c", "kill -9 $$", status=137)
    assert "cannot run nonsense: No such file" in project.run("with-fork", "--", "nonsense", status=127)
    assert "say what to run" in project.run("with-fork", status=2)
    project.write("schema.sql", "nonsense")
    assert "failed with exit code 3" in project.run("with-fork", "--", "true", status=125)
    assert not project.names()


@pytest.mark.parametrize("sig, how", [("INT", "group"), ("TERM", "one")])
def test_signals_let_the_command_finish(project, sig, how):
    project.write("cmd.py", f"""
import signal, sys, time, os, subprocess
def stop(*_):
    subprocess.run(["psql", "-c", "select 1 from t limit 1"], check=True, stdout=subprocess.DEVNULL)  # the database is still there
    print("tidy", flush=True); sys.exit(9)
signal.signal(signal.SIG{sig}, stop); open("ready", "w").close(); time.sleep(60)
""")
    p = project.start("with-fork", "--", sys.executable, "cmd.py")
    eventually((project.dir / "ready").exists)
    (os.killpg if how == "group" else os.kill)(p.pid, getattr(signal, f"SIG{sig}"))
    out, _ = p.communicate(timeout=20)
    assert (p.returncode, out) == (9, "tidy\n") and not project.names()


def test_interrupted_while_seeding(project):
    project.settings(seed="touch half; sleep 60")
    p = project.start("with-fork", "--", "true")
    eventually((project.dir / "half").exists)
    os.killpg(p.pid, signal.SIGTERM)
    out, _ = p.communicate(timeout=20)
    assert p.returncode == 143 and "Traceback" not in out, out
    project.settings()
    project.run("with-fork", "--", "true")
    assert not project.names()


def test_killed(project):
    p = project.start("with-fork", "--", "sh", "-c", "touch ready; exec sleep 60")
    eventually((project.dir / "ready").exists)
    os.killpg(p.pid, signal.SIGKILL)
    p.communicate()
    assert len(project.names()) == 1
    eventually(lambda: project.run("with-fork", "--", "true") == "" and not project.names())


def test_keep_and_clean(project):
    out = project.run("with-fork", "--keep", "--", "psql", "-qc", "create table mine()")
    url = out.split("kept ")[1].strip()
    assert project.run("psql", "-Atc", "select count(*) from mine", url) == "0\n"
    assert "2 databases deleted" in project.run("with-fork", "--clean")
    assert not project.names(f"tkk_|tks_{load(project.dir).project_id}_")


def test_many_at_once_seed_once(project):
    ps = [project.start("with-fork", "--", "psql", "-Atc", "select count(*) from t") for _ in range(6)]
    assert [p.communicate()[0] for p in ps] == ["100\n"] * 6
    assert project.seeds == 1 and not project.names()


@pytest.mark.parametrize("settings, message", [
    ({"inputs": []}, "'seed' is set but 'inputs' is not"),
    ({"inputs": ["migrations/**"]}, "no file matches 'migrations/**'"),
    ({"inputs": ["../x"]}, "lies outside the project"),
    ({"sede": "x"}, "unknown setting 'sede'"),
    ({"scope": "suite"}, "must be one of: test, worker"),
    ({"seed": 5}, "'seed' must be a string"),
    ({"url": "{db}"}, "'url' may only contain"),
])
def test_mistakes_in_settings(project, settings, message):
    project.settings(**settings)
    out = project.run("with-fork", "--", "true", status=125)
    assert message in out and "Traceback" not in out
    project.settings()


def test_mistakes_in_the_environment(project):
    def fails(**env: str) -> str:
        e = {k: v for k, v in project.env.items() if not k.startswith(("SNOWGLOB", "TESTKIT"))}
        project.env, saved = e, project.env
        try:
            out = project.run("with-fork", "--", "true", status=125, **env)
        finally:
            project.env = saved
        assert "Traceback" not in out, out
        return out

    assert "TESTKIT_PG_URL=" in fails() and "SNOWGLOB_API_KEY=" in fails()
    if project.kind == "template":
        assert "Cannot connect to the server" in fails(TESTKIT_PG_URL="postgresql://127.0.0.1:1/x")
        url = project.env["TESTKIT_PG_URL"]
        project.run("psql", "-qc", "drop role if exists weak; create role weak login", url)
        assert 'ALTER ROLE "weak" CREATEDB' in fails(TESTKIT_PG_URL=url.replace("postgres@", "weak@"))
        project.settings(backend="snowglob")
        assert "SNOWGLOB_URL is not set" in fails(TESTKIT_PG_URL=url)
        project.settings()
    else:
        assert "Cannot reach the snowglob server" in fails(SNOWGLOB_URL="http://127.0.0.1:1", SNOWGLOB_API_KEY="x")
        assert "refuses SNOWGLOB_API_KEY" in fails(SNOWGLOB_URL=project.env["SNOWGLOB_URL"], SNOWGLOB_API_KEY="wrong")


def test_old_seeds_are_pruned(project):
    project.settings(keep_seeds=1)
    for i in range(3):
        project.write("schema.sql", f"select {i}")
        project.run("with-fork", "--", "true")
    mine = f"tks_{load(project.dir).project_id}_"
    assert len(project.names(mine)) == 3, "all used within the hour"
    if project.kind == "template":
        for n in project.names(mine):
            project.run("psql", "-qc", f"comment on database {n} is 'snowglob-testkit seed, used 1'", project.env["TESTKIT_PG_URL"])
        project.write("schema.sql", "select 'new'")
        project.run("with-fork", "--", "true")
        assert len(project.names(mine)) == 1
