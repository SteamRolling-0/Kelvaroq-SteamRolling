// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Key,
    Test,
    Data,
}

impl Part {
    pub fn word(self) -> &'static str {
        match self {
            Part::Key => "key",
            Part::Test => "test",
            Part::Data => "data",
        }
    }
}

pub struct Parts {
    pub parts: BTreeMap<String, Part>,
    pub unsure: Option<String>,
    pub cut_inline_tests: bool,
}

pub fn read(src: &Path) -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    walk(src, src, &mut files);
    files
}

fn walk(base: &Path, dir: &Path, files: &mut BTreeMap<String, String>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for entry in entries {
        let path = entry.unwrap_or_else(|e| panic!("{}: {e}", dir.display())).path();
        if path.is_dir() {
            walk(base, &path, files);
        } else if path.extension().is_some_and(|x| x == "rs") {
            let rel = path.strip_prefix(base).expect("under the base");
            let parts: Vec<_> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            files.insert(parts.join("/"), text);
        }
    }
}

pub fn is_data(rel: &str) -> bool {
    rel.starts_with("emit/by_hash/") || rel == "emit/sites/table.rs"
}

pub fn parts(files: &BTreeMap<String, String>, tests_in_key: bool) -> Parts {
    let (tests, unsure) = if tests_in_key { (BTreeSet::new(), None) } else { test_only(files) };
    let parts = files
        .keys()
        .map(|rel| {
            let part = if is_data(rel) {
                Part::Data
            } else if tests.contains(rel) {
                Part::Test
            } else {
                Part::Key
            };
            (rel.clone(), part)
        })
        .collect();
    Parts { parts, unsure, cut_inline_tests: !tests_in_key }
}

pub fn digest(files: &BTreeMap<String, String>, parts: &Parts) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    for (rel, text) in files {
        if parts.parts.get(rel) == Some(&Part::Key) {
            let code = if parts.cut_inline_tests {
                crate::code_only::code_only(&without_test_modules(text))
            } else {
                crate::code_only::code_only(text)
            };
            hash.update(&(code.len() as u64).to_le_bytes());
            hash.update(&code);
        }
    }
    *hash.finalize().as_bytes()
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Visit {
    file: String,
    dir: String,
    relative: Option<String>,
    test: bool,
}

fn test_only(files: &BTreeMap<String, String>) -> (BTreeSet<String>, Option<String>) {
    let scans: BTreeMap<&str, Scan> = files.iter().map(|(rel, text)| (rel.as_str(), scan(text))).collect();
    let mut kept = BTreeSet::new();
    let mut tested = BTreeSet::new();
    let mut unsure = None;
    let mut seen = BTreeSet::new();
    let mut queue = VecDeque::from([Visit { file: "lib.rs".into(), dir: String::new(), relative: None, test: false }]);
    while let Some(visit) = queue.pop_front() {
        if !seen.insert(visit.clone()) {
            continue;
        }
        let Some(here) = scans.get(visit.file.as_str()) else { continue };
        if visit.test {
            tested.insert(visit.file.clone());
        } else {
            kept.insert(visit.file.clone());
            if let Some(why) = &here.unsure {
                note(&mut unsure, || format!("{}: {why}", visit.file));
            }
            for literal in here.includes.iter().flatten() {
                let exact = join(dir_of(&visit.file), literal);
                if let Some(included) = scans.get(exact.as_str())
                    && (!included.mods.is_empty() || included.unsure.is_some())
                {
                    note(&mut unsure, || format!("{}: includes {exact}, which declares modules", visit.file));
                }
                let name = literal.rsplit(['/', '\\']).next().unwrap_or(literal);
                for rel in files.keys().filter(|rel| **rel == exact || rel.rsplit('/').next() == Some(name)) {
                    kept.insert(rel.clone());
                }
            }
        }
        for decl in &here.mods {
            let (mut dir, mut relative) = (visit.dir.clone(), visit.relative.clone());
            for (name, path) in &decl.inline {
                match path {
                    Some(path) => {
                        dir = join(&dir, path);
                        relative = None;
                    }
                    None => {
                        if let Some(r) = relative.take() {
                            dir = join(&dir, &r);
                        }
                        dir = join(&dir, name);
                    }
                }
            }
            let test = visit.test || decl.test;
            if let Some(path) = &decl.path {
                let file = join(&dir, path);
                queue.push_back(Visit { dir: dir_of(&file).to_string(), file, relative: None, test });
                continue;
            }
            let base = match &relative {
                Some(r) => join(&dir, r),
                None => dir,
            };
            let flat = join(&base, &format!("{}.rs", decl.name));
            if files.contains_key(&flat) {
                queue.push_back(Visit { file: flat, dir: base.clone(), relative: Some(decl.name.clone()), test });
            }
            let nested = join(&base, &format!("{}/mod.rs", decl.name));
            if files.contains_key(&nested) {
                queue.push_back(Visit { file: nested, dir: join(&base, &decl.name), relative: None, test });
            }
        }
    }
    match unsure {
        Some(why) => (BTreeSet::new(), Some(why)),
        None => (tested.difference(&kept).cloned().collect(), None),
    }
}

pub fn without_test_modules(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (from, to) in test_module_spans(text) {
        out.push_str(&text[at..from]);
        out.push(' ');
        at = to;
    }
    out.push_str(&text[at..]);
    out
}

pub fn test_module_spans(text: &str) -> Vec<(usize, usize)> {
    let (t, spans) = spanned(text);
    let opens_attr = |k: usize| t.get(k) == Some(&Tok::Punct(b'#')) && t.get(k + 1) == Some(&Tok::Punct(b'['));
    let is = |k: usize, word: &str| matches!(t.get(k), Some(Tok::Ident(w)) if w == word);
    let mut cuts = Vec::new();
    let mut k = 0;
    while k < t.len() {
        if !opens_attr(k) {
            k += 1;
            continue;
        }
        let first = k;
        let mut test = false;
        while opens_attr(k) {
            let end = group_end(&t, k + 1);
            test |= test_cfg(&t[k + 2..end.saturating_sub(1).max(k + 2)]);
            k = end;
        }
        let mut item = k;
        if is(item, "pub") {
            item += 1;
            if t.get(item) == Some(&Tok::Punct(b'(')) {
                item = group_end(&t, item);
            }
        }
        if test
            && is(item, "mod")
            && matches!(t.get(item + 1), Some(Tok::Ident(_)))
            && t.get(item + 2) == Some(&Tok::Punct(b'{'))
        {
            let end = group_end(&t, item + 2);
            cuts.push((spans[first].0, spans[end - 1].1));
            k = end;
        }
    }
    cuts
}

fn note(slot: &mut Option<String>, why: impl FnOnce() -> String) {
    if slot.is_none() {
        *slot = Some(why());
    }
}

fn join(dir: &str, rel: &str) -> String {
    let rel = rel.replace('\\', "/");
    if rel.starts_with('/') || rel.as_bytes().get(1) == Some(&b':') {
        return format!("<outside>/{rel}");
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for part in rel.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return format!("<outside>/{rel}");
                }
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

fn dir_of(file: &str) -> &str {
    file.rsplit_once('/').map_or("", |(dir, _)| dir)
}

struct Decl {
    inline: Vec<(String, Option<String>)>,
    name: String,
    path: Option<String>,
    test: bool,
}

struct Scan {
    mods: Vec<Decl>,
    includes: Vec<Vec<String>>,
    unsure: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Ident(String),
    Str(String),
    Punct(u8),
    Other,
}

enum Frame {
    Module(String, Option<String>, bool),
    Other,
}

fn scan(text: &str) -> Scan {
    let t = tokens(text);
    let mut out = Scan { mods: Vec::new(), includes: Vec::new(), unsure: None };
    let mut frames: Vec<Frame> = Vec::new();
    let mut attrs: Vec<&[Tok]> = Vec::new();
    let mut k = 0;
    while k < t.len() {
        match &t[k] {
            Tok::Punct(b'#') if t.get(k + 1) == Some(&Tok::Punct(b'[')) => {
                let end = group_end(&t, k + 1);
                attrs.push(&t[k + 2..end.saturating_sub(1).max(k + 2)]);
                k = end;
                continue;
            }
            Tok::Punct(b'#') if t.get(k + 1) == Some(&Tok::Punct(b'!')) && t.get(k + 2) == Some(&Tok::Punct(b'[')) => {
                k = group_end(&t, k + 2);
            }
            Tok::Ident(w) if w == "pub" => {
                k += 1;
                if t.get(k) == Some(&Tok::Punct(b'(')) {
                    k = group_end(&t, k);
                }
                continue;
            }
            Tok::Ident(w) if w == "mod" => {
                let name = match t.get(k + 1) {
                    Some(Tok::Ident(name)) => name.trim_start_matches("r#").to_string(),
                    _ => {
                        note(&mut out.unsure, || "a `mod` with no plain name".into());
                        k += 1;
                        attrs.clear();
                        continue;
                    }
                };
                let path = path_attr(&attrs);
                let test = attrs.iter().any(|a| test_cfg(a));
                match t.get(k + 2) {
                    Some(Tok::Punct(b'{')) => {
                        frames.push(Frame::Module(name, path, test));
                        k += 3;
                    }
                    Some(Tok::Punct(b';')) => {
                        let placed = frames.iter().all(|f| matches!(f, Frame::Module(..)));
                        let cfg_path = attrs.iter().any(|a| {
                            a.first() == Some(&Tok::Ident("cfg_attr".into())) && a.contains(&Tok::Ident("path".into()))
                        });
                        if !placed {
                            note(&mut out.unsure, || format!("`mod {name};` inside a function, a macro or a bracket"));
                        } else if cfg_path {
                            note(&mut out.unsure, || format!("`mod {name};` with a path from a `cfg_attr`"));
                        } else {
                            let mut inline = Vec::new();
                            let mut under_test = test;
                            for frame in &frames {
                                if let Frame::Module(outer, outer_path, outer_test) = frame {
                                    inline.push((outer.clone(), outer_path.clone()));
                                    under_test |= *outer_test;
                                }
                            }
                            out.mods.push(Decl { inline, name, path, test: under_test });
                        }
                        k += 3;
                    }
                    _ => {
                        note(&mut out.unsure, || format!("`mod {name}` followed by neither `;` nor `{{`"));
                        k += 2;
                    }
                }
                attrs.clear();
                continue;
            }
            Tok::Ident(w)
                if matches!(w.as_str(), "include" | "include_str" | "include_bytes")
                    && t.get(k + 1) == Some(&Tok::Punct(b'!'))
                    && matches!(t.get(k + 2), Some(Tok::Punct(b'(' | b'[' | b'{'))) =>
            {
                let end = group_end(&t, k + 2);
                let literals = t[k + 3..end.max(k + 3)]
                    .iter()
                    .filter_map(|x| match x {
                        Tok::Str(s) => Some(s.clone()),
                        _ => None,
                    })
                    .collect();
                out.includes.push(literals);
                k = end;
            }
            Tok::Punct(b'{' | b'(' | b'[') => {
                frames.push(Frame::Other);
                k += 1;
            }
            Tok::Punct(b'}' | b')' | b']') => {
                frames.pop();
                k += 1;
            }
            _ => k += 1,
        }
        attrs.clear();
    }
    out
}

fn group_end(t: &[Tok], open: usize) -> usize {
    let mut depth = 0usize;
    for (k, tok) in t.iter().enumerate().skip(open) {
        match tok {
            Tok::Punct(b'(' | b'[' | b'{') => depth += 1,
            Tok::Punct(b')' | b']' | b'}') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return k + 1;
                }
            }
            _ => {}
        }
    }
    t.len()
}

fn path_attr(attrs: &[&[Tok]]) -> Option<String> {
    attrs.iter().find_map(|a| match a {
        [Tok::Ident(w), Tok::Punct(b'='), Tok::Str(path)] if w == "path" => Some(path.clone()),
        _ => None,
    })
}

fn test_cfg(attr: &[Tok]) -> bool {
    if attr.first() != Some(&Tok::Ident("cfg".into())) || attr.get(1) != Some(&Tok::Punct(b'(')) {
        return false;
    }
    let mut k = 2;
    let only = only_when_testing(attr, &mut k);
    only && k + 1 == attr.len() && attr.get(k) == Some(&Tok::Punct(b')'))
}

fn only_when_testing(t: &[Tok], k: &mut usize) -> bool {
    let Some(Tok::Ident(word)) = t.get(*k) else {
        *k = t.len();
        return false;
    };
    *k += 1;
    match t.get(*k) {
        Some(Tok::Punct(b'=')) => {
            *k += 2;
            false
        }
        Some(Tok::Punct(b'(')) => {
            *k += 1;
            let mut any = false;
            while *k < t.len() && t[*k] != Tok::Punct(b')') {
                any |= only_when_testing(t, k);
                match t.get(*k) {
                    Some(Tok::Punct(b',')) => *k += 1,
                    Some(Tok::Punct(b')')) => {}
                    _ => {
                        *k = t.len();
                        return false;
                    }
                }
            }
            *k += 1;
            word == "all" && any
        }
        _ => word == "test",
    }
}

fn tokens(text: &str) -> Vec<Tok> {
    spanned(text).0
}

fn spanned(text: &str) -> (Vec<Tok>, Vec<(usize, usize)>) {
    let b = text.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c >= 0x80;
    let mut out = Vec::new();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let (at, made) = (i, out.len());
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            let mut depth = 0usize;
            while i < b.len() {
                if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
        } else if c == b'"' {
            let (s, end) = string(b, i + 1);
            out.push(Tok::Str(s));
            i = end;
        } else if c == b'\'' {
            i = quote_end(b, i);
            out.push(Tok::Other);
        } else if word(c) {
            let start = i;
            while i < b.len() && word(b[i]) {
                i += 1;
            }
            let w = &text[start..i];
            if c.is_ascii_digit() {
                out.push(Tok::Other);
            } else if matches!(w, "r" | "br" | "cr") && matches!(b.get(i), Some(b'"' | b'#')) {
                let mut j = i;
                while b.get(j) == Some(&b'#') {
                    j += 1;
                }
                let hashes = j - i;
                if b.get(j) == Some(&b'"') {
                    let body = j + 1;
                    let closes = |at: usize| b[at] == b'"' && b.get(at + 1..at + 1 + hashes).is_some_and(|h| h.iter().all(|&x| x == b'#'));
                    let mut end = body;
                    while end < b.len() && !closes(end) {
                        end += 1;
                    }
                    out.push(Tok::Str(text[body.min(b.len())..end].to_string()));
                    i = (end + 1 + hashes).min(b.len());
                } else if w == "r" && hashes == 1 && b.get(j).is_some_and(|&x| word(x)) {
                    let mut end = j;
                    while end < b.len() && word(b[end]) {
                        end += 1;
                    }
                    out.push(Tok::Ident(format!("r#{}", &text[j..end])));
                    i = end;
                } else {
                    out.push(Tok::Ident(w.to_string()));
                }
            } else if matches!(w, "b" | "c") && b.get(i) == Some(&b'"') {
                let (s, end) = string(b, i + 1);
                out.push(Tok::Str(s));
                i = end;
            } else if w == "b" && b.get(i) == Some(&b'\'') {
                i = quote_end(b, i);
                out.push(Tok::Other);
            } else {
                out.push(Tok::Ident(w.to_string()));
            }
        } else {
            out.push(Tok::Punct(c));
            i += 1;
        }
        if out.len() > made {
            spans.push((at, i));
        }
    }
    (out, spans)
}

fn string(b: &[u8], start: usize) -> (String, usize) {
    let mut s = Vec::new();
    let mut j = start;
    while j < b.len() && b[j] != b'"' {
        if b[j] == b'\\' && j + 1 < b.len() {
            match b[j + 1] {
                q @ (b'\\' | b'"' | b'\'') => s.push(q),
                other => s.extend_from_slice(&[b'\\', other]),
            }
            j += 2;
        } else {
            s.push(b[j]);
            j += 1;
        }
    }
    (String::from_utf8_lossy(&s).into_owned(), (j + 1).min(b.len()))
}

fn quote_end(b: &[u8], i: usize) -> usize {
    if b.get(i + 1) == Some(&b'\\') {
        let mut j = i + 3;
        while j < b.len() && b[j] != b'\'' {
            j += 1;
        }
        return (j + 1).min(b.len());
    }
    if let Some(&first) = b.get(i + 1) {
        let len = match first {
            0x00..=0x7f => 1,
            0xc0..=0xdf => 2,
            0xe0..=0xef => 3,
            _ => 4,
        };
        if b.get(i + 1 + len) == Some(&b'\'') {
            return i + 2 + len;
        }
    }
    let mut j = i + 1;
    while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] >= 0x80) {
        j += 1;
    }
    j
}
