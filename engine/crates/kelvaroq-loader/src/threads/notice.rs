// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::Arc;

use kelvaroq_image::offsets;
use windows_sys::Wdk::System::Threading as nt;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::LibraryLoader as modules;
use windows_sys::Win32::System::Threading::GetCurrentThread;

use crate::LoadedImage;

const THREAD_ATTACH: u32 = 2;
const THREAD_DETACH: u32 = 3;
const TLS_DIRECTORY: usize = 9;
const TLS_FIELDS: [usize; 4] = [0, 8, 16, 32];

#[used]
#[unsafe(link_section = ".CRT$XLAV")]
static THREAD_NOTICE: unsafe extern "system" fn(*mut c_void, u32, *mut c_void) = on_thread;

pub(super) fn keep_callback() {
    let _ = unsafe { std::ptr::from_ref(&THREAD_NOTICE).read_volatile() };
}

unsafe extern "system" fn on_thread(_module: *mut c_void, reason: u32, _reserved: *mut c_void) {
    if !matches!(reason, THREAD_ATTACH | THREAD_DETACH) || super::exit::under_way() {
        return;
    }
    let starting = reason == THREAD_ATTACH;
    match starting {
        true => crate::report::thread_started(),
        false => crate::report::thread_ended(),
    }
    let images = super::attached();
    if images.is_empty() {
        return;
    }
    let from_executable = starting && unsafe { starts_in(GetCurrentThread(), null()) };
    let saved = from_executable.then(SavedBlock::take).flatten();
    #[cfg(feature = "diagnostics")]
    if starting {
        crate::tls_watch::arm_this_thread();
    }
    let tell = |(image, with_main): &(Arc<LoadedImage>, bool)| {
        let _ = unsafe { image.notify(reason, null_mut(), *with_main) };
    };
    match starting {
        true => images.iter().for_each(tell),
        false => images.iter().rev().for_each(tell),
    }
    if let Some(saved) = saved {
        saved.put_back();
    }
}

/// # Safety
/// `thread` is a handle with query access; `module` is null or a NUL-terminated name.
pub(super) unsafe fn starts_in(thread: HANDLE, module: *const u8) -> bool {
    let Some(holder) = unsafe { start_address(thread) }.and_then(crate::crash::module_of) else {
        return false;
    };
    let wanted = unsafe { modules::GetModuleHandleA(module) };
    !wanted.is_null() && wanted == holder
}

unsafe fn start_address(thread: HANDLE) -> Option<usize> {
    let mut start = 0usize;
    let len = size_of::<usize>() as u32;
    let status = unsafe {
        nt::NtQueryInformationThread(thread, nt::ThreadQuerySetWin32StartAddress, (&raw mut start).cast(), len, null_mut())
    };
    (status == 0).then_some(start)
}

struct SavedBlock {
    block: *mut u8,
    copy: Vec<u8>,
}

impl SavedBlock {
    fn take() -> Option<SavedBlock> {
        let (index, len) = engine_tls()?;
        let block = crate::tls::block_of(index)? as *mut u8;
        let copy = unsafe { std::slice::from_raw_parts(block, len) }.to_vec();
        Some(SavedBlock { block, copy })
    }

    fn put_back(self) {
        unsafe { std::slice::from_raw_parts_mut(self.block, self.copy.len()) }.copy_from_slice(&self.copy);
    }
}

fn engine_tls() -> Option<(u32, usize)> {
    let base = unsafe { modules::GetModuleHandleW(null()) } as usize;
    if base == 0 {
        return None;
    }
    let headers = unsafe { std::slice::from_raw_parts(base as *const u8, 0x1000) };
    let entry = offsets::data_directory_offset(headers, TLS_DIRECTORY)?;
    let directory = base + offsets::read_u32(headers, entry).filter(|&rva| rva != 0)? as usize;
    let [start, end, index_at, zero_fill] = TLS_FIELDS.map(|at| unsafe { ((directory + at) as *const u64).read_unaligned() });
    let raw = end.saturating_sub(start) as usize;
    let index = unsafe { (index_at as *const u32).read_unaligned() };
    Some((index, raw + zero_fill as u32 as usize))
}
