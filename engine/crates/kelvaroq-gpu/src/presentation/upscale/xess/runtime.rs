// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::path::{Path, PathBuf};

pub(super) const LIBRARY: &str = "libxess.dll";

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Version {
    pub(super) major: u16,
    pub(super) minor: u16,
    pub(super) patch: u16,
    pub(super) reserved: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Size {
    pub(super) x: u32,
    pub(super) y: u32,
}

#[repr(C)]
pub(super) struct InitParams {
    pub(super) output: Size,
    pub(super) quality: i32,
    pub(super) flags: u32,
    pub(super) creation_node_mask: u32,
    pub(super) visible_node_mask: u32,
    pub(super) buffer_heap: *mut c_void,
    pub(super) buffer_heap_offset: u64,
    pub(super) texture_heap: *mut c_void,
    pub(super) texture_heap_offset: u64,
    pub(super) pipeline_library: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(super) struct ExecuteParams {
    pub(super) color: *mut c_void,
    pub(super) velocity: *mut c_void,
    pub(super) depth: *mut c_void,
    pub(super) exposure_scale_texture: *mut c_void,
    pub(super) responsive_mask: *mut c_void,
    pub(super) output: *mut c_void,
    pub(super) jitter: [f32; 2],
    pub(super) exposure_scale: f32,
    pub(super) reset_history: u32,
    pub(super) input: Size,
    pub(super) color_base: Size,
    pub(super) velocity_base: Size,
    pub(super) depth_base: Size,
    pub(super) responsive_mask_base: Size,
    pub(super) reserved: Size,
    pub(super) output_base: Size,
    pub(super) descriptor_heap: *mut c_void,
    pub(super) descriptor_heap_offset: u32,
}

const _: () = {
    assert!(std::mem::size_of::<Version>() == 8);
    assert!(std::mem::size_of::<InitParams>() == 0x40);
    assert!(std::mem::offset_of!(InitParams, buffer_heap) == 0x18);
    assert!(std::mem::offset_of!(InitParams, pipeline_library) == 0x38);
    assert!(std::mem::offset_of!(ExecuteParams, jitter) == 0x30);
    assert!(std::mem::offset_of!(ExecuteParams, input) == 0x40);
    assert!(std::mem::offset_of!(ExecuteParams, output_base) == 0x70);
    assert!(std::mem::offset_of!(ExecuteParams, descriptor_heap) == 0x78);
    assert!(std::mem::size_of::<ExecuteParams>() == 0x88);
};

pub(super) const HIGH_RES_MV: u32 = 1 << 0;
pub(super) const INVERTED_DEPTH: u32 = 1 << 1;
pub(super) const EXPOSURE_SCALE_TEXTURE: u32 = 1 << 2;
pub(super) const LDR_INPUT_COLOR: u32 = 1 << 6;
pub(super) const JITTERED_MV: u32 = 1 << 7;
pub(super) const ENABLE_AUTOEXPOSURE: u32 = 1 << 8;

pub(super) const LOG_WARNING: i32 = 2;

pub(super) const PRESETS: [(i32, f32, &str); 7] = [
    (106, 1.0, "native anti-aliasing"),
    (105, 1.3, "ultra quality plus"),
    (104, 1.5, "ultra quality"),
    (103, 1.7, "quality"),
    (102, 2.0, "balanced"),
    (101, 2.3, "performance"),
    (100, 3.0, "ultra performance"),
];

pub(super) const WIDEST: usize = PRESETS.len() - 1;

pub(super) type Handle = *mut c_void;
pub(super) type LogCallback = unsafe extern "C" fn(message: *const std::ffi::c_char, level: i32);

pub(super) type GetVersion = unsafe extern "C" fn(*mut Version) -> i32;
pub(super) type Create = unsafe extern "C" fn(*mut c_void, *mut Handle) -> i32;
pub(super) type Optimal =
    unsafe extern "C" fn(Handle, *const Size, i32, *mut Size, *mut Size, *mut Size) -> i32;
pub(super) type Init = unsafe extern "C" fn(Handle, *const InitParams) -> i32;
pub(super) type Execute = unsafe extern "C" fn(Handle, *mut c_void, *const ExecuteParams) -> i32;
pub(super) type OnContext = unsafe extern "C" fn(Handle) -> i32;
pub(super) type SetPair = unsafe extern "C" fn(Handle, f32, f32) -> i32;
pub(super) type SetOne = unsafe extern "C" fn(Handle, f32) -> i32;
pub(super) type Logging = unsafe extern "C" fn(Handle, i32, LogCallback) -> i32;
pub(super) type ContextVersion = unsafe extern "C" fn(Handle, *mut Version) -> i32;

pub(super) struct Api {
    pub(super) get_version: GetVersion,
    pub(super) create: Create,
    pub(super) optimal: Optimal,
    pub(super) init: Init,
    pub(super) execute: Execute,
    pub(super) destroy: OnContext,
    pub(super) velocity_scale: SetPair,
    pub(super) exposure_multiplier: SetOne,
    pub(super) optimal_driver: OnContext,
    pub(super) logging: Logging,
    pub(super) xefx_version: ContextVersion,
}

pub(super) fn succeeded(result: i32) -> bool {
    result >= 0
}

pub(super) fn result_words(result: i32) -> &'static str {
    match result {
        0 => "success",
        2 => "the driver is older than XeSS wants",
        -1 => "the card does not run XeSS (it needs Shader Model 6.4 with DP4a)",
        -2 => "the driver does not run XeSS",
        -4 => "an argument XeSS does not take",
        -5 => "not enough video memory for XeSS",
        -6 => "XeSS could not make a resource on the device",
        -10 => "XeSS does not run in this configuration",
        -11 => "XeSS could not load a library of its own",
        _ => "XeSS failed",
    }
}

pub(super) fn version_text(v: Version) -> Option<String> {
    (v != Version::default()).then(|| format!("{}.{}.{}", v.major, v.minor, v.patch))
}

pub(super) fn library_path(
    environment: Option<&str>,
    beside: Option<PathBuf>,
) -> Result<PathBuf, String> {
    environment
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or(beside)
        .map(|folder| folder.join(LIBRARY))
        .ok_or_else(|| {
            format!("KELVAROQ_XESS_PATH unset and no xess folder with {LIBRARY} beside the program")
        })
}

pub(super) fn export(module: usize, name: &std::ffi::CStr) -> Result<usize, String> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    match unsafe { GetProcAddress(module as _, name.as_ptr().cast()) } {
        Some(f) => Ok(f as usize),
        None => Err(format!(
            "the XeSS runtime has no {}",
            name.to_string_lossy()
        )),
    }
}

pub(super) fn load(path: &Path) -> Result<Api, String> {
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
    };
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let module = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_WITH_ALTERED_SEARCH_PATH,
        )
    };
    if module.is_null() {
        return Err(format!("no XeSS runtime at {}", path.display()));
    }
    let module = module as usize;
    let f = |name: &std::ffi::CStr| export(module, name);
    unsafe {
        Ok(Api {
            get_version: std::mem::transmute::<usize, GetVersion>(f(c"xessGetVersion")?),
            create: std::mem::transmute::<usize, Create>(f(c"xessD3D12CreateContext")?),
            optimal: std::mem::transmute::<usize, Optimal>(f(c"xessGetOptimalInputResolution")?),
            init: std::mem::transmute::<usize, Init>(f(c"xessD3D12Init")?),
            execute: std::mem::transmute::<usize, Execute>(f(c"xessD3D12Execute")?),
            destroy: std::mem::transmute::<usize, OnContext>(f(c"xessDestroyContext")?),
            velocity_scale: std::mem::transmute::<usize, SetPair>(f(c"xessSetVelocityScale")?),
            exposure_multiplier: std::mem::transmute::<usize, SetOne>(f(
                c"xessSetExposureMultiplier",
            )?),
            optimal_driver: std::mem::transmute::<usize, OnContext>(f(c"xessIsOptimalDriver")?),
            logging: std::mem::transmute::<usize, Logging>(f(c"xessSetLoggingCallback")?),
            xefx_version: std::mem::transmute::<usize, ContextVersion>(f(
                c"xessGetIntelXeFXVersion",
            )?),
        })
    }
}
