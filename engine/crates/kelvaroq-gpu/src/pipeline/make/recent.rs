// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::pipeline::manifest::format::key_bytes;

pub(super) const FILE: &str = "drawn-recent.txt";

const KEEP: usize = 8_000;

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = requested(std::env::var("KELVAROQ_KEEP_DRAWN_RECENT").ok().as_deref());
        tracing::info!(
            on,
            "pipelines: those drawn in the latest runs lead the drawn ones kept before their \
             first draw ({FILE}, KELVAROQ_KEEP_DRAWN_RECENT, =0 off)"
        );
        on
    })
}

fn requested(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

static NOTED: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub(super) fn noted(p: &super::Pending) {
    if !p.computes() && p.base.is_none() && !crate::pipeline::prepare::recording_only() {
        note(&p.key);
    }
}

fn note(key: &str) {
    if !enabled() {
        return;
    }
    NOTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(key.to_owned());
}

fn path() -> Option<PathBuf> {
    crate::pipeline::blobs::dir().map(|d| d.join(FILE))
}

pub(super) fn earlier() -> &'static [String] {
    static EARLIER: OnceLock<Vec<String>> = OnceLock::new();
    EARLIER.get_or_init(|| {
        if enabled() {
            path().map(|p| read(&p)).unwrap_or_default()
        } else {
            Vec::new()
        }
    })
}

fn read(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    text.lines()
        .map(str::trim)
        .filter(|l| key_bytes(l).is_some())
        .take(KEEP)
        .map(str::to_owned)
        .collect()
}

fn merged(this_run: &[String], earlier: &[String], keep: usize) -> Vec<String> {
    let mut seen = HashSet::new();
    this_run
        .iter()
        .chain(earlier)
        .filter(|k| seen.insert(k.as_str()))
        .take(keep)
        .cloned()
        .collect()
}

pub(super) fn reorder(order: &mut Vec<String>, local: usize, recent: &[String]) -> (usize, usize) {
    let local = local.min(order.len());
    if recent.is_empty() {
        return (local, 0);
    }
    let mut rank: HashMap<&str, usize> = HashMap::with_capacity(recent.len());
    for (i, key) in recent.iter().enumerate() {
        rank.entry(key.as_str()).or_insert(i);
    }
    let (mut led, mut own, mut shipped) = (Vec::new(), Vec::with_capacity(local), Vec::new());
    for (i, key) in std::mem::take(order).into_iter().enumerate() {
        match rank.get(key.as_str()) {
            Some(&r) => led.push((r, key)),
            None if i < local => own.push(key),
            None => shipped.push(key),
        }
    }
    led.sort_by_key(|e| e.0);
    let n = led.len();
    let local = n + own.len();
    order.extend(led.into_iter().map(|(_, key)| key));
    order.extend(own);
    order.extend(shipped);
    (local, n)
}

fn write(path: &Path, keys: &[String]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        for key in keys {
            writeln!(file, "{key}")?;
        }
        file.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

pub(in crate::pipeline) fn save() {
    if !enabled() {
        return;
    }
    let this_run = std::mem::take(&mut *NOTED.lock().unwrap_or_else(|e| e.into_inner()));
    if this_run.is_empty() {
        return;
    }
    let Some(path) = path() else { return };
    let keys = merged(&this_run, earlier(), KEEP);
    let saved = write(&path, &keys).is_ok();
    tracing::info!(
        saved,
        this_run = this_run.len(),
        kept = keys.len(),
        "pipelines: the graphics pipelines drawn in the latest runs, most recent first \
         ({FILE}, KELVAROQ_KEEP_DRAWN_RECENT)"
    );
}
