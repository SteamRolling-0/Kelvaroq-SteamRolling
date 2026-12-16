// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeSet;
use std::fmt::Write as _;

pub type Digest = [u8; 32];

pub const TOOL: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Epoch {
    pub epoch: u64,
    pub key: Digest,
    pub proof_sources: Digest,
    pub proof_corpus: Digest,
    pub proof_programs: u64,
    pub proof_forms: Vec<String>,
    pub proof_tool: u32,
    pub pending: bool,
    pub past: Vec<(u64, Digest)>,
}

impl Epoch {
    pub fn parse(text: &str) -> Result<Epoch, String> {
        let mut epoch = None;
        let mut key = None;
        let mut sources = None;
        let mut corpus = None;
        let mut programs = None;
        let mut forms: Option<Vec<String>> = None;
        let mut tool = None;
        let mut pending = None;
        let mut past = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let at = n + 1;
            let mut words = line.split_ascii_whitespace();
            let name = words.next().unwrap_or_default();
            let values: Vec<&str> = words.collect();
            match name {
                "epoch" => put(&mut epoch, number(&values, at)?, name, at)?,
                "key" => put(&mut key, digest_of(&values, at)?, name, at)?,
                "proof-sources" => put(&mut sources, digest_of(&values, at)?, name, at)?,
                "proof-corpus" => put(&mut corpus, digest_of(&values, at)?, name, at)?,
                "proof-programs" => put(&mut programs, number(&values, at)?, name, at)?,
                "proof-forms" => {
                    if values.is_empty() {
                        return Err(format!("line {at}: proof-forms names no form"));
                    }
                    put(&mut forms, values.iter().map(|v| v.to_string()).collect(), name, at)?;
                }
                "proof-tool" => {
                    let v = u32::try_from(number(&values, at)?).map_err(|_| format!("line {at}: proof-tool too large"))?;
                    put(&mut tool, v, name, at)?;
                }
                "proof-pending" => {
                    if values != ["1"] {
                        return Err(format!("line {at}: proof-pending takes the value 1 alone"));
                    }
                    put(&mut pending, true, name, at)?;
                }
                "past" => match values.as_slice() {
                    [n, hex] => {
                        let n = n.parse().map_err(|_| format!("line {at}: past: `{n}` is not an epoch"))?;
                        let key = from_hex(hex).ok_or_else(|| format!("line {at}: past: not 64 lower-case hex digits"))?;
                        past.push((n, key));
                    }
                    _ => return Err(format!("line {at}: past takes an epoch and its key")),
                },
                other => return Err(format!("line {at}: unknown field `{other}`")),
            }
        }
        let missing = |name: &str| format!("no `{name}` line");
        Ok(Epoch {
            epoch: epoch.ok_or_else(|| missing("epoch"))?,
            key: key.ok_or_else(|| missing("key"))?,
            proof_sources: sources.ok_or_else(|| missing("proof-sources"))?,
            proof_corpus: corpus.ok_or_else(|| missing("proof-corpus"))?,
            proof_programs: programs.ok_or_else(|| missing("proof-programs"))?,
            proof_forms: forms.ok_or_else(|| missing("proof-forms"))?,
            proof_tool: tool.ok_or_else(|| missing("proof-tool"))?,
            pending: pending.unwrap_or(false),
            past,
        })
    }

    pub fn text(&self) -> String {
        let mut out = String::from(HEADER);
        let _ = writeln!(out, "epoch {}", self.epoch);
        let _ = writeln!(out, "key {}", hex(&self.key));
        let _ = writeln!(out, "proof-sources {}", hex(&self.proof_sources));
        let _ = writeln!(out, "proof-corpus {}", hex(&self.proof_corpus));
        let _ = writeln!(out, "proof-programs {}", self.proof_programs);
        let _ = writeln!(out, "proof-forms {}", self.proof_forms.join(" "));
        let _ = writeln!(out, "proof-tool {}", self.proof_tool);
        if self.pending {
            out.push_str("proof-pending 1\n");
        }
        for (n, key) in &self.past {
            let _ = writeln!(out, "past {n} {}", hex(key));
        }
        out
    }

    pub fn faults(&self) -> Vec<String> {
        let mut faults = Vec::new();
        if self.epoch < 1 {
            faults.push("epoch is below 1".to_owned());
        }
        if self.key == [0; 32] {
            faults.push("key is zero".to_owned());
        }
        if self.proof_forms.is_empty() {
            faults.push("proof-forms names no form".to_owned());
        }
        if self.proof_tool == 0 {
            faults.push("proof-tool is 0".to_owned());
        }
        let mut before = 0;
        for (n, _) in &self.past {
            if *n >= self.epoch || *n <= before {
                faults.push(format!("past epoch {n} is not after the one before it and below epoch {}", self.epoch));
            }
            before = *n;
        }
        faults
    }

    pub fn proves(&self, code: &Digest) -> bool {
        !self.pending && self.proof_sources == *code && self.key != [0; 32]
    }

    pub fn identity(&self, code: &Digest) -> Digest {
        if self.proves(code) { self.key } else { *code }
    }
}

const HEADER: &str = "\
# The translator's epoch (crates/kelvaroq-translator/build/epoch.rs). Players' translations are kept under `key` while
# `proof-sources` is the digest of the translator's code and no proof is pending; otherwise under that digest. The
# translator's proof (kelvaroq-gpu, tests/translator_proof.rs, run on the PC) writes the `proof-*` and `past` lines.
";

fn put<T>(slot: &mut Option<T>, value: T, name: &str, at: usize) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("line {at}: a second `{name}` line"));
    }
    *slot = Some(value);
    Ok(())
}

fn number(values: &[&str], at: usize) -> Result<u64, String> {
    match values {
        [v] => v.parse().map_err(|_| format!("line {at}: `{v}` is not a number")),
        _ => Err(format!("line {at}: one number expected")),
    }
}

fn digest_of(values: &[&str], at: usize) -> Result<Digest, String> {
    match values {
        [v] => from_hex(v).ok_or_else(|| format!("line {at}: not 64 lower-case hex digits")),
        _ => Err(format!("line {at}: one digest expected")),
    }
}

pub fn hex(digest: &Digest) -> String {
    let mut out = String::with_capacity(64);
    for b in digest {
        let _ = write!(out, "{b:02x}");
    }
    out
}

pub fn from_hex(text: &str) -> Option<Digest> {
    if text.len() != 64 || !text.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) {
        return None;
    }
    let mut out = [0u8; 32];
    for (k, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * k..2 * k + 2], 16).ok()?;
    }
    Some(out)
}

pub fn epoch_key(epoch: u64, code: &Digest) -> Digest {
    let mut hash = blake3::Hasher::new();
    hash.update(b"kelvaroq translator epoch");
    hash.update(&epoch.to_le_bytes());
    hash.update(code);
    *hash.finalize().as_bytes()
}

pub fn code_of(identity: &Digest, file: &Epoch) -> Digest {
    if !file.pending && *identity == file.key { file.proof_sources } else { *identity }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub program: String,
    pub form: String,
    pub fingerprint: Digest,
}

pub fn list_text(entries: &[Entry]) -> String {
    let mut lines: Vec<String> =
        entries.iter().map(|e| format!("{} {} {}\n", e.program, e.form, hex(&e.fingerprint))).collect();
    lines.sort_unstable();
    lines.concat()
}

pub fn corpus_digest(list: &str) -> Digest {
    *blake3::hash(list.as_bytes()).as_bytes()
}

pub fn differing<'a>(before: &'a str, after: &'a str, most: usize) -> Vec<&'a str> {
    let a: BTreeSet<&str> = before.lines().collect();
    let b: BTreeSet<&str> = after.lines().collect();
    let programs: BTreeSet<&str> =
        a.symmetric_difference(&b).map(|line| line.split(' ').next().unwrap_or_default()).collect();
    programs.into_iter().take(most).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub code: Digest,
    pub corpus: Digest,
    pub programs: u64,
    pub missing: u64,
    pub forms: Vec<String>,
    pub new_epoch: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    Kept(Epoch),
    Opened(Epoch),
    Refused(Refusal),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Incomplete {
        programs: u64,
        missing: u64,
    },
    NoReference,
    Changed { epoch: u64, was: Digest, now: Digest },
}

pub fn decide(file: &Epoch, run: &Run) -> Decision {
    if run.programs == 0 || run.missing > 0 {
        return Decision::Refused(Refusal::Incomplete { programs: run.programs, missing: run.missing });
    }
    let proven = |mut e: Epoch| {
        e.proof_sources = run.code;
        e.proof_corpus = run.corpus;
        e.proof_programs = run.programs;
        e.proof_forms = run.forms.clone();
        e.proof_tool = TOOL;
        e.pending = false;
        e
    };
    if run.new_epoch {
        let mut next = file.clone();
        next.past.push((file.epoch, file.key));
        next.epoch = file.epoch + 1;
        next.key = epoch_key(next.epoch, &run.code);
        return Decision::Opened(proven(next));
    }
    if file.pending && file.proof_corpus == [0; 32] {
        return Decision::Refused(Refusal::NoReference);
    }
    if run.corpus != file.proof_corpus {
        return Decision::Refused(Refusal::Changed { epoch: file.epoch, was: file.proof_corpus, now: run.corpus });
    }
    Decision::Kept(proven(file.clone()))
}
