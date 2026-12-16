// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::io::Write as _;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    LostReturn,
    Unplaced,
}

impl Why {
    fn words(self) -> &'static str {
        match self {
            Why::LostReturn => "lost its return address",
            Why::Unplaced => "ran before it was placed",
        }
    }
}

fn named(asked: Option<&str>) -> bool {
    asked.map(str::trim) != Some("0")
}

fn stop_line(named: bool, site: &str, why: Why, thread: Option<&str>, id: u32) -> Option<String> {
    named.then(|| {
        format!(
            "input hook {site} {}; the process stops (thread {}, id {id})",
            why.words(),
            thread.unwrap_or("unnamed")
        )
    })
}

#[cold]
#[inline(never)]
pub(super) fn lost_return(site: &'static str) -> ! {
    stop(site, Why::LostReturn)
}

#[cold]
#[inline(never)]
pub(super) fn unplaced(site: &'static str) -> ! {
    stop(site, Why::Unplaced)
}

fn stop(site: &'static str, why: Why) -> ! {
    static NAMED: OnceLock<bool> = OnceLock::new();
    let on = *NAMED.get_or_init(|| named(std::env::var("KELVAROQ_ABORT_NAMED").ok().as_deref()));
    let current = std::thread::current();
    let id = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    if let Some(line) = stop_line(on, site, why, current.name(), id) {
        tracing::error!(site, reason = why.words(), id, "{line}");
        kelvaroq_loader::log_crash(&line);
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
    }
    std::process::abort()
}
