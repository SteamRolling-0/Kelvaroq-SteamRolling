// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use super::{Batch, Manifest, format, from_bytes, play, to_bytes};
use crate::pipeline::created;

const EVERY: Duration = Duration::from_secs(120);
const MOST: usize = 30_000;

#[derive(Default)]
struct Found {
    keyed: Option<Arc<HashMap<String, u32>>>,
    held: Vec<(String, Vec<u8>)>,
    records: Vec<(String, Vec<u8>)>,
    record_keys: HashSet<String>,
    drawn: Vec<String>,
    drawn_seen: HashSet<String>,
    quads: HashSet<String>,
    costs: HashMap<String, u32>,
    quad_costs: HashMap<String, u32>,
    dirty: bool,
}

static FOUND: Mutex<Option<Found>> = Mutex::new(None);

struct Snapshot {
    keyed: Arc<HashMap<String, u32>>,
    records: Vec<(String, Vec<u8>)>,
    drawn: Vec<String>,
    quads: Vec<String>,
    costs: Vec<(String, u32)>,
    quad_costs: Vec<(String, u32)>,
}

impl Found {
    fn snapshot(&self) -> Option<Snapshot> {
        let sorted = |map: &HashMap<String, u32>| {
            let mut v: Vec<(String, u32)> = map.iter().map(|(k, &ms)| (k.clone(), ms)).collect();
            v.sort();
            v
        };
        let mut quads: Vec<String> = self.quads.iter().cloned().collect();
        quads.sort();
        Some(Snapshot {
            keyed: self.keyed.clone()?,
            records: self.records.clone(),
            drawn: self.drawn.clone(),
            quads,
            costs: sorted(&self.costs),
            quad_costs: sorted(&self.quad_costs),
        })
    }
}

fn manifest() -> Option<&'static Manifest> {
    static ON: OnceLock<bool> = OnceLock::new();
    let on = *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_PIPELINE_SHARE").is_none_or(|v| v != "0");
        if !on {
            tracing::info!("pipelines: the session's discoveries are not noted (KELVAROQ_PIPELINE_SHARE=0)");
        }
        on
    });
    if !on || super::super::blobs::dir().is_none() {
        return None;
    }
    play::shipped()
}

fn with<R>(f: impl FnOnce(&mut Found) -> R) -> R {
    let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    f(found.get_or_insert_with(Found::default))
}

fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    STARTED.get_or_init(|| {
        let spawned = std::thread::Builder::new().name("kelvaroq-pipelines-session".into()).spawn(run);
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "pipelines: no thread for the session's discoveries");
        }
    });
}

pub(crate) fn created(key: &str, body: &[u8]) {
    if manifest().is_none() {
        return;
    }
    start();
    with(|f| match &f.keyed {
        None => {
            if f.held.len() < MOST {
                f.held.push((key.to_owned(), body.to_vec()));
            }
        }
        Some(keyed) => {
            if !keyed.contains_key(key) && f.records.len() < MOST && f.record_keys.insert(key.to_owned()) {
                f.records.push((key.to_owned(), body.to_vec()));
                f.dirty = true;
            }
        }
    });
}

pub(crate) fn asked(key: &str, base: Option<&str>) {
    if manifest().is_none() {
        return;
    }
    let Some(known) = play::in_play() else { return };
    match base {
        Some(base) => {
            if !known.quads.contains(base) {
                with(|f| f.dirty |= f.quads.insert(base.to_owned()));
            }
        }
        None => {
            if !known.drawn_set.contains(key) {
                with(|f| {
                    if f.drawn_seen.insert(key.to_owned()) {
                        f.drawn.push(key.to_owned());
                        f.dirty = true;
                    }
                });
            }
        }
    }
}

pub(crate) fn slow(key: &str, base: Option<&str>, ms: u64) {
    if manifest().is_none() {
        return;
    }
    let Some(known) = play::in_play() else { return };
    if known.cost.contains_key(key) {
        return;
    }
    let ms = u32::try_from(ms).unwrap_or(u32::MAX);
    with(|f| {
        let map = if base.is_some() { &mut f.quad_costs } else { &mut f.costs };
        let at = map.entry(base.unwrap_or(key).to_owned()).or_default();
        if ms > *at {
            *at = ms;
            f.dirty = true;
        }
    });
}

fn run() {
    unsafe {
        use windows::Win32::System::Threading::*;
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
    let Some(m) = manifest() else { return };
    let began = std::time::Instant::now();
    let mut keyed = HashMap::with_capacity(m.records.len());
    for i in 0..m.records.len() {
        if let Some(listed) = created::listed(&m.body(i)) {
            keyed.entry(listed.key()).or_insert(i as u32);
        }
    }
    let held = with(|f| {
        let held = std::mem::take(&mut f.held);
        for (key, body) in &held {
            if !keyed.contains_key(key) && f.records.len() < MOST && f.record_keys.insert(key.clone()) {
                f.records.push((key.clone(), body.clone()));
                f.dirty = true;
            }
        }
        let n = held.len();
        f.keyed = Some(Arc::new(keyed));
        n
    });
    tracing::info!(
        records = m.records.len(),
        held,
        ms = began.elapsed().as_millis() as u64,
        "pipelines: the session's discoveries are noted against the manifest, written every {} s when they grow \
         (session-delta.kvm; KELVAROQ_PIPELINE_SHARE, =0 off)",
        EVERY.as_secs()
    );
    loop {
        std::thread::sleep(EVERY);
        write_now();
    }
}

pub(crate) fn write_now() {
    let Some(m) = manifest() else { return };
    let Some(path) = super::super::blobs::dir().map(|d| d.join("session-delta.kvm")) else { return };
    let began = std::time::Instant::now();
    let snapshot = with(|f| {
        if !f.dirty {
            return None;
        }
        let s = f.snapshot()?;
        f.dirty = false;
        Some(s)
    });
    let Some(snapshot) = snapshot else { return };
    let locked_us = began.elapsed().as_micros() as u64;
    match build(m, &snapshot, play::family().unwrap_or(0)).and_then(|d| {
        let bytes = to_bytes(&d)?;
        let (back, payload) = from_bytes(&bytes)?;
        anyhow::ensure!(back == d && format::audit(&bytes, &payload, &d).is_empty(), "the delta does not pass its audit");
        let part = path.with_extension("kvm.part");
        std::fs::write(&part, &bytes)?;
        std::fs::rename(&part, &path)?;
        let setting = std::env::var("KELVAROQ_AUTO_SEND");
        if let Some(digest) = delivery_digest(&bytes, setting.as_deref().ok()) {
            tracing::info!("pipelines: measured sha256={digest}");
        }
        Ok((d.records.len(), d.marks.len(), bytes.len()))
    }) {
        Ok((records, marks, bytes)) => tracing::info!(
            records,
            marks,
            bytes,
            locked_us,
            ms = began.elapsed().as_millis() as u64,
            "pipelines: the session's discoveries written (session-delta.kvm)"
        ),
        Err(e) => tracing::warn!(error = %e, "pipelines: the session's discoveries not written"),
    }
}

fn delivery_digest(bytes: &[u8], setting: Option<&str>) -> Option<String> {
    if setting != Some("0") {
        crate::platform::sha256(bytes)
    } else {
        None
    }
}

fn build(m: &Manifest, f: &Snapshot, family: usize) -> anyhow::Result<Manifest> {
    let keyed = &f.keyed;
    let mut out = format::Builder::new(m.console, m.build);
    let lacked: HashMap<&str, &Vec<u8>> = f.records.iter().map(|(k, b)| (k.as_str(), b)).collect();
    let body_of = |key: &str| -> Option<Vec<u8>> {
        if let Some(&i) = keyed.get(key) {
            return Some(m.body(i as usize));
        }
        lacked.get(key).map(|b| (*b).clone())
    };
    let mut at_of = HashMap::new();
    let mut push = |key: &str, out: &mut format::Builder| -> Option<usize> {
        if let Some(&at) = at_of.get(key) {
            return Some(at);
        }
        let n = format::normalize(&body_of(key)?)?;
        let (at, _) = out.push_at(&n, Batch::Unknown);
        at_of.insert(key.to_owned(), at);
        Some(at)
    };
    for (key, _) in &f.records {
        push(key, &mut out);
    }
    for (rank, key) in f.drawn.iter().enumerate() {
        if let Some(at) = push(key, &mut out) {
            let mark = out.mark(at);
            mark.drawn = Some(rank as u32);
            mark.seen = 1;
        }
    }
    for base in &f.quads {
        if let Some(at) = push(base, &mut out) {
            out.mark(at).quad = true;
        }
    }
    for (key, ms) in &f.costs {
        if let Some(at) = push(key, &mut out) {
            out.mark(at).cost[family] = (*ms).max(1);
        }
    }
    for (base, ms) in &f.quad_costs {
        if let Some(at) = push(base, &mut out) {
            out.mark(at).quad_cost[family] = (*ms).max(1);
        }
    }
    Ok(out.finish())
}

pub fn path() -> Option<PathBuf> {
    super::super::blobs::dir().map(|d| d.join("session-delta.kvm"))
}
