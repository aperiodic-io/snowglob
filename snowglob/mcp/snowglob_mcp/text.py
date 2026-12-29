# SPDX-License-Identifier: Apache-2.0
"""Make output short, and say how to get the rest."""
from __future__ import annotations

import re
from typing import List, NamedTuple, Optional

#: Characters of command output in one result. Errors tend to be at the end, so the tail gets more.
HEAD, TAIL = 2_000, 6_000
#: Characters in one page of a file.
PAGE = 16_000
LONG_LINE = 2_000

ESCAPES = re.compile(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)?|[PX^_][^\x1b]*(?:\x1b\\)?|[ -/]*[0-~])")
CONTROL = re.compile(r"[\x00-\x08\x0b-\x1f\x7f]")


def clean(s: str) -> str:
    """What a person would see on a terminal: no colours, and only the last state of a progress bar."""
    s = ESCAPES.sub("", s).replace("\r\n", "\n")
    if "\r" in s:
        s = "\n".join(line.rstrip("\r").rsplit("\r", 1)[-1] for line in s.split("\n"))
    return CONTROL.sub("", s)


def lines_of(s: str) -> List[str]:
    out = s.split("\n")
    if out and not out[-1]:
        out.pop()
    return out


def cut(line: str, limit: int = LONG_LINE) -> str:
    return line if len(line) <= limit else f"{line[:limit]} [+{len(line) - limit} characters]"


def size(n: int) -> str:
    return f"{n} B" if n < 1000 else f"{n / 1000:.1f} kB" if n < 1_000_000 else f"{n / 1_000_000:.1f} MB"


def count(n: int, noun: str) -> str:
    plural = noun + ("es" if noun.endswith(("ch", "s")) else "s")
    return f"{n:,} {noun if n == 1 else plural}"


class Clip(NamedTuple):
    text: str
    #: None if nothing is missing; otherwise what is shown, and the first line that is not.
    shown: Optional[str]
    next: int


def clip(s: str, head: int = HEAD, tail: int = TAIL) -> Clip:
    """The beginning and the end of a long text."""
    if len(s) <= head + tail:
        return Clip(s.rstrip("\n"), None, 0)
    lines = lines_of(s)
    first, room = 0, head
    while first < len(lines) and room > 0:
        room -= len(cut(lines[first])) + 1
        first += room >= 0
    last, room = len(lines), tail
    while last > first and room > 0:
        room -= len(cut(lines[last - 1])) + 1
        last -= room >= 0
    if last == first:  # only possible because of long lines
        return Clip("\n".join(map(cut, lines)), f"all {count(len(lines), 'line')}, long ones cut", 1)
    text = "\n".join([*map(cut, lines[:first]), f"[... lines {first + 1}-{last} left out ...]", *map(cut, lines[last:])])
    a = f"1-{first} and " if first else ""
    return Clip(text, f"lines {a}{last + 1}-{len(lines)} of {len(lines)}", first + 1)


class Page(NamedTuple):
    text: str
    first: int
    last: int
    total: int


def page(s: str, offset: int, limit: int) -> Page:
    lines = lines_of(s)
    out: List[str] = []
    room = PAGE
    for line in lines[offset - 1: offset - 1 + limit]:
        line = cut(line, PAGE // 2)
        room -= len(line) + 1
        if room < 0 and out:
            break
        out.append(line)
    return Page("\n".join(out), offset, offset + len(out) - 1, len(lines))
