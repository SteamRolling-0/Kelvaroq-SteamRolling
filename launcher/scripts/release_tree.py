# Copyright (C) 2026 the Kelvaroq contributors.
# SPDX-License-Identifier: GPL-3.0-or-later
"""Unpack the Windows package into a release tree and write its file list, kelvaroq-files.json.

    python scripts/release_tree.py tree --package ZIP --out DIR
"""

import argparse
import json
import re
import sys
import zipfile
from pathlib import Path, PurePosixPath

FILE_LIST = "kelvaroq-files.json"


def fail(message):
    print(f"error: {message}", file=sys.stderr)
    sys.exit(1)


def safe_path(name):
    path = PurePosixPath(name)
    return (
        name
        and "\\" not in name
        and ":" not in name
        and not path.is_absolute()
        and all(part not in ("", ".", "..") for part in name.split("/"))
        and not name.split("/")[0].lower().startswith(".kelvaroq-")
        and len(name) <= 240
    )


def tree_files(tree):
    files = []
    for path in sorted(p for p in Path(tree).rglob("*") if p.is_file()):
        name = path.relative_to(tree).as_posix()
        if not safe_path(name):
            fail(f"unsafe path in the release tree: {name}")
        files.append(name)
    return files


def cmd_tree(args):
    out = Path(args.out)
    if out.exists() and any(out.iterdir()):
        fail(f"{out} is not empty")
    out.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(args.package) as archive:
        for info in archive.infolist():
            if info.is_dir():
                continue
            if not safe_path(info.filename):
                fail(f"unsafe package entry {info.filename}")
            target = out / info.filename
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(archive.read(info))
    for required in ("Kelvaroq.exe", "kelvaroq-desktop.exe", "native/kelvaroq-engine.exe"):
        if not (out / required).is_file():
            fail(f"the package has no {required}")
    write_file_list(out)
    match = re.search(r"Kelvaroq-(\d+\.\d+\.\d+)-windows-x64\.zip$", Path(args.package).name)
    print(f"release tree {out} ({len(tree_files(out))} files){', version ' + match.group(1) if match else ''}")


def write_file_list(tree):
    tree = Path(tree)
    names = [n for n in tree_files(tree) if n != FILE_LIST]
    (tree / FILE_LIST).write_text(
        json.dumps({"format": 1, "files": names}, indent=1) + "\n", encoding="utf-8"
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    tree = sub.add_parser("tree")
    tree.add_argument("--package", required=True)
    tree.add_argument("--out", required=True)
    tree.set_defaults(func=cmd_tree)
    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
