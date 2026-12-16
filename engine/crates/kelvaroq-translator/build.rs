// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::Write as _;
use std::path::PathBuf;

#[path = "../kelvaroq-base/src/code_only.rs"]
mod code_only;
#[allow(dead_code)]
#[path = "build/epoch.rs"]
mod epoch;
#[path = "build/key.rs"]
mod key;

const CODE_ONLY: &str = "../kelvaroq-base/src/code_only.rs";
const KEY: &str = "build/key.rs";
const EPOCH: &str = "translator-epoch.txt";
const EPOCH_CODE: &str = "build/epoch.rs";

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR"));
    let src = root.join("src");
    println!("cargo:rerun-if-changed={}", src.display());
    println!("cargo:rerun-if-changed={}", root.join(CODE_ONLY).display());
    println!("cargo:rerun-if-changed={}", root.join(KEY).display());
    println!("cargo:rerun-if-changed={}", root.join(EPOCH).display());
    println!("cargo:rerun-if-changed={}", root.join(EPOCH_CODE).display());
    println!("cargo:rerun-if-env-changed=KELVAROQ_KEY_TESTS");
    let tests_in_key = std::env::var_os("KELVAROQ_KEY_TESTS").is_some_and(|v| v == "1");
    let files = key::read(&src);
    let parts = key::parts(&files, tests_in_key);
    if let Some(why) = &parts.unsure {
        println!("cargo:warning=the translator's key takes the tests too: {why}");
    }
    let code = key::digest(&files, &parts);
    let file = std::fs::read_to_string(root.join(EPOCH))
        .map_err(|e| e.to_string())
        .and_then(|text| epoch::Epoch::parse(&text));
    let (identity, number, proven) = match &file {
        Ok(file) if file.proves(&code) => (file.key, file.epoch, true),
        Ok(file) => {
            let why = if file.pending { "the proof is pending" } else { "the proof names other code" };
            println!(
                "cargo:warning=the translator changed without the proof of its corpus ({why}; code {}): the players' \
                 translations will be made again; run the translator's proof on the PC (kelvaroq-gpu, \
                 tests/translator_proof.rs) and commit the epoch file it writes",
                epoch::hex(&code)
            );
            (code, file.epoch, false)
        }
        Err(e) => {
            println!("cargo:warning={EPOCH}: {e}: the players' translations will be made again");
            (code, 0, false)
        }
    };
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    let sources = out.join("sources.rs");
    std::fs::write(&sources, format!("{identity:?}\n")).unwrap_or_else(|e| panic!("{}: {e}", sources.display()));
    let live = out.join("live.rs");
    let text = format!(
        "/// The digest of the translator's code (`build/key.rs`).\npub const CODE: [u8; 32] = {code:?};\n\
         /// The identity translations are kept under (`sources.rs`).\npub const IDENTITY: [u8; 32] = {identity:?};\n\
         /// The epoch the file gives (0: the file does not read).\npub const EPOCH: u64 = {number};\n\
         /// Whether the file's proof names the code.\npub const PROVEN: bool = {proven};\n"
    );
    std::fs::write(&live, text).unwrap_or_else(|e| panic!("{}: {e}", live.display()));
    let mut list = String::new();
    for (rel, part) in &parts.parts {
        let _ = writeln!(list, "{} {rel}", part.word());
    }
    let listed = out.join("sources-files.txt");
    std::fs::write(&listed, list).unwrap_or_else(|e| panic!("{}: {e}", listed.display()));
}
