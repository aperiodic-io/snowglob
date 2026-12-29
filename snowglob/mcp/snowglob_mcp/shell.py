# SPDX-License-Identifier: Apache-2.0
"""Exit codes that a pipeline hides: `pytest | tail -3` succeeds when the tests fail.

`sh` has no PIPESTATUS, so each program that feeds a pipe is made to report its status on stderr, and the reports are
taken out of the output again. Commands that this scanner does not understand completely run as they are.
"""
from __future__ import annotations

import re
import secrets
from typing import Dict, List, Optional, Tuple

WORDS = {"if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac", "function", "select", "time",
         "coproc", "exec", "trap", "!", "{", "}", "[["}
#: A failure of these is an answer.
ANSWERS = {"grep", "egrep", "fgrep", "zgrep", "rg", "ag", "diff", "cmp", "test", "[", "pgrep", "which", "command", "type"}
SIGPIPE = 141


def stages(command: str) -> Optional[List[Tuple[int, int, bool]]]:
    """Start and end of every simple command, and whether a pipe follows it. None: too difficult."""
    out: List[Tuple[int, int, bool]] = []
    start = i = 0
    word = True  # a word could begin here
    while i < len(command):
        c, two = command[i], command[i:i + 2]
        if c == "\\":
            i, word = i + 2, False
            continue
        if c == "'":
            i = command.find("'", i + 1)
            if i < 0:
                return None
        elif c == '"':
            i += 1
            while i < len(command) and command[i] != '"':
                if command[i] == "`" or command[i:i + 2] in ("$(", "${"):
                    return None
                i += 2 if command[i] == "\\" else 1
            if i >= len(command):
                return None
        elif c in "(){}`" or c == "#" and word or two in ("<<", "|&", "&>", "$'"):
            return None
        elif two in ("&&", "||") or c in ";\n|":
            pipe = c == "|" and two != "||"
            out.append((start, i, pipe))
            i += 2 if two in ("&&", "||") else 1
            start, word = i, True
            continue
        elif two in (">&", "<&", ">|"):
            i += 1
        elif c == "&":
            return None
        word = c in " \t"
        i += 1
    out.append((start, len(command), False))
    for a, b, _ in out:
        first = command[a:b].split(None, 1)
        if first and first[0] in WORDS:
            return None
    # A pipe or && at the end of a line goes on in the next one; empty stages elsewhere are errors for sh to report.
    if any(pipe and not command[a:b].strip() for a, b, pipe in out):
        return None
    return out


class Pipes:
    def __init__(self, command: str) -> None:
        self.command = command
        self.parts: Dict[str, Tuple[str, str]] = {}
        found = stages(command) if "|" in command else None
        if not found or not any(pipe for _, _, pipe in found):
            return
        self.id = secrets.token_hex(8)
        new, at = [], 0
        for n, (a, b, pipe) in enumerate(found):
            if not pipe:
                continue
            last = next(m for m in range(n, len(found)) if not found[m][2])
            self.parts[str(n)] = (command[a:b].strip(), command[slice(*found[last][:2])].strip())
            new.append(f"{command[at:a]}{{ {command[a:b]}; _snowglob=$?; printf '\\036{self.id}:{n}:%s\\036' $_snowglob >&2; (exit $_snowglob); }}")
            at = b
        self.command = "".join(new) + command[at:]

    def read(self, output: str) -> Tuple[str, List[str]]:
        """The output without the reports, and what to tell about failures."""
        if not self.parts:
            return output, []
        found = re.findall(f"\x1e{self.id}:(\\d+):(\\d+)\x1e", output)
        output = re.sub(f"\x1e{self.id}:\\d+:\\d+\x1e", "", output)
        notes = []
        for n, status in found:
            program, last = self.parts[n]
            words = [w for w in program.split() if not re.match(r"\w+=", w)]
            name = words[0].rsplit("/", 1)[-1] if words else ""
            if status not in ("0", str(SIGPIPE)) and name not in ANSWERS:
                notes.append(f"Hidden by a pipe: `{short(program)}` ended with exit {status}. The exit code above is not from it, "
                             f"but from `{short(last)}` or what came later.")
        return output, notes[:5]


def short(s: str) -> str:
    s = " ".join(s.split())
    return s if len(s) <= 60 else s[:60] + "..."
