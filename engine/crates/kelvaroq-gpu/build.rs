// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::{Path, PathBuf};

#[path = "../kelvaroq-base/src/code_only.rs"]
mod code_only;
#[path = "build/design.rs"]
mod design;
#[path = "build/adapter.rs"]
mod adapter;
#[path = "build/position_copy.rs"]
mod position_copy;
#[path = "build/shadow_tiles.rs"]
mod shadow_tiles;

fn main() {
    println!("cargo:rerun-if-changed=d3d12ma");
    println!("cargo:rerun-if-changed=native");
    code_digests();
    design_tokens();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    position_copy::compile();
    shadow_tiles::build();
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .include("d3d12ma")
        .file("d3d12ma/D3D12MemAlloc.cpp")
        .file("d3d12ma/shim.cpp")
        .warnings(false)
        .compile("kelvaroq_d3d12ma");
    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .file("native/antilag.cpp")
        .file("native/tests/antilag_contract.cpp")
        .compile("kelvaroq_antilag");
    cc::Build::new().file("native/guard.c").compile("kelvaroq_guard");
}

fn code_digests() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let code_only = root.join("../kelvaroq-base/src/code_only.rs");
    println!("cargo:rerun-if-changed={}", code_only.display());
    println!("cargo:rerun-if-changed=build/adapter.rs");
    let mut text = String::new();
    for (name, file) in [
        ("SHADER_CACHE", "src/pipeline/shader_cache.rs"),
        ("PIPELINE_HOST", "src/pipeline/host.rs"),
        ("SAMPLER_TABLE", "src/pipeline/sampler_table.rs"),
        ("SAMPLER_ORDER", "src/pipeline/sampler_order.rs"),
    ] {
        let path = root.join(file);
        println!("cargo:rerun-if-changed={}", path.display());
        text += &format!(
            "/// BLAKE3 of the code of `{file}` (comments and layout aside).\npub(crate) const {name}: [u8; 32] = {:?};\n",
            if name == "PIPELINE_HOST" {
                adapter::host(&root, &path)
            } else {
                digest(&path)
            }
        );
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("code_digest.rs");
    std::fs::write(&out, text).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
}

fn design_tokens() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let path = root.join("../../assets/design/tokens.json");
    println!("cargo:rerun-if-changed={}", path.display());
    println!("cargo:rerun-if-changed={}", root.join("build/design.rs").display());
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let json = design::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let code = design::rust(&json, "crate::overlay::design::Tone").unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("design_tokens.rs");
    std::fs::write(&out, code).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
}

fn digest(path: &Path) -> [u8; 32] {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    digest_source(&text)
}

fn digest_source(text: &str) -> [u8; 32] {
    let code = code_only::code_only(text);
    let mut hash = blake3::Hasher::new();
    hash.update(&(code.len() as u64).to_le_bytes());
    hash.update(&code);
    *hash.finalize().as_bytes()
}
