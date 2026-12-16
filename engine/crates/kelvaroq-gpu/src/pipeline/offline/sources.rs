// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

pub fn new_by_key<'a>(own: impl IntoIterator<Item = &'a str>, added: impl IntoIterator<Item = &'a str>) -> Vec<usize> {
    let mut seen: HashSet<&str> = own.into_iter().collect();
    added.into_iter().enumerate().filter(|&(_, key)| seen.insert(key)).map(|(i, _)| i).collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub total: usize,
    pub buildable: usize,
    pub waiting: usize,
}

pub fn count<'a>(records: impl IntoIterator<Item = &'a [u32]>, present: &[bool]) -> Counts {
    let mut counts = Counts::default();
    for shaders in records {
        counts.total += 1;
        if shaders.iter().all(|&s| present.get(s as usize).copied().unwrap_or(false)) {
            counts.buildable += 1;
        } else {
            counts.waiting += 1;
        }
    }
    counts
}

pub fn file_name(console: &str) -> String {
    format!("pipelines-{console}.kvm")
}

pub fn packaged(exe_dir: &Path, console: &str) -> [PathBuf; 2] {
    let name = file_name(console);
    [exe_dir.join("manifest").join(&name), exe_dir.join("native").join("manifest").join(&name)]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token<'a> {
    None,
    Used(&'a str),
    Refused(&'a str),
}

impl fmt::Display for Token<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Token::None => write!(f, "manifest none"),
            Token::Used(digest) => write!(f, "manifest used {digest}"),
            Token::Refused(digest) => write!(f, "manifest refused {digest}"),
        }
    }
}

pub fn completion(host: &str, stamp: &str, token: Token<'_>) -> String {
    format!("{host} {} {token}", stamp.trim_end())
}

pub fn completes(saved: &str, host: &str, stamp: &str, digest: Option<&str>) -> bool {
    match digest {
        None => saved == completion(host, stamp, Token::None),
        Some(d) => [Token::Used(d), Token::Refused(d)].into_iter().any(|t| saved == completion(host, stamp, t)),
    }
}
