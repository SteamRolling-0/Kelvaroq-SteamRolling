# Copyright (C) 2026 the Kelvaroq contributors.
# SPDX-License-Identifier: GPL-3.0-or-later
"""Kelvaroq Setup = the launcher-styled front-end (KelvaroqSetup.exe) carrying the Inno Setup
installer (installer/kelvaroq.iss) as a resource, which it runs silently.

  1. python installer/build_bundle.py light --tree TREE --version X.Y.Z
     Builds the front-end without payload and puts it in the release tree as KelvaroqSetup.exe
     (installed beside the launcher, it opens from Windows' Apps list to uninstall).
  2. python installer/build_bundle.py full --tree TREE --version X.Y.Z
     Builds the silent installer from the tree, then the front-end carrying it, and writes
     target/dist/KelvaroqSetup-X.Y.Z.exe, unsigned.

TREE is the release tree written by scripts/release_tree.py tree.
"""

import argparse
import hashlib
import importlib.util
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent


def release_tool():
    spec = importlib.util.spec_from_file_location("release_tree", ROOT / "scripts/release_tree.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def front_end(out, version, payload=None, payload_json=None):
    builder = ROOT / "scripts/build_setup.py"
    if not builder.is_file():
        sys.exit("error: scripts/build_setup.py (the front-end's builder) is missing")
    command = [sys.executable, str(builder), "--out", str(out), "--version", version]
    if payload:
        command += ["--payload", str(payload), "--payload-json", str(payload_json)]
    subprocess.run(command, check=True)
    exe = Path(out) / "KelvaroqSetup.exe"
    if not exe.is_file():
        sys.exit(f"error: the builder wrote no {exe}")
    return exe


def sha256(path):
    with open(path, "rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def cmd_light(args):
    tree = Path(args.tree)
    with tempfile.TemporaryDirectory(prefix="kelvaroq-setup-light-") as work:
        exe = front_end(work, args.version)
        shutil.copyfile(exe, tree / "KelvaroqSetup.exe")
    release_tool().write_file_list(tree)
    print(f"{tree / 'KelvaroqSetup.exe'} (front-end without payload, in the release tree)")


def cmd_full(args):
    tree, out = Path(args.tree), Path(args.out)
    if not (tree / "KelvaroqSetup.exe").is_file():
        sys.exit("error: run `light` first: the release tree has no KelvaroqSetup.exe")
    out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="kelvaroq-setup-full-") as work:
        work = Path(work)
        command = [sys.executable, str(HERE / "build_installer.py"), "--tree", str(tree), "--version", args.version, "--out", str(work)]
        subprocess.run(command, check=True)
        payload = work / f"Kelvaroq-Setup-{args.version}.exe"
        installed = sum(p.stat().st_size for p in tree.rglob("*") if p.is_file())
        (work / "payload.json").write_text(json.dumps({
            "version": args.version, "sha256": sha256(payload), "size": payload.stat().st_size, "installed_bytes": installed,
        }), encoding="utf-8")
        exe = front_end(work / "front-end", args.version, payload, work / "payload.json")
        target = out / f"KelvaroqSetup-{args.version}.exe"
        shutil.copyfile(exe, target)
        shutil.copyfile(payload, out / payload.name)
    print(f"{target} ({target.stat().st_size / 1e6:.1f} MB, UNSIGNED (test build)); backend {out / payload.name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("light"); p.add_argument("--tree", required=True); p.add_argument("--version", required=True)
    p.set_defaults(func=cmd_light)
    p = sub.add_parser("full"); p.add_argument("--tree", required=True); p.add_argument("--version", required=True)
    p.add_argument("--out", default=str(ROOT / "target/dist"))
    p.set_defaults(func=cmd_full)
    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()
