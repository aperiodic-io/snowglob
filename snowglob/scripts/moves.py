#!/usr/bin/env python3
"""What of a commit must be read? moves.py COMMIT...   (COMMIT or BASE..TIP)

This says which files of a commit are moved and need no reading, and which must be reviewed as usual:

  MOVED     a plain Rust file (mode 100644, .rs) renamed with the same bytes (git's R100) within one crate's src/ (not build.rs,
            main.rs, lib.rs or src/bin/, which Cargo finds by place), not onto a path another file left (a swap), and not to a lower
            level in scripts/risk.txt. Its lines need no reading, but each is listed: the reviewer looks at its new place (which
            mod, #[path], include! or macro there could now read another file: no text rule could tell, a second reviewer's R4 to R10).
  REVIEW    everything else: changed, new and deleted files (the edits that make a move build: mod and use lines, Cargo.toml),
            renames outside src/, renames to another crate, whose new place brings other features, switches.py rules and proofs.

And the build must read the same files: cargo check before and after, for the default features and for all features (one target:
snowglob is amd64 Linux only); every source file in its dep-info after the commit is a renamed file at its new place, or was read
before at the same place, or is listed under REVIEW. So in the default and all-features debug builds a move can't make mod, #[path] or include! find a planted file; the look at each place covers the rest.

Exit 0: the commit only moves; look at each place listed. Exit 2: moves and files to review, listed. Exit 1: no judgement (a merge, a symlink or mode, a swap,
a lower level, the build reads a file it didn't, the build fails, the build not compared): review all of it.
Why each rule: a second reviewer's attacks (fe5cb8f7, caf83558, b67f11f9, 522ae3a0, b34b89ec, d526c824, 6b25927e, 98d24e6e, 7abe88ab, 29267545), which scripts/moves-test.sh repeats."""
import fnmatch, glob, os, re, subprocess, sys

top = subprocess.check_output(["git", "rev-parse", "--show-toplevel"], text=True).strip()
git = lambda *x: subprocess.run(["git", "-C", top, *x], check=True, capture_output=True, text=True, errors="replace").stdout
if len(sys.argv) < 2:
    sys.exit(__doc__)
LEVELS = ["low", "medium", "high"]
SRC = re.compile(r"^snowglob/crates/[\w-]+/src/(?!bin/)([\w/]+/)?\w+\.rs$")
BYPLACE = re.compile(r"(^|/)(build|main|lib)\.rs$")
BUILDS = [[], ["--all-features"]]
CACHE = os.path.join(os.path.expanduser("~"), ".cache", "snowglob-moves")  # private: a list in it decides
os.makedirs(CACHE, mode=0o700, exist_ok=True)
if os.stat(CACHE).st_uid != os.getuid() or os.stat(CACHE).st_mode & 0o077:
    sys.exit(f"{CACHE} is not private to this user: no judgement")


def compiled(rev, flags):
    """The workspace's source files that `cargo check` reads at REV, all targets, from its dep-info, as paths from the root."""
    key = git("rev-parse", f"{rev}^{{tree}}").strip() + "".join(flags) + "-real"
    out = os.path.join(CACHE, key + ".list")
    if not os.path.exists(out):
        w, t = os.path.join(CACHE, "tree-" + key), os.path.join(CACHE, "target-" + key)
        subprocess.run(["rm", "-rf", w, t], check=False)  # what a run that was stopped left behind
        subprocess.run(["git", "-C", top, "worktree", "prune"], check=False)
        subprocess.run(["git", "-C", top, "worktree", "add", "-q", "--detach", w, rev], check=True)
        try:
            r = subprocess.run(["cargo", "check", "--quiet", "--locked", "--workspace", "--all-targets", *flags],
                               cwd=os.path.join(w, "snowglob"), env={**os.environ, "CARGO_TARGET_DIR": t, "CARGO_INCREMENTAL": "0"})
            if r.returncode:
                return None
            # By the path of the file itself: `#[path = "../../not_run.rs"]` from another crate reads the same file by another name.
            real = lambda d: os.path.relpath(os.path.realpath(os.path.join(w, "snowglob", d)), os.path.realpath(w))
            seen = {real(d) for f in glob.glob(os.path.join(t, "debug", "**", "*.d"), recursive=True)
                    for d in open(f).readline().partition(": ")[2].split() if not d.startswith("/")}
            open(out, "w").write("\n".join(sorted(seen)))
        finally:  # a target folder per tree is gigabytes: only the list is kept
            subprocess.run(["git", "-C", top, "worktree", "remove", "--force", w], check=False)
            subprocess.run(["rm", "-rf", t], check=False)
    return set(open(out).read().split())


def judge(one):
    """(moved, review, refused): files that need no reading, files to read, reasons to read everything."""
    if len(git("rev-list", "--parents", "-n1", one).split()) != 2:
        return [], [], ["a merge or a root commit"]
    rules = [w for w in (l.split() for l in git("show", f"{one}^:snowglob/scripts/risk.txt").splitlines()) if len(w) == 2 and not w[0].startswith("#")]
    level = lambda f: next((w[0].partition("/")[0] for w in rules if fnmatch.fnmatchcase(f, w[1])), "high")  # as queue.py reads it
    rows = []
    for l in git("diff-tree", "-r", "--raw", "-M100%", "--no-commit-id", "--no-ext-diff", one).splitlines():
        meta, _, paths = l.partition("\t")
        old_mode, new_mode, _, _, status = meta[1:].split()
        old, _, new = paths.partition("\t")
        rows.append((old_mode, new_mode, status, old, new or old))
    left = {old for _, _, s, old, _ in rows if s[0] in "RD"}
    moved, review, refused = [], [], []
    for om, nm, s, old, new in rows:
        if "120000" in (om, nm) or (om != nm and s[0] not in "AD"):
            refused.append(f"{old}: a symlink or a mode")
        elif s == "R100" and new in left:
            refused.append(f"{old} -> {new}: lands where another file left, a swap")
        elif s == "R100" and LEVELS.index(level(new)) < LEVELS.index(level(old)):
            refused.append(f"{old} -> {new}: its level in risk.txt falls")
        elif s == "R100" and SRC.match(old) and SRC.match(new) and not BYPLACE.search(old) and not BYPLACE.search(new):
            # No file is moved unread: a new place can make mod, #[path], include! or a macro (whatever its name, a review's R4 to
            # R10) read other files, under cfg that no build of ours compares. A place within one crate is listed for a look at
            # the place, not at the lines; a change of crate brings other features, rules and proofs and is reviewed.
            (moved if old.split("/")[2] == new.split("/")[2] else review).append((old, new))
        else:
            review.append((old, new) if s[0] == "R" else (new, new))
    if refused or os.environ.get("MOVES_BUILD", "1") != "1":
        return moved, review, refused or ["the build was not compared (MOVES_BUILD=0)"]
    ren = dict(moved + [(o, n) for o, n in review if o != n])
    looked = {n for _, n in review}
    for flags in BUILDS:
        before, after = compiled(f"{one}^", flags), compiled(one, flags)
        if before is None or after is None:
            return moved, review, [f"cargo check fails ({' '.join(flags) or 'default features'})"]
        mapped, how = {ren.get(b, b) for b in before}, " ".join(flags) or "default features"
        refused += [f"the build reads {f} ({how}), which it didn't" for f in sorted(after - mapped - looked)]
        refused += [f"the build no longer reads {f} ({how})" for f in sorted(mapped - after - looked)]
    return moved, review, refused


worst = 0
for c in sys.argv[1:]:
    for one in git("rev-list", "--reverse", c if ".." in c else f"{c}^!").split():
        moved, review, refused = judge(one)
        subject = git("log", "-1", "--format=%h %s", one).strip()
        print(("REVIEW ALL" if refused else "only moves" if not review else f"moves {len(moved)}, review {len(review)}") + f": {subject}")
        for o, n in moved:
            print(f"    review  {o} -> {n} (same bytes: review the place)")
        for o, n in review:
            place = o != n and SRC.match(o) and SRC.match(n)
            print(f"    review  {o}" + (f" -> {n} (same bytes: review the place)" if place else f" -> {n}" if o != n else ""))
        for r in refused:
            print(f"    because {r}")
        worst = 1 if refused or worst == 1 else 2 if review else worst
sys.exit(worst)
