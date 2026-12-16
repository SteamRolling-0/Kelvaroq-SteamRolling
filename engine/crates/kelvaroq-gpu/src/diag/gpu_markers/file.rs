// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write as _};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Duration;

use windows_sys::Win32::Storage::FileSystem::{FlushFileBuffers, SetEndOfFile};

use super::{SLOTS, Seen};

pub(crate) const NAME: &str = "gpu-markers.txt";

pub(crate) const PREVIOUS: &str = "gpu-markers-previous.txt";

const EVERY: Duration = Duration::from_secs(1);

const WINDOW: u32 = SLOTS / 4;

static WRITER: Mutex<Option<Writer>> = Mutex::new(None);

static FINISHED: AtomicBool = AtomicBool::new(false);

static FLUSHES: AtomicU64 = AtomicU64::new(0);

fn flush_on() -> bool {
    std::env::var("KELVAROQ_GPU_MARKERS_FLUSH").is_ok_and(|v| v.trim() == "1")
}

pub(super) fn start(mapped: usize) {
    let Some(dir) = kelvaroq_core::logging::log_dir() else {
        return;
    };
    if let Err(e) = start_in(dir.to_path_buf(), mapped, flush_on()) {
        tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "GPU markers: no thread for {NAME}; a PC that freezes leaves no markers");
    }
}

fn start_in(dir: PathBuf, mapped: usize, flush: bool) -> io::Result<()> {
    let spawned = std::thread::Builder::new()
        .name("kelvaroq-gpu-markers-file".to_owned())
        .spawn(move || {
            use windows_sys::Win32::System::Threading::{
                GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
            };
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            if !open(&dir, mapped, flush) {
                return;
            }
            loop {
                match WRITER.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    Some(writer) => writer.rewrite(),
                    None => return,
                }
                std::thread::sleep(EVERY);
            }
        });
    spawned.map(drop)
}

fn open(dir: &Path, mapped: usize, flush: bool) -> bool {
    let mut held = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    if FINISHED.load(Relaxed) {
        return false;
    }
    keep_left(dir);
    let path = dir.join(NAME);
    match File::create(&path) {
        Ok(file) => {
            tracing::info!(
                target: "kelvaroq_gpu::host",
                flush,
                "GPU markers: where the card stands is written to {NAME} in the log folder every second, {} \
                 (KELVAROQ_GPU_MARKERS_FLUSH=1: flushed)",
                if flush { "flushed to the disk" } else { "not flushed" }
            );
            *held = Some(Writer {
                file,
                path,
                mapped,
                flush,
                started: unix_now(),
                rewrites: 0,
                passes: Vec::new(),
                text: String::new(),
                failed: false,
            });
            true
        }
        Err(e) => {
            tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "GPU markers: {NAME} could not be made; a PC that freezes leaves no markers");
            false
        }
    }
}

fn keep_left(dir: &Path) {
    let left = dir.join(NAME);
    if !left.exists() {
        return;
    }
    match std::fs::rename(&left, dir.join(PREVIOUS)) {
        Ok(()) => {
            tracing::info!(target: "kelvaroq_gpu::host", "GPU markers: the file left by a session that did not end cleanly is kept as {PREVIOUS}")
        }
        Err(e) => tracing::warn!(
            target: "kelvaroq_gpu::host",
            error = %e,
            "GPU markers: the file left by a session that did not end cleanly could not be kept as {PREVIOUS}; this session writes over it"
        ),
    }
}

pub(crate) fn finish() {
    let mut held = WRITER.lock().unwrap_or_else(|e| e.into_inner());
    FINISHED.store(true, Relaxed);
    let Some(Writer { file, path, .. }) = held.take() else {
        return;
    };
    drop(file);
    if let Err(e) = std::fs::remove_file(&path) {
        tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "GPU markers: {NAME} could not be removed at the clean exit; the next session reads it as left by an unclean end");
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

struct Writer {
    file: File,
    path: PathBuf,
    mapped: usize,
    flush: bool,
    started: u64,
    rewrites: u64,
    passes: Vec<Seen>,
    text: String,
    failed: bool,
}

fn submission_status(started: u64, finished: u64) -> String {
    format!(
        "last submission {started} started, latest finished {finished}, {} in flight",
        started.saturating_sub(finished)
    )
}

impl Writer {
    fn rewrite(&mut self) {
        self.rewrites += 1;
        unsafe { super::recent(self.mapped as *const u8, WINDOW, &mut self.passes) };
        let summary = super::summary(&self.passes);
        let (started, finished) = crate::host::submissions();
        self.text.clear();
        let _ = writeln!(
            self.text,
            "kelvaroq {} GPU markers, process {}",
            env!("CARGO_PKG_VERSION"),
            std::process::id()
        );
        let _ = writeln!(
            self.text,
            "started unix time {}, written unix time {}, rewrite {}, flushed {}, frame {} being made",
            self.started,
            unix_now(),
            self.rewrites,
            FLUSHES.load(Relaxed),
            crate::submission::queue::presented() + 1
        );
        let _ = writeln!(self.text, "{}", submission_status(started, finished));
        let _ = writeln!(
            self.text,
            "{}",
            summary.as_deref().unwrap_or("no pass recorded yet")
        );
        if let Err(e) = self.put() {
            if !self.failed {
                tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "GPU markers: {NAME} could not be rewritten; tried again every second");
            }
            self.failed = true;
        }
    }

    fn put(&mut self) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(self.text.as_bytes())?;
        let handle = self.file.as_raw_handle();
        if unsafe { SetEndOfFile(handle) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if self.flush {
            if unsafe { FlushFileBuffers(handle) } == 0 {
                return Err(io::Error::last_os_error());
            }
            FLUSHES.fetch_add(1, Relaxed);
        }
        Ok(())
    }
}
