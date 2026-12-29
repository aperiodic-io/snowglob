#!/bin/sh
# Runs once in the x86-64 root. /work becomes a git repository of Django with some history and one bug; no network.
set -e
S=$(python3 -c 'import sysconfig; print(sysconfig.get_paths()["purelib"])')
for w in /srv/index/*.whl; do python3 -m zipfile -e "$w" "$S"; done
mkdir -p /data /tmp; chmod 1777 /tmp
git config --system user.name agent; git config --system user.email agent@example.invalid
# Copying a root changes inodes and ctimes; without this the first `git diff` of a copy reads all of Django again.
git config --system core.checkStat minimal; git config --system core.trustctime false
git config --system init.defaultBranch main; git config --system gc.auto 0; git config --system --add safe.directory '*'
export GIT_AUTHOR_DATE='2026-01-01T00:00:00Z' GIT_COMMITTER_DATE='2026-01-01T00:00:00Z'
cd /work
cp -r /bench/real/app app
printf '__pycache__/\n*.pyc\n*.sqlite3\n' > .gitignore
git init -q
git add .gitignore LICENSE README.rst AUTHORS pyproject.toml; git commit -qm 'Start'
git add docs; git commit -qm 'Documentation'
for d in db forms template utils contrib; do git add django/$d; git commit -qm "Add django/$d"; done
git add django; git commit -qm 'Add the rest of the framework'
git add tests; git commit -qm 'Tests'
git add app; git commit -qm 'Shop'
git add -A; git commit -qm 'Packaging files'
sed -i 's/return re.sub(r"\[-\\s\]+", "-", value).strip("-_")/return re.sub(r"[-\\s]+", "-", value).strip("-")/' django/utils/text.py
git diff --quiet && { echo 'the bug was not planted'; exit 1; }
git add -A; git commit -qm 'Simplify slugify'
python3 -m compileall -q django tests/runtests.py app "$S" || true
python3 - <<'P'
import random
r = random.Random(7)
with open("/data/sales.csv", "w") as f:
    f.write("day,region,product,units,cents\n")
    for i in range(60000):
        f.write(f"2026-{1 + i % 12:02}-{1 + i % 28:02},{r.choice(['north', 'south', 'east', 'west'])},p{r.randrange(40):02},{r.randrange(1, 20)},{r.randrange(100, 9000)}\n")
P
sleep 2; cd /work; rm .git/index; git reset -q; git status --short  # an index newer than every file
