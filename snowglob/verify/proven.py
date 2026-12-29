"""What a prover said about exactly these inputs, kept so that it isn't asked twice. For heart.py and pages/run.py; edges/kani.py has its own.

The key is everything the answer depends on: the contents of the files, the command, the program that runs it, and the prover itself. Who uses
this gives the prover a folder with these files and no others: one that is missing from the key is missing there too, and the proof fails.
Kept is what the prover printed, and only if it was as expected; each run judges it anew. SNOWGLOB_PROOFS_ANEW=1, or --no-cache, asks the prover again.
"""
import hashlib
import json
import os
import tempfile
from pathlib import Path

DIR = Path(os.environ.get("SNOWGLOB_PROOF_CACHE") or Path.home() / ".cache/snowglob-proofs")
ANEW = bool(os.environ.get("SNOWGLOB_PROOFS_ANEW"))


def tool(*paths):
    """The prover: the contents of these files and folders."""
    h = hashlib.sha256()
    for p in paths:
        for f in sorted(x for x in p.rglob("*") if x.is_file()) if p.is_dir() else [p]:
            h.update(f"{f.relative_to(p.parent)}\0".encode() + hashlib.sha256(f.read_bytes()).digest())
    return h.hexdigest()


def key(files, **what):
    """files: {name: contents}."""
    said = {k: hashlib.sha256(v if isinstance(v, bytes) else v.encode()).hexdigest() for k, v in files.items()}
    return hashlib.sha256(json.dumps({"files": said, "arch": os.uname().machine, **what}, sort_keys=True).encode()).hexdigest()


def get(k):
    if ANEW:
        return None
    try:
        return json.loads((DIR / f"{k}.json").read_text())
    except (OSError, ValueError):
        return None


def put(k, answer):
    try:
        DIR.mkdir(parents=True, exist_ok=True)
        fd, tmp = tempfile.mkstemp(prefix=".tmp-", dir=DIR)
        with os.fdopen(fd, "w") as f:
            json.dump(answer, f)
        os.replace(tmp, DIR / f"{k}.json")
    except OSError as e:
        print(f"note: not kept: {e}")
