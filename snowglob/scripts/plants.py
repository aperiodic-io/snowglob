#!/usr/bin/env python3
"""Does a test notice the fault it is there for? Copies the last commit, plants one fault after the other in the engine, never in a test,
and runs the test that must fail for it.

  scripts/plants.py [--target DIR] [NAME...]     default: all; the copy and what is built go to DIR (default target/plants)

Exit status 1 if a test passes with its fault, fails without one, or a fault can't be planted any more: then the code has moved on,
and the fault has to follow. A fault that doesn't compile counts as not planted."""
import os, re, subprocess, sys

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
K = "crates/crystal/src/"
# Name: what goes wrong, file, text, what it becomes, and the test of crates/crystal/tests/abi.rs that must notice.
PLANTS = {
    "clones": ("a copy goes on in the processes of the machine it was made from", K + "slots_native.rs",
               "        self.share();\n        TlbState::new()",
               "        TlbState { inst: self.inst, shared: AtomicBool::new(false) }", "clones_run_their_own_code"),
    "proc": ("every thread has a folder with threads", K + "procfs.rs",
             "if matches!(p, P::Pid(_)) { 5 } else { 3 }", "5", "proc_is_finite"),
    "writes": ("a write that goes on after a pause begins a byte too early", K + "io.rs",
               "let mut c = iov.seek(skip as u64);", "let mut c = iov.seek((skip as u64).saturating_sub(1));", "large_writes"),
    "delta": ("one changed page is missing in what is stored against a base", "crates/fs/src/codec.rs",
              "let delta = base.and_then(|b| map.diff(b));",
              "let delta = base.and_then(|b| map.diff(b)).map(|mut d| { if d.len() > 1 { d.pop(); } d });", "delta_encoding_and_forks"),
    "code": ("a process keeps the page of a file that has moved", K + "follow.rs",
             "let new = fs.moved_since(cpu.shadow.seen);", "let new = fs.moved_since(cpu.shadow.seen).map(|n| n.take(0));", "kept_mappings_do_not_leak"),
    "unmapped": ("a page that was unmapped stays mapped in the process", K + "memsys.rs",
                 "            self.cpu.shadow.unmap(s >> 12, e >> 12);\n", "", "changing_code"),
    "calls": ("a descriptor from the guest is used as an index", K + "vfs.rs",
              "self.proc().fds.get(fd as u32 as usize).copied().flatten().map(|f| f.file).ok_or(Errno::EBADF)",
              "self.proc().fds[fd as u32 as usize].map(|f| f.file).ok_or(Errno::EBADF)", "hostile_system_calls"),
}


def main():
    a = sys.argv[1:]
    out = os.path.join(HERE, "target/plants")
    if a[:1] == ["--target"]:
        out, a = os.path.abspath(a[1]), a[2:]
    if set(a) - set(PLANTS):
        sys.exit(__doc__)
    src = os.path.join(out, "src")
    subprocess.run(["rm", "-rf", src], check=True)
    os.makedirs(src)
    git = subprocess.Popen(["git", "-C", HERE, "archive", "HEAD", "."], stdout=subprocess.PIPE)
    # -m: with the times of the commit, cargo would take what the last run built, with its fault in it, for new.
    subprocess.run(["tar", "xm", "-C", src, "--exclude=./arch", "--exclude=arch"], stdin=git.stdout, check=True)
    if git.wait():
        sys.exit("git archive failed")

    def run(tests):
        env = dict(os.environ, CARGO_TARGET_DIR=os.path.join(out, "build"))
        cmd = ["cargo", "test", "--release", "-q", "-p", "snowglob-crystal", "--features", "native", "--test", "abi"]
        b = subprocess.run(cmd + ["--no-run"], cwd=src, env=env, text=True, capture_output=True)
        if b.returncode:
            return None, b.stderr
        r = subprocess.run(["timeout", "300", *cmd, "--", *tests], cwd=src, env=env, text=True, capture_output=True)
        return r.returncode, r.stdout + r.stderr

    names = a or list(PLANTS)
    tests = sorted({PLANTS[n][4] for n in names})
    rc, text = run(tests)
    ran = re.search(r"(\d+) passed", text)
    if rc != 0 or not ran or int(ran[1]) != len(tests) or "NOT RUN" in text:
        sys.exit(f"without a fault not all of {tests} pass:\n{text[-3000:]}")
    print(f"without a fault: {ran[1]} pass", flush=True)
    bad = 0
    for n in names:
        what, file, old, new, test = PLANTS[n]
        p = os.path.join(src, file)
        good = open(p).read()
        if old not in good:
            print(f"{n:8} CAN'T BE PLANTED: {file} has changed")
            bad += 1
            continue
        open(p, "w").write(good.replace(old, new))
        rc, text = run([test])
        open(p, "w").write(good)
        why = re.search(r"panicked at .*\n.*", text)
        state = "DOESN'T COMPILE" if rc is None else "NOT NOTICED" if rc == 0 else "noticed"
        bad += state != "noticed"
        print(f"{n:8} {state:12} {test}: {what}\n         {(why[0] if why else text[-600:]).replace(chr(10), ' ')[:230]}", flush=True)
    sys.exit(bad > 0)


if __name__ == "__main__":
    main()
