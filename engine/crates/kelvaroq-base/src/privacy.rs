// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::borrow::Cow;
use std::sync::RwLock;

struct Redaction {
    needle: String,
    with: &'static str,
    bounded: bool,
}

static LIST: RwLock<Vec<Redaction>> = RwLock::new(Vec::new());

const COMMON: [&str; 24] = [
    "game", "games", "content", "app", "apps", "application", "main", "launcher", "client", "data", "default", "title",
    "xbox", "xboxgames", "windowsapps", "microsoft", "program", "files", "user", "users", "admin", "administrator",
    "public", "kelvaroq",
];

pub fn redact(needle: &str, with: &'static str, bounded: bool) {
    let needle = needle.trim().trim_end_matches(['\\', '/']);
    if needle.chars().count() < 3 || (bounded && COMMON.iter().any(|c| c.eq_ignore_ascii_case(needle))) {
        return;
    }
    let mut list = LIST.write().unwrap_or_else(|e| e.into_inner());
    let variants = [needle.to_owned(), needle.replace('\\', "/")];
    for needle in variants {
        if !list.iter().any(|r| r.needle.eq_ignore_ascii_case(&needle)) {
            list.push(Redaction { needle, with, bounded });
        }
    }
    list.sort_by_key(|r| std::cmp::Reverse(r.needle.len()));
}

pub fn redact_user() {
    let var = |key: &str| std::env::var_os(key).map(|v| v.to_string_lossy().into_owned()).filter(|v| !v.trim().is_empty());
    if let Some(profile) = var("USERPROFILE") {
        redact(&profile, "%USERPROFILE%", false);
        if let Some(rest) = drive_less(&profile) {
            redact(rest, "%USERPROFILE%", false);
        }
    }
    if let Some(name) = var("USERNAME") {
        redact(&name, "<user>", true);
    }
    for key in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Some(folder) = var(key) {
            redact(&folder, "%OneDrive%", false);
        }
    }
    if let Some(name) = var("COMPUTERNAME") {
        redact(&name, "<computer>", true);
    }
    if let Some(server) = var("LOGONSERVER") {
        redact(server.trim_start_matches('\\'), "<computer>", true);
    }
    for key in ["USERDOMAIN", "USERDOMAIN_ROAMINGPROFILE"] {
        if let Some(domain) = var(key) {
            redact(&domain, "<domain>", true);
        }
    }
}

fn drive_less(path: &str) -> Option<&str> {
    let b = path.as_bytes();
    (b.len() > 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')).then(|| &path[2..])
}

pub fn scrub(text: &str) -> Cow<'_, str> {
    let list = read();
    let mut out: Option<String> = None;
    for r in list.iter() {
        if let Some(replaced) = replace(out.as_deref().unwrap_or(text), r) {
            out = Some(replaced);
        }
    }
    drop(list);
    match out {
        Some(replaced) => Cow::Owned(scrub_more(&replaced).into_owned()),
        None => scrub_more(text),
    }
}

fn scrub_more(text: &str) -> Cow<'_, str> {
    const SID: &str = "S-1-5-21-";
    let has_sid = text.as_bytes().windows(SID.len()).any(|w| w.eq_ignore_ascii_case(SID.as_bytes()));
    if !text.contains('@') && !has_sid {
        return Cow::Borrowed(text);
    }
    let b = text.as_bytes();
    let local = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'%' | b'+' | b'-');
    let host = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-');
    let mut out = String::with_capacity(text.len());
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        if b[i] == b'@' {
            let start = (0..i).rev().take_while(|&j| local(b[j])).last().unwrap_or(i);
            let mut end = (i + 1..b.len()).take_while(|&j| host(b[j])).last().map_or(i + 1, |j| j + 1);
            while end > i + 1 && matches!(b[end - 1], b'.' | b'-') {
                end -= 1;
            }
            let domain = &text[i + 1..end];
            let tld = domain.rsplit('.').next().unwrap_or("");
            if start < i && domain.contains('.') && tld.len() >= 2 && tld.bytes().all(|c| c.is_ascii_alphabetic()) {
                out.push_str(&text[last..start]);
                out.push_str("<e-mail>");
                (last, i) = (end, end);
                continue;
            }
        } else if b.len() - i > SID.len() && b[i..i + SID.len()].eq_ignore_ascii_case(SID.as_bytes()) && b[i + SID.len()].is_ascii_digit() {
            let end = (i + SID.len()..b.len()).take_while(|&j| b[j].is_ascii_digit() || b[j] == b'-').last().map_or(i, |j| j + 1);
            out.push_str(&text[last..i + SID.len()]);
            out.push_str("<sid>");
            (last, i) = (end, end);
            continue;
        }
        i += 1;
    }
    if last == 0 {
        return Cow::Borrowed(text);
    }
    out.push_str(&text[last..]);
    Cow::Owned(out)
}

pub fn scrub_into(text: &str, out: &mut String) {
    out.clear();
    match scrub(text) {
        Cow::Borrowed(same) => out.push_str(same),
        Cow::Owned(replaced) => out.push_str(&replaced),
    }
}

pub fn mask(data: &mut [u8]) {
    let forms = all_forms(environment());
    for _ in 0..3 {
        let found = scan(data, &forms);
        if found.is_empty() {
            return;
        }
        for (start, end, unit) in found {
            blank_units(&mut data[start..end], unit);
        }
    }
}

pub fn left(data: &[u8]) -> usize {
    scan(data, &all_forms(environment())).len()
}

fn environment() -> impl Iterator<Item = (String, String)> {
    std::env::vars_os().map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned()))
}

struct Form {
    bytes: Vec<u8>,
    unit: usize,
    from: usize,
}

const ENV_LEAST: usize = 4;

fn all_forms(vars: impl Iterator<Item = (String, String)>) -> Vec<Form> {
    let mut out = Vec::new();
    for (key, value) in vars {
        if value.trim().is_empty() {
            continue;
        }
        let ours = key.get(..9).is_some_and(|start| start.eq_ignore_ascii_case("KELVAROQ_")) && key.len() > 9;
        let path = value.contains(['\\', '/', ':']);
        if ours && !path {
            continue;
        }
        let text = format!("{key}={value}");
        if text.chars().count() >= ENV_LEAST {
            forms(&text, if ours { key.chars().count() + 1 } else { 0 }, &mut out);
        }
    }
    for r in read().iter() {
        forms(&r.needle, 0, &mut out);
    }
    out.sort_by_key(|f| std::cmp::Reverse(f.bytes.len()));
    out
}

fn forms(text: &str, from: usize, out: &mut Vec<Form>) {
    let utf8 = text.char_indices().nth(from).map_or(text.len(), |(at, _)| at);
    out.push(Form { bytes: text.as_bytes().to_vec(), unit: 1, from: utf8 });
    let wide = text.chars().take(from).map(char::len_utf16).sum::<usize>() * 2;
    out.push(Form { bytes: text.encode_utf16().flat_map(u16::to_le_bytes).collect(), unit: 2, from: wide });
    if !text.is_ascii() && text.chars().all(|c| (c as u32) < 0x100) {
        out.push(Form { bytes: text.chars().map(|c| c as u8).collect(), unit: 1, from });
    }
}

fn scan(data: &[u8], forms: &[Form]) -> Vec<(usize, usize, usize)> {
    let mut by_first: Vec<Vec<usize>> = vec![Vec::new(); 256];
    for (i, f) in forms.iter().enumerate() {
        if let Some(&b) = f.bytes.first() {
            by_first[usize::from(b.to_ascii_lowercase())].push(i);
        }
    }
    let mut found = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let first = data[i].to_ascii_lowercase();
        let hit = by_first[usize::from(first)].iter().map(|&k| &forms[k]).find(|f| {
            let end = i + f.bytes.len();
            end <= data.len() && data[i..end].eq_ignore_ascii_case(&f.bytes)
        });
        if let Some(f) = hit {
            found.push((i + f.from, i + f.bytes.len(), f.unit));
            i += f.bytes.len();
            continue;
        }
        if first == b's'
            && let Some((end, unit)) = sid_at(data, i, 1).map(|e| (e, 1)).or_else(|| sid_at(data, i, 2).map(|e| (e, 2)))
        {
            found.push((i + SID_PREFIX.len() * unit, end, unit));
            i = end;
            continue;
        }
        i += 1;
    }
    found
}

const SID_PREFIX: &[u8] = b"s-1-5-21-";

fn sid_at(data: &[u8], at: usize, unit: usize) -> Option<usize> {
    const SID: &[u8] = SID_PREFIX;
    let unit_at = |k: usize| -> Option<u8> {
        let p = at + k * unit;
        let b = *data.get(p)?;
        (unit == 1 || *data.get(p + 1)? == 0).then_some(b)
    };
    if !(0..SID.len()).all(|k| unit_at(k).is_some_and(|b| b.to_ascii_lowercase() == SID[k])) {
        return None;
    }
    let mut k = SID.len();
    while unit_at(k).is_some_and(|b| b.is_ascii_digit() || b == b'-') {
        k += 1;
    }
    (k > SID.len() && unit_at(SID.len()).is_some_and(|b| b.is_ascii_digit())).then_some(at + k * unit)
}

fn blank_units(part: &mut [u8], unit: usize) {
    for u in (0..part.len()).step_by(unit) {
        part[u] = b'_';
        if unit == 2 && u + 1 < part.len() {
            part[u + 1] = 0;
        }
    }
}

fn read() -> std::sync::RwLockReadGuard<'static, Vec<Redaction>> {
    LIST.read().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn replace(text: &str, r: &Redaction) -> Option<String> {
    let (hay, needle) = (text.as_bytes(), r.needle.as_bytes());
    let mut out: Option<String> = None;
    let (mut last, mut i) = (0, 0);
    while i + needle.len() <= hay.len() {
        if hay[i..i + needle.len()].eq_ignore_ascii_case(needle)
            && (!r.bounded || word_at(hay, i, i + needle.len(), 1))
        {
            let o = out.get_or_insert_with(|| String::with_capacity(text.len()));
            o.push_str(&text[last..i]);
            o.push_str(r.with);
            i += needle.len();
            last = i;
        } else {
            i += 1;
        }
    }
    out.map(|mut o| {
        o.push_str(&text[last..]);
        o
    })
}

fn word_at(hay: &[u8], start: usize, end: usize, unit: usize) -> bool {
    let letter = |at: usize| {
        let value = if unit == 2 { u16::from_le_bytes([hay[at], hay[at + 1]]) } else { u16::from(hay[at]) };
        value >= 0x80 || (value as u8).is_ascii_alphanumeric()
    };
    (start < unit || !letter(start - unit)) && (end + unit > hay.len() || !letter(end))
}
