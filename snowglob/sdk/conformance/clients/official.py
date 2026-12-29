"""Uses the published vers-burst Python client, unmodified.   official.py CLIENT_DIR URL KEY"""
import sys
import threading
import time
import uuid

path, url, key = sys.argv[1:4]
sys.path.insert(0, path)
from vers_burst import Burst, VersShell, VersShellError  # noqa: E402


def status_of(f):
    try:
        f()
    except VersShellError as e:
        return e.status_code
    raise AssertionError("no error")


b = Burst(api_key=key, base_url=url)
assert b.healthz()["ok"] is True
name = f"ct-py-{uuid.uuid4().hex[:12]}"
with b.session(session_id=name, env={"WHO": "wörld"}) as sh:
    assert (sh.session_id, sh.cwd) == (name, "/work")
    r = sh.exec("echo hello $WHO").raise_for_error()
    assert (r.ok, r.output, r.exit_code) == (True, "hello wörld\n", 0), r
    assert r.exec_us > 0
    assert sh.exec("exit 3").exit_code == 3
    sh.exec("cd /tmp; export K=v1")
    assert sh.cwd == "/tmp" and sh.exec("echo $K$X", env={"X": "x"}).output == "v1x\n"
    r = sh.exec("sleep 9", timeout_ms=300)
    assert not r.ok and "timed out" in r.error, r

    out, err = [], []
    r = sh.exec_stream("echo a; echo b >&2; exit 4", on_stdout=out.append, on_stderr=err.append)
    assert ("".join(out), "".join(err), r.exit_code) == ("a\n", "b\n", 4), (out, err, r)

    sh.write_file("d/x y.bin", b"\0\xffdata")
    assert sh.read_file("d/x y.bin") == b"\0\xffdata"
    assert status_of(lambda: sh.read_file("missing")) == 404
    assert status_of(lambda: sh.read_file("../etc/passwd")) == 400

    sh.exec("echo 1 > /work/f")
    assert sh.branch("side").name == "side"
    sh.exec("echo 2 > /work/f")
    assert sh.checkout("side").name == "side"
    assert sh.exec("cat /work/f").output == "1\n"
    sh.exec("rm /work/f")
    assert sh.undo().reverted
    assert sh.exec("cat /work/f").output == "1\n"

    assert sh.rpc(code="def handler(p): return p[::-1]").exit_code == 0
    assert sh.rpc(payload="abc").output == "cba\n"

    assert sh.interrupt() is False
    timer = threading.Timer(0.5, sh.interrupt)
    timer.start()
    t = time.time()
    assert sh.exec("sleep 20").exit_code != 0 and time.time() - t < 5
    timer.join()

    assert sh.services() == []
    assert sh.stop_service("all").stopped == 0
    assert sh.park()["parked"] is True
    st = sh.status()
    assert (st.session_id, st.branches) == (name, ["side"]), st
    assert name in [s["session_id"] for s in b.list_sessions()]
    assert "hi" in sh.handle_tool_call("shell_exec", {"command": "echo hi"})
assert name not in [s["session_id"] for s in b.list_sessions()]

assert VersShell.connect_http(url, api_key=key, session_id=name).session_id == name
assert b.delete_session(name)["deleted"] == name
assert b.get_template("default")["status"] == "ready"
assert "default" in [t["name"] for t in b.list_templates()]
assert status_of(lambda: b.get_template("ct-none")) == 404
assert status_of(lambda: Burst(api_key="wrong", base_url=url).session()) == 401
print("ok")
