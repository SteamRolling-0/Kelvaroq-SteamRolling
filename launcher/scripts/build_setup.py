# Copyright (C) 2026 the Kelvaroq contributors.
# SPDX-License-Identifier: GPL-3.0-or-later
"""Build KelvaroqSetup.exe.

  python scripts/build_setup.py --out DIR --version X.Y.Z
      the light build, for the release tree: it uninstalls an installation ({app}\\KelvaroqSetup.exe)
  python scripts/build_setup.py --out DIR --version X.Y.Z --payload Kelvaroq-Setup-X.Y.Z.exe --payload-json payload.json
      the full build, the one download: the silent installer and its description embedded

The program is not signed here; signing is a separate step of the release.
"""
import argparse
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def build(out, version, payload=None, payload_json=None):
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    if (payload is None) != (payload_json is None):
        raise SystemExit("--payload and --payload-json go together")
    framework = Path(os.environ["WINDIR"]) / "Microsoft.NET/Framework64/v4.0.30319"
    launcher = ROOT / "src/launcher"
    setup = ROOT / "src/setup"
    art = ROOT / "assets/launcher"
    icon = art / "kelvaroq.ico"
    work = out / "setup-build"
    work.mkdir(exist_ok=True)
    core, _, pre = version.partition("-test.")
    numeric = core + "." + (pre if pre else "0")
    manifest = work / "setup.manifest"
    manifest.write_text((launcher / "app.manifest").read_text(encoding="utf-8")
                        .replace("@VERSION@.0", numeric).replace("@VERSION@", core).replace("Kelvaroq.Desktop", "Kelvaroq.Setup"), encoding="utf-8")
    attrs = work / "version.cs"
    attrs.write_text('[assembly:System.Runtime.Versioning.TargetFramework(".NETFramework,Version=v4.8")]\n'
                     '[assembly:System.Reflection.AssemblyVersion("' + numeric + '")]\n'
                     '[assembly:System.Reflection.AssemblyFileVersion("' + numeric + '")]\n'
                     '[assembly:System.Reflection.AssemblyInformationalVersion("' + version + '")]\n'
                     '[assembly:System.Reflection.AssemblyCompany("Kelvaroq")]\n'
                     '[assembly:System.Reflection.AssemblyProduct("Kelvaroq")]\n'
                     '[assembly:System.Reflection.AssemblyTitle("Kelvaroq Setup")]\n'
                     '[assembly:System.Reflection.AssemblyCopyright("Copyright (C) 2026 the Kelvaroq contributors")]\n',
                     encoding="ascii")
    resources = [(p, p.name) for p in sorted((setup / "locales").glob("setup-*.json"))]
    resources += [(launcher / "controls.xaml", "controls.xaml"), (art / "mark.png", "mark.png"), (icon, "kelvaroq.ico"),
                  (ROOT / "LICENSE", "LICENSE.txt")]
    from build_desktop import check_shapes, check_tokens, check_us_english
    check_shapes(launcher, setup)
    check_us_english(setup / "locales/setup-en.json")
    resources += [(p, p.name) for p in sorted((art / "fonts").glob("*.ttf"))]
    resources += [(check_tokens(ROOT / "design/tokens.json", launcher / "controls.xaml"), "tokens.json")]
    if payload is not None:
        resources += [(Path(payload), "Kelvaroq.Payload.exe"), (Path(payload_json), "Kelvaroq.Payload.json")]
    sources = sorted(setup.glob("*.cs")) + [launcher / "Ui.cs", launcher / "Brand.cs", launcher / "FolderPicker.cs",
                                           launcher / "Theme.cs", launcher / "Icons.cs", launcher / "IconPaths.cs",
                                           launcher / "CopyMetrics.cs", launcher / "Authenticode.cs", launcher / "ProfileFile.cs",
                                           launcher / "SharedUpdateFile.cs", launcher / "InterfaceLanguages.cs"]
    assemblies = ["System.Core", "System.Xml", "System.Web.Extensions", "System.Windows.Forms",
                  "WPF/PresentationCore", "WPF/PresentationFramework", "WPF/WindowsBase", "System.Xaml"]
    binding = []
    if payload is not None and os.environ.get("KELVAROQ_TESTER_BUILD") == "1":
        binding = ["/define:KELVAROQ_PC_BIND"]
        sources.append(launcher / "TesterField.cs")
    else:
        locales = work / "locales"
        locales.mkdir(exist_ok=True)
        for i, (path, name) in enumerate(resources):
            if name.startswith("setup-") and name.endswith(".json"):
                words = json.loads(path.read_text(encoding="utf-8-sig"))
                for key in ("failLedger", "failPersonalization"):
                    words.pop(key, None)
                resources[i] = (locales / name, name)
                resources[i][0].write_text(json.dumps(words, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    dest = out / "KelvaroqSetup.exe"
    target = ["/target:winexe"]
    subprocess.run([framework / "csc.exe", "/nologo", *target, "/platform:x64", "/optimize+", *binding,
                    "/utf8output", "/codepage:65001", "/win32manifest:" + str(manifest), "/win32icon:" + str(icon),
                    "/out:" + str(dest), *["/reference:" + str(framework / (a + ".dll")) for a in assemblies],
                    *["/resource:" + str(p) + "," + name for p, name in resources], attrs, *sources], check=True)
    shutil.rmtree(work, ignore_errors=True)
    return dest


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--payload")
    parser.add_argument("--payload-json")
    a = parser.parse_args()
    if sys.platform != "win32":
        parser.error("Kelvaroq Setup is built on Windows")
    print(build(a.out, a.version, a.payload, a.payload_json))
