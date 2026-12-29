#!/usr/bin/env python3
"""Which linux/riscv64 images exist and which ISA their ELF files ask for.

usage: survey.py REPO[:TAG]... > survey.jsonl

Streams the layers of one platform manifest (nothing is stored) and reads every ELF file:
Tag_RISCV_arch from .riscv.attributes, e_flags, interpreter, and for Go binaries GORISCV64.
Attributes say what the compiler was allowed to emit. They do not cover code that is selected at run
time, hand-written assembly with `.option arch`, or JIT output, so `smoke.py` checks by running too.
"""
import collections, gzip, hashlib, io, json, os, re, struct, sys, tarfile, urllib.request
from concurrent.futures import ThreadPoolExecutor

ACCEPT = ("application/vnd.oci.image.index.v1+json, application/vnd.oci.image.manifest.v1+json, "
          "application/vnd.docker.distribution.manifest.v2+json, application/vnd.docker.distribution.manifest.list.v2+json")
# Beyond these an ELF file needs more than mote's CPU (RV64GC + Zba, Zbb, Zbs, plus what G implies).
GC = {"i", "m", "a", "f", "d", "c", "zicsr", "zifencei", "zmmul", "zaamo", "zalrsc", "zca", "zcd", "zicntr", "zihpm"}
B = {"zba", "zbb", "zbs", "b"}


def attributes(sec):
    """Tag_RISCV_arch of a .riscv.attributes section, or None."""
    if sec[:1] != b"A":
        return None
    p = 1
    while p + 4 < len(sec):
        n = struct.unpack_from("<I", sec, p)[0]
        end, q = p + n, sec.find(b"\0", p + 4) + 1
        if n < 5 or q == 0:
            return None
        q += 5  # Tag_File and its size
        while q < min(end, len(sec)):
            tag = shift = 0
            while q < len(sec):
                c = sec[q]; q += 1
                tag |= (c & 127) << shift; shift += 7
                if c < 128:
                    break
            if tag & 1:
                e = sec.find(b"\0", q)
                if e < 0:
                    return None
                if tag == 5:
                    return sec[q:e].decode("ascii", "replace")
                q = e + 1
            else:
                while q < len(sec) and sec[q] >= 128:
                    q += 1
                q += 1
        p = end
    return None


def elf(b):
    """(arch string or None, interpreter, kind) of an ELF image, or None if it is not riscv64."""
    if b[:5] != b"\x7fELF\x02" or len(b) < 64 or struct.unpack_from("<H", b, 18)[0] != 243:
        return None
    phoff, shoff = struct.unpack_from("<QQ", b, 32)
    phn, phs = struct.unpack_from("<H", b, 56)[0], struct.unpack_from("<H", b, 54)[0]
    arch = interp = None
    for i in range(phn):
        at = phoff + i * phs
        if at + 56 > len(b):
            break
        ty, _, off, _, _, size = struct.unpack_from("<IIQQQQ", b, at)
        if ty == 3:
            interp = b[off:off + size].rstrip(b"\0").decode("ascii", "replace")
        elif ty == 0x70000003:  # PT_RISCV_ATTRIBUTES
            arch = attributes(b[off:off + size])
    shn, shs = struct.unpack_from("<H", b, 60)[0], struct.unpack_from("<H", b, 58)[0]
    if arch is None and shoff:
        for i in range(shn):
            at = shoff + i * shs
            if at + 64 > len(b):
                break
            if struct.unpack_from("<I", b, at + 4)[0] == 0x70000003:
                off, size = struct.unpack_from("<QQ", b, at + 24)
                arch = attributes(b[off:off + size])
    go = re.search(rb"GORISCV64=(\w+)", b) if b.find(b"\xff Go buildinf:") >= 0 else None
    if go or b.find(b"\xff Go buildinf:") >= 0:
        return arch or "go:" + (go[1].decode() if go else "rva20u64"), interp, "go"
    return arch, interp, "elf"


def exts(arch):
    if arch.startswith("go:"):
        return {"go:rva20u64": GC, "go:rva22u64": GC | B}.get(arch, GC | B | {"v"})
    out, parts = set(), arch.split("_")
    out |= {c for c in re.sub(r"\d+p\d+", "", parts[0][4:])}
    return out | {re.sub(r"\d+p\d+$", "", p) for p in parts[1:]}


def level(e):
    if e <= GC:
        return "RV64GC"
    if e <= GC | B:
        return "RV64GC+Zba/Zbb/Zbs"
    return "RVA23 (needs V)" if "v" in e else "RVA22-like: +" + ",".join(sorted(e - GC - B))


def classify(r):
    """Adds `level`, what the whole image was compiled for, and `selected`, single files whose attributes name more:
    libraries that contain, say, vector routines and choose at run time. A level needs 5 % of the files."""
    known = {a: n for a, n in r["arch"].items() if a != "none"}
    main = {a for a, n in known.items() if n * 20 >= r["elf_files"]} or set(known)
    need = set().union(*map(exts, main))
    r["level"] = level(need) if known else "unknown (no attributes)"
    r["selected"] = {r["first"][a]: sorted(exts(a) - need - GC) for a in known if a not in main and exts(a) - need - GC}
    return r


def registry(repo, token={}):
    def get(kind, ref):
        if repo not in token:
            u = f"https://auth.docker.io/token?service=registry.docker.io&scope=repository:{repo}:pull"
            token[repo] = json.load(urllib.request.urlopen(u, timeout=60))["token"]
        return urllib.request.urlopen(urllib.request.Request(
            f"https://registry-1.docker.io/v2/{repo}/{kind}/{ref}",
            headers={"Authorization": "Bearer " + token[repo], "Accept": ACCEPT}), timeout=300)
    return get


def survey(name):
    ref, tag = name.split(":") if ":" in name else (name, "latest")
    get = registry(ref if "/" in ref else "library/" + ref)
    out = {"image": f"{ref}:{tag}"}
    try:
        idx = json.load(get("manifests", tag))
        d = [m["digest"] for m in idx.get("manifests", []) if m["platform"]["architecture"] == "riscv64"]
        if not d:
            return {**out, "riscv64": False}
        man = json.load(get("manifests", d[0]))
        cfg = json.load(get("blobs", man["config"]["digest"]))["config"]
        arch, by, files, os_id = collections.Counter(), {}, 0, None
        for l in man["layers"]:
            raw = get("blobs", l["digest"]).read()
            if hashlib.sha256(raw).hexdigest() != l["digest"].split(":")[1]:
                raise ValueError("layer digest mismatch")
            with tarfile.open(fileobj=io.BytesIO(raw), mode="r|*") as t:
                for m in t:
                    if m.name.endswith("os-release") and m.isfile():
                        x = t.extractfile(m).read().decode()
                        os_id = (re.search(r'PRETTY_NAME="?([^"\n]*)', x) or [0, None])[1]
                        continue
                    if not m.isfile() or m.size < 64 or re.search(r"\.(py|js|h|o|a|html|json|txt)$", m.name):
                        continue
                    f = t.extractfile(m)
                    head = f.read(20)
                    if head[:4] != b"\x7fELF":
                        continue
                    e = elf(head + f.read())
                    if e:
                        files += 1
                        a = e[0] or "none"
                        arch[a] += 1
                        by.setdefault(a, m.name)
        return classify({**out, "riscv64": True, "manifest": d[0], "os": os_id, "mb": sum(l["size"] for l in man["layers"]) // 10**6,
                         "elf_files": files, "arch": dict(arch.most_common()), "first": by,
                         "entrypoint": cfg.get("Entrypoint"), "cmd": cfg.get("Cmd")})
    except Exception as e:
        return {**out, "error": f"{type(e).__name__}: {e}"}


if __name__ == "__main__":
    with ThreadPoolExecutor(3) as ex:
        for r in ex.map(survey, sys.argv[1:]):
            print(json.dumps(r), flush=True)
