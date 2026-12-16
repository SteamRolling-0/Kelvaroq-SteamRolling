// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
use serde_json::Value;

pub const MOST_IMAGE: u64 = 16 << 20;
pub const MOST_PAGE_LINES: usize = 5000;

fn digits(s: &str, n: usize) -> bool {
    s.len() == n && s.bytes().all(|b| b.is_ascii_digit())
}
pub const MOST_SUFFIX: usize = 32;
fn run_folder(s: &str) -> bool {
    if !s.is_ascii() || s.len() < 15 || !digits(&s[..8], 8) || s.as_bytes()[8] != b'-' || !digits(&s[9..15], 6) {
        return false;
    }
    let rest = &s[15..];
    rest.is_empty()
        || (rest.len() >= 2
            && rest.len() <= MOST_SUFFIX + 1
            && rest.starts_with('-')
            && rest[1..].bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}
fn step_folder(s: &str) -> bool {
    ["step-", "run-", "config-"]
        .iter()
        .any(|p| s.strip_prefix(p).is_some_and(|n| !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit())))
}
pub fn run_id(id: &str) -> bool {
    let Some((kind, rest)) = id.split_once(':') else { return false };
    if kind != "run" && kind != "sweep" || id.len() > 160 {
        return false;
    }
    let mut parts = rest.split('/');
    let (Some(folder), step, None) = (parts.next(), parts.next(), parts.next()) else { return false };
    if !run_folder(folder) || step.is_some_and(|s| !step_folder(s)) {
        return false;
    }
    (kind == "sweep") == folder.ends_with("-sweep")
}
pub fn shot_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') && s.as_bytes()[0].is_ascii_alphanumeric()
}
pub fn job_id(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("job:") else { return false };
    rest.is_ascii() && rest.len() == 20 && run_folder(&rest[..15]) && rest.as_bytes()[15] == b'-' && rest[16..].bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
pub fn profile_name(s: &str) -> bool {
    let t = s.trim();
    !t.is_empty() && s.chars().count() <= 40 && s.chars().all(|c| c.is_alphanumeric() || c == ' ' || c == '-' || c == '_')
}
pub fn game(s: &str) -> bool {
    !s.is_empty() && s.len() <= 3 && s.bytes().all(|b| b.is_ascii_digit()) && s != "0"
}
pub fn session_id(s: &str) -> bool {
    let name = s.strip_prefix("session:").unwrap_or(s);
    !name.is_empty()
        && name.len() <= 80
        && !name.contains("..")
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

pub struct Masks {
    pairs: Vec<(String, &'static str)>,
}
impl Masks {
    pub fn new() -> Masks {
        let mut pairs = vec![];
        for (var, name) in [("LOCALAPPDATA", "%LOCALAPPDATA%"), ("APPDATA", "%APPDATA%"), ("USERPROFILE", "%USERPROFILE%")] {
            if let Some(v) = std::env::var_os(var) {
                let v = v.to_string_lossy().trim_end_matches('\\').to_string();
                if v.len() > 3 {
                    pairs.push((v, name));
                }
            }
        }
        Masks { pairs }
    }
    pub fn text(&self, s: &str) -> String {
        let mut out = s.to_string();
        for (path, name) in &self.pairs {
            if path.is_empty() {
                continue;
            }
            let lower = out.to_lowercase();
            let needle = path.to_lowercase();
            if lower.len() != out.len() {
                out = out.replace(path.as_str(), name);
                continue;
            }
            let mut result = String::with_capacity(out.len());
            let mut from = 0;
            while let Some(at) = lower[from..].find(&needle) {
                result.push_str(&out[from..from + at]);
                result.push_str(name);
                from += at + needle.len();
            }
            result.push_str(&out[from..]);
            out = result;
        }
        out
    }
    pub fn value(&self, v: &Value) -> Value {
        match v {
            Value::String(s) => Value::String(self.text(s)),
            Value::Array(a) => Value::Array(a.iter().map(|x| self.value(x)).collect()),
            Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), self.value(x))).collect()),
            other => other.clone(),
        }
    }
}

pub fn base64_ok(s: &str) -> bool {
    let body = s.trim_end_matches('=');
    !s.is_empty() && s.len() as u64 <= MOST_IMAGE && s.len() - body.len() <= 2 && s.len() % 4 == 0 && body.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}
