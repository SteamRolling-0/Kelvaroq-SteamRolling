// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::Write as _;
use std::path::PathBuf;

#[path = "../kelvaroq-base/src/code_only.rs"]
mod code_only;
#[path = "build/key.rs"]
mod key;
#[path = "build/adapter.rs"]
mod adapter;

const CODE_ONLY: &str = "../kelvaroq-base/src/code_only.rs";
const KEY: &str = "build/key.rs";

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let src = root.join("src");
    println!("cargo:rerun-if-changed={}", src.display());
    println!("cargo:rerun-if-changed={}", root.join(CODE_ONLY).display());
    println!("cargo:rerun-if-changed={}", root.join(KEY).display());
    println!("cargo:rerun-if-env-changed=KELVAROQ_KEY_TESTS");
    let tests_in_key = std::env::var_os("KELVAROQ_KEY_TESTS").is_some_and(|v| v == "1");
    println!("cargo:rerun-if-changed=build/adapter.rs");
    let mut files = key::read(&src);
    let parts = key::parts(&files, tests_in_key);
    if let Some(why) = &parts.unsure {
        println!("cargo:warning=the translator's key takes the tests too: {why}");
    }
    let full = key::digest(&files, &parts);
    let split = !tests_in_key && parts.unsure.is_none();
    let identity =
        |files: &std::collections::BTreeMap<String, String>,
         strip: fn(&mut std::collections::BTreeMap<String, String>) -> bool| {
            let mut files = files.clone();
            if split && strip(&mut files) {
                key::digest(&files, &parts)
            } else {
                full
            }
        };
    let amd = identity(&files, adapter::without_intel);
    let intel = identity(&files, adapter::without_amd);
    let digest = if split && adapter::common(&mut files) {
        key::digest(&files, &parts)
    } else {
        full
    };
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    std::fs::write(out.join("amd_sources.rs"), format!("{amd:?}\n"))
        .expect("AMD translator identity");
    std::fs::write(out.join("intel_sources.rs"), format!("{intel:?}\n"))
        .expect("Intel translator identity");
    let sources = out.join("sources.rs");
    std::fs::write(&sources, format!("{digest:?}\n")).unwrap_or_else(|e| panic!("{}: {e}", sources.display()));
    let mut list = String::new();
    for (rel, part) in &parts.parts {
        let _ = writeln!(list, "{} {rel}", part.word());
    }
    let listed = out.join("sources-files.txt");
    std::fs::write(&listed, list).unwrap_or_else(|e| panic!("{}: {e}", listed.display()));
}
