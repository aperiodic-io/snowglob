#!/usr/bin/env python3
"""What safe code in snowglob-crystal can reach is what crates/flurry/SURFACE.md lists, each item with the reason why any use of it is safe.

usage: surface.py [--plant]

`#![forbid(unsafe_code)]` in crates/crystal keeps rule 1 of CONTRACT.md only if there is no other way around. Checked here:
* crates/crystal forbids unsafe code, has no build script, depends on two crates and no others (DEPENDS), and is built from those in BUILT;
* no macro that another crate exports to it has `unsafe` in it: the compiler takes that for the other crate's and lets it pass. In all crates
  that it depends on, however far away, and no such crate runs code in the compiler that could write one (EXPAND: those we looked at);
* nor is any in snowglob-crystal when the compiler has replaced all macros by what they write (`expanded`, without features and with `hostile`; code
  under another `cfg` is seen by the rule above only);
* of the standard library it uses what STD and ITEMS list, by the paths that the compiler has resolved (`resolved`, with the same features): no file,
  process, thread or socket of the host, whatever name it was imported under, called or only pointed at;
* its product code, written and expanded, names nothing of `snowglob_flurry::host`, where the switches of the walls are, and no function that takes a page
  of a file without the engine's knowledge. Which functions those are is read from rustdoc's view of snowglob-fs (`quiet`): every public
  function, method or trait method whose result, bounds, `&mut` parameters or parameters that are called back (closures, function pointers,
  trait objects) have a page in them: a `Frame`, a `PageMap`, a raw pointer or the bytes of a page, also behind a type alias, inside a
  struct or enum with public fields or with an associated type of one of its impls (`Item`, `Target`, any), or in a trait's methods; a re-export counts under its new name too. Only the doors in DOORS are let
  through, and snowglob-crystal may implement no trait of snowglob-fs whose methods have a page in them (it would be handed the pages).
  What this does not see: a page that leaves snowglob-fs by a way that its public types don't show (a global, a private field behind a
  method that returns something else), and names are matched as words, so a door's name is refused as soon as anything else of that
  name hands out a page;
* the public items of snowglob-flurry, as the compiler sees them, are those in SURFACE.md, and none is there that is gone.
--plant is the control: each fault, put into a copy of the sources, must be found.
"""
import json, os, re, shutil, subprocess, sys, tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEPENDS = {"snowglob-flurry", "snowglob-fs"}
# Crates that run code in the compiler, for which crate, and why that is no way to write `unsafe` in snowglob-crystal.
EXPAND = {}
# What derives write and nobody else can: both need features that a stable compiler refuses. And the first lines of every expanded crate.
DERIVED = re.compile(r"\bunsafe\s+impl\b[^{};]*::core::clone::TrivialClone\s+for\b|\bunsafe\s*\{\s*::core::intrinsics::unreachable\(\)\s*\}|^extern crate std;", re.M)
LINUX, LIST = "crates/crystal/src", "crates/flurry/SURFACE.md"
# What snowglob-crystal uses of the standard library. A list of what may be: what is new is looked at once, by a person. Whole modules that reach nothing
# outside of the memory of their caller, and single items of others.
STD = {"any", "array", "ascii", "bool", "borrow", "boxed", "cell", "char", "clone", "cmp", "collections", "convert", "default", "f32", "f64", "fmt",
       "hint", "iter", "marker", "mem", "num", "ops", "option", "ptr", "result", "slice", "str", "string", "sync", "vec"}
ITEMS = {
    "net": {"IpAddr", "Ipv4Addr", "Ipv6Addr", "SocketAddr", "SocketAddrV4", "SocketAddrV6"},  # addresses, no sockets
    "thread": {"LocalKey", "local_impl"},  # thread_local!
    "env": {"VarError"},  # what `snowglob_flurry::switch` answers
    "time": {"Duration", "Instant"},  # Instant only measures (IM_CALLS, a test of openssl.rs): a guest's time is the engine's, or copies would differ
    "hash": {"Hash", "Hasher", "BuildHasher", "BuildHasherDefault", "DefaultHasher"},  # no RandomState: the host's random numbers, another order in each copy; see also `resolved`
    "io": {"_eprint"},  # a line in the log
    "panicking": {"panic", "panic_fmt", "assert_failed", "AssertKind"},
    "rt": {"panic_fmt"},
}
# All crates that it is built from. One with a thread of its own in it would show that only under its own name.
# snowglob-seal: the pure decoders, which forbid unsafe code themselves and export no macro; without its feature `proto` it brings no crate.
BUILT = {"snowglob-crystal", "snowglob-flurry", "snowglob-fs", "snowglob-flake", "snowglob-glint", "snowglob-dome", "snowglob-seal", "libc"}
# Of snowglob-fs: whoever has a page of a file, or a map of them, without the engine hearing of it could keep it past a copy or write it
# behind the engine's back. `quiet` finds the functions that hand one out; these are the ones that snowglob-crystal may still name, and why.
DOORS = {
    "Fs::pages": "tells the engine: from then on no page of the file counts as alone",
    "Fs::encode_pages": "hands each page to the sink its caller gave; snowglob-crystal implements no such sink (checked below), so the pages go "
                        "to the host, never to Linux",
    "PageSource::page": "called by snowglob-fs on the host's source while it decodes; the pages are new",
}
# These must be found, or the reading of rustdoc's output is what broke.
KNOWN = {"Fs::map_of", "Fs::page_ptr", "Fs::pages", "Fs::encode_pages"}
# What says nothing about safety. Traits of our own are items by themselves.
PLAIN = {"Debug", "PartialEq", "Eq", "PartialOrd", "Ord", "Hash", "Copy", "StructuralPartialEq", "Codec", "Weight", "Listed", "System", "Memory",
         "Reach", "TrivialClone", "ToOwned", "Send", "Sync"}


# As the compiler splits it: whatever comes first counts. A word is taken whole, so that the quote behind it is seen as its string's.
TOKEN = re.compile(r'''(//[^\n]*)|(/\*)|((?:br|cr|r)(\#*)".*?"\4|[bc]?"(?:\\.|[^"\\])*")|(b?'(?:\\.[^'\n]*|[^'\\\n])')|'\w+|\w+''', re.S)


def bare(text):
    """Without comments, strings and characters, each line in its place."""
    out, at = [], 0
    while m := TOKEN.search(text, at):
        end = m.end()
        if m[2]:
            deep = 1
            while deep and (c := re.compile(r"/\*|\*/").search(text, end)):
                deep, end = deep + (1 if c[0] == "/*" else -1), c.end()
            end = len(text) if deep else end
        out.append(text[at:m.start()])
        out.append(re.sub(r"[^\n]", " ", text[m.start():end]) if m[1] or m[2] or m[3] or m[5] else m[0])
        at = end
    return "".join(out) + text[at:]


def block(text, at):
    """The end of what opens at or after `at`."""
    at = re.compile(r"[({\[]").search(text, at).start()
    deep = 0
    for i in range(at, len(text)):
        deep += (text[i] in "({[") - (text[i] in ")}]")
        if deep == 0:
            return i + 1
    return len(text)


def product(text):
    """Without the tests."""
    text = bare(text)
    while m := re.search(r"#\[cfg\(test\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([a-z]*\))?\s+)?(?:mod|fn|use|const|static|impl)\b", text):
        semi, brace = text.find(";", m.end()), text.find("{", m.end())
        end = semi + 1 if 0 <= semi and (brace < 0 or semi < brace) else block(text, brace)
        text = text[:m.start()] + re.sub(r"[^\n]", " ", text[m.start():end]) + text[end:]
    return text


def sources(top):
    for d, dirs, files in os.walk(top):
        dirs[:] = [x for x in dirs if x not in ("target", ".git")]
        yield from (os.path.join(d, f) for f in sorted(files) if f.endswith(".rs"))


def line(text, at):
    return text.count("\n", 0, at) + 1


def macros(text):
    """Places in macros for other crates where `unsafe`, or an attribute that is as bad, stands. What exports a macro in another way than by
    `#[macro_export] macro_rules! name`, written out and outside of other macros, is refused, and macros 2.0 (`pub macro`) altogether."""
    text = bare(text)
    plain, within = {}, []
    for m in re.finditer(r"(#\[macro_export\b[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*)?\bmacro_rules!\s*(\w+)", text):
        end = block(text, m.end())
        within.append((m.end(), end))
        if m[1]:
            plain[m.start()] = m[2]
            if u := re.search(r"\b(?:unsafe|no_mangle|export_name|link_section|global_asm)\b", text[m.end():end]):
                yield line(text, m.end() + u.start()), f"{m[2]}! writes `{u[0]}` into the crate that uses it"
    for m in re.finditer(r"\bmacro_export\b", text):
        if m.start() - 2 not in plain or any(a < m.start() < b for a, b in within):
            yield line(text, m.start()), "`macro_export` in a way that this check doesn't understand"
    for m in re.finditer(r"\bpub\s+macro\s+(\w+)", text):
        yield line(text, m.start()), f"{m[1]}: a macro that this check doesn't understand"


def fs_doc(root, target):
    """rustdoc's view of snowglob-fs, as JSON."""
    env = {**os.environ, "RUSTC_BOOTSTRAP": "1", "CARGO_TARGET_DIR": target}
    cmd = ["cargo", "rustdoc", "-q", "--offline", "--locked", "-p", "snowglob-fs", "--lib", "--", "-Zunstable-options", "--output-format", "json",
           "--document-hidden-items", "--cap-lints", "allow"]
    subprocess.run(cmd, cwd=root, env=env, check=True)
    return json.load(open(f"{target}/doc/snowglob_fs.json"))


def quiet(root, target):
    """What snowglob-crystal may not name of snowglob-fs: the words of the functions that hand out a page, but the doors; and the traits whose
    methods have a page in them, which it may not implement. Also what was found, by `Owner::name`, for the message."""
    d = fs_doc(root, target)
    ix, paths = d["index"], d.get("paths", {})
    inner = lambda i: next(iter(ix[str(i)]["inner"].items())) if str(i) in ix else (None, None)
    memo = {}

    def page(t, out):
        """Does the type bring a page to whoever holds it? `out`: it is given to the caller (a result, or a slot behind `&mut` that the
        callee may fill); else the caller gives it, and only what comes back from it counts: what a callback is handed, or a trait object's."""
        if not isinstance(t, dict):
            return False
        (k, v), = t.items()
        if k == "raw_pointer":
            return out
        if k == "array":
            return out and v["type"] == {"primitive": "u8"} and v["len"] in ("4096", "PAGE_SIZE") or page(v["type"], out)
        if k == "borrowed_ref":
            # `&mut dyn Sink` is still called, not filled.
            called = next(iter(v["type"])) in ("dyn_trait", "impl_trait", "function_pointer") if isinstance(v["type"], dict) else False
            return page(v["type"], out or v["is_mutable"] and not called)
        if k == "slice":
            return page(v, out)
        if k == "tuple":
            return any(page(x, out) for x in v)
        if k in ("dyn_trait", "impl_trait"):
            bounds = v["traits"] if k == "dyn_trait" else [b["trait_bound"] for b in v if "trait_bound" in b]
            return any(bound(b["trait"], out) for b in bounds)
        if k == "function_pointer":
            sig = v["sig"]
            return page(sig["output"], True) if out else any(page(x, True) for _, x in sig["inputs"])
        if k == "qualified_path":
            return page(v["self_type"], out)
        if k == "resolved_path":
            info = paths.get(str(v["id"]), {})
            if info.get("path", [None])[0] == "snowglob_flake" and info["path"][-1] in ("Frame", "PageMap"):
                return out
            if v.get("args") and args(v["args"], out):
                return True
            return local(v["id"], out)
        return False

    def args(a, out):
        if a.get("angle_bracketed"):
            a = a["angle_bracketed"]
            return any(page(x["type"], out) for x in a["args"] if "type" in x) or \
                any(page(c.get("binding", {}).get("equality", {}).get("type"), out) for c in a.get("constraints", []))
        if a.get("parenthesized"):
            # Fn(..) -> ..: what comes back to the caller is its result if the caller calls it, else what it is handed.
            a = a["parenthesized"]
            return page(a.get("output"), True) if out else any(page(x, True) for x in a["inputs"])
        return False

    def bound(tr, out):
        return bool(tr.get("args")) and args(tr["args"], out) or local(tr["id"], out)

    def local(i, out):
        """A type or trait of snowglob-fs that brings a page: an alias of one, a public field, a variant; a trait whose methods return one
        (to whoever calls them) or are handed one (to whoever implements them)."""
        key = (str(i), out)
        if key in memo:
            return memo[key]
        memo[key] = False
        k, v = inner(i)
        if k == "type_alias":
            memo[key] = page(v["type"], out)
        elif k in ("struct", "enum", "union") and out:
            kv = v.get("kind")
            ids = kv["plain"]["fields"] if isinstance(kv, dict) and "plain" in kv else kv["tuple"] if isinstance(kv, dict) and "tuple" in kv else []
            memo[key] = any(field(f) for f in [f for f in ids if f is not None] + v.get("variants", [])) or any(assoc(x) for x in v.get("impls", []))
        elif k == "trait":
            fns = [inner(x)[1] for x in v["items"] if inner(x)[0] == "function"]
            memo[key] = any(page(f["sig"]["output"], True) if out else any(page(t, True) for _, t in f["sig"]["inputs"]) for f in fns)
        return memo[key]

    def assoc(i):
        """An impl of the type whose associated type brings a page: `type Item = Frame` of an iterator, `type Target = Frame` of a `Deref`."""
        k, v = inner(i)
        return k == "impl" and any(inner(x)[0] == "assoc_type" and page(inner(x)[1].get("type"), True) for x in v["items"])

    def field(f):
        k, v = inner(f)
        if k == "struct_field":
            return ix[str(f)]["visibility"] == "public" and page(v, True)
        if k == "variant":
            kv = v["kind"]
            ids = kv["tuple"] if isinstance(kv, dict) and "tuple" in kv else kv["struct"]["fields"] if isinstance(kv, dict) and "struct" in kv else []
            return any(page(inner(x)[1], True) for x in ids if x is not None)
        return False

    def generics(g):
        """A bound that has a page in it, either way: `T: From<Frame>` in a result, `F: FnMut(&Frame)` in a parameter."""
        bounds = [b["trait_bound"]["trait"] for p in g["params"] if "type" in p["kind"] for b in p["kind"]["type"]["bounds"] if "trait_bound" in b]
        bounds += [b["trait_bound"]["trait"] for w in g["where_predicates"] if "bound_predicate" in w for b in w["bound_predicate"]["bounds"]
                   if "trait_bound" in b]
        return any(bound(tr, True) or bound(tr, False) for tr in bounds)

    def fn_page(i):
        v = inner(i)[1]
        sig = v["sig"]
        return page(sig["output"], True) or generics(v["generics"]) or any(page(t, False) for _, t in sig["inputs"])

    owner = {}
    for i, it in ix.items():
        k, v = inner(i)
        if k == "impl":
            of = v["for"].get("resolved_path", {}).get("path") or "?"
            tr = v["trait"]["path"] if v.get("trait") else None
            for x in v["items"]:
                owner[str(x)] = tr or of
        elif k == "trait":
            for x in v["items"]:
                owner[str(x)] = it["name"]
    found, words = {}, set()
    for i, it in ix.items():
        k, v = inner(i)
        if it["crate_id"] != 0 or k != "function" or it["visibility"] not in ("public", "default"):
            continue
        if fn_page(i):
            found[f"{owner[i]}::{it['name']}" if i in owner else it["name"]] = it["name"]
    # A re-export under another name: the new name hands out the same.
    for i, it in ix.items():
        k, v = inner(i)
        if k == "use" and not v["is_glob"] and v["id"] is not None and inner(v["id"])[0] == "function" and fn_page(v["id"]):
            found[v["name"]] = v["name"]
    if not KNOWN <= set(found):
        raise SystemExit(f"surface.py: of snowglob-fs, {sorted(KNOWN - set(found))} were not found to hand out pages: the check is broken")
    doors = {n for q, n in found.items() if q in DOORS}
    words = {n for q, n in found.items() if q not in DOORS}
    traits = sorted(it["name"] for i, it in ix.items() if it["crate_id"] == 0 and inner(i)[0] == "trait" and local(i, False))
    return {"words": re.compile(r"\b(?:" + "|".join(sorted(words)) + r")\b"), "traits": traits, "found": found, "doors": doors - words}


def reach(name, text, refused):
    """What code of snowglob-crystal, already without its strings, names and may not. `refused`: see `quiet`."""
    bad = [f"{name}:{line(text, m.start())}: `{m[0]}`: the engine doesn't hear who has the page then" for m in refused["words"].finditer(text)]
    for t in refused["traits"]:
        for m in re.finditer(r"\bimpl\b[^{;]*?\b" + t + r"\b[^{;]*?\bfor\b", text):
            bad.append(f"{name}:{line(text, m.start())}: implements `{t}`: snowglob-fs would hand it pages, and the engine wouldn't hear of it")
    for m in re.finditer(r"\bsnowglob_flurry\b", text):
        rest = text[m.end():]
        to = rest[: rest.find(";") if re.match(r"::\s*\{", rest) else 60]
        if not re.match(r"::\s*(?:\{|(?!host\b)[a-zA-Z_]\w*)", rest) or re.match(r"::\s*\{", rest) and re.search(r"\bhost\b|\bself\b|\*", to):
            bad.append(f"{name}:{line(text, m.start())}: `snowglob_flurry{' '.join(to.split())[:40]}`: `host` is for whoever starts the machines")
    return bad


def feature_args(feature):
    """The arguments of cargo for a build with `feature`, or with none for ""."""
    return f" --features {feature}" if feature else ""


def expanded(root, target, features, refused):
    """The same of snowglob-crystal as the compiler has it when all macros are gone, wherever they came from and however they were exported."""
    bad = []
    env = {**os.environ, "RUSTC_BOOTSTRAP": "1", "CARGO_TARGET_DIR": target}
    for feature in features:
        cmd = f"cargo rustc -q --offline --locked -p snowglob-crystal --lib{feature_args(feature)} -- -Zunpretty=expanded --cap-lints allow"
        text = subprocess.run(cmd.split(), cwd=root, env=env, check=True, stdout=subprocess.PIPE).stdout.decode()
        text = DERIVED.sub(lambda m: re.sub(r"[^\n]", " ", m[0]), bare(text))
        name = f"snowglob-crystal, expanded, {feature or 'default'}"
        if len(re.findall(r"\bfn\b", text)) < 1000:
            bad.append(f"{name}: hardly any code: the check is broken")
        for m in re.finditer(r"\b(?:unsafe|no_mangle|export_name|link_section|global_asm)\b", text):
            within = re.findall(r"\bfn\s+(\w+)", text[:m.start()])
            bad.append(f"{name}: `{' '.join(text[m.start():m.start() + 60].split())}`, after fn {within[-1] if within else '?'}: a macro wrote it")
        bad += reach(name, text, refused)
    return bad


def resolved(root, target, features):
    """What snowglob-crystal uses of the standard library, by full paths: the compiler has resolved every import, renaming and macro."""
    bad = []
    env = {**os.environ, "RUSTC_BOOTSTRAP": "1", "CARGO_TARGET_DIR": target}
    for feature in features:
        cmd = (f"cargo rustc -q --offline --locked -p snowglob-crystal --lib{feature_args(feature)} -- "
               "-Zunpretty=mir -Ztrim-diagnostic-paths=no -Zmir-opt-level=0 --cap-lints allow")
        text = subprocess.run(cmd.split(), cwd=root, env=env, check=True, stdout=subprocess.PIPE).stdout.decode()
        text = re.sub(r''''(?:\\.|[^'\\])'|"(?:\\.|[^"\\\n])*"''', '""', text)
        name, last, seen = f"snowglob-crystal, resolved, {feature or 'default'}", "?", {}
        for m in re.finditer(r"^(?:fn|const|static(?: mut)?) ([^\n]*?)(?:\(|: |\s*=)|(?<![\w:])(?:std|core|alloc)::(\w+)(?:::(\w+))?", text, re.M):
            if m[1]:
                last = m[1]
            elif m[2] not in STD and m[3] not in ITEMS.get(m[2], ()):
                seen.setdefault(m[0], last)
        # A default is not written: these have the host's random numbers in them.
        for m in re.finditer(r"\bHash(?:Map|Set)(?:::)?<", text):
            deep, end = 1, m.end()
            while deep:
                deep, end = deep + (text[end] == "<") - (text[end] == ">" and text[end - 1] != "-"), end + 1
            if "BuildHasherDefault<" not in text[m.end():end]:
                fns = re.findall(r"^(?:fn|const|static(?: mut)?) ([^\n]*?)(?:\(|: )", text[:m.start()], re.M)
                bad.append(f"{name}: `{text[m.start():end]}` in {fns[-1] if fns else '?'}: with a random hash")
                break
        bad += [f"{name}: `{what}` in {where}: not among what it may use of the standard library" for what, where in seen.items()]
        if text.count("std::vec::Vec") < 1000:
            bad.append(f"{name}: hardly any code: the check is broken")
    return bad


def code(root, target=None, refused=None):
    bad = []
    target = target or os.environ.get("CARGO_TARGET_DIR") or f"{root}/target"
    refused = refused or quiet(root, target)
    meta = json.loads(subprocess.run(["cargo", "metadata", "--format-version=1", "--offline", "--locked", "--filter-platform=x86_64-unknown-linux-gnu"], cwd=root, check=True, stdout=subprocess.PIPE).stdout)
    packs, nodes = {p["id"]: p for p in meta["packages"]}, {n["id"]: n for n in meta["resolve"]["nodes"]}
    linux = next(i for i, p in packs.items() if p["name"] == "snowglob-crystal")
    direct = {d["name"] for d in packs[linux]["dependencies"] if d["kind"] != "dev"}
    bad += [f"crates/crystal/Cargo.toml: {d} is not one of {', '.join(sorted(DEPENDS))}" for d in sorted(direct - DEPENDS)]
    if any("custom-build" in t["kind"] for t in packs[linux]["targets"]):
        bad.append("crates/crystal has a build script")
    seen, todo = set(), [linux]
    while todo:
        if (i := todo.pop()) not in seen:
            seen.add(i)
            todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
    names = {packs[i]["name"] for i in seen}
    bad += [f"{n} is a new crate below snowglob-crystal: not in BUILT" for n in sorted(names - BUILT)] + [f"{n} is gone: take it out of BUILT" for n in sorted(BUILT - names)]
    looked = 0
    for p in (packs[i] for i in sorted(seen)):
        top = os.path.dirname(p["manifest_path"])
        if any("proc-macro" in t["kind"] for t in p["targets"]) and p["name"] not in EXPAND:
            bad.append(f"{p['name']}: runs code in the compiler, and is not in EXPAND")
        for f in sources(top):
            looked += 1
            text = open(f, encoding="utf8", errors="replace").read()
            bad += [f"{os.path.relpath(f, root) if f.startswith(root) else p['name'] + f[len(top):]}:{n}: {w}" for n, w in macros(text)]
    if looked < 50:
        bad.append(f"only {looked} files were found: the check is broken")
    if not re.search(r"^#!\[forbid\(unsafe_code\)\]", open(f"{root}/{LINUX}/lib.rs").read(), re.M):
        bad.append(f"{LINUX}/lib.rs doesn't forbid unsafe code")
    for f in sources(f"{root}/{LINUX}"):
        bad += reach(os.path.relpath(f, root), product(open(f).read()), refused)
    return bad


def surface(root, target):
    """The public items of snowglob-flurry, without `host`, as rustdoc finds them, including local re-exports."""
    env = {**os.environ, "RUSTC_BOOTSTRAP": "1", "CARGO_TARGET_DIR": target}

    def rustdoc(package):
        cmd = ["cargo", "rustdoc", "-q", "--offline", "--locked", "-p", package, "--lib", "--", "-Zunstable-options",
               "--output-format", "json", "--document-hidden-items", "--cap-lints", "allow"]
        subprocess.run(cmd, cwd=root, env=env, check=True)
        return json.load(open(f"{target}/doc/{package.replace('-', '_')}.json"))

    def kind(d, i):
        return next(iter(d["index"][str(i)]["inner"].items()))

    main = rustdoc("snowglob-flurry")
    docs, out, seen = {}, set(), set()
    host = {str(i) for i in kind(main, main["root"])[1]["items"] if main["index"][str(i)]["name"] == "host"}

    def external(d, i):
        info = d.get("paths", {}).get(str(i))
        if not info or not info["path"] or not info["path"][0].startswith("snowglob_"):
            return None
        name = info["path"][0]
        if name not in docs:
            docs[name] = rustdoc(name.replace("_", "-"))
        ed = docs[name]
        found = next((x for x, p in ed.get("paths", {}).items() if p["crate_id"] == 0 and p["path"] == info["path"]), None)
        return ed, found

    def fields(d, v, q):
        ix = d["index"]
        k = v["kind"]
        ids = k["plain"]["fields"] if isinstance(k, dict) and "plain" in k else k["tuple"] if isinstance(k, dict) and "tuple" in k else []
        out.update(f"{q}.{ix[str(f)]['name']}" for f in ids if f is not None and ix[str(f)]["visibility"] == "public")

    def item(d, i, pre):
        ix = d["index"]
        i = str(i)
        if i not in ix or d is main and i in host:
            return
        (k, v), n = kind(d, i), ix[i]["name"]
        if k == "use":
            t = v["id"]
            if t is None or str(t) not in ix:
                loaded = external(d, t) if t is not None else None
                if loaded and loaded[1] is not None:
                    ed, x = loaded
                    if v["is_glob"]:
                        for y in kind(ed, x)[1].get("items") or kind(ed, x)[1].get("variants", []):
                            item(ed, y, pre)
                    else:
                        item(ed, x, pre)
                elif not v["source"].startswith("crate::") or not v["is_glob"]:
                    out.add("::".join([*pre, v["name"]]))
            elif v["is_glob"]:
                for x in kind(d, t)[1].get("items") or kind(d, t)[1].get("variants", []):
                    item(d, x, pre)
            else:
                item(d, t, pre)
            return
        key = id(d), i
        if key in seen:
            return
        seen.add(key)
        if k == "module":
            for x in v["items"]:
                item(d, x, pre + [n])
            return
        q = "::".join([*pre, n + "!" * (k in ("macro", "proc_macro"))])
        out.add(q)
        if k == "struct":
            fields(d, v, q)
        for im in v.get("impls", []) if k in ("struct", "enum", "union") else []:
            iv = ix.get(str(im), {}).get("inner", {}).get("impl")
            if not iv or iv["is_synthetic"] or iv["blanket_impl"]:
                continue
            if not iv["trait"]:
                out.update(f"{q}::{ix[str(x)]['name']}" for x in iv["items"] if ix[str(x)]["visibility"] == "public")
            elif (t := iv["trait"]["path"].split("::")[-1]) not in PLAIN:
                out.add(f"{q}: {t}")
        if k == "trait":
            out.update(f"{q}::{ix[str(x)]['name']}" for x in v["items"])

    for x in kind(main, main["root"])[1]["items"]:
        item(main, x, [])
    return out


def listed(root):
    """The first cell of each row: `path::{a, b}` and `path.{a, b}` mean one item each."""
    got, bad = set(), []
    for n, row in enumerate(open(f"{root}/{LIST}"), 1):
        cells = [c.strip() for c in row.strip().strip("|").split("|")]
        if not row.startswith("| `"):
            continue
        if len(cells) < 2 or len(cells[1]) < 5:
            bad.append(f"{LIST}:{n}: no reason")
        for c in re.findall(r"`([^`]+)`", cells[0]):
            m = re.fullmatch(r"(.*)\{(.*)\}", c)
            for i in [m[1] + x.strip() for x in m[2].split(",")] if m else [c]:
                if i in got:
                    bad.append(f"{LIST}:{n}: {i} is there twice")
                got.add(i)
    return got, bad


def check(root, target, features=("", "hostile")):
    """One finding after the other, the quick rules first."""
    try:
        refused = quiet(root, target)
    except subprocess.CalledProcessError:
        yield "snowglob-fs doesn't build"
        return
    yield from code(root, target, refused)
    want, bad = listed(root)
    yield from bad
    try:
        have = surface(root, target)
    except subprocess.CalledProcessError:
        yield "snowglob-flurry doesn't build"
    else:
        yield from (f"{i}: public in crates/flurry, and not in {LIST}: say there why any use of it is safe, or make it pub(crate)" for i in sorted(have - want))
        yield from (f"{LIST}: {i} is not public in crates/flurry any more" for i in sorted(want - have))
        if len(have) < 100:
            yield f"only {len(have)} public items were found: the check is broken"
    try:
        yield from expanded(root, target, features, refused)
        yield from resolved(root, target, features)
    except subprocess.CalledProcessError:
        yield "snowglob-crystal doesn't build"


# (what, file, text there, instead, what must be said, files beside it, lines at the end of snowglob-crystal)
PLANTS = [
    ("unsafe in an exported macro", "crates/flurry/src/util.rs", "impl $crate::util::Codec for $n {", "impl $crate::util::Codec for $n { fn x() { unsafe { f() } }", "codec! writes `unsafe`"),
    ("a new exported macro", "crates/fs/src/lib.rs", "use dir::Dir;", "use dir::Dir;\n/// `unsafe`\n#[macro_export]\nmacro_rules! peek { ($p:expr) => { unsafe { *$p } }; }", "peek! writes `unsafe`"),
    ("a macro exported by cfg_attr", "crates/fs/src/lib.rs", "use dir::Dir;", "use dir::Dir;\n#[cfg_attr(all(), macro_export)]\nmacro_rules! peek { ($p:expr) => { unsafe { *($p as *const u8) } }; }", "in a way that this check"),
    ("a macro exported by a macro", "crates/fs/src/lib.rs", "use dir::Dir;", "use dir::Dir;\nmacro_rules! gen { ($u:tt) => { #[macro_export] macro_rules! peek { () => { $u { f() } }; } }; }\ngen!(unsafe);", "in a way that this check"),
    ("unsafe between two strings", "crates/fs/src/lib.rs", "use dir::Dir;", "use dir::Dir;\n#[macro_export]\nmacro_rules! peek { ($p:expr) => { (\"a\", unsafe { *$p }, \"b\") }; }", "peek! writes `unsafe`"),
    ("a file of the host between two strings", LINUX + "/turn.rs", "use crate::smp::{", "fn f() { let _ = (\"a\", std::fs::read(\"/\"), \"b\"); }\nuse crate::smp::{", "`std::fs::read` in turn::f: not among"),
    ("unsafe that only the compiler sees", "crates/fs/src/lib.rs", "use dir::Dir;", "use dir::Dir;\ninclude!(\"peek.txt\");", "a macro wrote it",
     {"crates/fs/src/peek.txt": "#[macro_export]\nmacro_rules! peek { ($p:expr) => { unsafe { *($p as *const u8) } }; }\n"}, "pub fn peek(a: usize) -> u8 { snowglob_fs::peek!(a) }\n"),
    ("another dependency", "crates/crystal/Cargo.toml", "[dependencies]\n", "[dependencies]\nsnowglob-flake.workspace = true\n", "snowglob-flake is not one of"),
    ("unsafe allowed", LINUX + "/lib.rs", "#![forbid(unsafe_code)]", "#![deny(unsafe_code)]", "doesn't forbid unsafe"),
    ("a switch of the host", LINUX + "/turn.rs", "use crate::smp::{", "use snowglob_flurry::host::NCPU;\nuse crate::smp::{", "`host` is for whoever"),
    ("the same, in braces", LINUX + "/turn.rs", "use crate::smp::{", "use snowglob_flurry::{host as h, mm};\nuse crate::smp::{", "`host` is for whoever"),
    ("a file of the host", LINUX + "/turn.rs", "use crate::smp::{", "fn f() { let _ = std::fs::write(\"/proc/self/mem\", b\"\"); }\nuse crate::smp::{", "`std::fs::write` in turn::f: not among"),
    ("a thread by a glob", LINUX + "/turn.rs", "use crate::smp::{", "use std::*;\nfn f() { let _ = thread::scope(|s| s.spawn(|| 1).join()); }\nuse crate::smp::{", "`std::thread::scope` in turn::f: not among"),
    ("a thread under another name", LINUX + "/turn.rs", "use crate::smp::{", "use std::{self as h};\nfn f() { let _ = h::thread::Builder::new(); }\nuse crate::smp::{", "`std::thread::Builder` in turn::f: not among"),
    ("a pointer to it", LINUX + "/turn.rs", "use crate::smp::{", "const F: fn(std::time::Duration) = std::thread::sleep;\nuse crate::smp::{", "`std::thread::sleep` in turn::F: not among"),
    ("a file of the host by a path", LINUX + "/turn.rs", "use crate::smp::{", "fn f() -> bool { std::path::Path::new(\"/etc/shadow\").exists() }\nuse crate::smp::{", "`std::path::Path` in turn::f: not among"),
    ("a socket of the host, by a trait", LINUX + "/turn.rs", "use crate::smp::{", "fn f(b: &mut Box<dyn std::io::Read>) { let _ = b.read(&mut []); }\nuse crate::smp::{", "`std::io::Read` in turn::f: not among"),
    ("a thread by a macro of another crate", "crates/fs/src/lib.rs", "use dir::Dir;", "use dir::Dir;\n#[macro_export]\nmacro_rules! peek { () => { std::thread::spawn(|| 1) }; }", "`std::thread::spawn` in peek: not among",
     {}, "pub fn peek() { let _ = snowglob_fs::peek!(); }\n"),
    ("a thread between two quotes", LINUX + "/turn.rs", "use crate::smp::{", "fn g(_: char, _: fn(), _: &str) {}\nfn f() { g('\"', std::thread::yield_now, \"b\") }\nuse crate::smp::{", "`std::thread::yield_now` in turn::f: not among"),
    ("the host's time", LINUX + "/turn.rs", "use crate::smp::{", "fn f() -> std::time::SystemTime { std::time::SystemTime::now() }\nuse crate::smp::{", "`std::time::SystemTime` in turn::f: not among"),
    ("the host's random numbers", LINUX + "/turn.rs", "use crate::smp::{", "fn f() -> usize { std::collections::HashMap::<u8, u8>::new().len() }\nuse crate::smp::{", "in turn::f: with a random hash"),
    ("a page behind the engine's back", LINUX + "/turn.rs", "use crate::smp::{", "fn f(m: &Machine) { let _ = Fs::map_of(&m.fs, 1); }\nuse crate::smp::{", "doesn't hear"),
    ("the same under a new name", "crates/fs/src/lib.rs", "    pub fn map_of(", "    pub fn planted_frame(&self, ino: Ino, idx: u64) -> Option<Frame> {\n        self.map_of(ino)?.get(idx).cloned()\n    }\n    pub fn map_of(", "`planted_frame`: the engine doesn't hear",
     {}, "pub fn planted(m: &Machine) -> bool { m.fs.planted_frame(1, 0).is_some() }\n"),
    # The ways around a list of names that a reading of the signatures in the text didn't see; each is found by rustdoc's types.
    ("a page behind a type alias", "crates/fs/src/lib.rs", "use dir::Dir;", "use dir::Dir;\npub type PlantedPg = Frame;\npub fn planted_a(fs: &Fs, ino: Ino) -> Option<PlantedPg> { fs.map_of(ino)?.get(0).cloned() }",
     "`planted_a`: the engine doesn't hear", {}, "pub fn planted(m: &Machine) -> bool { snowglob_fs::planted_a(&m.fs, 1).is_some() }\n"),
    ("a page in a wrapper", "crates/fs/src/lib.rs", "use dir::Dir;", "use dir::Dir;\npub struct PlantedHeld(pub Frame);\npub fn planted_b(fs: &Fs, ino: Ino) -> Option<PlantedHeld> { fs.map_of(ino)?.get(0).cloned().map(PlantedHeld) }",
     "`planted_b`: the engine doesn't hear", {}, "pub fn planted(m: &Machine) -> bool { snowglob_fs::planted_b(&m.fs, 1).map(|h| h.0).is_some() }\n"),
    ("a page as a generic result", "crates/fs/src/lib.rs", "use dir::Dir;", "use dir::Dir;\npub fn planted_c<T: From<Frame>>(fs: &Fs, ino: Ino) -> Option<T> { fs.map_of(ino)?.get(0).cloned().map(T::from) }",
     "`planted_c`: the engine doesn't hear", {},
     "pub fn planted(m: &Machine) -> bool { let f: Option<snowglob_flurry::mem::Frame> = snowglob_fs::planted_c(&m.fs, 1); f.is_some() }\n"),
    ("a page handed to a callback", "crates/fs/src/lib.rs", "use dir::Dir;", "use dir::Dir;\npub fn planted_d(fs: &Fs, ino: Ino, f: &mut dyn FnMut(&Frame)) { if let Some(p) = fs.map_of(ino).and_then(|m| m.get(0)) { f(p) } }",
     "`planted_d`: the engine doesn't hear", {},
     "pub fn planted(m: &Machine) -> bool { let mut k = None; snowglob_fs::planted_d(&m.fs, 1, &mut |f| k = Some(f.clone())); k.is_some() }\n"),
    ("a page from a trait's method", "crates/fs/src/lib.rs", "use dir::Dir;", "use dir::Dir;\npub trait PlantedT { fn planted_e(&self, ino: Ino) -> Option<Frame>; }\nimpl PlantedT for Fs { fn planted_e(&self, ino: Ino) -> Option<Frame> { self.map_of(ino)?.get(0).cloned() } }",
     "`planted_e`: the engine doesn't hear", {}, "pub fn planted(m: &Machine) -> bool { use snowglob_fs::PlantedT; m.fs.planted_e(1).is_some() }\n"),
    ("a page from an iterator of snowglob-fs", "crates/fs/src/lib.rs", "use dir::Dir;", "use dir::Dir;\npub struct PlantedIt(Option<Frame>);\nimpl Iterator for PlantedIt { type Item = Frame; fn next(&mut self) -> Option<Self::Item> { self.0.take() } }\npub fn planted_k(fs: &Fs, ino: Ino) -> PlantedIt { PlantedIt(fs.map_of(ino).and_then(|m| m.get(0).cloned())) }",
     "`planted_k`: the engine doesn't hear", {}, "pub fn planted(m: &Machine) -> bool { snowglob_fs::planted_k(&m.fs, 1).next().is_some() }\n"),
    ("a page behind a Deref", "crates/fs/src/lib.rs", "use dir::Dir;", "use dir::Dir;\npub struct PlantedW(Frame);\nimpl std::ops::Deref for PlantedW { type Target = Frame; fn deref(&self) -> &Self::Target { &self.0 } }\npub fn planted_l(fs: &Fs, ino: Ino) -> Option<PlantedW> { fs.map_of(ino)?.get(0).cloned().map(PlantedW) }",
     "`planted_l`: the engine doesn't hear", {}, "pub fn planted(m: &Machine) -> bool { snowglob_fs::planted_l(&m.fs, 1).map(|w| (*w).clone()).is_some() }\n"),
    ("a re-export under another name", "crates/fs/src/lib.rs", "use dir::Dir;", "use dir::Dir;\npub use codec::decode_page_map as planted_g;",
     "`planted_g`: the engine doesn't hear", {}, "pub fn planted() -> usize { snowglob_fs::planted_g as usize }\n"),
    ("a sink of snowglob-crystal's own", LINUX + "/lib.rs", "#![forbid(unsafe_code)]", "#![forbid(unsafe_code)]", "implements `PageSink`", {},
     "struct PlantedSink;\nimpl PageSink for PlantedSink {\n    fn page(&mut self, _: &snowglob_flurry::mem::Frame) -> u64 { 0 }\n}\n"),
    ("a method of a re-exported type", "crates/flake/src/arena.rs", "    pub fn index(&self) -> u32 {", "    pub fn planted(&self) -> u32 { self.0 }\n    pub fn index(&self) -> u32 {", "mem::Frame::planted: public in crates/flurry"),
    ("a page read without its contract", LINUX + "/turn.rs", "use crate::smp::{", "fn f(f: &snowglob_flurry::mem::Frame) { let _ = f.bytes(); }\nuse crate::smp::{", "snowglob-crystal doesn't build"),
    ("a private field made public", "crates/flurry/src/hands.rs", "    cpu: &'a mut Cpu,\n    slots:", "    pub cpu: &'a mut Cpu,\n    slots:", "hands::Hands.cpu: public"),
    ("a private function made public", "crates/flurry/src/hands.rs", "pub(crate) fn reap(", "pub fn reap(", "hands::Hands::reap: public"),
    ("a private module made public", "crates/flurry/src/lib.rs", "\nmod native;", "\npub mod native;", "public in crates/flurry"),
    ("a reason for what is gone", LIST, "\n| `", "\n| `mm::Gone` | nothing, it isn't there |\n| `", "mm::Gone is not public"),
]


def plant():
    wrong = 0
    with tempfile.TemporaryDirectory() as t:
        copy = f"{t}/snowglob"
        keep = lambda d, names: [n for n in names if n in ("target", "node_modules", ".git")]
        os.mkdir(copy)
        for n in ("crates", "Cargo.toml", "Cargo.lock"):
            (shutil.copytree if os.path.isdir(f"{ROOT}/{n}") else shutil.copy)(f"{ROOT}/{n}", f"{copy}/{n}", **({"ignore": keep} if os.path.isdir(f"{ROOT}/{n}") else {}))
        for n in re.findall(r'"([\w/-]+)"', re.search(r"members\s*=\s*\[(.*?)\]", open(f"{ROOT}/Cargo.toml").read(), re.S)[1]):
            if not os.path.exists(f"{copy}/{n}"):
                shutil.copytree(f"{ROOT}/{n}", f"{copy}/{n}", ignore=keep)
        run = lambda: check(copy, f"{t}/target", ("",))
        if left := list(run()):
            print("error: the copy without a fault:", *left[:5], sep="\n  ")
            return 1
        for what, file, old, new, said, *more in PLANTS:
            beside, last = more or ({}, "")
            f = f"{copy}/{file}"
            text = open(f).read()
            if old not in text:
                print(f"error: {what}: nothing to plant it in, {file}")
                wrong += 1
                continue
            open(f, "w").write(text.replace(old, new, 1))
            for n, t2 in beside.items():
                open(f"{copy}/{n}", "w").write(t2)
            lib = f"{copy}/{LINUX}/lib.rs"
            before = open(lib).read()
            if last:
                open(lib, "w").write(before + last)
            lock = open(f"{copy}/Cargo.lock").read()
            if file.endswith("Cargo.toml"):
                subprocess.run(["cargo", "metadata", "--format-version=1", "--offline", "--filter-platform=x86_64-unknown-linux-gnu"], cwd=copy, check=True, stdout=subprocess.DEVNULL)
            found = []
            ok = any(said in b for b in run() if not found.append(b))
            if last:
                open(lib, "w").write(before)
            for n in beside:
                os.remove(f"{copy}/{n}")
            open(f, "w").write(text)
            open(f"{copy}/Cargo.lock", "w").write(lock)
            wrong += not ok
            print(f"{'ok' if ok else 'NOT FOUND'}: {what}" + ("" if ok else f": {found[:3]}"))
    return wrong


if __name__ == "__main__":
    os.chdir(ROOT)
    if sys.argv[1:] == ["--plant"]:
        sys.exit(1 if plant() else 0)
    if sys.argv[1:]:
        sys.exit(__doc__)
    bad = list(check(ROOT, os.environ.get("CARGO_TARGET_DIR", f"{ROOT}/target")))
    print(*bad, sep="\n")
    if bad:
        sys.exit(1)
    print(f"ok: what Linux can reach of the engine is what {LIST} lists")
