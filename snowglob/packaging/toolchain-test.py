#!/usr/bin/env python3
"""The toolchain comes by itself: rust-toolchain.toml names the version that packaging/toolchain pins, with the target and the
components a release and check.sh need, so rustup fetches them on the first cargo in snowglob/. The two files can't drift apart."""
import pathlib, sys, tomllib

top = pathlib.Path(__file__).resolve().parent.parent
want = (top / "packaging/toolchain").read_text().strip()
try:
    t = tomllib.loads((top / "rust-toolchain.toml").read_text())["toolchain"]
except (OSError, KeyError, tomllib.TOMLDecodeError) as e:
    sys.exit(f"WRONG rust-toolchain.toml: {e}")
bad = []
if t.get("channel") != want:
    bad.append(f"channel is {t.get('channel')!r}, packaging/toolchain pins {want!r}")
for k, v in (("targets", "x86_64-unknown-linux-musl"), ("components", "rustfmt"), ("components", "clippy")):
    if v not in t.get(k, []):
        bad.append(f"{k} lacks {v}")
for b in bad:
    print("WRONG", b)
print("ALL AS EXPECTED" if not bad else f"{len(bad)} WRONG")
sys.exit(1 if bad else 0)
