use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use super::Pending;
use crate::pipeline::manifest::format::{key_bytes, key_text};

const LIMIT: usize = 64;
const FILE: &str = "draw-stalls.txt";
type Key = [u8; 16];
static OBSERVED: Mutex<Vec<(u64, Key)>> = Mutex::new(Vec::new());

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        parse(
            std::env::var("KELVAROQ_PIPELINE_STALL_ORDER")
                .ok()
                .as_deref(),
        )
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Off,
    Record,
    Prioritize,
}

fn parse(value: Option<&str>) -> Mode {
    match value {
        Some("1") => Mode::Prioritize,
        Some("record") => Mode::Record,
        _ => Mode::Off,
    }
}

fn remember(rows: &mut Vec<(u64, Key)>, key: Key, ms: u64) {
    if let Some((old, _)) = rows.iter_mut().find(|(_, k)| *k == key) {
        *old = (*old).max(ms);
    } else {
        rows.push((ms, key));
    }
    rows.sort_unstable_by(|a, b| b.cmp(a));
    rows.truncate(LIMIT);
}

pub(super) fn note(p: &Pending, waited: Duration, frame: u64) {
    if frame == 0 || p.computes() || mode() == Mode::Off || !matches!(p.made.get(), Some(Some(_))) {
        return;
    }
    let base = p.base.as_deref().unwrap_or(p);
    if base.slow.load(Ordering::Relaxed) || p.slow.load(Ordering::Relaxed) {
        return;
    }
    if let Some(key) = key_bytes(&base.key) {
        let mut rows = OBSERVED.lock().unwrap_or_else(|e| e.into_inner());
        remember(&mut rows, key, waited.as_millis() as u64);
    }
}

fn read(path: &Path) -> Vec<Key> {
    let mut buffer = String::new();
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    if file
        .take((LIMIT * 34) as u64)
        .read_to_string(&mut buffer)
        .is_err()
    {
        return Vec::new();
    }
    buffer.lines().filter_map(key_bytes).take(LIMIT).collect()
}

fn hints(mode: Mode, load: impl FnOnce() -> Vec<Key>) -> Vec<Key> {
    if mode == Mode::Prioritize {
        load()
    } else {
        Vec::new()
    }
}

pub(super) fn previous() -> Vec<Key> {
    hints(mode(), || {
        crate::pipeline::blobs::dir()
            .map(|dir| read(&dir.join(FILE)))
            .unwrap_or_default()
    })
}

pub(super) fn drain<T>(
    waiting: &mut HashMap<String, T>,
    hints: &[Key],
    order: &[String],
    local: usize,
    repeated: Option<&HashSet<String>>,
    mut keep: impl FnMut(T),
) {
    if !hints.is_empty() {
        let before = waiting.len();
        for key in hints {
            if let Some(item) = waiting.remove(&key_text(key)) {
                keep(item);
            }
        }
        tracing::info!(
            matched = before - waiting.len(),
            hints = hints.len(),
            "pipelines: previous draw stalls in the retention queue"
        );
    }
    super::retention::visit(order, local, repeated, |key| {
        if let Some(item) = waiting.remove(key) {
            keep(item);
        }
    });
}

fn write(path: &Path, rows: &[(u64, Key)]) -> std::io::Result<()> {
    let mut keys: Vec<Key> = rows.iter().map(|&(_, key)| key).collect();
    for key in read(path) {
        if keys.len() >= LIMIT {
            break;
        }
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = std::fs::File::create_new(&tmp)?;
    let result = (|| {
        for key in keys {
            writeln!(file, "{}", key_text(&key))?;
        }
        drop(file);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}

pub(in crate::pipeline) fn save() {
    if mode() == Mode::Off {
        return;
    }
    let Some(dir) = crate::pipeline::blobs::dir() else {
        return;
    };
    let rows = std::mem::take(&mut *OBSERVED.lock().unwrap_or_else(|e| e.into_inner()));
    if !rows.is_empty() {
        let saved = write(&dir.join(FILE), &rows).is_ok();
        tracing::info!(saved, observed = rows.len(), "pipelines: local draw stalls");
    }
}
