// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs::{self, File};
use std::io::Write as _;
use std::os::windows::fs::OpenOptionsExt as _;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

const CURRENT: &str = "exit-origin.txt";
const PREVIOUS: &str = "exit-origin-previous.txt";
static SESSION: OnceLock<Option<Session>> = OnceLock::new();

#[derive(Clone, Copy)]
pub enum Event {
    MarkAttempt(u64),
    ThreadStarted,
    CommandError(u32),
    TitleReturn(u32),
    TitleQuit(u32),
    OtherQuit(u32),
}

pub fn start() {
    SESSION.get_or_init(|| {
        Session::open(
            kelvaroq_core::logging::title_log_dir(),
            std::env::var("KELVAROQ_EXIT_ORIGIN_DIAG").ok().as_deref(),
        )
    });
}

pub fn record(event: Event) {
    if let Some(Some(session)) = SESSION.get() {
        session.record(event);
    }
}

struct Session {
    file: File,
    seen: AtomicU8,
}

impl Session {
    fn open(dir: Option<&Path>, switch: Option<&str>) -> Option<Self> {
        if !matches!(switch, None | Some("1")) {
            return None;
        }
        let dir = dir?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        let path = dir.join(CURRENT);
        if path.is_file() {
            fs::rename(&path, dir.join(PREVIOUS)).ok()?;
        }
        let mut file = File::options()
            .create_new(true)
            .append(true)
            .share_mode(FILE_SHARE_READ)
            .open(path)
            .ok()?;
        let pid = std::process::id();
        writeln!(file, "v=1 unix={now} pid={pid} phase=before origin=unknown").ok()?;
        Some(Self {
            file,
            seen: AtomicU8::new(0),
        })
    }

    fn record(&self, event: Event) {
        use Event::*;
        const THREAD: u8 = 1;
        let slot = match event {
            ThreadStarted => THREAD,
            MarkAttempt(_) => 2,
            CommandError(_) | TitleReturn(_) => 4,
            TitleQuit(_) | OtherQuit(_) => 8,
        };
        let seen = self.seen.fetch_or(slot, Ordering::Relaxed);
        if seen & slot != 0 {
            return;
        }
        let (origin, code) = match event {
            MarkAttempt(when) => return self.line(format_args!("mark_attempt_unix={when}")),
            ThreadStarted => return self.line(format_args!("phase=thread origin=unknown")),
            CommandError(code) if seen & THREAD == 0 => ("start_up", code),
            CommandError(code) => ("thread_error", code),
            TitleReturn(code) => ("title_return", code),
            TitleQuit(code) => ("title_quit", code),
            OtherQuit(code) => ("other_quit", code),
        };
        self.line(format_args!("origin={origin} code={code}"));
    }

    fn line(&self, args: std::fmt::Arguments<'_>) {
        const CAPACITY: usize = 64;
        let mut bytes = [0; CAPACITY];
        let mut tail = &mut bytes[..];
        if writeln!(tail, "{args}").is_ok() {
            let len = CAPACITY - tail.len();
            let _ = (&self.file).write_all(&bytes[..len]);
        }
    }
}
