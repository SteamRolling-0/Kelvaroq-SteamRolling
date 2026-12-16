#!/usr/bin/env bash
# Copyright (C) 2026 the Kelvaroq contributors.
# SPDX-License-Identifier: GPL-3.0-or-later
#
# The release build of kelvaroq-engine.exe and kelvaroq-watch.exe, guided by the profile beside this script
# (profile-guided optimization): the build 0.3.1-test.46 ships. The profile was recorded with an instrumented build of
# this engine (rustc 1.98.1, LLVM 22.1.8); a function changed since then is built without its profile data.
# The flags: the target's own (.cargo/config.toml), the profile, and the release's path prefix.
# Run from any folder, in Git Bash with the MSVC build tools; the programs land in
# ${CARGO_TARGET_DIR:-target}/x86_64-pc-windows-msvc/release. Extra arguments go to cargo.
set -euo pipefail
here=$(cd "$(dirname "$0")" && { pwd -W 2>/dev/null || pwd; })
cd "$here/.."
T=x86_64-pc-windows-msvc
export RUSTC_WRAPPER="" CARGO_BUILD_RUSTC_WRAPPER=""
home=$(cygpath -m "$HOME" 2>/dev/null || printf '%s' "$HOME")
flags="'-Cprofile-use=$here/kelvaroq.profdata','-Cllvm-args=-pgo-warn-missing-function','--remap-path-prefix=$home=/build'"
cargo +1.98.1 build --locked --release --target "$T" -p kelvaroq-engine --bin kelvaroq-engine --bin kelvaroq-watch \
    --config "target.$T.rustflags=[$flags]" "$@"
