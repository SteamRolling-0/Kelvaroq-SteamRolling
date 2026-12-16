// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ptr::null_mut;

use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, RtlLookupFunctionEntry, RtlVirtualUnwind, UNW_FLAG_NHANDLER,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadStackLimits;

pub(crate) const MAX_FRAMES: usize = 64;

#[repr(C, align(16))]
pub(crate) struct AlignedContext(pub(crate) CONTEXT);

pub(crate) fn walk_stack_into(context: CONTEXT, low: usize, high: usize, frames: &mut Vec<u64>) {
    let room = MAX_FRAMES.min(frames.capacity()).saturating_sub(frames.len());
    let start = context.Rip;
    let callers = Unwinder { state: AlignedContext(context), stack: low..high.saturating_sub(8).saturating_add(1) };
    frames.extend(std::iter::once(start).chain(callers).take(room));
}

struct Unwinder {
    state: AlignedContext,
    stack: std::ops::Range<usize>,
}

impl Iterator for Unwinder {
    type Item = u64;

    fn next(&mut self) -> Option<u64> {
        let c = &mut self.state.0;
        let sp = c.Rsp as usize;
        if !self.stack.contains(&sp) {
            return None;
        }
        let mut image_base = 0u64;
        let function = unsafe { RtlLookupFunctionEntry(c.Rip, &mut image_base, null_mut()) };
        if function.is_null() {
            c.Rip = unsafe { (sp as *const u64).read() };
            c.Rsp += 8;
        } else {
            let (mut handler, mut frame) = (null_mut(), 0u64);
            unsafe {
                RtlVirtualUnwind(UNW_FLAG_NHANDLER, image_base, c.Rip, function, c, &mut handler, &mut frame, null_mut())
            };
        }
        (c.Rip != 0).then_some(c.Rip)
    }
}

pub(crate) fn this_thread_stack(context: &CONTEXT) -> Vec<u64> {
    let (mut low, mut high) = (0usize, 0usize);
    unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
    let mut frames = Vec::with_capacity(MAX_FRAMES);
    walk_stack_into(*context, low, high, &mut frames);
    frames
}
