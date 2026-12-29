"""Python and JavaScript must give a seed the same name, or each would build its own."""
import json
import shutil
import subprocess
from pathlib import Path

import pytest

from snowglob_testkit import Testkit, TestkitError, load

JS = Path(__file__).resolve().parents[2] / "js"
pytestmark = pytest.mark.skipif(not shutil.which("node") or not (JS / "node_modules/pg").exists(), reason="needs node and npm install in js/")


def node(project, code):
    r = subprocess.run(["node", "--input-type=module", "-e", code], cwd=project.dir, env=project.env, capture_output=True, text=True)
    assert r.returncode == 0, r.stderr
    return r.stdout.strip()


@pytest.mark.parametrize("inputs", [["."], ["a"], ["a/"], ["./a/*.sql"], ["**/*.sql"], ["a/**"], ["a/**/z?.sql", "ü [1].txt"], ["*"]])
def test_same_name(tmp_path, inputs):
    for i, name in enumerate(["a/1.sql", "a/b/z1.sql", "a/b/c/z2.sql", "ü [1].txt", "b.SQL", "a-b", "a.b", "node_modules/x.sql",
                              "sub/.git/x.sql", "\U0001f600", "\uffee", "a/b/new\nline.sql"]):
        (tmp_path / name).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / name).write_text(f"{i}")
    (tmp_path / "snowglob-testkit.json").write_text(json.dumps({"seed": "x 'ü'", "inputs": inputs}))
    (tmp_path / "link.sql").symlink_to("a/1.sql")
    (tmp_path / "dangling.sql").symlink_to("nowhere")
    (tmp_path / "dirlink").symlink_to("a")
    c = load(tmp_path)
    r = subprocess.run(["node", "--input-type=module", "-e",
                        f"import {{ load, seedName }} from {json.dumps((JS / 'src/config.js').as_uri())}; console.log(seedName(load(), 'me'))"],
                       cwd=tmp_path, capture_output=True, text=True)
    assert r.stdout.strip() == c.seed_name("me"), r.stderr
    assert len(c.files()) >= 1


def test_mistakes_read_the_same(tmp_path):
    for s in ({"seed": "x"}, {"inputs": ["no"]}, {"inputs": ["/x"]}, {"x": 1}, {"scope": "y"}, {"env": [1]}, {"url": "{x}"}, []):
        (tmp_path / "snowglob-testkit.json").write_text(json.dumps(s))
        with pytest.raises(TestkitError) as e:
            load(tmp_path).seed_name("me")
        r = subprocess.run(["node", "--input-type=module", "-e",
                            f"import {{ load, seedName }} from {json.dumps((JS / 'src/config.js').as_uri())};"
                            "try { seedName(load(), 'me') } catch (e) { console.log(e.message) }"], cwd=tmp_path, capture_output=True, text=True)
        assert r.stdout.strip().split("There are")[0] == str(e.value).split("There are")[0]


def test_shared_seed_and_owners(here):
    project = here
    kit = Testkit(load(project.dir))
    f = kit.fork()
    (project.dir / "node_modules").mkdir()
    (project.dir / "node_modules/pg").symlink_to(JS / "node_modules/pg")
    (project.dir / "node_modules/snowglob-sdk").symlink_to(JS.parents[1] / "sdk/typescript")
    js = f"import {{ Testkit }} from {json.dumps((JS / 'src/index.js').as_uri())}; const kit = await Testkit.open();"
    # The seed is found, our fork is seen to have an owner, and the other way round.
    out = node(project, js + "console.log(await kit.seed(), await kit.reap()); await kit.fork(); await kit.close()")
    assert out == f"{kit.seed()} 0" and project.seeds == 1
    assert len(project.names()) == 2
    assert kit.reap() == 1 and project.names() == [f.name]
    kit.drop(f)
    kit.close()
