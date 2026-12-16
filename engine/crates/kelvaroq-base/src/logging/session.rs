// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs::File;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

use tracing_subscriber::fmt::MakeWriter;

const TAIL_LINES: usize = 200;

const RETRY_FOR: Duration = Duration::from_millis(100);

const RETRY_PAUSE: Duration = Duration::from_millis(2);

struct Session {
    file: Option<File>,
    tail: Tail,
}

struct Tail {
    slots: Vec<String>,
    oldest: usize,
}

impl Tail {
    const fn new() -> Tail {
        Tail { slots: Vec::new(), oldest: 0 }
    }

    fn keep(&mut self, line: &str) {
        if self.slots.len() < TAIL_LINES {
            self.slots.push(line.to_owned());
            return;
        }
        let slot = &mut self.slots[self.oldest];
        slot.clear();
        slot.push_str(line);
        self.oldest = (self.oldest + 1) % TAIL_LINES;
    }

    fn give(&self, each: &mut dyn FnMut(&str)) {
        let (newer, older) = self.slots.split_at(self.oldest);
        for line in older.iter().chain(newer) {
            each(line);
        }
    }
}

static SESSION: Mutex<Session> = Mutex::new(Session { file: None, tail: Tail::new() });

static CRASH_MODE: AtomicBool = AtomicBool::new(false);

fn wait_for_session() -> MutexGuard<'static, Session> {
    SESSION.lock().unwrap_or_else(PoisonError::into_inner)
}

fn try_session() -> Option<MutexGuard<'static, Session>> {
    match SESSION.try_lock() {
        Ok(session) => Some(session),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

pub(super) fn attach(file: File) {
    wait_for_session().file = Some(file);
}

#[derive(Clone, Copy)]
pub(super) struct SessionFile;

impl<'a> MakeWriter<'a> for SessionFile {
    type Writer = SessionFile;

    fn make_writer(&'a self) -> SessionFile {
        SessionFile
    }
}

impl Write for SessionFile {
    fn write(&mut self, formatted: &[u8]) -> io::Result<usize> {
        record_event(formatted);
        Ok(formatted.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn record_event(formatted: &[u8]) {
    let text = String::from_utf8_lossy(formatted);
    let clean = crate::privacy::scrub(&text);
    let session = if CRASH_MODE.load(Ordering::Relaxed) { try_session() } else { Some(wait_for_session()) };
    let Some(mut session) = session else { return };
    let Session { file, tail } = &mut *session;
    if let Some(file) = file {
        let _ = file.write_all(clean.as_bytes());
    }
    for line in clean.lines() {
        tail.keep(line);
    }
}

pub fn append(line: &str) {
    let Some(mut session) = try_session() else { return };
    let Some(file) = session.file.as_mut() else { return };
    let clean = crate::privacy::scrub(line);
    let _ = file.write_all(clean.as_bytes());
    let _ = file.write_all(b"\n");
}

pub fn flush() -> bool {
    let began = Instant::now();
    loop {
        if let Some(mut session) = try_session() {
            return session.file.as_mut().is_some_and(|file| file.flush().is_ok() && file.sync_data().is_ok());
        }
        if began.elapsed() >= RETRY_FOR {
            return false;
        }
        std::thread::sleep(RETRY_PAUSE);
    }
}

pub fn recent_lines(each: &mut dyn FnMut(&str)) -> bool {
    let began = Instant::now();
    loop {
        if let Some(session) = try_session() {
            session.tail.give(each);
            return true;
        }
        if began.elapsed() >= RETRY_FOR {
            return false;
        }
        std::thread::sleep(RETRY_PAUSE);
    }
}

pub fn hold_back() {
    CRASH_MODE.store(true, Ordering::Relaxed);
}

pub fn go_on() {
    CRASH_MODE.store(false, Ordering::Relaxed);
}
