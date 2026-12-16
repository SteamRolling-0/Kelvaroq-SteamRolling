// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::thread::Thread;
use std::time::{Duration, Instant, SystemTime};

use kelvaroq_gpu::overlay::notice::{self as toast, Notice};
use serde_json::{Value, json};

const EVERY: Duration = Duration::from_secs(30);
const KEPT: usize = 64;
const LARGEST: u64 = 64 * 1024;
const LONGEST: usize = 240;
const SHOWN_FORMAT: &str = "kelvaroq-notices-shown";

fn file() -> Option<(PathBuf, String)> {
    if let Some(p) = std::env::var_os("KELVAROQ_NOTICE_FILE").filter(|p| !p.is_empty()) {
        let p = PathBuf::from(p);
        let named = p.display().to_string();
        return Some((p, named));
    }
    let local = std::env::var_os("LOCALAPPDATA").filter(|d| !d.is_empty())?;
    Some((PathBuf::from(local).join("Kelvaroq").join("notice.json"), "%LOCALAPPDATA%\\Kelvaroq\\notice.json".to_owned()))
}

fn shown_path() -> PathBuf {
    super::editor::path().with_file_name("notices-shown.json")
}

static SHOWN_NOW: Mutex<Vec<String>> = Mutex::new(Vec::new());
static THREAD: OnceLock<Thread> = OnceLock::new();

fn shown(id: &str) {
    SHOWN_NOW.lock().unwrap_or_else(|e| e.into_inner()).push(id.to_owned());
    if let Some(thread) = THREAD.get() {
        thread.unpark();
    }
}

pub(super) fn start() {
    if !toast::enabled() {
        tracing::info!("notice: off (KELVAROQ_NOTICES=0)");
        return;
    }
    let Some((path, named)) = file() else {
        tracing::info!("notice: no LOCALAPPDATA folder, no notices this run");
        return;
    };
    toast::on_shown(shown);
    let spawned = std::thread::Builder::new().name("kelvaroq-notices".into()).spawn(move || {
        let _ = THREAD.set(std::thread::current());
        let kept = shown_path();
        let mut seen = read_seen(&kept);
        let mut watch = Watch { time: None, offered: None };
        let mut next = Instant::now();
        loop {
            keep(&kept, &mut seen);
            let now = Instant::now();
            if now >= next {
                watch.look(&path, &named, &seen);
                next = now + EVERY;
            }
            std::thread::park_timeout(next.saturating_duration_since(Instant::now()));
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("notice: no thread to read the launcher's notices ({e})");
    }
}

struct Watch {
    time: Option<Option<SystemTime>>,
    offered: Option<String>,
}

impl Watch {
    fn look(&mut self, path: &Path, named: &str, seen: &[String]) {
        let time = std::fs::metadata(path).ok().filter(|m| m.is_file()).map(|m| m.modified().unwrap_or(SystemTime::UNIX_EPOCH));
        if self.time == Some(time) {
            return;
        }
        let first = self.time.is_none();
        self.time = Some(time);
        if time.is_none() {
            match self.offered.take() {
                Some(id) => {
                    toast::withdraw(&id);
                    tracing::info!("notice: {named} is gone: id={id} taken back");
                }
                None if first => tracing::info!("notice: none ({named} absent), looked at every {} s", EVERY.as_secs()),
                None => {}
            }
            return;
        }
        let notice = match read(path) {
            Ok(n) => n,
            Err(why) => {
                tracing::info!("notice: {named} not taken: {why}");
                return;
            }
        };
        if let Some(old) = self.offered.take_if(|old| *old != notice.id) {
            toast::withdraw(&old);
        }
        if seen.contains(&notice.id) {
            tracing::info!("notice: id={} already shown, kept in notices-shown.json", notice.id);
            return;
        }
        tracing::info!(
            "notice: id={} version={} read from {named} ({} texts), offered to the toast",
            notice.id,
            notice.version,
            notice.texts.len()
        );
        self.offered = Some(notice.id.clone());
        toast::offer(notice);
    }
}

fn read(path: &Path) -> Result<Notice, String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > LARGEST {
        return Err(format!("{size} bytes, more than {LARGEST}"));
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse(&text)
}

fn parse(text: &str) -> Result<Notice, String> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("not JSON ({e})"))?;
    let kind = v["kind"].as_str().unwrap_or_default();
    if kind != "update" {
        return Err(format!("its kind \"{kind}\" is not one the engine shows"));
    }
    let id = v["id"].as_str().map(str::trim).filter(|id| !id.is_empty()).ok_or("no id")?;
    let version = v["version"].as_str().map(clean).unwrap_or_default();
    let texts: Vec<(String, String)> = v["text"]
        .as_object()
        .map(|o| {
            o.iter()
                .filter_map(|(code, t)| Some((code.trim().to_owned(), clean(t.as_str()?))))
                .filter(|(code, t)| !code.is_empty() && !t.is_empty())
                .collect()
        })
        .unwrap_or_default();
    if texts.is_empty() {
        return Err("no text".into());
    }
    Ok(Notice { id: id.to_owned(), version, texts })
}

fn clean(text: &str) -> String {
    let t: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(LONGEST).collect();
    t.trim().to_owned()
}

fn read_seen(path: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    let Ok(v) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else { return Vec::new() };
    if v["format"].as_str() != Some(SHOWN_FORMAT) {
        return Vec::new();
    }
    v["shown"].as_array().map(|a| a.iter().filter_map(|id| id.as_str().map(str::to_owned)).collect()).unwrap_or_default()
}

fn keep(path: &Path, seen: &mut Vec<String>) {
    let new: Vec<String> = std::mem::take(&mut *SHOWN_NOW.lock().unwrap_or_else(|e| e.into_inner()));
    let mut changed = false;
    for id in new {
        if !seen.contains(&id) {
            seen.push(id);
            changed = true;
        }
    }
    if !changed {
        return;
    }
    let over = seen.len().saturating_sub(KEPT);
    seen.drain(..over);
    let text = serde_json::to_string_pretty(&json!({ "format": SHOWN_FORMAT, "version": 1, "shown": seen })).unwrap_or_default() + "\n";
    match super::editor::replace(path, &text) {
        Ok(()) => tracing::info!("notice: id={} kept as shown ({} kept)", seen.last().map_or("", String::as_str), seen.len()),
        Err(e) => tracing::warn!("notice: the ids shown not kept ({e}): they may show again next session"),
    }
}
