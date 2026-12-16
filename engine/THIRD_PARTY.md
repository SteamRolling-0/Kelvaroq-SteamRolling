Kelvaroq — © the Kelvaroq contributors. Portions are derived from other open-source projects: see NOTICE.

# Third-party components

Copyright (C) 2026 the Kelvaroq contributors.

Kelvaroq is licensed under the GNU General Public License v3.0 or later (text in `licenses/GPL-3.0.txt`).

## Derived works and additional terms

Parts of Kelvaroq are derived from other free software projects. Those projects, their licences and their
copyright notices are listed in `NOTICE`. `NOTICE` also states the additional terms under section 7(e) of the
GPL-3.0 that apply to the Kelvaroq name, logo and visual identity.

## Components shipped with the engine

Third-party components shipped with the engine, each under its own licence; their texts are in `licenses/`, one file
per component.

| Component | Licence | Text |
|---|---|---|
| SDL3 (`SDL3.dll`) | zlib | `licenses/SDL3-zlib.txt` |
| AMD Radeon Anti-Lag 2 SDK (DirectX 12) | MIT | `licenses/AMD-Anti-Lag-2-MIT.txt` |
| AMD FidelityFX SDK, FSR (`fsr\`) | MIT | `licenses/FidelityFX-SDK-MIT.txt` |
| Intel XeSS SDK 3.0.2: super resolution, frame generation and Xe Low Latency (`xess\libxess.dll`, `xess\libxess_fg.dll`, `xess\libxell.dll`, unmodified binaries) | Intel Simplified Software License (October 2022) | `licenses/Intel-XeSS-SDK.txt`, `licenses/Intel-XeSS-SDK-third-party-programs.txt` |
| NVIDIA DLSS, DLSS Ray Reconstruction and DLSS frame generation (`streamline\`) | NVIDIA RTX SDK | `licenses/NVIDIA-DLSS.txt`, `licenses/NVIDIA-Reflex.txt` |
| NVIDIA Streamline 2.14.16 (`streamline\sl.*.dll`: DLSS frame generation on RTX 20 and 30, unofficial) | MIT | `licenses/NVIDIA-Streamline-MIT.txt` |
| Microsoft DirectX 12 Agility SDK (`D3D12\`) | Microsoft (licence terms) | `licenses/D3D12-Agility-SDK-Microsoft.txt` |
| D3D12 Memory Allocator (in the engine) | MIT | `licenses/D3D12MA-MIT.txt`, `licenses/D3D12MA-NOTICES.txt` |
| mimalloc 3.3.2 and `libmimalloc-sys` 0.1.49 (in the engine) | MIT | `licenses/mimalloc-MIT.txt`, `licenses/libmimalloc-sys-MIT.txt` |
| NVIDIA Image Scaling SDK (in the engine) | MIT | `licenses/NIS-MIT.txt` |
| AMD FidelityFX CAS 1.20190610 (in the engine) | MIT | `licenses/FidelityFX-CAS-MIT.txt` |
| AMD texture addressing tables (in the engine) | MIT | `licenses/AMD-addrlib-MIT.txt` |
| fast-bcpack 0.2.0 (BCPack decoder, in the engine) | MIT OR Apache-2.0, used under MIT | `licenses/fast-bcpack-MIT.txt`, `licenses/fast-bcpack-NOTICES.md` |
| Mesa ACO opcode list (GFX10 tables, in the engine) | MIT | `licenses/GFX10-Opcode-Tables-MIT.txt` |
| AMD machine-readable RDNA 2 ISA (GFX10 tables, in the engine) | MIT | `licenses/AMD-Machine-Readable-ISA-MIT.txt` |
| FFmpeg WMA Pro tables (XMA2 decoder, in the engine) | LGPL-2.1-or-later, used under GPL-3.0-or-later (section 3 of the LGPL-2.1) | `licenses/FFmpeg-LGPL-2.1.txt` |
| MFG Unlocker (`mfg-unlocker\`) | MIT | `licenses/MFG-Unlocker-MIT.txt`, `licenses/MFG-Unlocker-NOTICE.md` |
| Dear ImGui, in MFG Unlocker | MIT | `licenses/MFG-Unlocker-ImGui-MIT.txt` |
| MinHook, in MFG Unlocker | BSD-2-Clause | `licenses/MFG-Unlocker-MinHook-BSD-2-Clause.txt` |
| Ultimate ASI Loader, in MFG Unlocker | MIT | `licenses/MFG-Unlocker-Ultimate-ASI-Loader-MIT.txt` |
| Plus Jakarta Sans, JetBrains Mono and Silkscreen fonts (in the engine) | SIL Open Font License 1.1 | `licenses/OFL-1.1-fonts.txt` |
| Lucide icons (in the engine) | ISC | `licenses/ISC-lucide.txt` |
| Kelvaroq | GPL-3.0-or-later | `licenses/GPL-3.0.txt` |

The headers of the third-party files kept in the source tree (`crates/kelvaroq-gpu/d3d12ma/`,
`crates/kelvaroq-gpu/native/amd/`, `crates/kelvaroq-gpu/src/presentation/upscale/cas/` and `nis/`, the GFX10 opcode
and ISA tables) carry their own copyright and licence notices, which apply to those files.
