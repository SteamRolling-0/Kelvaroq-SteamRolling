// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(feature = "diagnostics")]
use std::sync::Mutex;

#[track_caller]
pub(crate) fn copy_mapped(dst: *mut u8, src: *const u8, len: usize, title_dst: bool) {
    let _zone = kelvaroq_tracy::zone_fine!("copy of title memory");
    if title_dst && (crate::memory::streamed::card_pieces::holds(dst as u64, len as u64) || crate::memory::streamed::card_pieces::holds(src as u64, len as u64)) {
        crate::memory::streamed::card_pieces::refused(crate::memory::streamed::card_pieces::Refused::TitleCopy, dst as u64, len as u64);
        return;
    }
    #[cfg(feature = "diagnostics")]
    if title_dst {
        crate::memory::streamed::card_pieces::ours(dst as usize, len, crate::memory::streamed::card_pieces::Ours::TitleCopy);
    }
    if crate::memory::regions::touches_taken(src as usize, len) {
        crate::memory::regions::stale_read(src as usize, len, std::panic::Location::caller());
    }
    if len == 0 {
        return;
    }
    #[cfg(feature = "diagnostics")]
    crate::memory::regions::read_any(src as usize, len);
    #[cfg(feature = "diagnostics")]
    if title_dst {
        crate::memory::regions::into(dst as usize, len);
    }
    let _written = title_dst.then(|| {
        crate::memory::buffer_objects::layer_writes(dst as usize, len);
        crate::memory::watch::writing(dst as usize, len)
    });
    #[cfg(feature = "diagnostics")]
    let moved = std::time::Instant::now();
    let whole = read_to(src, dst, len, !title_dst);
    #[cfg(feature = "diagnostics")]
    crate::diag::copy_counts::add(crate::diag::copy_counts::C::MoveUs, moved.elapsed().as_micros() as u64);
    if whole {
        return;
    }
    if title_dst && !crate::textures::host_copies::committed(dst, len) {
        return;
    }
    #[cfg(feature = "diagnostics")]
    crate::diag::copy_counts::add(crate::diag::copy_counts::C::Fallbacks, 1);
    #[cfg(feature = "diagnostics")]
    let sparse = std::time::Instant::now();
    if !title_dst && len >= 64 << 10 {
        read_around_holes(src, dst, len);
    } else {
        read_by_pages(src, dst, len, !title_dst);
    }
    #[cfg(feature = "diagnostics")]
    crate::diag::copy_counts::add(crate::diag::copy_counts::C::SparseUs, sparse.elapsed().as_micros() as u64);
}

fn read_around_holes(src: *const u8, dst: *mut u8, len: usize) {
    let _zone = kelvaroq_tracy::zone!("read around unmapped pages");
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_NOACCESS, VirtualQuery,
    };
    let mut offset = 0;
    while offset < len {
        let at = src.wrapping_add(offset);
        let to = dst.wrapping_add(offset);
        let remaining = len - offset;
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        let size = unsafe { VirtualQuery(at.cast(), &mut info, size_of_val(&info)) };
        let n = (info.BaseAddress as usize).saturating_add(info.RegionSize)
            .saturating_sub(at as usize).min(remaining);
        if size != size_of_val(&info) || n == 0 {
            read_by_pages(at, to, remaining, true);
            break;
        }
        #[cfg(feature = "diagnostics")]
        if info.State == MEM_COMMIT && info.Protect & windows_sys::Win32::System::Memory::PAGE_GUARD != 0 {
            static SAID: Mutex<Vec<usize>> = Mutex::new(Vec::new());
            let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
            if said.len() < 64 && !said.contains(&(info.AllocationBase as usize)) {
                said.push(info.AllocationBase as usize);
                tracing::debug!(
                    target: "kelvaroq_gpu::host",
                    copy = format_args!("{:#x}+{:#x}", src as usize, len),
                    region = format_args!("{:#x}+{:#x}", info.BaseAddress as usize, info.RegionSize),
                    allocation = format_args!("{:#x}", info.AllocationBase as usize),
                    "title memory copies: a copy spans a guard page, read as zeros (said once per region, the first 64)"
                );
            }
        }
        let guard = info.Protect & windows_sys::Win32::System::Memory::PAGE_GUARD != 0;
        if info.State != MEM_COMMIT || info.Protect == PAGE_NOACCESS || guard {
            #[cfg(feature = "diagnostics")]
            crate::diag::copy_counts::add(crate::diag::copy_counts::C::Unmapped, n as u64);
            unsafe { to.write_bytes(0, n) };
        } else if !read(at, to, n) {
            read_by_pages(at, to, n, true);
        }
        offset += n;
    }
}

fn read_by_pages(src: *const u8, dst: *mut u8, len: usize, in_place: bool) {
    walk_steps(src as usize, len, 64 << 10, |at, n| {
        let to = dst.wrapping_add(at - src as usize);
        if !read_to(at as *const u8, to, n, in_place) {
            walk_steps(at, n, 4 << 10, |at, n| {
                let to = dst.wrapping_add(at - src as usize);
                if !read_to(at as *const u8, to, n, in_place) {
                    #[cfg(feature = "diagnostics")]
                    crate::diag::copy_counts::add(crate::diag::copy_counts::C::Unmapped, n as u64);
                    unsafe { to.write_bytes(0, n) };
                }
            });
        }
    });
}

#[track_caller]
pub(crate) fn read_into(src: *const u8, dst: &mut [u8]) -> bool {
    if crate::memory::regions::touches_taken(src as usize, dst.len()) {
        crate::memory::regions::stale_read(src as usize, dst.len(), std::panic::Location::caller());
    }
    read_title(src, dst)
}

pub(crate) fn read_title(src: *const u8, dst: &mut [u8]) -> bool {
    #[cfg(feature = "diagnostics")]
    crate::memory::regions::read_any(src as usize, dst.len());
    read(src, dst.as_mut_ptr(), dst.len())
}

fn read(src: *const u8, dst: *mut u8, len: usize) -> bool {
    read_to(src, dst, len, true)
}

fn read_to(src: *const u8, dst: *mut u8, len: usize, in_place: bool) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    if in_place && crate::memory::safe_copy::read(src, dst, len) {
        return true;
    }
    if !in_place {
        crate::memory::safe_copy::not_in_place(0, len);
        crate::memory::safe_copy::step_read(crate::memory::safe_copy::how::TITLE_DST);
    }
    let mut done = 0;
    crate::diag::vm_calls::timed(
        || crate::memory::census_paths::kernel(src, len, || unsafe { ReadProcessMemory(GetCurrentProcess(), src.cast(), dst.cast(), len, &mut done) }),
        |_| crate::diag::vm_calls::Vm::Read,
    ) != 0
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtWriteVirtualMemory(
        process: *mut std::ffi::c_void,
        base: *mut std::ffi::c_void,
        buffer: *const std::ffi::c_void,
        size: usize,
        written: *mut usize,
    ) -> i32;
}

pub(crate) fn write_mapped(dst: *mut u8, src: *const u8, len: usize) -> bool {
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let write = |at: usize, n: usize| {
        let from = src.wrapping_add(at - dst as usize);
        let mut done = 0;
        unsafe { NtWriteVirtualMemory(GetCurrentProcess(), at as _, from.cast(), n, &mut done) >= 0 }
    };
    let write = |at: usize, n: usize| crate::diag::vm_calls::timed(|| write(at, n), |_| crate::diag::vm_calls::Vm::Write);
    if len == 0 || write(dst as usize, len) {
        return true;
    }
    let mut whole = true;
    walk_steps(dst as usize, len, 64 << 10, |at, n| {
        if !write(at, n) {
            walk_steps(at, n, 4 << 10, |at, n| {
                if !write(at, n) {
                    whole = false;
                    crate::memory::shadow::race(7, || format!("our write into title memory at {at:#x}+{n:#x} failed"));
                }
            });
        }
    });
    whole
}

fn walk_steps(start: usize, len: usize, step: usize, mut f: impl FnMut(usize, usize)) {
    let end = start + len;
    let mut at = start;
    while at < end {
        let next = ((at / step + 1) * step).min(end);
        f(at, next - at);
        at = next;
    }
}
