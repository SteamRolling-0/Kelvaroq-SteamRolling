// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) mod direct_reads;
pub(crate) mod give_back;

use std::sync::OnceLock;

pub(crate) const DIRECT_READS_DEFAULT: bool = true;
const POOL_SIZING_DEFAULT: bool = true;
const RESIDENCY_PRIORITY_DEFAULT: bool = true;

fn switch(name: &str, default: bool) -> bool {
    match std::env::var(name).as_deref().map(str::trim) {
        Ok("1") => true,
        Ok("0") => false,
        _ => default,
    }
}

pub(crate) fn pool_sizing() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch("KELVAROQ_POOL_SIZING", POOL_SIZING_DEFAULT);
        if on {
            tracing::info!(
                share_under_mb = crate::memory::card_budget::share_line() >> 20,
                sized_under_mb = crate::memory::card_budget::SIZED_SHARE_UNDER >> 20,
                "pool sizing on: under share_under_mb the alias pool's host copies share memory (as with it off), under \
                 sized_under_mb the kept mip textures are held to a sixteenth of the budget (KELVAROQ_POOL_SIZING)"
            );
        }
        on
    })
}

pub(crate) fn residency_priority() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = switch("KELVAROQ_RESIDENCY_PRIORITY", RESIDENCY_PRIORITY_DEFAULT);
        if on {
            tracing::info!(
                "residency priorities on: the layer's memory on the card at high priority, the streamed textures' heaps \
                 at normal (KELVAROQ_RESIDENCY_PRIORITY)"
            );
        }
        on
    })
}

pub(crate) fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.get().is_some() {
        return;
    }
    let direct = direct_reads::on();
    let sizing = pool_sizing();
    let priorities = residency_priority();
    let pressure = crate::memory::card_budget::pressure::on();
    let give = give_back::allowed() || pressure;
    let emulated = crate::memory::ballast::emulated() != 0;
    crate::memory::alias_pool::rules::whole_pages();
    STARTED.get_or_init(|| {
        crate::memory::card_budget::trim::start();
        let made = std::thread::Builder::new().name("kelvaroq-hybrid-memory".to_owned()).spawn(move || {
            use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL};
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            let budget_event = if pressure { crate::host::host().and_then(|h| h.budget_event()) } else { None };
            let mut seconds = 0u64;
            loop {
                next_second(budget_event, give);
                seconds += 1;
                if direct {
                    crate::memory::shadow::direct_pass();
                }
                crate::memory::card_budget::physical::second();
                crate::memory::card_budget::pressure::second();
                crate::memory::commit::margin::second();
                crate::memory::pager::texture_budget::live::second();
                if give {
                    give_back::second();
                }
                if emulated {
                    crate::memory::ballast::second();
                }
                crate::memory::heaps::second();
                crate::textures::heap::apply_tiers();
                if !seconds.is_multiple_of(5) {
                    continue;
                }
                if direct {
                    direct_reads::log_activity();
                }
                if sizing {
                    crate::memory::card_budget::log_sizing();
                }
                if priorities {
                    crate::memory::host_pools::log_priorities();
                }
                crate::memory::resident::line();
                if seconds.is_multiple_of(30) {
                    crate::memory::copy_back::readbacks::line();
                    crate::memory::heaps::spare_line();
                    crate::memory::buffer_objects::send_once_line();
                }
            }
        });
        if let Err(e) = made {
            tracing::warn!(error = %e, "hybrid memory layer: its thread could not be made; no cold guard and no activity lines");
        }
    });
}

const BUDGET_WAKE_LEAST: std::time::Duration = std::time::Duration::from_millis(250);

fn next_second(event: Option<usize>, give: bool) {
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    let end = Instant::now() + Duration::from_secs(1);
    let Some(event) = event else {
        std::thread::sleep(Duration::from_secs(1));
        return;
    };
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        let woke = unsafe {
            windows::Win32::System::Threading::WaitForSingleObject(
                HANDLE(event as *mut std::ffi::c_void),
                left.as_millis() as u32,
            )
        };
        if woke == WAIT_TIMEOUT {
            return;
        }
        if woke != WAIT_OBJECT_0 {
            std::thread::sleep(left);
            return;
        }
        crate::memory::card_budget::trim::budget_moved();
        if crate::memory::card_budget::pressure::budget_moved() && give {
            give_back::second();
        }
        std::thread::sleep(BUDGET_WAKE_LEAST.min(end.saturating_duration_since(Instant::now())));
    }
}
