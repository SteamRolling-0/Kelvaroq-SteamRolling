# kelvaroq_pq.dll: provenance

Native library of the launcher for kvsig1 (signed requests) and the `pq1` update key: Ed25519 and ML-DSA-65 (FIPS 204)
installation keys, hybrid signature (64 + 3309 bytes), verification of both halves, kid
(SHA-384). The code of this crate is by the Kelvaroq contributors (GPL-3.0-or-later). All the cryptography comes from AWS-LC, through
the crates below, unmodified.

## Crates (versions and sums from `Cargo.lock`, checked against the `.crate` archives)

Linked into the DLL:

| Crate | Version | Archive SHA-256 | License (Cargo.toml) |
|---|---|---|---|
| aws-lc-rs | 1.19.0 | `048006790404103c488e6c5616b3e7e702a71292aadda08e8f7698a9e0d2eb53` | ISC AND (Apache-2.0 OR ISC) |
| aws-lc-sys (AWS-LC 5.12.0) | 0.47.0 | `8bfbe32ac36b3c428696ce315464181bc4029d689fd58e3f2a4e58c252242f52` | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) |
| zeroize | 1.9.2 | `85ccff8a4805aba1eaa4cd4afcd49f7557dd2cf5fd79ffc37f8959466effc5aa` | Apache-2.0 OR MIT |

Build tools only (nothing from them in the DLL): cc 1.12.0 (`95e45cf2…8d66`), cmake 0.1.58
(`c0f78a02…0678`, crate linked but the CMake tool is not called), find-msvc-tools 0.1.16 (`3e44f110…b9c8`), fs_extra
1.3.0 (`42703706…b11c`, MIT), jobserver 0.1.35 (`1c00acbd…cb3`), getrandom 0.4.3 (`300e883d…6099`), shlex 2.0.1
(`f8fadd59…aba`), dunce 1.0.5 (already present); pkg-config 0.3.34 and r-efi 6.0.0 appear in `Cargo.lock` for
other platforms and are not built on Windows. All MIT OR Apache-2.0 unless noted.

Functions used: `aws_lc_rs::signature` (Ed25519KeyPair, PqdsaKeyPair, ML_DSA_65, UnparsedPublicKey) and
`aws_lc_rs::digest` (SHA-384). ML-DSA is stable in aws-lc-rs 1.19: the `unstable` feature is not enabled
(in aws-lc-sys it only changes the search for a system AWS-LC). Crate features:
`default-features = false`, `aws-lc-sys`, `prebuilt-nasm`.

## Licenses, compatibility with the launcher's GPL-3.0-or-later

Read from `aws-lc-sys-0.47.0/LICENSE` and `aws-lc-rs-1.19.0/LICENSE` (cargo cache), and from the SPDX headers of the compiled
sources (`aws-lc/crypto`, `include`, `third_party/{fiat,s2n-bignum,jitterentropy}`):

- AWS-LC's own code: Apache-2.0 OR ISC; code derived from BoringSSL: ISC (old) or Apache-2.0 (recent);
- code derived from OpenSSL: **Apache-2.0** (AWS-LC states this for all OpenSSL-derived code, including files
  that still carry Eric Young's SSLeay copyright); no compiled source carries the text of the old
  OpenSSL/SSLeay license or its advertising clause (searched: "OpenSSL License", "written by Eric Young",
  "advertising materials": no results);
- mldsa-native and mlkem-native: Apache-2.0 OR ISC OR MIT; s2n-bignum: Apache-2.0 OR ISC OR MIT-0; Fiat
  Cryptography: MIT; Jitter Entropy: BSD-3-Clause (dual BSD/GPL-2.0 license, Amazon chooses BSD-3-Clause);
  reference Keccak and AES: CC0;
- aws-lc-rs: ISC AND (Apache-2.0 OR ISC) (part of it comes from *ring*, ISC).

Compatibility: Apache-2.0 (one way into GPL-3.0), ISC, MIT, MIT-0, BSD-3-Clause, and CC0 are all compatible
with GPL-3.0-or-later. Obligations: ship the license texts and notices (done: the package's `licenses/rust/` receives
each crate's `LICENSE`, and aws-lc-sys's carries all of AWS-LC's notices and the full texts of
Apache-2.0, ISC, MIT, BSD-3-Clause). A point to keep in mind: Apache-2.0 is **not** compatible with GPL-2.0 alone;
the launcher is GPL-3.0-or-later, so it has no effect here (the GPL-2.0-or-later reference module does not link this DLL).

## Build

- aws-lc-sys's `cc` builder (no CMake), precompiled NASM objects supplied by aws-lc-sys for Windows x64
  (`prebuilt-nasm`; NASM is not installed on this PC), pre-generated Rust bindings (no bindgen or libclang).
- `scripts/package_windows.py`: `--remap-path-prefix` (Rust) as for the other binaries, and
  `AWS_LC_SYS_CFLAGS=/d1trimfile:<home folder>\` (with `CC_SHELL_ESCAPED_FLAGS=1`): cl.exe otherwise writes the path
  of each C file (`__FILE__`, AWS-LC's error queue) with the builder's home folder, in its 8.3 and long forms; the package's "local build path" check
  would refuse it. Verified: 0 occurrences of the home folder or of the repository in the DLL built this way.
- Release size (x86_64-pc-windows-msvc, Rust 1.99.1, MSVC): **1,472,512 bytes** (1.40 MiB) with the package's options;
  1,475,584 bytes without them.

## Authenticode signature

As for `kelvaroq_simd.dll`, the DLL is one of the launcher's own programs in `Updater.Programs` (a signed installation
accepts the update of its own programs only if signed by the same publisher). The sources sign nothing: official builds
are signed at publication.
