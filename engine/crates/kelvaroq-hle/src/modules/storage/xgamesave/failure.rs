use super::{
    E_GS_OUT_OF_LOCAL_STORAGE, E_GS_QUOTA_EXCEEDED, E_GS_UPDATE_TOO_BIG, HRESULT, NO_ACCESS,
};
use std::ffi::OsStr;
use std::io::{Error, ErrorKind};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION};

static SESSION: LazyLock<Session> =
    LazyLock::new(|| Session::new(std::env::var_os("KELVAROQ_SAVE_FAILURE_DIAG").as_deref()));

pub fn enabled() -> bool {
    SESSION.enabled
}

pub(super) fn start() -> Option<Instant> {
    enabled().then(Instant::now)
}

struct Session {
    enabled: bool,
    seen: AtomicU16,
}

impl Session {
    fn new(value: Option<&OsStr>) -> Self {
        Self {
            enabled: value == Some(OsStr::new("1")),
            seen: AtomicU16::new(0),
        }
    }

    fn first(&self, class: Class) -> bool {
        let bit = 1 << (class as u8);
        self.enabled && self.seen.fetch_or(bit, Ordering::Relaxed) & bit == 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Phase {
    Write,
    Submit,
    Current,
    Capacity,
    Stage,
    Publish,
    Completion,
    Read,
    Delete,
    Migration,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Class {
    UpdateSize,
    Quota,
    TemporarySpace,
    StorageFull,
    Denied,
    Busy,
    Io,
    Conflict,
    Invalid,
    Async,
    Read,
    Delete,
    Migration,
}

#[derive(Debug)]
pub(super) struct Failure {
    phase: Phase,
    class: Class,
    hr: HRESULT,
}

fn io_result(e: &Error) -> HRESULT {
    if e.kind() == ErrorKind::StorageFull {
        E_GS_OUT_OF_LOCAL_STORAGE
    } else {
        NO_ACCESS
    }
}

fn io_class(e: &Error) -> Class {
    match e.raw_os_error().map(|code| code as u32) {
        Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION) => Class::Busy,
        _ => match e.kind() {
            ErrorKind::StorageFull => Class::StorageFull,
            ErrorKind::PermissionDenied => Class::Denied,
            ErrorKind::ResourceBusy | ErrorKind::WouldBlock => Class::Busy,
            _ => Class::Io,
        },
    }
}

impl Failure {
    pub(super) fn io(phase: Phase, e: &Error) -> Self {
        let class = match phase {
            Phase::Read => Class::Read,
            Phase::Delete => Class::Delete,
            Phase::Migration => Class::Migration,
            _ => io_class(e),
        };
        Self {
            phase,
            class,
            hr: io_result(e),
        }
    }

    pub(super) fn refusal(phase: Phase, hr: HRESULT) -> Self {
        let class = match hr {
            E_GS_QUOTA_EXCEEDED => Class::Quota,
            E_GS_OUT_OF_LOCAL_STORAGE => Class::TemporarySpace,
            E_GS_UPDATE_TOO_BIG => Class::UpdateSize,
            _ if phase == Phase::Completion => Class::Async,
            NO_ACCESS => Class::Conflict,
            _ => Class::Invalid,
        };
        Self { phase, class, hr }
    }

    pub(super) fn report(self, started: Option<Instant>) -> HRESULT {
        if let Some(started) = started
            && SESSION.first(self.class)
        {
            tracing::warn!(
                phase = ?self.phase,
                result = %format_args!("{:?}/0x{:08X}", self.class, self.hr as u32),
                duration = bucket(started.elapsed()),
                "game save: failed"
            );
        }
        self.hr
    }
}

fn bucket(elapsed: Duration) -> &'static str {
    match elapsed.as_millis() {
        0..=9 => "<10ms",
        10..=99 => "10-99ms",
        100..=999 => "100-999ms",
        1000..=4999 => "1-<5s",
        _ => ">=5s",
    }
}
