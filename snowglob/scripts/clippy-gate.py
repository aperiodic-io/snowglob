#!/usr/bin/env python3
"""clippy with `-D warnings`, except for the findings listed in scripts/clippy-baseline, if there is one. There has been none since the
tree was cleaned up in December 2026.

usage: clippy-gate.py [--update] [--baseline FILE] [CARGO-CLIPPY-ARGUMENTS]...

The baseline counts findings by file and lint, so it survives moved lines. A finding above its count
fails. When code improves, --update lowers the counts; delete the file's last line and this is plain
`-D warnings`.
"""
import collections, json, os, subprocess, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BASE = os.path.join(ROOT, "scripts/clippy-baseline")

args = sys.argv[1:]
update = "--update" in args
args = [a for a in args if a != "--update"]
if "--baseline" in args:  # another build of the same files, as for the native engine
    i = args.index("--baseline")
    BASE = os.path.join(ROOT, args[i + 1])
    del args[i : i + 2]
# Correctness lints are errors by default, which would hide the crates that depend on the failing one.
cmd = ["cargo", "clippy", "--message-format=json", "--keep-going", *args, "--", "-W", "clippy::correctness"]
p = subprocess.Popen(cmd, cwd=ROOT, stdout=subprocess.PIPE, text=True)
seen, failed = {}, []
for line in p.stdout:
    m = json.loads(line)
    if m.get("reason") != "compiler-message":
        continue
    m = m["message"]
    if m["level"] not in ("warning", "error"):
        continue
    span = next((s for s in m["spans"] if s["is_primary"]), None)
    if m["level"] == "error" and not (m["code"] or {}).get("code", "").startswith("clippy::"):
        failed.append(m["rendered"])
    elif span:
        # The same file is compiled for several targets: count each place once.
        at = (os.path.relpath(os.path.normpath(os.path.join(ROOT, span["file_name"])), ROOT), (m["code"] or {}).get("code", "warning"), span["line_start"], span["column_start"])
        seen[at] = m["rendered"]
status = p.wait()
if failed or status not in (0, 101):
    print("".join(failed) or f"cargo clippy failed with status {status}")
    sys.exit(1)
count = collections.Counter(k[:2] for k in seen)
if update:
    with open(BASE, "w") as f:
        f.writelines(f"{n} {lint} {file}\n" for (file, lint), n in sorted(count.items()))
base = collections.Counter()
if os.path.exists(BASE):
    for l in open(BASE):
        n, lint, file = l.split()
        base[file, lint] = int(n)
new = {k: n for k, n in count.items() if n > base[k]}
for at, text in sorted(seen.items()):
    if at[:2] in new:
        print(text)
for (file, lint), n in sorted(new.items()):
    print(f"error: {file}: {n} times {lint}, {base[file, lint]} in the baseline")
print(f"{sum(count.values())} findings, {sum(base.values())} allowed by the baseline")
sys.exit(1 if new else status)
