"""Settings, the same for pytest, Vitest, Jest and with-fork; and the names of seeds, which all of them share.

js/src/config.js does the same. tests/test_parity.py holds the two together."""
from __future__ import annotations

import hashlib
import json
import os
import re
import sys
from dataclasses import dataclass, fields
from pathlib import Path
from typing import Any, Dict, Iterator, List, Mapping, Optional, Tuple

from ._base import DEFAULT_URL, TestkitError

FILE = "snowglob-testkit.json"
SKIP = {".git", "node_modules", "__pycache__", ".venv", ".pytest_cache", ".mypy_cache"}


@dataclass(frozen=True)
class Config:
    #: Paths and the seed command are relative to this directory.
    root: Path = Path(".")
    #: File the settings came from, if any.
    source: Optional[Path] = None
    #: "snowglob", "template", or "auto": whichever has an address, snowglob first.
    backend: str = "auto"
    #: Shell command that fills an empty database. It finds it in the same variables as the tests.
    seed: str = ""
    #: Files that the seed depends on: names, directories or patterns. When one changes, the seed is built again.
    inputs: Tuple[str, ...] = ()
    #: pytest only. "test": a fork for each test that asks. "worker": one per process, there before anything is imported.
    scope: str = "test"
    #: Format of the address.
    url: str = DEFAULT_URL
    #: Variables that get the address.
    env: Tuple[str, ...] = ("DATABASE_URL",)
    #: Seeds with the same project count against `keep_seeds`. Default: the name of the root directory.
    project: str = ""
    keep_seeds: int = 5
    #: snowglob only.
    image: str = "postgres:17-alpine"

    @property
    def project_id(self) -> str:
        return _hex(self.project or self.root.resolve().name, 8)

    def seed_name(self, identity: str) -> str:
        """Equal names mean equal contents: made from the command and the files it depends on."""
        h = hashlib.sha256(f"snowglob-testkit 1\n{identity}\n{self.seed}\n".encode())
        for rel, path in self.files():
            h.update(f"{rel}\0{hashlib.sha256(path.read_bytes()).hexdigest()}\n".encode())
        return f"tks_{self.project_id}_{h.hexdigest()[:16]}"

    def files(self) -> List[Tuple[str, Path]]:
        if self.seed and not self.inputs:
            raise TestkitError(f"{self.where}: 'seed' is set but 'inputs' is not. List the files the seed depends on, for "
                               "example [\"migrations/**\"]; without them a changed schema would go unnoticed.")
        found = dict(_walk(self.root))
        chosen = {}
        for p in self.inputs:
            match = _pattern(p)
            hits = {rel: path for rel, path in found.items() if match.fullmatch(rel)}
            if not hits:
                raise TestkitError(f"{self.where}: no file matches '{p}' of 'inputs' below {self.root.resolve()}.")
            chosen.update(hits)
        return sorted(chosen.items(), key=lambda x: x[0].encode())

    @property
    def where(self) -> str:
        return str(self.source) if self.source else "snowglob-testkit"


def _hex(s: str, n: int) -> str:
    return hashlib.sha256(s.encode()).hexdigest()[:n]


def _walk(root: Path) -> Iterator[Tuple[str, Path]]:
    for d, dirs, names in os.walk(root):
        dirs[:] = [x for x in dirs if x not in SKIP]
        for n in names:
            p = Path(d, n)
            if not n.endswith(".pyc") and p.is_file():
                yield p.relative_to(root).as_posix(), p


def _pattern(p: str) -> "re.Pattern[str]":
    """`*` and `?` stay within a directory, `**` does not; the name of a directory means all of it."""
    p = re.sub(r"^(\./)+|/+$", "", p)
    if p.startswith(("/", "../")):
        raise TestkitError(f"'{p}' of 'inputs' lies outside the project. Put the settings file above it.")
    out = ""
    for part in re.findall(r"\*\*/|\*\*|\*|\?|[^*?]+", p):
        out += {"**/": "(?:.*/)?", "**": ".*", "*": "[^/]*", "?": "[^/]"}.get(part) or re.escape(part)
    return re.compile("(?s:.*)" if p in (".", "") else f"(?s:{out}(?:/.*)?)")


def _toml(p: Path) -> Dict[str, Any]:
    if sys.version_info >= (3, 11):
        import tomllib
    else:
        import tomli as tomllib
    try:
        return tomllib.loads(p.read_text("utf-8"))
    except tomllib.TOMLDecodeError as e:
        raise TestkitError(f"{p}: {e}") from None


def _find(start: Path) -> Tuple[Optional[Path], Path, Mapping[str, Any]]:
    for d in (start, *start.parents):
        p = d / FILE
        if p.is_file():
            try:
                return p, d, json.loads(p.read_text("utf-8"))
            except ValueError as e:
                raise TestkitError(f"{p}: {e}") from None
        p = d / "pyproject.toml"
        if p.is_file() and "snowglob-testkit" in p.read_text("utf-8"):
            section = _toml(p).get("tool", {}).get("snowglob-testkit")
            if section is not None:
                return p, d, section
    return None, start, {}


def load(start: "str | os.PathLike[str]" = ".", **override: Any) -> Config:
    """Settings from snowglob-testkit.json or [tool.snowglob-testkit] in pyproject.toml, here or in a directory above.

    `override` wins over the file."""
    source, root, raw = _find(Path(start).resolve())
    where = str(source) if source else "snowglob-testkit"
    if not isinstance(raw, Mapping):
        raise TestkitError(f"{where}: expected an object with settings")
    known = {f.name: f for f in fields(Config)[2:]}
    values: Dict[str, Any] = {**raw, **{k: v for k, v in override.items() if v is not None}}
    for k, v in values.items():
        if k not in known:
            raise TestkitError(f"{where}: unknown setting '{k}'. There are: {', '.join(known)}.")
        if k in ("inputs", "env"):
            v = [v] if isinstance(v, str) else v
            if not isinstance(v, (list, tuple)) or not all(isinstance(x, str) for x in v):
                raise TestkitError(f"{where}: '{k}' must be a list of strings")
            values[k] = tuple(v)
        elif isinstance(v, bool) or not isinstance(v, int if k == "keep_seeds" else str):
            raise TestkitError(f"{where}: '{k}' must be a {'number' if k == 'keep_seeds' else 'string'}")
    for k, choices in (("backend", ("auto", "snowglob", "template")), ("scope", ("test", "worker"))):
        if values.get(k, choices[0]) not in choices:
            raise TestkitError(f"{where}: '{k}' is '{values[k]}' but must be one of: {', '.join(choices)}.")
    try:
        values.get("url", "").format(user="", password="", host="", port=0, database="")
    except (KeyError, IndexError, ValueError):
        raise TestkitError(f"{where}: 'url' may only contain {{user}}, {{password}}, {{host}}, {{port}} and {{database}}; "
                           f"it is {values['url']}") from None
    return Config(root=root, source=source, **values)
