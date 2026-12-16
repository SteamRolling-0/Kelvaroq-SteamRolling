// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod ring;

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, Once, OnceLock, TryLockError};
use std::time::{Duration, Instant};

use ring::{BusyRecord, BusyRing, CSV_HEADER, PresentRecord, PresentRing, release, take_figures, write_line};

const TARGET: &str = "kelvaroq_gpu::diag::frame_file";

const FRAME_RING_RECORDS: usize = 4096;
const BUSY_RING_RECORDS: usize = 1024;
const HOLD: Duration = Duration::from_secs(2);
const DRAIN_EVERY: Duration = Duration::from_millis(100);
const FLUSH_EVERY: Duration = Duration::from_secs(1);
const FILE_BUFFER_BYTES: usize = 64 * 1024;
const TRIES: u32 = 50;
const TRY_EVERY: Duration = Duration::from_millis(2);

pub type OnRecord = fn(i64, usize, bool, i64);

struct FrameFile {
    ring: PresentRing,
    busy: BusyRing,
    lines: AtomicU64,
    frequency: i64,
    out: Mutex<Out>,
    on_record: OnRecord,
}

struct Out {
    file: BufWriter<File>,
    written: u64,
    lost_said: u64,
    flushed: Instant,
    failed: bool,
    pending: VecDeque<PresentRecord>,
    figures: VecDeque<BusyRecord>,
    figures_came: bool,
}

static FRAME_FILE: OnceLock<Option<FrameFile>> = OnceLock::new();
static NAMED: OnceLock<bool> = OnceLock::new();

pub type Fallback = fn() -> Option<PathBuf>;

#[inline]
fn frame_file(on_record: OnRecord, fallback: Fallback) -> Option<&'static FrameFile> {
    if let Some(f) = FRAME_FILE.get() {
        return f.as_ref();
    }
    let named = *NAMED.get_or_init(|| std::env::var_os("KELVAROQ_FRAME_FILE").is_some_and(|p| !p.is_empty()));
    let path = if named { std::env::var_os("KELVAROQ_FRAME_FILE").map(PathBuf::from) } else { fallback() }?;
    FRAME_FILE.get_or_init(|| open(path, on_record)).as_ref()
}

pub fn start(on_record: OnRecord, fallback: Fallback) -> bool {
    frame_file(on_record, fallback).is_some()
}

#[inline]
pub fn presenting(swap_chain: usize, generated: bool, on_record: OnRecord, fallback: Fallback) -> Option<u64> {
    let frame_file = frame_file(on_record, fallback)?;
    let line = if generated { 0 } else { frame_file.lines.fetch_add(1, Relaxed) + 1 };
    let pushed = frame_file.ring.push(PresentRecord { ticks: clock::ticks(), swap_chain, generated, line });
    (pushed && !generated).then_some(line)
}

#[inline]
pub fn is_open() -> bool {
    FRAME_FILE.get().is_some_and(Option::is_some)
}

#[inline]
pub fn frame_busy(line: u64, gpu_us: Option<u32>, cpu_us: Option<u32>, wait_us: Option<(u32, u32)>) {
    if let Some(Some(frame_file)) = FRAME_FILE.get() {
        let (unsent_us, sent_us) = wait_us.map_or((None, None), |(unsent, sent)| (Some(unsent), Some(sent)));
        frame_file.busy.push(BusyRecord { line, gpu_us, cpu_us, unsent_us, sent_us });
    }
}

pub fn flush() {
    write_out();
}

pub fn crash_report() -> String {
    match write_out() {
        Some((written, lost, busy_lost)) => format!(
            "{written} presents written, {lost} lost to a full ring (expected 0); {busy_lost} frames' times at work lost to \
             a full ring (expected 0)"
        ),
        None => "not written out: its writer thread held it".to_owned(),
    }
}

fn write_out() -> Option<(u64, u64, u64)> {
    let frame_file = FRAME_FILE.get()?.as_ref()?;
    for _ in 0..TRIES {
        let mut out = match frame_file.out.try_lock() {
            Ok(out) => out,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            Err(TryLockError::WouldBlock) => {
                std::thread::sleep(TRY_EVERY);
                continue;
            }
        };
        frame_file.drain(&mut out, true);
        frame_file.flush(&mut out);
        return Some((out.written, frame_file.ring.dropped_count(), frame_file.busy.dropped_count()));
    }
    None
}

fn open(path: PathBuf, on_record: OnRecord) -> Option<FrameFile> {
    let Some(frequency) = clock::frequency() else {
        tracing::warn!(
            target: TARGET,
            "frame file: {} not written: the system gives no performance counter frequency",
            path.display()
        );
        return None;
    };
    let made = OpenOptions::new().append(true).create_new(true).open(&path).and_then(|file| {
        let mut file = BufWriter::with_capacity(FILE_BUFFER_BYTES, file);
        file.write_all(CSV_HEADER.as_bytes())?;
        file.flush()?;
        Ok(file)
    });
    let file = match made {
        Ok(file) => file,
        Err(e) => {
            tracing::warn!(target: TARGET, "frame file: {} not written: {e}", path.display());
            return None;
        }
    };
    let thread = std::thread::Builder::new().name("kelvaroq-frame-file".into());
    if let Err(e) = thread.spawn(run_writer_thread) {
        tracing::warn!(
            target: TARGET,
            "frame file: {} not written: no writer thread ({e})",
            path.display()
        );
        return None;
    }
    tracing::info!(
        target: TARGET,
        "frame file: writing {} (a line per present: performance counter, its frequency, swap chain, generated 1 or 0, \
         then for the title's pictures the card's and the engine's ms at work on the frame; written out every second)",
        path.display()
    );
    let out = Out {
        file,
        written: 0,
        lost_said: 0,
        flushed: Instant::now(),
        failed: false,
        pending: VecDeque::with_capacity(FRAME_RING_RECORDS),
        figures: VecDeque::with_capacity(BUSY_RING_RECORDS),
        figures_came: false,
    };
    let ring = PresentRing::new(FRAME_RING_RECORDS);
    let busy = BusyRing::new(BUSY_RING_RECORDS);
    Some(FrameFile { ring, busy, lines: AtomicU64::new(0), frequency, out: Mutex::new(out), on_record })
}

impl FrameFile {
    fn drain(&self, out: &mut Out, last: bool) {
        while let Some(figures) = self.busy.pop() {
            out.figures_came = true;
            if out.figures.len() == BUSY_RING_RECORDS {
                out.figures.pop_front();
            }
            out.figures.push_back(figures);
        }
        while let Some(record) = self.ring.pop() {
            (self.on_record)(record.ticks, record.swap_chain, record.generated, self.frequency);
            if out.pending.len() == FRAME_RING_RECORDS
                && let Some(oldest) = out.pending.pop_front()
            {
                let figures = take_figures(&mut out.figures, &oldest);
                self.write(out, &oldest, figures.as_ref());
            }
            out.pending.push_back(record);
        }
        let held_ticks = (self.frequency as f64 * HOLD.as_secs_f64()) as i64;
        let now = clock::ticks();
        while let Some(&record) = out.pending.front() {
            let may_hold = !last && out.figures_came && now.saturating_sub(record.ticks) < held_ticks;
            let Some(figures) = release(&record, &mut out.figures, may_hold) else { break };
            out.pending.pop_front();
            self.write(out, &record, figures.as_ref());
        }
    }

    fn write(&self, out: &mut Out, record: &PresentRecord, figures: Option<&BusyRecord>) {
        if out.failed {
            return;
        }
        match write_line(&mut out.file, record, self.frequency, figures) {
            Ok(()) => out.written += 1,
            Err(e) => mark_write_failed(out, &e),
        }
    }

    fn flush(&self, out: &mut Out) {
        out.flushed = Instant::now();
        if !out.failed
            && let Err(e) = out.file.flush()
        {
            mark_write_failed(out, &e);
        }
        let lost = self.ring.dropped_count();
        if lost > out.lost_said {
            tracing::warn!(
                target: TARGET,
                "frame file: {} presents not written since the last line, the ring was full ({lost} in all; expected 0)",
                lost - out.lost_said
            );
            out.lost_said = lost;
        }
    }
}

fn mark_write_failed(out: &mut Out, e: &std::io::Error) {
    out.failed = true;
    tracing::warn!(target: TARGET, "frame file: writing failed ({e}); no more lines are written");
}

fn run_writer_thread() {
    static EXIT_HOOK_REGISTERED: Once = Once::new();
    loop {
        std::thread::sleep(DRAIN_EVERY);
        let Some(frame_file) = FRAME_FILE.get().and_then(Option::as_ref) else { continue };
        let mut out = frame_file.out.lock().unwrap_or_else(|e| e.into_inner());
        frame_file.drain(&mut out, false);
        if out.flushed.elapsed() >= FLUSH_EVERY {
            frame_file.flush(&mut out);
        }
        let started = out.written > 0;
        drop(out);
        if started {
            EXIT_HOOK_REGISTERED.call_once(|| {
                unsafe { atexit(at_exit) };
            });
        }
    }
}

unsafe extern "C" {
    fn atexit(function: extern "C" fn()) -> i32;
}

extern "C" fn at_exit() {
    flush();
}

#[cfg(windows)]
mod clock {
    use windows_sys::Win32::System::Performance::{
        QueryPerformanceCounter, QueryPerformanceFrequency,
    };

    #[inline]
    pub(super) fn ticks() -> i64 {
        let mut ticks = 0i64;
        unsafe { QueryPerformanceCounter(&mut ticks) };
        ticks
    }

    pub(super) fn frequency() -> Option<i64> {
        let mut frequency = 0i64;
        let ok = unsafe { QueryPerformanceFrequency(&mut frequency) } != 0;
        (ok && frequency > 0).then_some(frequency)
    }
}

#[cfg(not(windows))]
mod clock {
    use std::sync::OnceLock;
    use std::time::Instant;

    #[inline]
    pub(super) fn ticks() -> i64 {
        static ORIGIN: OnceLock<Instant> = OnceLock::new();
        ORIGIN.get_or_init(Instant::now).elapsed().as_nanos() as i64
    }

    pub(super) fn frequency() -> Option<i64> {
        Some(1_000_000_000)
    }
}
