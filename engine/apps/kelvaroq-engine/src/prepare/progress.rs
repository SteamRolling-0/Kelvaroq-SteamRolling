// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub(super) const VARIABLE: &str = "KELVAROQ_PREPARE_PROGRESS";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Start,
    World,
    Quiet,
    Saving,
    Done,
    Capped,
    Failed,
}

impl Phase {
    pub(super) fn name(self) -> &'static str {
        match self {
            Phase::Start => "start",
            Phase::World => "world",
            Phase::Quiet => "quiet",
            Phase::Saving => "saving",
            Phase::Done => "done",
            Phase::Capped => "capped",
            Phase::Failed => "failed",
        }
    }

    fn ended(code: i32) -> Phase {
        match code {
            0 => Phase::Done,
            super::CAPPED => Phase::Capped,
            _ => Phase::Failed,
        }
    }
}

pub(super) fn path_for(cache: &Path) -> Option<PathBuf> {
    match std::env::var_os(VARIABLE) {
        Some(v) if v == "0" => None,
        Some(v) if !v.is_empty() => Some(PathBuf::from(v)),
        _ => Some(cache.join("prepare-progress.json")),
    }
}

pub(super) fn now_unix_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

pub(super) struct Progress {
    path: Option<PathBuf>,
    pid: u32,
    began_unix_ms: u64,
    phase: Phase,
    seen: u64,
    expected: u64,
    created: u64,
    exit_code: Option<i32>,
    written: Option<Instant>,
    said: bool,
}

impl Progress {
    pub(super) fn new(path: Option<PathBuf>, pid: u32, began_unix_ms: u64) -> Progress {
        Progress {
            path,
            pid,
            began_unix_ms,
            phase: Phase::Start,
            seen: 0,
            expected: 0,
            created: 0,
            exit_code: None,
            written: None,
            said: false,
        }
    }

    pub(super) fn counts(&mut self, seen: u64, expected: u64, created: u64) {
        if (self.seen, self.expected, self.created) == (seen, expected, created) {
            return;
        }
        (self.seen, self.expected, self.created) = (seen, expected, created);
        if self.written.is_none_or(|t| t.elapsed() >= Duration::from_millis(250)) {
            self.write();
        }
    }

    pub(super) fn phase(&mut self, phase: Phase) {
        self.phase = phase;
        self.write();
    }

    pub(super) fn end(&mut self, code: i32) {
        self.exit_code = Some(code);
        self.phase(Phase::ended(code));
    }

    pub(super) fn take_counts_from_file(&mut self) {
        let Some(text) = self.path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()) else { return };
        for (field, value) in [("seen", &mut self.seen), ("expected", &mut self.expected), ("created", &mut self.created)]
        {
            if let Some(n) = number(&text, field) {
                *value = n;
            }
        }
    }

    fn json(&self) -> String {
        let fraction = if self.expected == 0 {
            "null".to_owned()
        } else {
            format!("{:.4}", (self.seen as f64 / self.expected as f64).min(1.0))
        };
        let now = now_unix_ms();
        format!(
            "{{\"schema\":1,\"pid\":{},\"phase\":\"{}\",\"seen\":{},\"expected\":{},\"created\":{},\"fraction\":{fraction},\
             \"elapsed_ms\":{},\"exit_code\":{},\"updated_unix_ms\":{now}}}\n",
            self.pid,
            self.phase.name(),
            self.seen,
            self.expected,
            self.created,
            now.saturating_sub(self.began_unix_ms),
            self.exit_code.map_or("null".to_owned(), |c| c.to_string()),
        )
    }

    fn write(&mut self) {
        let Some(path) = self.path.clone() else { return };
        self.written = Some(Instant::now());
        let mut result = Ok(());
        for _ in 0..5 {
            result = publish(&path, &self.json());
            match &result {
                Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) => std::thread::sleep(Duration::from_millis(50)),
                _ => break,
            }
        }
        if let Err(e) = result
            && !std::mem::replace(&mut self.said, true)
        {
            tracing::warn!("prepare: the progress file {} is not written: {e}", path.display());
        }
    }
}

fn publish(path: &Path, text: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = std::fs::File::create(&tmp)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .and_then(|()| std::fs::rename(&tmp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

fn number(text: &str, field: &str) -> Option<u64> {
    let key = format!("\"{field}\":");
    let at = text.find(&key)? + key.len();
    let digits: String = text[at..].chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}
