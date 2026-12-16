// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod callhook;
mod console_insn;
mod console_rewrite;
mod crash;
pub mod data_watch;
mod detour;
mod hooks;
pub mod prepare;
mod after;
mod relocate;
mod replay;
pub mod report;
pub mod resolve;
mod short_jump;
mod stacks;
mod thread_halt;
mod threads;
mod thunks;
mod tls;
#[cfg(feature = "diagnostics")]
mod tls_watch;
mod windows;

pub use crash::{
    locate, log_crash, log_crashes_to, note_title_output, report_crashes, report_unhandled,
};
pub use after::call_after;
pub use detour::{DetourError, call_site, call_stub, detour, near_data, patch, replace};
pub use prepare::{PrepareError, PreparedImage, prepare};
pub use relocate::{MoveError, Moved, function_ends, move_data};
pub use replay::{MAX_ADDED, detour_found, replay_bytes, replay_dirty, replay_for, replay_install, replayed};
pub use hooks::watchdog_heartbeat;
pub use resolve::{ImportResolver, Provenance, Resolution};
pub use short_jump::{JMP_REL8, JNE_REL8, set_short_jump};
pub use stacks::{dump_stacks_on_schedule, stacks_report};
pub use threads::disable_thread_calls;
pub use thunks::UnimplementedPolicy;
pub use tls::title_tls_index;
#[cfg(feature = "diagnostics")]
pub use tls_watch::{TlsWatchCounts, tls_watch_counts};
pub use windows::{
    BindReport, LoadedImage, MissingImport, WithTitleDlls, load, load_title_dll, load_title_dlls,
};

pub const DLL_PROCESS_ATTACH: u32 = 1;
pub const DLL_PROCESS_DETACH: u32 = 0;
