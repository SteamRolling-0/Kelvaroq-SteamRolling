# Copyright (C) 2026 the Kelvaroq contributors.
# SPDX-License-Identifier: GPL-3.0-or-later
"""Scans the launcher's displayed texts (locales and menu files) and the documents it ships (notes, documentation,
docs/*.md) for the benchmark tool's name (as a name, any case) and for the word github (a link or not, any case). The
licence texts, the SDKs' provenance files and THIRD_PARTY.md, where the author's credit is a legal duty (MIT), are left out
(they are not among the files scanned); so is the source code, whose paths and protocol words
(native/benchmark/..., the results' format name) are functional.

    python scripts/check_shipped_text.py [root]

Exit 0 with nothing found, 1 otherwise."""

import re
import sys
from pathlib import Path

FORBIDDEN = (("the benchmark tool's name", re.compile("vi" + "rage", re.IGNORECASE)), ("the word github (a link or not)", re.compile("git" + "hub", re.IGNORECASE)))
FILES = ("RELEASE_NOTES.md",)
FOLDERS = (("docs", "*.md"), ("src/launcher/locales", "*.json"), ("src/launcher/menu", "*.json"))


def shipped_texts(root):
    root = Path(root)
    for name in FILES:
        if (root / name).is_file():
            yield root / name
    for folder, pattern in FOLDERS:
        yield from sorted((root / folder).glob(pattern))


CODE_LITERAL = re.compile(r'"(?:[^"\\\n]|\\.)*V[Ii]' + "rage" + r'(?![A-Za-z0-9_])(?:[^"\\\n]|\\.)*"')
DOC_NAME = re.compile(r"V[Ii]" + "rage" + r"(?![A-Za-z0-9_])")
SELF_TESTS = re.compile(r"(Checks|Demo)\.cs$|Checks\.cs$")


def code_findings(root):
    root = Path(root)
    found = []
    for path in sorted((root / "src/launcher").glob("*.cs")) + [root / "src/main.rs"]:
        if not path.is_file() or SELF_TESTS.search(path.name):
            continue
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            doc = path.suffix == ".rs" and line.lstrip().startswith("///")
            if line.lstrip().startswith("//") and not doc:
                continue
            if CODE_LITERAL.search(line) or (doc and DOC_NAME.search(line)):
                found.append(f"{path.relative_to(root).as_posix()}:{number}: the tool's name in a displayed or logged string")
    return found


def findings(root):
    found = code_findings(root)
    for path in shipped_texts(root):
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            for what, pattern in FORBIDDEN:
                if pattern.search(line):
                    found.append(f"{path.relative_to(root).as_posix()}:{number}: {what}")
    return found


def main(argv):
    root = Path(argv[0]) if argv else Path(__file__).resolve().parent.parent
    found = findings(root)
    for line in found:
        print(line)
    print(f"check_shipped_text: {len(found)} finding(s)")
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
