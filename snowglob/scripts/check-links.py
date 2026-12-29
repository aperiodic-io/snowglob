#!/usr/bin/env python3
"""Check relative links and anchors in the Markdown files below a directory. No network access."""
import os, re, sys
from urllib.parse import unquote

SKIP = {"target", "node_modules", ".git", ".data"}
FENCE = re.compile(r"^ *(```|~~~).*?^ *\1", re.S | re.M)
LINK = re.compile(r"\]\(\s*<?([^)\s>]+)>?(?:\s+\"[^\"]*\")?\s*\)|^\s*\[[^\]]+\]:\s+<?(\S+?)>?\s*$", re.M)


def anchors(text):
    seen, out = {}, set()
    for h in re.findall(r"^#{1,6}\s+(.*?)\s*#*$", FENCE.sub("", text), re.M):
        h = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", h)
        a = re.sub(r"[^\w\- ]", "", h.lower()).replace(" ", "-")
        n = seen.get(a, 0)
        seen[a] = n + 1
        out.add(a if n == 0 else f"{a}-{n}")
    return out | set(re.findall(r"<a\s+(?:id|name)=\"([^\"]+)\"", text))


def main(root):
    bad = files = links = 0
    for d, subs, names in os.walk(root):
        subs[:] = [s for s in subs if s not in SKIP and not s.startswith("target")]
        for name in names:
            if not name.endswith(".md"):
                continue
            path = os.path.join(d, name)
            text = open(path, encoding="utf-8").read()
            files += 1
            # Blank code out, keeping line numbers.
            blank = lambda m: re.sub(r"[^\n]", " ", m.group())
            prose = re.sub(r"`[^`\n]*`", blank, FENCE.sub(blank, text))
            for m in LINK.finditer(prose):
                url = unquote(m.group(1) or m.group(2))
                if re.match(r"[a-z][a-z0-9+.-]*:|//", url):
                    continue
                links += 1
                file, _, frag = url.partition("#")
                to = os.path.normpath(os.path.join(d, file)) if file else path
                why = None
                if not os.path.exists(to):
                    why = "no such file"
                elif frag and to.endswith(".md") and frag.lower() not in anchors(open(to, encoding="utf-8").read()):
                    why = "no such heading"
                if why:
                    bad += 1
                    print(f"{path}:{text[:m.start()].count(chr(10)) + 1}: {url}: {why}")
    print(f"{links} relative links in {files} files, {bad} broken")
    return bad > 0


sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else "."))
