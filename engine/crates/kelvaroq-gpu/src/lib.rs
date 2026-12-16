// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub mod presentation;
pub mod raytracing;
pub mod submission;
pub mod device;
pub mod memory;
pub mod textures;
pub mod diag;
#[cfg(feature = "diagnostics")]
mod passes;
mod host;
mod out_of_memory;
mod room;
pub mod heap;
pub mod overlay;
pub mod outlines;
pub mod pipeline;
pub mod platform;

pub use presentation::display::alt_enter;
pub use host::arc::on_discrete_arc;
pub use host::{on_every_report, on_failure, on_frame_thread, on_report};
pub use diag::stall::{last_report as last_stall_report, on_hang};
pub use host::{FailureKind, HostFailure, crash_details, remove_device_for_test, stall_submissions_for_test};
pub use out_of_memory::{on_out_of_memory, out_of_memory_for_test, out_of_memory_now};
pub use memory::host_pools::title_wc_heap;
pub use textures::views::title_pages::title_memory_view;
pub fn mapping_call<T>(unmap: bool, f: impl FnOnce() -> T) -> T {
    let _zone = if unmap {
        kelvaroq_tracy::zone!("title memory: unmap a view")
    } else {
        kelvaroq_tracy::zone!("title memory: map a view")
    };
    diag::vm_calls::timed(f, |_| if unmap { diag::vm_calls::Vm::Unmap } else { diag::vm_calls::Vm::Map })
}
#[derive(Clone, Copy)]
pub enum MappingCall {
    Split,
}
pub fn mapping_call_of<T>(kind: MappingCall, f: impl FnOnce() -> T, ok: impl FnOnce(&T) -> bool) -> T {
    let _zone = match kind {
        MappingCall::Split => kelvaroq_tracy::zone!("title memory: split a placeholder"),
    };
    diag::vm_calls::timed(f, |r| match kind {
        MappingCall::Split if ok(r) => diag::vm_calls::Vm::Split,
        MappingCall::Split => diag::vm_calls::Vm::SplitFailed,
    })
}
pub fn mapping_note(what: usize, n: u64) {
    #[cfg(feature = "diagnostics")]
    diag::vm_calls::count_mapping_note(what, n);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (what, n);
}
#[derive(Clone, Copy)]
pub enum MappingOrigin {
    Scatter,
    Title { at: usize, image: usize },
}
pub fn mapping_change(origin: MappingOrigin, map: bool, pages: u64) {
    #[cfg(feature = "diagnostics")]
    diag::vm_calls::count_mapping_change(origin, map, pages);
    #[cfg(not(feature = "diagnostics"))]
    let _ = (origin, map, pages);
}
pub use memory::watch::{
    ViewShort, kernel_write_begins, kernel_wrote, title_memory_reading, title_memory_remapped,
    title_memory_remapping,
    title_memory_view_again, title_memory_view_call, title_memory_view_cut, title_memory_view_short,
};
