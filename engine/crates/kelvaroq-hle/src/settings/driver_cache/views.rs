// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::fmt::Write as _;

pub const LOCAL_DIR: &str = "%LOCALAPPDATA%\\NVIDIA\\DXCache";
pub const OTHER_DIR: &str = "other";
const MARK: &str = "\\nvidia\\dxcache\\";

fn folded(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}

pub fn in_dxcache(path: &str) -> bool {
    folded(path).contains(MARK)
}

pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Nvph,
    Shm,
    Other,
}

impl Kind {
    pub fn of(name: &str) -> Kind {
        let name = name.to_ascii_lowercase();
        if name.ends_with(".nvph") {
            Kind::Nvph
        } else if name.ends_with(".dxcache-shm") {
            Kind::Shm
        } else {
            Kind::Other
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Kind::Nvph => "nvph",
            Kind::Shm => "shm",
            Kind::Other => "other",
        }
    }
}

pub fn drive(folder: &str) -> Option<&str> {
    let b = folder.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':').then(|| &folder[..2])
}

pub fn local_folder(local_app_data: &str, device: &str) -> Option<String> {
    let rest = &local_app_data[drive(local_app_data)?.len()..];
    let device = device.trim_end_matches(['\\', '/']);
    if device.is_empty() {
        return None;
    }
    Some(folded(&format!("{device}{}\\NVIDIA\\DXCache\\", rest.trim_end_matches(['\\', '/']))))
}

fn in_folder(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|name| !name.is_empty() && !name.contains('\\'))
}

fn mb(bytes: u64) -> u64 {
    bytes.div_ceil(1 << 20)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub name: String,
    pub bytes: u64,
    pub mapped_mb: u64,
    pub kind: Kind,
    pub local: bool,
}

fn sort(files: &mut [File]) {
    files.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(b.mapped_mb.cmp(&a.mapped_mb)).then_with(|| a.name.cmp(&b.name)));
}

pub fn gather(views: impl IntoIterator<Item = (String, u64)>, folder: Option<&str>, mut size: impl FnMut(&str) -> Option<u64>) -> Vec<File> {
    let mut by_path: BTreeMap<String, (String, u64)> = BTreeMap::new();
    for (path, bytes) in views {
        if in_dxcache(&path) {
            by_path.entry(folded(&path)).or_insert_with(|| (path, 0)).1 += bytes;
        }
    }
    let mut files: Vec<File> = by_path
        .into_iter()
        .map(|(key, (path, mapped))| {
            let name = file_name(&path).to_owned();
            let local = folder.is_some_and(|f| in_folder(&key, f));
            File {
                bytes: if local { size(&name).unwrap_or(0) } else { 0 },
                mapped_mb: mb(mapped),
                kind: Kind::of(&name),
                local,
                name,
            }
        })
        .collect();
    sort(&mut files);
    files
}

#[derive(Clone, Debug)]
pub struct Check {
    pub when: &'static str,
    pub at_s: f64,
    pub at_utc: String,
    pub files: Vec<File>,
}

#[derive(Debug, Default)]
pub struct Record {
    pub checks: Vec<Check>,
}

impl Record {
    pub fn union(&self) -> Vec<File> {
        let mut all: Vec<File> = Vec::new();
        for f in self.checks.iter().flat_map(|c| &c.files) {
            match all.iter_mut().find(|a| a.name.eq_ignore_ascii_case(&f.name)) {
                Some(a) => {
                    let most = a.mapped_mb.max(f.mapped_mb);
                    *a = f.clone();
                    a.mapped_mb = most;
                }
                None => all.push(f.clone()),
            }
        }
        sort(&mut all);
        all
    }

    pub fn dir(&self) -> &'static str {
        if self.checks.iter().flat_map(|c| &c.files).all(|f| f.local) { LOCAL_DIR } else { OTHER_DIR }
    }

    pub fn json(&self) -> String {
        let mut out = String::new();
        let _ = write!(
            out,
            "{{\"dir\":{},\"at_utc\":{},\"checked\":[",
            quote(self.dir()),
            self.checks.last().map_or_else(|| "null".to_owned(), |c| quote(&c.at_utc))
        );
        for (i, c) in self.checks.iter().enumerate() {
            let at_s = if c.at_s.is_finite() && c.at_s > 0.0 { c.at_s } else { 0.0 };
            let _ = write!(
                out,
                "{}{{\"when\":{},\"at_s\":{at_s:.1},\"at_utc\":{},\"files\":{}}}",
                if i > 0 { "," } else { "" },
                quote(c.when),
                quote(&c.at_utc),
                files_json(&c.files)
            );
        }
        let _ = write!(out, "],\"files\":{}}}", files_json(&self.union()));
        out
    }
}

fn files_json(files: &[File]) -> String {
    let mut out = String::from("[");
    for (i, f) in files.iter().enumerate() {
        let _ = write!(
            out,
            "{}{{\"name\":{},\"bytes\":{},\"mapped_mb\":{},\"kind\":{}}}",
            if i > 0 { "," } else { "" },
            quote(&f.name),
            f.bytes,
            f.mapped_mb,
            quote(f.kind.word())
        );
    }
    out.push(']');
    out
}

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub const RELOOK_EVERY_S: f64 = 60.0;
pub const GAP_S: f64 = 2.0;
pub const LEAST_S: f64 = 10.0;

#[derive(Clone, Debug)]
pub struct Schedule {
    last_s: f64,
    frames: u64,
    frames_at_s: f64,
    gap_seen: bool,
    gap_waits: bool,
}

impl Schedule {
    pub fn new(now_s: f64, frames: u64) -> Schedule {
        Schedule { last_s: now_s, frames, frames_at_s: now_s, gap_seen: false, gap_waits: false }
    }

    pub fn looked(&mut self, now_s: f64) {
        self.last_s = now_s;
    }

    pub fn due(&mut self, now_s: f64, frames: u64, on: bool) -> Option<&'static str> {
        if !on {
            return None;
        }
        if frames != self.frames {
            self.frames = frames;
            self.frames_at_s = now_s;
            self.gap_seen = false;
        }
        if frames > 0 && !self.gap_seen && now_s - self.frames_at_s > GAP_S {
            self.gap_seen = true;
            self.gap_waits = true;
        }
        let since = now_s - self.last_s;
        if self.gap_waits && since >= LEAST_S {
            self.gap_waits = false;
            self.last_s = now_s;
            return Some("gap");
        }
        if since >= RELOOK_EVERY_S {
            self.last_s = now_s;
            return Some("recheck");
        }
        None
    }
}

pub fn changed(before: &[File], files: &[File]) -> bool {
    before.len() != files.len()
        || files.iter().any(|f| !before.iter().any(|b| b.name.eq_ignore_ascii_case(&f.name) && b.bytes == f.bytes))
}

pub fn keep_if_changed(record: &mut Record, check: Check) -> bool {
    let changed = record.checks.last().is_none_or(|last| changed(&last.files, &check.files));
    if changed {
        record.checks.push(check);
    }
    changed
}

pub fn line(files: &[File]) -> String {
    match files.first() {
        None => "driver cache views: none under DXCache".to_owned(),
        Some(f) => format!(
            "driver cache views: {} files under DXCache, the largest {} {} bytes ({} MB mapped)",
            files.len(),
            f.name,
            f.bytes,
            f.mapped_mb
        ),
    }
}
