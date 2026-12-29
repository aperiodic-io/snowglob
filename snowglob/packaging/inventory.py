#!/usr/bin/env python3
"""What the released binary for one target contains.

usage: inventory.py TARGET VERSION EPOCH SBOM.json THIRD-PARTY.txt

Writes a CycloneDX 1.5 SBOM (crates linked in or run at build time, with checksums from Cargo.lock,
the Rust standard library, musl and the console's fonts) and every licence text that must travel
with the binary. Fails if a linked crate comes without a licence text. Output depends only on the
arguments, Cargo.lock and the toolchain.
"""
import datetime, hashlib, html, json, os, re, subprocess, sys, tomllib, uuid

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LICENCE_FILE = re.compile(r"^(licen[cs]e|copying|notice|copyright|unlicense)", re.I)


def run(*cmd):
    return subprocess.run(cmd, cwd=ROOT, check=True, capture_output=True, text=True).stdout


def licence_texts(d):
    """Licence files at the top of a crate and in its LICENSES directory and bundled C code."""
    out = []
    for base, subs, names in os.walk(d):
        depth = os.path.relpath(base, d).count(os.sep) + (base != d)
        subs[:] = sorted(s for s in subs if s not in (".git", "tests", "benches", "examples") and depth < 4)
        for n in sorted(names):
            if LICENCE_FILE.match(n) and not n.endswith((".rs", ".py", ".h", ".c", ".go")):
                p = os.path.join(base, n)
                out.append((os.path.relpath(p, d), open(p, encoding="utf-8", errors="replace").read()))
    return out


def crates(target):
    """(package, linked) for everything `snowglob` needs on `target`: normal and build dependencies."""
    meta = json.loads(run("cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target))
    by_id = {p["id"]: p for p in meta["packages"]}
    # `cargo tree` applies the features that `snowglob-base-server` alone selects, as the release build does.
    def tree(edges):
        text = run("cargo", "tree", "--locked", "-p", "snowglob-base-server", "--target", target, "-e", edges, "--prefix", "none", "-f", "{p}")
        return {tuple(l.split()[:2]) for l in text.splitlines() if l}
    linked = {(n, v) for n, v in tree("normal,no-proc-macro")}
    everything = tree("normal,build")
    for p in sorted(by_id.values(), key=lambda p: (p["name"], p["version"])):
        key = (p["name"], "v" + p["version"])
        if key in everything:
            yield p, key in linked


def main(target, version, epoch, sbom_path, text_path):
    lock = {(p["name"], p["version"]): p.get("checksum") for p in tomllib.load(open(os.path.join(ROOT, "Cargo.lock"), "rb"))["package"]}
    components, texts, missing = [], {}, []

    def add_text(owner, name, text):
        texts.setdefault(text.replace("\r\n", "\n").strip() + "\n", []).append(f"{owner}: {name}")

    table = []
    for p, linked in crates(target):
        ours = p["source"] is None
        c = {"type": "library", "bom-ref": f"pkg:cargo/{p['name']}@{p['version']}", "name": p["name"], "version": p["version"],
             "scope": "required" if linked else "excluded"}
        if ours:
            c["description"] = "part of snowglob"
        else:
            lic = (p["license"] or "").replace("/", " OR ") if p["license"] and " " not in p["license"] else p["license"]
            c["purl"] = c["bom-ref"]
            c["hashes"] = [{"alg": "SHA-256", "content": lock[p["name"], p["version"]]}]
            c["licenses"] = [{"expression": lic.replace(" / ", " OR ").replace("MPL-2.0+", "MPL-2.0-or-later")}]
            if p["repository"]:
                c["externalReferences"] = [{"type": "vcs", "url": p["repository"]}]
            if linked:
                found = licence_texts(os.path.dirname(p["manifest_path"]))
                table.append((p["name"], p["version"], c["licenses"][0]["expression"], p["repository"] or ""))
                for name, text in found:
                    add_text(f"{p['name']} {p['version']}", name, text)
                if not found:
                    missing.append(f"{p['name']} {p['version']} ({p['license']})")
        components.append(c)

    # The standard library is compiled into the binary; so is musl on musl targets.
    rustc = dict(l.split(": ", 1) for l in run("rustc", "-vV").splitlines() if ": " in l)
    components.append({"type": "library", "bom-ref": "rust-std", "name": "rust-std", "version": rustc["release"], "scope": "required",
                       "licenses": [{"expression": "MIT OR Apache-2.0"}],
                       "externalReferences": [{"type": "vcs", "url": "https://github.com/rust-lang/rust", "comment": rustc["commit-hash"]}]})
    table.append(("rust-std", rustc["release"], "MIT OR Apache-2.0", "https://github.com/rust-lang/rust"))
    page = os.path.join(run("rustc", "--print", "sysroot").strip(), "share/doc/rust/COPYRIGHT-library.html")
    text = re.sub(r"<(style|head)\b.*?</\1>|<[^>]*>", "", open(page, encoding="utf-8").read(), flags=re.S)
    add_text(f"rust-std {rustc['release']}", "COPYRIGHT-library", re.sub(r"\n\s*\n+", "\n\n", html.unescape(text)))
    if target.endswith("musl"):
        components.append({"type": "library", "bom-ref": "musl", "name": "musl", "version": "1.2.5", "scope": "required", "licenses": [{"license": {"id": "MIT"}}],
                           "description": "as shipped with the Rust target"})
        table.append(("musl", "1.2.5", "MIT", "https://musl.libc.org"))
        add_text("musl 1.2.5", "COPYRIGHT", open(os.path.join(ROOT, "packaging/licences/musl.txt"), encoding="utf-8").read())
    fonts = os.path.join(ROOT, "console/css/fonts")
    for n in sorted(os.listdir(fonts)):
        path = os.path.join(fonts, n)
        if n.endswith(".woff2"):
            components.append({"type": "file", "bom-ref": "font-" + n, "name": n, "scope": "required", "licenses": [{"license": {"id": "OFL-1.1"}}],
                               "hashes": [{"alg": "SHA-256", "content": hashlib.sha256(open(path, "rb").read()).hexdigest()}]})
            table.append((n, "", "OFL-1.1", ""))
        else:
            add_text("console font", n, open(path, encoding="utf-8").read())
    known = os.path.join(ROOT, "packaging/licences")
    for entry in list(missing):
        # Crates published without the text: kept here, copied from their repositories.
        f = os.path.join(known, entry.split()[0] + ".txt")
        if os.path.exists(f):
            add_text(" ".join(entry.split()[:2]), "from its repository", open(f, encoding="utf-8").read())
            missing.remove(entry)
    if missing:
        sys.exit("no licence text for: " + ", ".join(missing) + "\nadd packaging/licences/NAME.txt from the project's repository")

    when = datetime.datetime.fromtimestamp(int(epoch), datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    body = {"components": components, "metadata": {"timestamp": when, "component": {
        "type": "application", "bom-ref": "snowglob", "name": "snowglob", "version": version, "properties": [{"name": "target", "value": target}]}}}
    serial = uuid.UUID(bytes=hashlib.sha256(json.dumps(body, sort_keys=True).encode()).digest()[:16], version=8 if sys.version_info >= (3, 14) else 4)
    with open(sbom_path, "w") as f:
        json.dump({"bomFormat": "CycloneDX", "specVersion": "1.5", "serialNumber": f"urn:uuid:{serial}", "version": 1, **body}, f, indent=1)
        f.write("\n")
    with open(text_path, "w") as f:
        f.write(f"Third-party software in snowglob {version} for {target}\n\n")
        f.write("The source of every crate below is available, unmodified, from https://crates.io/crates/NAME/VERSION\n"
                "and from the repository listed. This includes the MPL-2.0 crates imbl and imbl-sized-chunks.\n\n")
        for row in sorted(table):
            f.write("  %-28s %-12s %-50s %s\n" % row)
        for text, owners in sorted(texts.items(), key=lambda t: t[1]):
            f.write("\n" + "=" * 100 + "\n" + "\n".join(sorted(set(owners))) + "\n" + "-" * 100 + "\n\n" + text)


if __name__ == "__main__":
    if len(sys.argv) != 6:
        sys.exit(__doc__)
    main(*sys.argv[1:])
