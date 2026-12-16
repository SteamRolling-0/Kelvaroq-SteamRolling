// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::ptr::null_mut;
use std::time::Duration;

use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::ProcessStatus::{K32EnumProcessModulesEx, LIST_MODULES_ALL};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const LATER: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq, Eq)]
struct Loaded {
    who: &'static str,
    path: String,
    version: Option<String>,
}

pub(crate) fn say_now_and_later() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        say("when the swap chain was made");
        let later = std::thread::Builder::new().name("kelvaroq-overlays".into()).spawn(|| {
            std::thread::sleep(LATER);
            say("a minute after the swap chain was made");
        });
        if let Err(e) = later {
            tracing::warn!(target: "kelvaroq_gpu::diag::overlays", error = %e, "overlays: not said again a minute later");
        }
    });
}

fn say(when: &str) {
    let loaded = loaded(&module_paths(), file_version);
    let nvidia_capture = loaded.iter().any(|l| kelvaroq_core::overlays::nvidia_capture(&l.path));
    tracing::info!(
        target: "kelvaroq_gpu::diag::overlays",
        when,
        count = loaded.len(),
        nvidia_capture,
        "overlays and captures in the process: {}",
        text(&loaded)
    );
}

fn loaded(paths: &[String], version_of: impl Fn(&str) -> Option<String>) -> Vec<Loaded> {
    paths
        .iter()
        .filter_map(|path| {
            kelvaroq_core::overlays::overlay(path).map(|who| Loaded { who, path: path.clone(), version: version_of(path) })
        })
        .collect()
}

fn text(loaded: &[Loaded]) -> String {
    if loaded.is_empty() {
        return "none known".to_owned();
    }
    let one = |l: &Loaded| {
        let name = l.path.rsplit(['\\', '/']).next().unwrap_or(&l.path);
        let version = l.version.as_deref().unwrap_or("no version");
        format!("{}: {name} {version} ({})", l.who, l.path)
    };
    loaded.iter().map(one).collect::<Vec<_>>().join("; ")
}

fn module_paths() -> Vec<String> {
    let mut handles: Vec<HMODULE> = vec![null_mut(); 1024];
    let count = loop {
        let mut needed = 0u32;
        let listed = unsafe {
            K32EnumProcessModulesEx(
                GetCurrentProcess(),
                handles.as_mut_ptr(),
                size_of_val(handles.as_slice()) as u32,
                &mut needed,
                LIST_MODULES_ALL,
            )
        } != 0;
        if !listed {
            return Vec::new();
        }
        let count = needed as usize / size_of::<HMODULE>();
        if count <= handles.len() {
            break count;
        }
        handles.resize(count + 64, null_mut());
    };
    let mut path = vec![0u16; 1024];
    handles[..count]
        .iter()
        .filter_map(|&module| {
            let n = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) } as usize;
            (n > 0).then(|| String::from_utf16_lossy(&path[..n.min(path.len())]))
        })
        .collect()
}

pub(crate) fn file_version(path: &str) -> Option<String> {
    let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
    unsafe {
        let size = GetFileVersionInfoSizeW(wide.as_ptr(), null_mut());
        if size == 0 {
            return None;
        }
        let mut block = vec![0u8; size as usize];
        if GetFileVersionInfoW(wide.as_ptr(), 0, size, block.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let mut fixed: *mut c_void = null_mut();
        let mut length = 0u32;
        let root = [u16::from(b'\\'), 0];
        if VerQueryValueW(block.as_ptr().cast(), root.as_ptr(), &mut fixed, &mut length) == 0
            || fixed.is_null()
            || (length as usize) < size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        let fixed = fixed.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        (fixed.dwSignature == 0xFEEF_04BD).then(|| {
            let (ms, ls) = (fixed.dwFileVersionMS, fixed.dwFileVersionLS);
            format!("{}.{}.{}.{}", ms >> 16, ms & 0xFFFF, ls >> 16, ls & 0xFFFF)
        })
    }
}
