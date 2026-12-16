Kelvaroq — © the Kelvaroq contributors. Portions are derived from other open-source projects: see NOTICE.

# Third-party components

Copyright (C) 2026 the Kelvaroq contributors.

Kelvaroq is licensed under the GNU General Public License v3.0 or later (text in `licenses/GPL-3.0.txt`), except
the reference CPU module (`runtime/kelvaroq_reference`, sources in `research/`), licensed GPL-2.0-or-later.

## Derived works and additional terms

Parts of Kelvaroq are derived from other free software projects. Those projects, their licences and their
copyright notices are listed in `NOTICE`. `NOTICE` also states the additional terms under section 7(e) of the
GPL-3.0 that apply to the Kelvaroq name, logo and visual identity.

## Components shipped in this package

Third-party components shipped in this package, each under its own licence; their texts are in `licenses/`, one file
(or one folder) per component. Those of the engine are listed in `native/THIRD_PARTY.md`.

| Component | Licence | Text |
|---|---|---|
| Kelvaroq | GPL-3.0-or-later | `licenses/GPL-3.0.txt` |
| Reference CPU module (`runtime/kelvaroq_reference`) | GPL-2.0-or-later | `licenses/GPL-2.0.txt` |
| CPython 3.14 (`runtime/`) | PSF | `licenses/Python-PSF-License.html` |
| Capstone 5.0.7 (`runtime/`) | BSD-3-Clause | `licenses/Capstone/` |
| Unicorn Engine 2.1.4 (`runtime/`) | GPL-2.0 | `licenses/Unicorn/` |
| Rust crates and the Rust standard library | per crate (MIT, Apache-2.0…) | `licenses/rust/` |
| AWS-LC 5.12.0 through aws-lc-sys 0.47.0 and aws-lc-rs 1.19.0 (`kelvaroq_pq.dll`) | Apache-2.0 OR ISC, ISC, Apache-2.0 (code from OpenSSL), MIT, BSD-3-Clause, CC0; aws-lc-rs: ISC AND (Apache-2.0 OR ISC) | `licenses/rust/aws-lc-sys-0.47.0/LICENSE`, `licenses/rust/aws-lc-rs-1.19.0/LICENSE` |
| VIrage benchmark plugins, by enzo_frnt and The VIrage Team, modified by the Kelvaroq contributors (`native/benchmark/virage`) | MIT | `licenses/VIrage-MIT.txt` |
| ScriptHook VI (`native/benchmark/virage/shvi`) | GPL-3.0 | `licenses/ScriptHookVI-GPL-3.0.txt` |
| Dear ImGui, in ScriptHook VI | MIT | `licenses/ScriptHookVI-ImGui-MIT.txt` |
| MinHook, in ScriptHook VI | BSD-2-Clause | `licenses/ScriptHookVI-MinHook-BSD-2-Clause.txt` |
| Zydis and Zycore, in ScriptHook VI | MIT | `licenses/ScriptHookVI-Zydis-MIT.txt`, `licenses/ScriptHookVI-Zycore-MIT.txt` |
| ScriptHook VI natives database | CC BY 4.0 | `licenses/ScriptHookVI-Natives-CC-BY-4.0.txt` |
| Plus Jakarta Sans, JetBrains Mono and Silkscreen fonts (in the launcher and Kelvaroq Setup) | OFL-1.1 | `licenses/OFL-1.1-fonts.txt` |
| Lucide icons (in the launcher and Kelvaroq Setup) | ISC | `licenses/ISC-lucide.txt` |
| Brand outlines of Windows (Simple Icons 12.4.0), NVIDIA, AMD and Intel (Simple Icons 16.39.0), in the launcher | CC0-1.0 for the outlines; the trademarks remain their owners' | `licenses/CC0-1.0-simple-icons.txt` |
| Tux (Simple Icons 16.40.0 outline), in the launcher: by Larry Ewing (lewing@isc.tamu.edu), made with The GIMP | outline CC0-1.0; "Permission to use and/or modify this image is granted provided you acknowledge me lewing@isc.tamu.edu and The GIMP if someone asks." | `licenses/CC0-1.0-simple-icons.txt` |
| MFG Unlocker 1.7.3, unofficial (`native/mfg-unlocker`) | MIT | `licenses/MFG-Unlocker-MIT.txt`, `licenses/MFG-Unlocker-NOTICE.md` |
| Dear ImGui, in MFG Unlocker | MIT | `licenses/MFG-Unlocker-ImGui-MIT.txt` |
| MinHook, in MFG Unlocker | BSD-2-Clause | `licenses/MFG-Unlocker-MinHook-BSD-2-Clause.txt` |
| Ultimate ASI Loader, in MFG Unlocker | MIT | `licenses/MFG-Unlocker-Ultimate-ASI-Loader-MIT.txt` |
| Engine components | see `native/THIRD_PARTY.md` | `licenses/` |

The paths under `licenses/` are those of the installed package. In the source tree, `licenses/` holds the texts of
the fonts, icons and brand outlines; `scripts/package_windows.py` adds the others when it builds the package: the
GPL-3.0 text from `LICENSE`, the GPL-2.0 text from `research/LICENSE`, the engine's `licenses/`, the texts shipped
with the bundled runtimes, the Rust crates and the benchmark bundle.

Manufacturer and system brands in the launcher: unchanged outlines, in a single colour (that of the text), at icon
size, only to identify the graphics card, the processor or the system (nominative use); no partnership or endorsement
is implied. The Simple Icons CC0 covers the outlines, not the trademarks. Windows is a trademark of the Microsoft group
of companies. NVIDIA is a trademark of NVIDIA Corporation. AMD is a trademark of Advanced Micro Devices, Inc. Intel is
a trademark of Intel Corporation or its subsidiaries. Linux® is the registered trademark of Linus Torvalds in the U.S.
and other countries.
