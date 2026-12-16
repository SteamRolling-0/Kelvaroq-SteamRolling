# Copyright (C) 2026 the Kelvaroq contributors.
# SPDX-License-Identifier: GPL-3.0-or-later
"""Build and test the portable x64 Windows distribution. Run with Python 3.11+."""

import argparse
import hashlib
import json
import os
import re
import shlex
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import urllib.request
import zipfile
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target"
PLATFORM = "x86_64-pc-windows-msvc"
PYTHON = "python-3.14.10-embed-amd64.zip"
CAPSTONE = "capstone-5.0.7-py3-none-win_amd64.whl"
UNICORN = "unicorn-2.1.4-cp37-abi3-win_amd64.whl"
UNICORN_SOURCE = "unicorn-2.1.4-upstream.tar.gz"
CAPSTONE_SOURCE = "capstone-5.0.7.tar.gz"
PYTHON_SBOM = PYTHON + ".spdx.json"

ARTIFACTS = {
    PYTHON: (
        f"https://www.python.org/ftp/python/3.14.10/{PYTHON}",
        "90905e64a840557d8c1bc4f5b74db3d7ee85e3ffb217611cac1c7813acea4159",
    ),
    PYTHON_SBOM: (
        f"https://www.python.org/ftp/python/3.14.10/{PYTHON_SBOM}",
        "d448c78f5fae170303d3b022d61507155e4d30e541c32bff3a4edd2b1e8dbf47",
    ),
    "python-license.html": (
        "https://docs.python.org/release/3.14.10/license.html",
        "a264986fb67db8f5e9eb890a1e82d7983ae1059ecd2fd5eb3209edee68849d78",
    ),
    CAPSTONE: (
        f"https://files.pythonhosted.org/packages/70/39/2138d890a8e827636b9de9924fbc8527fe83e38b6d26605b30ac55e30ebe/{CAPSTONE}",
        "4ab8bcb7da8f221ff45926ca168ca33e76f7237d06fbf3c10780002faa2670e1",
    ),
    CAPSTONE_SOURCE: (
        f"https://files.pythonhosted.org/packages/dd/9c/28b11f64e2425774efb21c206a6e952cfce6e3e2ef3e4b63cdae32ccd8a5/{CAPSTONE_SOURCE}",
        "796bdd69b05fa124fc2aa2e74b9a0b3d4c4e7f3e02add5e583cf2f3bca282ede",
    ),
    UNICORN: (
        f"https://files.pythonhosted.org/packages/70/3d/de7be9bd1addabe6d8a1369381f8a080400c349850e978689c5e18287957/{UNICORN}",
        "d7107500c64ce5c168fbff6bef9485b5db1350050036f4cea568650cf8bdbdf5",
    ),
    UNICORN_SOURCE: (
        "https://codeload.github.com/unicorn-engine/unicorn/tar.gz/8028ec436f2d9376525352dd38ed9ed6b9f6be10",
        "9d2a2003f0307d0fc239af439654564fe6ef17b67f7c5a39b45fad4c69d6aec2",
    ),
}


STREAMLINE = {
    "nvngx_dlss.dll": "d00b5b0ab29c3ca101b70c3a5ecb3a01b7ef33766a3383a28a18623083e6123e",
    "nvngx_dlss.license.txt": "3027f23ca5a46dd9cb8183fbd522983a86f64d7daac5982912bf9f214671f294",
    "nvngx_dlssd.dll": "b49435ae346f227feafe7bbe937d88277ea0ee7323975ec06488f377fdb46cee",
    "nvngx_dlssg.dll": "8d59d49b36410dd6b62fef2503a5871d347415bd85d943fa0848563a95dd50c7",
    "nvngx_latewarp.dll": "4cd075c1602458f731480db39c8c84965fb15c36e77c5ecc3304a6c199a893d2",
    "reflex.license.txt": "ebf83c07fb3b2939908c3795d887afde3161c89a28ba391724efc784ce1bdabe",
    "sl.common.dll": "38eea3b4209afc455636ea372b5933d65fcc13becec6c84d101dcfc4d8648f75",
    "sl.dlss_g.dll": "3ed9538df724993bea8a050195a6a78b9c8c8a566d5b05ade477aab3c390e90f",
    "sl.interposer.dll": "b1d7395aebd7b9722841d64dcf7433680020b6a8e421f851c16d5ba0c2182edf",
    "sl.pcl.dll": "5698c38e722318681f215c9fe68e45b9bedd51378acc699d8eee26e961e57770",
    "sl.reflex.dll": "443577e869352436ff7ec8f4d9c90418d3e95368436ce219261e0f4f07a38122",
    "streamline.license.txt": "7b6f23e7d6f3ad6292f9308d2b42cdc3d82ae4e9b2abb55f230279d83bedd43d",
}
ENGINE_SWITCHES = "native/engine-switches.txt"
ENGINE_SWITCH_LINE = re.compile(r"^KELVAROQ_[A-Z0-9_]+=0$")


def engine_switches(path=None):
    """The bytes of native/engine-switches.txt: nothing, or the named file once each line is checked."""
    path = path or os.environ.get("KELVAROQ_ENGINE_SWITCHES_FILE")
    if not path:
        return b""
    data = Path(path).read_bytes()
    for line in data.decode("utf-8").splitlines():
        if line and not ENGINE_SWITCH_LINE.match(line):
            raise ValueError(f"engine switches: line refused: {line!r}")
    return data


STREAMLINE_ROUTE = ("sl.interposer.dll", "sl.common.dll", "sl.dlss_g.dll", "sl.reflex.dll", "sl.pcl.dll")
RAY_RECONSTRUCTION = "nvngx_dlssd.dll"


AGILITY = {
    "D3D12Core.dll": "70a6d47d335b4a15180544c01a35b84474522a369dc582d85fe057313a3aeaa0",
    "d3d12SDKLayers.dll": "3140822f550003d322b0a0681e0c40af7364c561296a1d7eeb96b3258c9cd32d",
}


FSR = {
    "amd_fidelityfx_denoiser_dx12.dll": "4ca5182d5c8a855441e0c82673716e4776f9afcfadfdb4225d2fc6113b0f853c",
    "LICENSE-FidelityFX.txt": "32357259b965d6a8001e9e508ba60eda6034027c5923a7d226ffbaff813c2bfb",
    "SOURCE.txt": "e869c4b820b817ac363243bad0cd8d1de10157401977ea7bb28d567c3a5b9e5d",
    "amd_fidelityfx_framegeneration_dx12.dll": "e6843252f58b0341a0d80f6a20bc0d840643ee95bc48c22cac08745344577bb6",
    "amd_fidelityfx_loader_dx12.dll": "e2191d3c0828be45eb8affd4e3ec0378f2293adc345b772a7170edcf3b021ecb",
    "amd_fidelityfx_upscaler_dx12.dll": "aad4fccccb29084a655f9a4f9f613bd22c8c03fb4a0f8840148cc6543b4ccace",
}


XESS = {
    "LICENSE.txt": "784be42c39a4a4d03cf85d88e15e59d75828fca773ce45b8dbfffbd7eaf208df",
    "SOURCE.txt": "ef9478e475fb64969f7969d800e4caf0e634523173f4d66f02ac58c2c5849806",
    "libxess.dll": "251659dd84a3e84de67c886a4186e01f3eca49b00641906fe38bb6b807e5d5b7",
    "third-party-programs.txt": "e8d8899dbfc4de0e8ca25560be9358e03c1405d7c956d20a1838c3c709b9b51c",
}
XESS_OPTIONAL = {
    "libxess_fg.dll": "ec5e0c65e075570c6ede72618bb666d0be0c2e10b2ea9762c0fe8cb8e375ab27",
    "libxell.dll": "d2030dcd694fda8f2ec7e044b13e6db8f0b56d4ba9113a5efad334e3f3ded8c7",
}
XESS_LICENCES = {
    "LICENSE.txt": "Intel-XeSS-SDK.txt",
    "third-party-programs.txt": "Intel-XeSS-SDK-third-party-programs.txt",
}


def xess_files(folder):
    """The engine folder's xess/ by its path in native/ ("xess/libxess.dll"), each file pinned (XESS): none without the
    folder; a file missing (XESS), changed or pinned nowhere stops the packaging; XESS_OPTIONAL's when they are there."""
    xess = folder / "xess"
    if not xess.is_dir():
        return {}
    found = {}
    for path in sorted(p for p in xess.iterdir() if p.is_file()):
        expected = XESS.get(path.name) or XESS_OPTIONAL.get(path.name)
        if expected is None:
            raise ValueError(f"xess/{path.name} is pinned nowhere (package_windows.XESS)")
        data = path.read_bytes()
        if hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(f"SHA-256 mismatch for xess/{path.name}")
        found["xess/" + path.name] = data
    missing = sorted(set(XESS) - {n[len("xess/"):] for n in found})
    if missing:
        raise ValueError("xess/ is missing " + ", ".join(missing))
    return found


VIRAGE = {
    "shvi/shvi_core.dll": "28c6902a8acfcf18abf1ea6d5df4eaf1c5563ae27ea9d4a822ddf62717163f99",
    "shvi/natives/1794606036.json": "667389e1798ad9f8bb7a05fef23c5122ab80fcb4681e4d1549f05ce42fd30b6c",
    "shvi/plugins/hello_engine.asi": "36d1a7a03adb3333b79e969bd17302cd613b850d493150af6d1bd717a50d21ea",
    "shvi/revision.txt": "9a3f8c16100f28562b53108fadf281dcdcdd9ae6aff796a6090ea357367c7e80",
    "shvi/scenarios/benchmark_aircraft.asi": "60ae1a39c11f17d8c6d54a35547301a94efaea12e7e8b0ab127788ca48edfbc1",
    "shvi/scenarios/benchmark_flyover.asi": "94cf539905d0c41c8e6b8c923be66d4807aba86b53b0ee8e4393d18624015996",
    "shvi/scenarios/benchmark_lighting.asi": "b28dc10f4509c553ca12d27c169e89864921e26b2d8cb5e7125ac663d5466742",
    "shvi/scenarios/route_scout.asi": "0bf8362c66fc2fdbda7dba265c3ec0a471bdb4c9c4098711b91f0545d87fa662",
}
VIRAGE_NOTICES = {
    "LICENSE-VIrage.txt": "21971e1cc39eacc52e3cf124fde0fa727b228b06cae51086cfc4cc85873733dc",
    "COPYING-scripthook-vi.txt": "e57f1c320b8cf8798a7d2ff83a6f9e06a33a03585f6e065fea97f1d86db84052",
}
VIRAGE_LICENCES = {
    "LICENSE-VIrage.txt": "VIrage-MIT.txt",
    "COPYING-scripthook-vi.txt": "ScriptHookVI-GPL-3.0.txt",
}
SHVI_SOURCE = "scripthook-vi-source.zip"
SHVI_PARTS = {
    "deps/imgui/LICENSE.txt": ("ScriptHookVI-ImGui-MIT.txt", "173506a2d6f7fb67990d257fb2507f188690eca39060c39469ae7bef43aae2a3"),
    "deps/minhook/LICENSE.txt": ("ScriptHookVI-MinHook-BSD-2-Clause.txt", "d5c2224982b0b95a16b098a561335fa93f3eaf4d0aa964b7843edb986df78dc8"),
    "deps/zydis/LICENSE": ("ScriptHookVI-Zydis-MIT.txt", "e5e99718209e94baaf3e9cbf6f64aa3329c9e73c63b1ab47e10f29d81974e6f3"),
    "deps/zycore/LICENSE": ("ScriptHookVI-Zycore-MIT.txt", "7991ec4481a82c51d196f7440fda34c578aab51f8b9c7023935c6e03b57638bd"),
    "scripthook-vi/nativedb/db/LICENSE": ("ScriptHookVI-Natives-CC-BY-4.0.txt", "9ba9550ad48438d0836ddab3da480b3b69ffa0aac7b7878b5a0039e7ab429411"),
}


THIRD_PARTY_HEAD = ("Kelvaroq — © the Kelvaroq contributors. Portions are derived from other open-source projects: "
                    "see NOTICE.")
GPL_OFFER = (
    "\n----------------------------------------------------------------------------\n\n"
    "La source correspondante est fournie aux destinataires de ce logiciel sur demande ou via leur espace de "
    "téléchargement.\n\n"
    "The corresponding source is provided to the recipients of this software on request or through their "
    "download space.\n"
)
STREAMLINE_LICENCES = {
    "nvngx_dlss.license.txt": "NVIDIA-DLSS.txt",
    "reflex.license.txt": "NVIDIA-Reflex.txt",
    "streamline.license.txt": "NVIDIA-Streamline-MIT.txt",
}
MODS_DOCS = ("docs/mods.md", "docs/mods.fr.md")
SETTINGS_DOCS = ("docs/settings.md", "docs/settings.fr.md")


def guide_docs(root=ROOT):
    """The guides the launcher's buttons open (Topics of src/launcher/Guides.cs), each in English and French."""
    found = re.search(r"\bTopics = \{([^}]*)\}", (root / "src/launcher/Guides.cs").read_text(encoding="utf-8"))
    if not found:
        raise ValueError("src/launcher/Guides.cs: its Topics list was not found")
    topics = re.findall(r'"([a-z0-9-]+)"', found.group(1))
    if not topics:
        raise ValueError("src/launcher/Guides.cs: no topic")
    return tuple(f"docs/{topic}{suffix}" for topic in topics for suffix in (".md", ".fr.md"))


def mods_docs(root=ROOT, names=MODS_DOCS):
    """The guide files `names` of `root` (the mods guide by default), by their path in the package: each file must be there and start with its "# " title."""
    found = {}
    for name in names:
        path = root / name
        if not path.is_file():
            raise ValueError(f"{name} is missing: the mods guide ships with the launcher")
        data = path.read_bytes()
        if not data.startswith(b"# "):
            raise ValueError(f"{name} does not start with its title")
        found[name] = data
    return found


VIRAGE_SAVE_TITLE = "7952987A"
VIRAGE_SAVE = {
    "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/Player~333dc56ddffd8ea0/v44/0": "f5d2c6e340024ddecf45b7194748899068f75c771e5ad95cc1687bbe0825aea8",
    "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/Player~333dc56ddffd8ea0/v44/1": "202e6817fcfbabc2dadff4e40cee4c0005e352429b4fdef63fc118ece7201bef",
    "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/Player~333dc56ddffd8ea0/v44/manifest": "2f5cdc29ceeb2a1c87503eef5969a59f4440eaa919fae0d15daefc5e3145b0cc",
    "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0000~f3a9b4e1a0576c96/v2/0": "4616c13b2b14339330a33f837f44d40b9d7ea92fc74bcf6ecdea6ecde66d4d25",
    "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0000~f3a9b4e1a0576c96/v2/1": "fdb998d34b53b71f6e460df59f4262390a1c6cf1b33d238cb55ece45f7abd0b7",
    "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0000~f3a9b4e1a0576c96/v2/manifest": "05728aa92e5f19d8c70f6e00db235b7ef5c5e41cc6d4f67288723b68a495c783",
    "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0001~f3a9b5e1a0576e49/v1/0": "1d3a92cc8fbb9bbc5d98af689730b280528d8c3fdef6bec3bb28208948d7356c",
    "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0001~f3a9b5e1a0576e49/v1/1": "906ee7290283e6d3ccea479e7dcbf42e9f99024f679e66b6b3e85f43e6e6989d",
    "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0001~f3a9b5e1a0576e49/v1/manifest": "33c9b415ae1d80fb407bc6a3ff255fc88bbb6b28061956173de7c74f91603216",
    "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0002~f3a9b2e1a0576930/v1/0": "f25d1dfe050a5122c97014ff0d109148e2b0e3cff16987b8008943ffa42be8ca",
    "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0002~f3a9b2e1a0576930/v1/1": "3db353cc5324d2c890e8f3ee218999e71438806ddefde54b2a50302535c75ea0",
    "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0002~f3a9b2e1a0576930/v1/manifest": "d6e2517350c9fd595dad024bd7e6dc88b581b5e39bf95784f54ec35be61378dc",
    "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0015~f3ad35e1a05a7da0/v51/0": "b4de71c9b8dc610e808565870366c40c72bb9b1d49ec76f2f9d1780ebb072091",
    "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0015~f3ad35e1a05a7da0/v51/1": "fc0e93ecd6c8089a6f4da40ffab7fd28d7b8777213517c8d6e9309de508d01c6",
    "saves/0009000000000001/00000000-0000-0000-0000-00007952987a/SARC0015~f3ad35e1a05a7da0/v51/manifest": "523658b4bea6b6b94f8d5051d284da6c95c242652c0a160d850db7efabd362be",
}


def virage_save_files(folder):
    """The benchmark's save, every file checked against its SHA-256."""
    files = {}
    for name, expected in VIRAGE_SAVE.items():
        data = (folder / name).read_bytes()
        if hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(f"SHA-256 mismatch for the benchmark save's {name}")
        files[name] = data
    return files


VIRAGE_TRACKS = "a10d7af812a32351aee1399af77ff0389b5ff74d7403fe4a9fb00275116c704d"


def virage_tracks(folder, tracks=None):
    """tracks.json's bytes from VIrage's tracks/ (tracks, else the bundle's own tracks/), checked against
    VIRAGE_TRACKS; None when neither is there."""
    import importlib.util

    source = Path(tracks) if tracks is not None else Path(folder) / "tracks"
    if not source.is_dir():
        if tracks is not None:
            raise ValueError(f"--virage-tracks: no folder {source}")
        return None
    spec = importlib.util.spec_from_file_location("virage_tracks", Path(__file__).resolve().with_name("virage_tracks.py"))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    data = module.dumps(module.convert(module.Folder(source), module.DEFAULT_ROUTES, module.bundle_commit(folder))).encode("ascii")
    if hashlib.sha256(data).hexdigest() != VIRAGE_TRACKS:
        raise ValueError("SHA-256 mismatch for tracks.json made from the VIrage bundle's tracks (update VIRAGE_TRACKS with the VIrage commit)")
    return data


def virage_files(folder):
    """The benchmark mod's bundle, every file checked against its SHA-256."""
    files = {}
    for name, expected in {**VIRAGE, **VIRAGE_NOTICES}.items():
        data = (folder / name).read_bytes()
        if hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(f"SHA-256 mismatch for the VIrage bundle's {name}")
        files[name] = data
    parts = {}
    with zipfile.ZipFile(folder / SHVI_SOURCE) as source:
        for member, (name, expected) in SHVI_PARTS.items():
            data = source.read(member)
            if hashlib.sha256(data).hexdigest() != expected:
                raise ValueError(f"SHA-256 mismatch for {member} in the VIrage bundle's {SHVI_SOURCE}")
            parts[name] = data
    files["parts"] = parts
    return files


CLI_DOC = "docs/cli.md"


def cli_doc(root=ROOT):
    """docs/cli.md as shipped: it must name every command of the launcher's command line (src/launcher/Cli.cs, its
    Commands list, help aside) as `kelvaroq-cli <command>`, every exit code (0 to 8) in its table, and every reason_id of
    its closed list (Cli.Reasons) as `reason_id`."""
    path = root / CLI_DOC
    if not path.is_file():
        raise ValueError(f"{CLI_DOC} is missing: the command line's documentation ships with the launcher")
    data = path.read_bytes()
    text = data.decode("utf-8")
    found = re.search(r"\b(?:All)?Commands = \{([^}]*)\}", (root / "src/launcher/Cli.cs").read_text(encoding="utf-8"))
    if found is None:
        raise ValueError("src/launcher/Cli.cs: its Commands list was not found")
    commands = [c for c in re.findall(r'"([a-z]+)"', found.group(1)) if c != "help"]
    missing = [c for c in commands if f"kelvaroq-cli {c}" not in text]
    if not commands or missing:
        raise ValueError(f"{CLI_DOC} does not document: {', '.join(missing) or 'any command'}")
    codes = [str(code) for code in range(9) if f"| {code} |" not in text]
    if codes:
        raise ValueError(f"{CLI_DOC} does not say the exit codes {', '.join(codes)}")
    reasons = re.search(r"Reasons = \{([^}]*)\}", (root / "src/launcher/Cli.cs").read_text(encoding="utf-8"))
    unsaid = [r for r in re.findall(r'"([a-z_]+)"', reasons.group(1)) if f"`{r}`" not in text] if reasons else []
    if unsaid:
        raise ValueError(f"{CLI_DOC} does not say the reasons {', '.join(unsaid)}")
    return data


MCP_DOCS = ("docs/mcp.md", "docs/mcp.fr.md")


def mcp_docs(root=ROOT):
    """docs/mcp.md and docs/mcp.fr.md as shipped: both present, each naming the server's command and its print-config."""
    if os.environ.get("KELVAROQ_MCP") == "0":
        return {}
    found = {}
    for name in MCP_DOCS:
        path = root / name
        if not path.is_file():
            raise ValueError(f"{name} is missing: the MCP server's guide ships with the launcher")
        data = path.read_bytes()
        if b"kelvaroq-cli mcp" not in data or b"--print-config" not in data:
            raise ValueError(f"{name} does not say kelvaroq-cli mcp and --print-config")
        found[name] = data
    return found


WATCH = ("kelvaroq-watch.exe",)
SDL3 = ("SDL3.dll", "LICENSE-SDL3.txt", "gamecontrollerdb.txt")
MFG_UNLOCKER_VERSION = "1.7.3"
MFG_UNLOCKER = {
    "mfg-unlocker/MFGUnlocker.dll": "ae31d1d40ad47c017e7a61c94b40ee828475ebc544bf4a84711c70b7fa46db7c",
    "RTX40MFG-UI.ini": "cf05653be0f3d197ea798550996ae43d2cbf54bbe04a8fbf948b3d2d553eeb66",
}
MFG_UNLOCKER_LICENCES = (
    "MFG-Unlocker-MIT.txt",
    "MFG-Unlocker-NOTICE.md",
    "MFG-Unlocker-ImGui-MIT.txt",
    "MFG-Unlocker-MinHook-BSD-2-Clause.txt",
    "MFG-Unlocker-Ultimate-ASI-Loader-MIT.txt",
)


def mfg_unlocker_files(folder):
    """MFG Unlocker's DLL and its settings file from the engine's folder, each checked against its
    SHA-256; nothing when the folder has no mfg-unlocker/."""
    files = {}
    if not (folder / "mfg-unlocker").is_dir():
        return files
    for name, expected in MFG_UNLOCKER.items():
        path = folder / name
        if not path.is_file():
            raise ValueError(f"{name} is missing in {folder}: MFG Unlocker goes with its settings file")
        data = path.read_bytes()
        if hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(f"SHA-256 mismatch for {name}: pinned {expected[:12]}")
        files[name] = data
    return files


def engine_sums(folder):
    """The engine folder's SHA256.txt: `<sha256> *<name>` lines, as sha256sum writes them."""
    path = folder / "SHA256.txt"
    if not path.is_file():
        raise ValueError(f"no SHA256.txt in {folder}: the engine's build writes it beside the exe")
    sums = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        parts = line.strip().split(None, 1)
        if len(parts) == 2 and len(parts[0]) == 64:
            sums[parts[1].strip().lstrip("*")] = parts[0].lower()
    return sums


def pinned(folder, sums, name):
    """A file of the engine folder, checked against the folder's SHA256.txt."""
    path = folder / name
    if not path.is_file():
        raise ValueError(f"{name} is missing beside the engine in {folder}")
    expected = sums.get(name)
    if expected is None:
        raise ValueError(f"{name} is not listed in {folder / 'SHA256.txt'}")
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != expected:
        raise ValueError(f"SHA-256 mismatch for {name}: the engine's SHA256.txt pins {expected[:12]}")
    return data


def engine_files(folder):
    """The current engine's release folder: kelvaroq-engine.exe with its replacement shaders
    (shader-replace), the Agility SDK runtime (D3D12, pinned) and the DLSS files (streamline,
    pinned), and source.zip, the engine's complete corresponding source (GPL-3.0-or-later): read
    for the engine's LICENSE, THIRD_PARTY.md and licenses/ when the folder has none, never packaged
    (the testers' private space carries it)."""
    shaders = folder / "shader-replace"
    sums = engine_sums(folder)
    files = {
        "kelvaroq-engine.exe": pinned(folder, sums, "kelvaroq-engine.exe"),
    }
    replacements = sorted(p for p in shaders.iterdir() if p.is_file()) if shaders.is_dir() else []
    if not any(p.suffix == ".dxil" for p in replacements):
        raise ValueError(f"no replacement shaders in {shaders}")
    if os.environ.get("KELVAROQ_PACKAGE_SHADER_VARIANTS") != "0":
        for directory in sorted(shaders.iterdir()):
            if directory.is_dir() and directory.name != "diagnostics":
                replacements.extend(sorted(path for path in directory.rglob("*")
                                           if path.is_file() and path.suffix in {".dxil", ".interface", ".views"}))
    for path in replacements:
        files["shader-replace/" + path.relative_to(shaders).as_posix()] = path.read_bytes()
    for name, expected in FSR.items():
        data = (folder / "fsr" / name).read_bytes()
        if hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(f"SHA-256 mismatch for fsr/{name}")
        files["fsr/" + name] = data
    files["fsr/RayRegeneration.txt"] = (
        "Supplement to SOURCE.txt. This package also includes the AMD-signed "
        "amd_fidelityfx_denoiser_dx12.dll 1.2.1.4555 from the same SDK 2.4.0 signedbin folder. "
        "See the MIT section of LICENSE-FidelityFX.txt.\n"
    ).encode("ascii")
    for name in WATCH:
        files[name] = pinned(folder, sums, name)
    for name in SDL3:
        if (folder / name).is_file():
            files[name] = pinned(folder, sums, name)
    files.update(mfg_unlocker_files(folder))
    files.update(xess_files(folder))
    manifests = folder / "manifest"
    if manifests.is_dir():
        found = sorted(p.name for p in manifests.iterdir() if p.is_file() and p.suffix == ".kvm")
        if not found:
            raise ValueError(f"no .kvm manifest in {manifests}")
        for name in found:
            files["manifest/" + name] = pinned(folder, sums, "manifest/" + name)
    for name, expected in AGILITY.items():
        data = (folder / "D3D12" / name).read_bytes()
        if hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(f"SHA-256 mismatch for D3D12/{name}")
        files["D3D12/" + name] = data
    source = folder / "source.zip"
    if not source.is_file():
        raise ValueError(
            f"{source} is missing: the engine's complete source goes with it (GPL-3.0-or-later)"
        )
    with zipfile.ZipFile(source) as archive:
        names = archive.namelist()
        for notice_name in ("LICENSE", "NOTICE", "THIRD_PARTY.md"):
            path = folder / notice_name
            if path.is_file():
                files[notice_name] = path.read_bytes()
                continue
            inside = [n for n in names if n == notice_name or (n.count("/") == 1 and n.endswith("/" + notice_name))]
            if not inside:
                raise ValueError(f"{notice_name} is in neither {folder} nor its source.zip")
            files[notice_name] = archive.read(inside[0])
    if THIRD_PARTY_HEAD not in files["THIRD_PARTY.md"].decode("utf-8", "replace"):
        raise ValueError("the engine's THIRD_PARTY.md is a former one: build the engine from a trunk whose "
                         "THIRD_PARTY.md starts with THIRD_PARTY_HEAD and whose licenses/ holds the license texts")
    licences = {}
    if (folder / "licenses").is_dir():
        for path in sorted(p for p in (folder / "licenses").iterdir() if p.is_file()):
            licences[path.name] = path.read_bytes()
    else:
        with zipfile.ZipFile(source) as archive:
            for entry in archive.namelist():
                parts = entry.split("/")
                if entry.endswith("/") or len(parts) not in (2, 3) or parts[-2] != "licenses":
                    continue
                licences[parts[-1]] = archive.read(entry)
    if "GPL-3.0.txt" not in licences:
        raise ValueError(f"no licenses/GPL-3.0.txt in {folder} nor in its source.zip: the engine's licence texts go with it")
    if "mfg-unlocker/MFGUnlocker.dll" in files:
        missing = [name for name in MFG_UNLOCKER_LICENCES if name not in licences]
        if missing:
            raise ValueError(f"MFG Unlocker's licence texts are missing from the engine's licenses/: {', '.join(missing)}")
    revision = None
    for note in ("COMMIT.txt", "BUILD.txt"):
        if (folder / note).is_file():
            words = (folder / note).read_text(encoding="utf-8", errors="replace").split()
            if words and len(words[0]) == 40 and all(c in "0123456789abcdef" for c in words[0]):
                revision = words[0]
                break
    name = None
    if (folder / "COMMIT.txt").is_file():
        words = (folder / "COMMIT.txt").read_text(encoding="utf-8", errors="replace").split()
        if len(words) > 1 and words[1][:2] == "kv" and words[1][2:].rstrip("abcdefghijklmnopqrstuvwxyz").isdigit():
            name = words[1]
    receipt = {
        "revision": revision,
        "name": name,
        "patched_tree": hashlib.sha256(files["kelvaroq-engine.exe"]).hexdigest(),
        "patches": [],
        "sha256": {name: hashlib.sha256(data).hexdigest() for name, data in sorted(files.items())},
    }
    digest = folder / "cache-digest.txt"
    receipt["cache_digest"] = hashlib.sha256(digest.read_bytes()).hexdigest() if digest.is_file() else None
    return files, source.read_bytes(), json.dumps(receipt, indent=2).encode(), streamline_files(folder / "streamline"), licences


def streamline_files(folder):
    """The pinned files of the folder, each checked against its SHA-256; a module of the RTX 20 and
    30 route (STREAMLINE_ROUTE) missing stops the packaging by its name."""
    files = {}
    for name, expected in STREAMLINE.items():
        path = folder / name
        if not path.is_file():
            if name in STREAMLINE_ROUTE:
                raise ValueError(f"streamline/{name} is missing: DLSS frame generation on an RTX 20 or 30 needs "
                                 "the five Streamline modules")
            if name == RAY_RECONSTRUCTION:
                raise ValueError(f"streamline/{name} is missing: DLSS Ray Reconstruction needs NVIDIA's model")
            raise ValueError(f"streamline/{name} is missing")
        data = path.read_bytes()
        if hashlib.sha256(data).hexdigest() != expected:
            raise ValueError(f"SHA-256 mismatch for streamline/{name}")
        files[name] = data
    return files


def fetch_inputs():
    cache = TARGET / "package-inputs"
    cache.mkdir(parents=True, exist_ok=True)
    for name, (url, expected) in ARTIFACTS.items():
        dest = cache / name
        if dest.is_file():
            with dest.open("rb") as stream:
                if hashlib.file_digest(stream, "sha256").hexdigest() == expected:
                    continue
        request = urllib.request.Request(
            url, headers={"User-Agent": "Kelvaroq packager"}
        )
        with urllib.request.urlopen(request, timeout=90) as response:
            content = response.read()
        if hashlib.sha256(content).hexdigest() != expected:
            raise ValueError(f"SHA-256 mismatch for {name}")
        dest.write_bytes(content)
    return cache


def cargo_metadata():
    return json.loads(
        subprocess.check_output(
            [
                "cargo",
                "+stable",
                "metadata",
                "--locked",
                "--format-version",
                "1",
                "--filter-platform",
                PLATFORM,
            ],
            cwd=ROOT,
        )
    )


def check_launcher_build(version):
    """Compile the standard launcher from this tree even when packaging prebuilt binaries."""
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        out = root / "build/pkg/out"
        out.mkdir(parents=True)
        subprocess.run(
            [sys.executable, "-I", "-B", ROOT / "scripts/build_desktop.py", out, version],
            check=True,
            env={**os.environ, "KELVAROQ_TESTER_BUILD": "0"},
        )
        with (root / "kelvaroq-desktop.exe").open("rb") as image:
            if image.read(2) != b"MZ":
                raise ValueError("invalid desktop launcher")


def release_build():
    build = TARGET / "package-build"
    env = os.environ.copy()
    flags = [
        f"--remap-path-prefix={ROOT}=project",
        f"--remap-path-prefix={Path.home()}=builder",
        f"--remap-path-prefix={Path(os.getenv('CARGO_HOME', Path.home() / '.cargo'))}=cargo",
        "-Clink-arg=/PDBALTPATH:%_PDB%",
    ]
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    env["CC_SHELL_ESCAPED_FLAGS"] = "1"
    env["AWS_LC_SYS_CFLAGS"] = shlex.quote(f"/d1trimfile:{Path.home()}\\")
    subprocess.run(
        [
            "cargo",
            "+stable",
            "build",
            "--release",
            "--locked",
            "--target",
            PLATFORM,
            "--target-dir",
            str(build),
        ],
        check=True,
        cwd=ROOT,
        env=env,
    )
    return build / PLATFORM / "release"


def put(archive, name, content):
    path = PurePosixPath(name)
    if path.suffix.casefold() == ".pdb":
        raise ValueError(f"private symbols in public package: {name}")
    if path.is_absolute() or ".." in path.parts or "\\" in name or ":" in name:
        raise ValueError(f"unsafe package entry {name}")
    if name in archive.NameToInfo:
        raise ValueError(f"duplicate package entry {name}")
    archive.writestr(zipfile.ZipInfo(name), content, compress_type=zipfile.ZIP_DEFLATED)


def notice(path):
    return path.name.upper().startswith(
        ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE", "AUTHORS")
    )


def rust_notices(archive, metadata):
    for pkg in metadata["packages"]:
        if pkg["source"] is None:
            continue
        base = Path(pkg["manifest_path"]).parent
        names = [p for p in base.iterdir() if p.is_file() and notice(p)]
        for directory in ("licenses", "LICENSES"):
            folder = base / directory
            if folder.is_dir():
                names.extend(p for p in folder.rglob("*") if p.is_file())
                break
        if not names:
            raise ValueError(f"no packaged license file for {pkg['name']}")
        for p in sorted(set(names)):
            put(
                archive,
                f"licenses/rust/{pkg['name']}-{pkg['version']}/{p.relative_to(base).as_posix()}",
                p.read_bytes(),
            )
    sysroot = subprocess.check_output(
        ["rustc", "+stable", "--print", "sysroot"], text=True
    ).strip()
    std_notice = Path(sysroot) / "share/doc/rust/COPYRIGHT-library.html"
    put(
        archive,
        "licenses/rust/standard-library/COPYRIGHT-library.html",
        std_notice.read_bytes(),
    )


def package(archive, release, cache, metadata, native, streamline, engine=None, virage=None):
    import importlib.util

    spec = importlib.util.spec_from_file_location("check_shipped_text", Path(__file__).resolve().with_name("check_shipped_text.py"))
    checker = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(checker)
    found = checker.findings(ROOT)
    if found:
        raise ValueError("shipped texts name the benchmark tool or github: " + "; ".join(found[:5]))
    mapping = {
        "kelvaroq-launcher.exe": "Kelvaroq.exe",
        "kelvaroq-desktop.exe": "kelvaroq-desktop.exe",
        "kelvaroq-nvprofile.exe": "kelvaroq-nvprofile.exe",
        "kelvaroq.exe": "kelvaroq-cli.exe",
        "kelvaroq_simd.dll": "kelvaroq_simd.dll",
        "kelvaroq_pq.dll": "kelvaroq_pq.dll",
    }
    for src, dest in mapping.items():
        data = (release / src).read_bytes()
        for directory in (ROOT, Path.home()):
            for encoding in ("utf-8", "utf-16-le"):
                if str(directory).lower().encode(encoding) in data.lower():
                    raise ValueError(f"local build path in {src}")
        put(archive, dest, data)
    written = {}

    def licence(name, data):
        """A licence text in licenses/, once (one file per component); a name met twice must be the
        same text."""
        if name in written:
            if written[name] != data:
                raise ValueError(f"two different texts for licenses/{name}")
            return
        written[name] = data
        put(archive, "licenses/" + name, data)

    if virage:
        for name in VIRAGE:
            put(archive, "native/benchmark/virage/" + name, virage[name])
        for name, target in VIRAGE_LICENCES.items():
            licence(target, virage[name])
        for name, data in virage.get("parts", {}).items():
            licence(name, data)
        for name, data in virage.get("save", {}).items():
            put(archive, f"native/benchmark/virage/save/{VIRAGE_SAVE_TITLE}/" + name, data)
        if virage.get("tracks") is not None:
            put(archive, "native/benchmark/virage/tracks.json", virage["tracks"])
    if engine is not None:
        files, _, receipt, _, licences = engine
        for name, data in files.items():
            put(archive, "native/" + name, data)
        for name, data in sorted(licences.items()):
            licence(name, data)
        for name, target in XESS_LICENCES.items():
            if "xess/" + name in files:
                licence(target, files["xess/" + name])
    else:
        receipt = (native / "build.json").read_bytes()
        recorded = json.loads(receipt)["sha256"]
        for source, dest in (
            ("kelvaroq-engine.exe", "native/kelvaroq-engine.exe"),
            ("LICENSE", "native/LICENSE"),
        ):
            data = (native / source).read_bytes()
            if hashlib.sha256(data).hexdigest() != recorded[source]:
                raise ValueError(f"native build receipt mismatch for {source}")
            put(archive, dest, data)
        licence("GPL-3.0.txt", (ROOT / "LICENSE").read_bytes() + GPL_OFFER.encode("utf-8"))
    put(archive, "native/build.json", receipt)
    put(archive, ENGINE_SWITCHES, engine_switches())
    for name, data in streamline.items():
        put(archive, "native/streamline/" + name, data)
        if name in STREAMLINE_LICENCES:
            licence(STREAMLINE_LICENCES[name], data)
    for name, data in {**mods_docs(), **mods_docs(names=SETTINGS_DOCS), **mods_docs(names=guide_docs())}.items():
        put(archive, name, data)
    put(archive, "LICENSE.txt", (ROOT / "LICENSE").read_bytes())
    put(archive, "NOTICE", (ROOT / "NOTICE").read_bytes())
    third_party = (ROOT / "THIRD_PARTY.md").read_bytes()
    if THIRD_PARTY_HEAD not in third_party.decode("utf-8", "replace"):
        raise ValueError("THIRD_PARTY.md must start with THIRD_PARTY_HEAD")
    put(archive, "THIRD_PARTY.md", third_party)
    put(archive, "RELEASE_NOTES.md", (ROOT / "RELEASE_NOTES.md").read_bytes())
    put(archive, CLI_DOC, cli_doc())
    for name, data in mcp_docs().items():
        put(archive, name, data)
    for path in sorted((ROOT / "licenses").glob("*.txt")):
        licence(path.name, path.read_bytes().replace(b"\r\n", b"\n"))
    licence("GPL-2.0.txt", (ROOT / "research/LICENSE").read_bytes())
    for module in sorted((ROOT / "research/kelvaroq_reference").glob("*.py")):
        put(archive, "runtime/kelvaroq_reference/" + module.name, module.read_bytes())
    with zipfile.ZipFile(cache / PYTHON) as python:
        for member in python.namelist():
            put(archive, "runtime/" + member, python.read(member))
        put(archive, "vcruntime140.dll", python.read("vcruntime140.dll"))
    for wheel in (CAPSTONE, UNICORN):
        with zipfile.ZipFile(cache / wheel) as deps:
            for member in deps.namelist():
                path = PurePosixPath(member)
                if path.suffix in (".py", ".dll") or notice(path):
                    put(archive, "runtime/" + member, deps.read(member))
    licence("Python-PSF-License.html", (cache / "python-license.html").read_bytes())
    for name, component in ((CAPSTONE_SOURCE, "Capstone"), (UNICORN_SOURCE, "Unicorn")):
        with tarfile.open(cache / name) as source:
            for member in source:
                path = PurePosixPath(member.name)
                if member.isfile() and notice(path):
                    put(
                        archive,
                        f"licenses/{component}/" + "/".join(path.parts[1:]),
                        source.extractfile(member).read(),
                    )
    rust_notices(archive, metadata)


def verify(path):
    with tempfile.TemporaryDirectory(prefix="kelvaroq-portable-") as tmp:
        copied = Path(tmp) / "application"
        with zipfile.ZipFile(path) as archive:
            archive.extractall(copied)
        env = {
            k: os.environ[k]
            for k in ("SystemRoot", "WINDIR", "TEMP", "TMP")
            if k in os.environ
        }
        env["PATH"] = str(Path(env["SystemRoot"]) / "System32")
        env["KELVAROQ_PROFILE_DIR"] = str(Path(tmp) / "profile")
        env["KELVAROQ_TEST_HEADLESS"] = "1"
        worker = [str(copied / "runtime/python.exe"), "-I", "-X", "utf8"]
        subprocess.run(
            [*worker, "-m", "kelvaroq_reference", "--help"],
            check=True,
            cwd=tmp,
            env=env,
        )
        check = (
            "import pathlib, sys, capstone, unicorn, kelvaroq_reference;"
            "base=pathlib.Path(sys.executable).parent;"
            "assert all(pathlib.Path(p).is_relative_to(base) for p in sys.path);"
            "assert all(pathlib.Path(m.__file__).is_relative_to(base) for m in "
            "(capstone, unicorn, kelvaroq_reference));"
            "uc=unicorn.Uc(unicorn.UC_ARCH_X86,unicorn.UC_MODE_64);"
            "cs=capstone.Cs(capstone.CS_ARCH_X86,capstone.CS_MODE_64);"
            "assert next(cs.disasm_lite(bytes([0xc3]),0))[2]=='ret';"
            "import ctypes; ctypes.CDLL(str(base.parent/'kelvaroq_simd.dll'));"
            "assert ctypes.CDLL(str(base.parent/'kelvaroq_pq.dll')).kvpq_abi()==1"
        )
        subprocess.run([*worker, "-c", check], check=True, cwd=tmp, env=env)
        if not (copied / CLI_DOC).is_file():
            raise ValueError(f"the package has no {CLI_DOC}")
        subprocess.run(
            [str(copied / "kelvaroq-cli.exe"), "--version"],
            check=True,
            cwd=tmp,
            env=env,
        )
        if os.environ.get("KV_SKIP_UI_CAPTURE") == "1":
            print("ui capture: skipped (KV_SKIP_UI_CAPTURE=1)", flush=True)
        else:
            subprocess.run(
                [str(copied / "Kelvaroq.exe"), "--ui-demo", "--capture", str(Path(tmp) / "screens")],
                check=True, cwd=tmp, env=env,
            )
        for name in MODS_DOCS + SETTINGS_DOCS + guide_docs():
            if not (copied / name).is_file():
                raise ValueError(f"the package has no {name}")
        subprocess.run(
            [str(copied / "native/kelvaroq-engine.exe"), "run", "--help"],
            check=True,
            cwd=tmp,
            env=env,
            stdout=subprocess.DEVNULL,
        )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--streamline",
        type=Path,
        default=os.environ.get("KELVAROQ_PACKAGE_STREAMLINE"),
        help="folder with the pinned DLSS files (never in the repository)",
    )
    parser.add_argument(
        "--no-streamline",
        action="store_true",
        help="package without DLSS and frame generation (a test package)",
    )
    parser.add_argument(
        "--prebuilt",
        type=Path,
        help="a folder with the release binaries built elsewhere (kelvaroq-launcher.exe, "
        "kelvaroq-desktop.exe, kelvaroq-nvprofile.exe, kelvaroq.exe, kelvaroq_simd.dll, kelvaroq_pq.dll), in "
        "place of a release build on this PC",
    )
    parser.add_argument(
        "--engine-dir",
        type=Path,
        default=os.environ.get("KELVAROQ_PACKAGE_ENGINE"),
        help="the engine's release folder: kelvaroq-engine.exe, shader-replace, D3D12, "
        "streamline and source.zip (mfg-unlocker and RTX40MFG-UI.ini when it has MFG Unlocker)",
    )
    parser.add_argument(
        "--virage-dir",
        type=Path,
        default=os.environ.get("KELVAROQ_PACKAGE_VIRAGE"),
        help="the VIrage bundle built from source (shvi/, licences, ScriptHook's source), "
        "every file pinned; without it the package has no benchmark mod",
    )
    parser.add_argument(
        "--virage-save-dir",
        type=Path,
        default=os.environ.get("KELVAROQ_PACKAGE_VIRAGE_SAVE"),
        help="the benchmark's save (a title's data folder: saves/, storage/), every file "
        "pinned; required with --virage-dir",
    )
    parser.add_argument(
        "--virage-tracks",
        type=Path,
        default=os.environ.get("KELVAROQ_PACKAGE_VIRAGE_TRACKS"),
        help="VIrage's tracks/ at the bundle's commit (default: the bundle's own tracks/), made into "
        "native/benchmark/virage/tracks.json (pinned); without either, no tracks.json",
    )
    args = parser.parse_args()
    if sys.platform != "win32":
        parser.error("the package build and portable smoke test require Windows")
    native = TARGET / "release/native"
    engine = None
    if args.engine_dir is not None:
        if args.no_streamline or args.streamline is not None:
            parser.error("--engine-dir takes the engine folder's own streamline folder")
        engine = engine_files(Path(args.engine_dir))
    elif not (native / "build.json").is_file():
        parser.error(
            "give the engine's release folder with --engine-dir (or KELVAROQ_PACKAGE_ENGINE)"
        )
    with (ROOT / "research/pyproject.toml").open("rb") as manifest:
        dependencies = tomllib.load(manifest)["project"]["dependencies"]
    if set(dependencies) != {"capstone==5.0.7", "unicorn==2.1.4"}:
        raise ValueError("update pinned packaging inputs for the worker dependencies")
    if engine is not None:
        streamline = engine[3]
    elif args.no_streamline:
        streamline = {}
    elif args.streamline is None:
        parser.error(
            "the player package needs the DLSS folder: --streamline DIR "
            "(or --no-streamline for a package without DLSS)"
        )
    else:
        streamline = streamline_files(Path(args.streamline))
    metadata = cargo_metadata()
    version = next(
        p["version"]
        for p in metadata["packages"]
        if p["id"] == metadata["resolve"]["root"]
    )
    check_launcher_build(version)
    cache = fetch_inputs()
    release = Path(args.prebuilt) if args.prebuilt is not None else release_build()
    if os.environ.get("KELVAROQ_TESTER_BUILD") == "1" or "-test." in version:
        build_key = os.environ.get("KELVAROQ_BUILD_PUBLIC", "")
        if (not re.fullmatch("[0-9a-f]{3968}", build_key)
                or build_key.encode("utf-16le") not in (release / "kelvaroq-desktop.exe").read_bytes()
                or any(not any(bytes.fromhex(build_key[a:b])) for a, b in ((0, 64), (64, 3968)))):
            parser.error("tester-build key missing")
    out = TARGET / "dist"
    out.mkdir(exist_ok=True)
    target = out / f"Kelvaroq-{version}-windows-x64.zip"
    with tempfile.TemporaryDirectory(dir=out) as staging:
        candidate = Path(staging) / target.name
        with zipfile.ZipFile(candidate, "w") as archive:
            virage = virage_files(Path(args.virage_dir)) if args.virage_dir is not None else None
            if virage is not None:
                if args.virage_save_dir is None:
                    parser.error("--virage-dir needs --virage-save-dir (the benchmark's save)")
                virage["save"] = virage_save_files(Path(args.virage_save_dir))
                virage["tracks"] = virage_tracks(Path(args.virage_dir), args.virage_tracks)
            package(archive, release, cache, metadata, native, streamline, engine, virage)
        verify(candidate)
        os.replace(candidate, target)
    with target.open("rb") as stream:
        print(
            f"{target.name}  SHA-256 {hashlib.file_digest(stream, 'sha256').hexdigest()}"
        )


if __name__ == "__main__":
    main()
