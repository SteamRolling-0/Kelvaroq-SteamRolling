// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_char;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use super::{
    AsyncBlock, Container, E_GS_OUT_OF_LOCAL_STORAGE, E_GS_QUOTA_EXCEEDED, E_GS_UPDATE_TOO_BIG,
    E_INVALIDARG, HRESULT, MANIFEST, NO_ACCESS, PER_USER_LIMIT, S_OK, This, current, get, give,
    local, manifest, put, take, text, used_bytes, xasync,
};

use super::{Failure, failure, failure::Phase as FailurePhase};

mod order;
#[cfg(test)]
static COUNT_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub(super) mod background;

#[cfg(test)]
use super::hold_save_lock;

use order::{Attempt, Phase, Watch};

const UPDATE_LIMIT: usize = 16 << 20;
static SUBMIT: u8 = 0;

static COUNTED: OnceLock<&'static str> = OnceLock::new();
static COUNTED_SAVES: AtomicU64 = AtomicU64::new(0);

pub fn count_saves(prefix: &'static str) {
    let _ = COUNTED.set(prefix);
}

pub fn saves() -> u64 {
    COUNTED_SAVES.load(Ordering::Acquire)
}

static OPEN: AtomicU64 = AtomicU64::new(0);
static OPENED_AT: AtomicU64 = AtomicU64::new(0);
static SAVED_AT: AtomicU64 = AtomicU64::new(0);

pub fn saving() -> bool {
    const SAVE_LONGEST: Duration = Duration::from_secs(30);
    OPEN.load(Ordering::Acquire) > 0
        && clock().saturating_sub(OPENED_AT.load(Ordering::Acquire)) < SAVE_LONGEST.as_millis() as u64
}

pub fn since_last_save() -> Option<Duration> {
    match SAVED_AT.load(Ordering::Acquire) {
        0 => None,
        at => Some(Duration::from_millis(clock().saturating_sub(at))),
    }
}

fn clock() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

fn saved(container: &str, attempt: &mut Attempt) {
    attempt.announced();
    SAVED_AT.store(clock(), Ordering::Release);
    if COUNTED
        .get()
        .is_some_and(|prefix| container.starts_with(prefix))
    {
        COUNTED_SAVES.fetch_add(1, Ordering::AcqRel);
    }
}

pub(super) struct Update {
    watch: Option<Watch>,
    name: String,
    dir: PathBuf,
    display: Option<String>,
    changes: Vec<(String, Option<Vec<u8>>)>,
}

pub(super) enum Source<'a> {
    Data(&'a [u8]),
    Kept(PathBuf),
}

pub(super) fn commit(
    dir: &Path,
    number: u64,
    name: &str,
    display: &str,
    blobs: &[(&str, Source<'_>)],
) -> std::io::Result<()> {
    write_version(dir, number, name, display, blobs, &mut Attempt::default()).map_err(|(_, e)| e)
}

fn write_version(
    dir: &Path,
    number: u64,
    name: &str,
    display: &str,
    blobs: &[(&str, Source<'_>)],
    attempt: &mut Attempt,
) -> Result<(), (FailurePhase, std::io::Error)> {
    let staged = dir.join(format!("v{number}.new"));
    let mut stage = || -> std::io::Result<()> {
        attempt.enter(Phase::Write);
        if staged.exists() {
            std::fs::remove_dir_all(&staged)?;
        }
        std::fs::create_dir_all(&staged)?;
        let mut write = |path: PathBuf, data: &[u8], last: bool| -> std::io::Result<()> {
            let mut file = std::fs::File::create(path)?;
            #[cfg(test)]
            tests::before_write()?;
            file.write_all(data)?;
            attempt.enter(Phase::Flush);
            file.sync_all()?;
            attempt.enter(Phase::Close);
            drop(file);
            if !last {
                attempt.enter(Phase::Write);
            }
            Ok(())
        };
        for (i, (_, source)) in blobs.iter().enumerate() {
            let path = staged.join(i.to_string());
            match source {
                Source::Data(data) => write(path, data, false)?,
                Source::Kept(from) => {
                    std::fs::hard_link(from, &path).or_else(|_| std::fs::copy(from, &path).map(drop))?
                }
            }
        }
        let names: Vec<&str> = blobs.iter().map(|(n, _)| *n).collect();
        write(
            staged.join(MANIFEST),
            &manifest(name, display, &names),
            true,
        )?;
        #[cfg(test)]
        tests::close_manifest()?;
        Ok(())
    };
    stage().map_err(|e| (FailurePhase::Stage, e))?;
    attempt.enter(Phase::Confirmed);
    #[cfg(test)]
    tests::before_rename().and_then(|_| failure_tests::before_publish())
        .map_err(|e| (FailurePhase::Publish, e))?;
    std::fs::rename(&staged, dir.join(format!("v{number}"))).map_err(|e| (FailurePhase::Publish, e))?;
    attempt.enter(Phase::Published);
    Ok(())
}

fn no_room(written: u64, replaced: u64, used: u64, free: u64) -> Option<HRESULT> {
    if written > PER_USER_LIMIT.saturating_sub(used) + replaced {
        Some(E_GS_QUOTA_EXCEEDED)
    } else if written > free {
        Some(E_GS_OUT_OF_LOCAL_STORAGE)
    } else {
        None
    }
}

impl Update {
    fn submit(&self, attempt: &mut Attempt) -> Result<(), Failure> {
        #[cfg(test)]
        tests::before_lock();
        let _saves = super::lock_storage();
        attempt.enter(Phase::Inspect);
        let current = match current(&self.dir) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(attempt.io_error(FailurePhase::Current, &self.dir, &e)),
        };
        if current.as_ref().is_some_and(|v| v.name != self.name) {
            return Err(Failure::refusal(FailurePhase::Current, NO_ACCESS));
        }
        let mut blobs: Vec<(&str, Source<'_>)> = current
            .iter()
            .flat_map(|v| {
                let kept = v.blobs.iter().enumerate();
                kept.map(|(i, n)| (n.as_str(), Source::Kept(v.blob(i))))
            })
            .collect();
        for (name, data) in &self.changes {
            blobs.retain(|(n, _)| n != name);
            if let Some(data) = data {
                blobs.push((name, Source::Data(data)));
            }
        }
        blobs.sort_by(|a, b| a.0.cmp(b.0));
        let written: usize = blobs
            .iter()
            .map(|(_, s)| match s {
                Source::Data(d) => d.len(),
                Source::Kept(_) => 0,
            })
            .sum();
        attempt.enter(Phase::Capacity);
        if written > UPDATE_LIMIT {
            return Err(Failure::refusal(FailurePhase::Capacity, E_GS_UPDATE_TOO_BIG));
        }
        let replaced: u64 = current.as_ref().map_or(0, |v| {
            let sizes = v.sizes();
            let changed = sizes
                .iter()
                .filter(|(n, _)| self.changes.iter().any(|(c, _)| c == n));
            changed.map(|(_, size)| size).sum()
        });
        let root = self.dir.parent().unwrap_or(&self.dir);
        let free = local::host_free_bytes(root);
        #[cfg(test)]
        let free = tests::available(free);
        let used = used_bytes(root);
        #[cfg(test)]
        let (used, free) = failure_tests::capacity(used, free);
        if let Some(hr) = no_room(written as u64, replaced, used, free) {
            return Err(Failure::refusal(FailurePhase::Capacity, hr));
        }
        let display = self.display.as_deref();
        let display = display.or(current.as_ref().map(|v| v.display.as_str()));
        let number = current.as_ref().map_or(1, |v| v.number + 1);
        if let Err((phase, e)) = write_version(
            &self.dir,
            number,
            &self.name,
            display.unwrap_or(""),
            &blobs,
            attempt,
        ) {
            return Err(attempt.io_error(phase, &self.dir, &e));
        }
        if let Some(old) = &current {
            let _ = std::fs::remove_dir_all(&old.dir);
        }
        Ok(())
    }
}

pub(super) extern "system" fn create_update(
    _: This,
    container: *const Container,
    display: *const c_char,
    out: *mut *mut Update,
) -> HRESULT {
    let Some(c) = get(container) else {
        return E_INVALIDARG;
    };
    let hr = put(
        out,
        give(Update {
            watch: Watch::new(),
            name: c.name.clone(),
            dir: c.dir.clone(),
            display: text(display),
            changes: Vec::new(),
        }),
    );
    if hr >= 0 {
        OPEN.fetch_add(1, Ordering::AcqRel);
        OPENED_AT.store(clock(), Ordering::Release);
    }
    hr
}
pub(super) extern "system" fn close_update(_: This, update: *mut Update) {
    if !update.is_null() {
        let _ = OPEN.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1));
    }
    take(update);
}

pub(super) extern "system" fn submit_blob_write(
    _: This,
    update: *mut Update,
    name: *const c_char,
    data: *const u8,
    size: usize,
) -> HRESULT {
    let started = failure::start();
    let refuse = |hr| Failure::refusal(FailurePhase::Write, hr).report(started);
    let Some(update) = (unsafe { update.as_mut() }) else {
        return refuse(E_INVALIDARG);
    };
    let Some(name) = text(name) else {
        return refuse(order::rejected(update.watch.as_ref(), E_INVALIDARG));
    };
    if name.is_empty() || (data.is_null() && size > 0) {
        return refuse(order::rejected(update.watch.as_ref(), E_INVALIDARG));
    }
    if size > UPDATE_LIMIT {
        return refuse(order::rejected(update.watch.as_ref(), E_GS_UPDATE_TOO_BIG));
    }
    let data = if size == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(data, size) }.to_vec()
    };
    update.changes.push((name, Some(data)));
    S_OK
}

pub(super) extern "system" fn submit_blob_delete(
    _: This,
    update: *mut Update,
    name: *const c_char,
) -> HRESULT {
    match (unsafe { update.as_mut() }, text(name)) {
        (Some(update), Some(name)) if !name.is_empty() => {
            update.changes.push((name, None));
            S_OK
        }
        _ => E_INVALIDARG,
    }
}

pub(super) extern "system" fn submit_update_async(
    _: This,
    update: *const Update,
    block: *mut AsyncBlock,
) -> HRESULT {
    let started = failure::start();
    if background::enabled() && let Some(update) = get(update) {
        if let Some(result) = background::enqueue(update, block) {
            return result;
        }
        background::drain();
    }
    let mut attempt = Attempt::default();
    let hr = match get(update) {
        Some(update) => {
            attempt = Attempt::begin(update.watch.as_ref());
            match update.submit(&mut attempt) {
                Ok(()) => {
                    saved(&update.name, &mut attempt);
                    S_OK
                }
                Err(error) => error.report(started),
            }
        }
        None => Failure::refusal(FailurePhase::Submit, E_INVALIDARG).report(started),
    };
    attempt.submitted();
    let completing = failure::start();
    let result = xasync::finished(block, (&raw const SUBMIT).cast(), hr);
    attempt.finish(hr, result);
    if result < 0 {
        return Failure::refusal(FailurePhase::Completion, result).report(completing);
    }
    result
}
pub(super) extern "system" fn submit_update_result(_: This, block: *mut AsyncBlock) -> HRESULT {
    let none = std::ptr::null_mut();
    xasync::XAsyncGetResult(block, (&raw const SUBMIT).cast(), 0, none, none.cast())
}
