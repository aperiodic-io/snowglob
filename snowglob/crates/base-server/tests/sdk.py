"""Drives a running server with the published client library. Run by tests/server_sessions.rs.

Arguments: base URL, API key, directory holding the unpacked client package.
The guest is the scripted one from src/vm.rs, so this covers the protocol, not Linux."""
import sys
import threading
import time

url, key, path = sys.argv[1:4]
sys.path.insert(0, path)
from vers_burst import Burst, VersShellError  # noqa: E402

b = Burst(api_key=key, base_url=url)
assert b.healthz()["status"] == "ok"

with b.session(session_id="sdk", env={"WHO": "world"}) as sh:
    r = sh.exec("echo hello $WHO")
    assert (r.exit_code, r.output) == (0, "hello world\n"), r
    assert sh.exec("exit 3").exit_code == 3

    # Working directory and exported variables carry over.
    sh.exec("cd /tmp; export K v1")
    assert sh.cwd == "/tmp"
    assert sh.exec("echo $K").output == "v1\n"
    assert sh.exec("echo $X", env={"X": "once"}).output == "once\n"

    out, err = [], []
    r = sh.exec_stream("echo a; echo b; nonsense", on_stdout=out.append, on_stderr=err.append)
    assert "".join(out) == "a\nb\n" and "not found" in "".join(err) and r.exit_code == 127, (out, err, r)

    sh.write_file("d/x.bin", b"\x00\xffdata")
    assert sh.read_file("d/x.bin") == b"\x00\xffdata"
    for bad in ("missing", "../etc/passwd"):
        try:
            sh.read_file(bad)
        except VersShellError:
            pass
        else:
            raise AssertionError(bad)

    sh.exec("append /work/f one")
    sh.branch("side")
    sh.exec("append /work/f two")
    assert sh.exec("cat /work/f").output == "onetwo"
    sh.checkout("side")
    assert sh.exec("cat /work/f").output == "one"
    sh.exec("append /work/f three")
    sh.undo()
    assert sh.exec("cat /work/f").output == "one"

    assert sh.rpc(code="print(1)").output == "ran print(1)\n"

    sh.exec("serve 7000")
    s = sh.services()
    assert len(s) == 1, s
    assert sh.stop_service(7000).stopped == 1
    assert sh.services() == []

    assert sh.interrupt() is False
    t = threading.Timer(0.3, sh.interrupt)
    t.start()
    t0 = time.time()
    assert sh.exec("sleep 20000").exit_code != 0
    assert time.time() - t0 < 5
    t.join()

    st = sh.status()
    assert st.session_id == "sdk", st
    sh.park()
    assert any(s["session_id"] == "sdk" for s in b.list_sessions())

assert [t["name"] for t in b.list_templates()] == ["default"]
assert b.get_template("default")["status"] == "ready"
# Leaving the block deleted the session.
assert b.list_sessions() == []
b.session(session_id="two")
b.delete_session("two")
assert b.list_sessions() == []
try:
    Burst(api_key="wrong", base_url=url).session()
except VersShellError as e:
    assert e.status_code == 401, e.status_code
else:
    raise AssertionError("a wrong key was accepted")
print("sdk ok")
