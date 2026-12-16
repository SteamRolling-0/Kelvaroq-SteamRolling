// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::{
    CompareObjectHandles, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ACCESS_DENIED, HANDLE,
    SetLastError, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, GetThreadPriority, SetThreadPriority,
    THREAD_MODE_BACKGROUND_BEGIN, WaitForSingleObject,
};

use super::realtime::{self, TIME_CRITICAL};
use super::realtime_host;

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        realtime_host::on() && realtime::switch_on(std::env::var_os("KELVAROQ_AUDIO_PRIORITY"))
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Role {
    Output,
    Mixer,
    Decoder,
}

impl Role {
    pub(super) fn rank(self) -> i32 {
        match self {
            Self::Output | Self::Mixer => 2,
            Self::Decoder => 1,
        }
    }
}

struct Active {
    thread: OwnedHandle,
    role: Role,
    resume: Option<i32>,
}

impl Active {
    fn matches(&self, thread: HANDLE) -> bool {
        unsafe { CompareObjectHandles(self.thread.as_raw_handle(), thread) != 0 }
    }

    fn running(&self) -> bool {
        unsafe { WaitForSingleObject(self.thread.as_raw_handle(), 0) != WAIT_OBJECT_0 }
    }
}

static THREADS: Mutex<Vec<Active>> = Mutex::new(Vec::new());
pub(super) static DEFERRED: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Admission {
    Protected,
    Ineligible,
    Legacy,
}

pub(super) fn admission(role: Role) -> Admission {
    if !enabled() {
        return Admission::Legacy;
    }
    match enter(role) {
        Ok(true) => Admission::Protected,
        Ok(false) => Admission::Ineligible,
        Err(error) => {
            static ERRORS: AtomicU64 = AtomicU64::new(0);
            if ERRORS.fetch_add(1, Relaxed) == 0 {
                tracing::warn!(?role, %error, "audio: using ordinary MMCSS scheduling");
            }
            Admission::Legacy
        }
    }
}

fn enter(role: Role) -> std::io::Result<bool> {
    let mut active = THREADS.lock().unwrap_or_else(|e| e.into_inner());
    active.retain(Active::running);
    let limit = match role {
        Role::Mixer => realtime::MOST_MIXER_THREADS,
        Role::Output => realtime_host::MOST_OUTPUT_THREADS,
        Role::Decoder => u64::MAX,
    };
    if active.iter().filter(|a| a.role == role).count() as u64 >= limit {
        return Ok(false);
    }

    let (process, current) = unsafe { (GetCurrentProcess(), GetCurrentThread()) };
    let before = unsafe { GetThreadPriority(current) };
    if before == i32::MAX {
        return Err(std::io::Error::last_os_error());
    }
    if role == Role::Mixer && before < TIME_CRITICAL {
        return Ok(false);
    }
    let mut copy = std::ptr::null_mut();
    let ok = unsafe {
        DuplicateHandle(
            process,
            current,
            process,
            &mut copy,
            0,
            0,
            DUPLICATE_SAME_ACCESS,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let thread = unsafe { OwnedHandle::from_raw_handle(copy) };
    let resume = (before < TIME_CRITICAL).then_some(before);
    if resume.is_some() {
        // SAFETY: only the current thread is raised, before MMCSS sets its own priority.
        if unsafe { SetThreadPriority(current, TIME_CRITICAL) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    active.push(Active {
        thread,
        role,
        resume,
    });
    Ok(true)
}

pub(super) fn leave_output() {
    let current = unsafe { GetCurrentThread() };
    let mut active = THREADS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = active
        .iter()
        .position(|a| a.role == Role::Output && a.matches(current))
        && let Some(priority) = active.swap_remove(i).resume
    {
        unsafe { SetThreadPriority(current, priority) };
    }
}

pub(in crate::modules) fn apply(thread: HANDLE, given: i32, set: impl FnOnce() -> i32) -> i32 {
    if !enabled()
        || !matches!(
            given,
            -15 | -2..=2 | TIME_CRITICAL | THREAD_MODE_BACKGROUND_BEGIN
        )
    {
        return set();
    }
    let mut active = THREADS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(audio) = active.iter_mut().find(|a| a.matches(thread) && a.running()) else {
        return set();
    };
    if given == THREAD_MODE_BACKGROUND_BEGIN {
        unsafe { SetLastError(ERROR_ACCESS_DENIED) };
        return 0;
    }
    audio.resume = Some(given);
    DEFERRED.fetch_add(1, Relaxed);
    1
}

#[cfg(test)]
pub(super) fn test_session() -> std::sync::MutexGuard<'static, ()> {
    static SESSION: Mutex<()> = Mutex::new(());
    SESSION.lock().unwrap_or_else(|e| e.into_inner())
}
