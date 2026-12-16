// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::{CStr, c_char, c_void};
use std::path::Path;

pub(super) const FRAME_GENERATION: &str = "libxess_fg.dll";
pub(super) const LOW_LATENCY: &str = "libxell.dll";

pub(super) type Handle = *mut c_void;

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
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FrameConstants {
    pub(super) view: [f32; 16],
    pub(super) projection: [f32; 16],
    pub(super) jitter: [f32; 2],
    pub(super) vectors_scale: [f32; 2],
    pub(super) reset_history: u32,
    pub(super) frame_ms: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PresentStatus {
    pub(super) presented: u32,
    pub(super) result: i32,
    pub(super) enabled: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(super) struct InitParams {
    pub(super) swap_chain: *mut c_void,
    pub(super) flags: u32,
    pub(super) most_interpolated: u32,
    pub(super) creation_node_mask: u32,
    pub(super) visible_node_mask: u32,
    pub(super) buffer_heap: *mut c_void,
    pub(super) buffer_heap_offset: u64,
    pub(super) texture_heap: *mut c_void,
    pub(super) texture_heap_offset: u64,
    pub(super) pipeline_library: *mut c_void,
    pub(super) ui_mode: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(super) struct ResourceData {
    pub(super) kind: u32,
    pub(super) validity: u32,
    pub(super) base: Size,
    pub(super) size: Size,
    pub(super) resource: *mut c_void,
    pub(super) state: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct SleepParams {
    pub(super) minimum_interval_us: u32,
    pub(super) modes: u32,
}

const _: () = {
    assert!(std::mem::size_of::<FrameConstants>() == 152);
    assert!(std::mem::offset_of!(FrameConstants, reset_history) == 144);
    assert!(std::mem::size_of::<PresentStatus>() == 12);
    assert!(std::mem::size_of::<InitParams>() == 72);
    assert!(std::mem::offset_of!(InitParams, buffer_heap) == 24);
    assert!(std::mem::offset_of!(InitParams, ui_mode) == 64);
    assert!(std::mem::size_of::<ResourceData>() == 40);
    assert!(std::mem::offset_of!(ResourceData, resource) == 24);
    assert!(std::mem::size_of::<SleepParams>() == 8);
};

pub(super) const INVERTED_DEPTH: u32 = 1 << 0;
pub(super) const JITTERED_MV: u32 = 1 << 4;

pub(super) const MOST_SUPPORTED: u32 = u32::MAX;

pub(super) const RES_HUDLESS: u32 = 0;
pub(super) const RES_DEPTH: u32 = 1;
pub(super) const RES_MOTION_VECTORS: u32 = 2;
pub(super) const RES_BACKBUFFER: u32 = 4;

pub(super) const UNTIL_NEXT_PRESENT: u32 = 0;

pub(super) const UI_AUTO: u32 = 0;

pub(super) const LOG_WARNING: i32 = 2;

pub(super) const LOW_LATENCY_MODE: u32 = 1 << 0;
pub(super) const LOW_LATENCY_BOOST: u32 = 1 << 1;

pub(super) type FgLog = unsafe extern "C" fn(*const c_char, i32, *mut c_void);
pub(super) type XellLog = unsafe extern "C" fn(*const c_char, i32);

type FgCreate = unsafe extern "C" fn(*mut c_void, *mut Handle) -> i32;
type FgInitFromDesc = unsafe extern "C" fn(
    Handle,
    *mut c_void,
    *const c_void,
    *const c_void,
    *mut c_void,
    *mut c_void,
    *const InitParams,
) -> i32;
type FgSwapChainPtr =
    unsafe extern "C" fn(Handle, *const windows::core::GUID, *mut *mut c_void) -> i32;
type FgGetInit = unsafe extern "C" fn(Handle, *mut InitParams) -> i32;
type FgTag = unsafe extern "C" fn(Handle, *mut c_void, u32, *const ResourceData) -> i32;
type FgConstants = unsafe extern "C" fn(Handle, u32, *const FrameConstants) -> i32;
type FgSetOne = unsafe extern "C" fn(Handle, u32) -> i32;
type FgStatus = unsafe extern "C" fn(Handle, *mut PresentStatus) -> i32;
type FgOnContext = unsafe extern "C" fn(Handle) -> i32;
type FgLatency = unsafe extern "C" fn(Handle, Handle) -> i32;
type FgLogging = unsafe extern "C" fn(Handle, i32, FgLog, *mut c_void) -> i32;
type FgVersion = unsafe extern "C" fn(*mut Version) -> i32;

type XellCreate = unsafe extern "C" fn(*mut c_void, *mut Handle) -> i32;
type XellSleepMode = unsafe extern "C" fn(Handle, *const SleepParams) -> i32;
type XellSleep = unsafe extern "C" fn(Handle, u32) -> i32;
type XellMarker = unsafe extern "C" fn(Handle, u32, u32) -> i32;
type XellOnContext = unsafe extern "C" fn(Handle) -> i32;
type XellLogging = unsafe extern "C" fn(Handle, i32, XellLog) -> i32;
type XellVersion = unsafe extern "C" fn(*mut Version) -> i32;

pub(super) struct Fg {
    pub(super) module: usize,
    pub(super) create: FgCreate,
    pub(super) init_from_desc: FgInitFromDesc,
    pub(super) swap_chain_ptr: FgSwapChainPtr,
    pub(super) init_params: FgGetInit,
    pub(super) tag: FgTag,
    pub(super) constants: FgConstants,
    pub(super) present_id: FgSetOne,
    pub(super) enabled: FgSetOne,
    pub(super) interpolated: FgSetOne,
    pub(super) status: FgStatus,
    pub(super) destroy: FgOnContext,
    pub(super) latency: FgLatency,
    pub(super) logging: FgLogging,
    pub(super) version: FgVersion,
}

pub(super) struct Xell {
    pub(super) create: XellCreate,
    pub(super) sleep_mode: XellSleepMode,
    pub(super) sleep: XellSleep,
    pub(super) marker: XellMarker,
    pub(super) destroy: XellOnContext,
    pub(super) logging: XellLogging,
    pub(super) version: XellVersion,
}

pub(super) fn succeeded(result: i32) -> bool {
    result >= 0
}

pub(super) fn fg_words(result: i32) -> &'static str {
    match result {
        0 => "success",
        2 => "the driver is older than XeSS frame generation wants",
        3 => "too few frames to generate from yet",
        4 => "a frame's inputs and its present do not carry the same number",
        6 => "the inputs' sizes changed between two frames",
        -1 => "the card does not run XeSS frame generation (it needs Shader Model 6.4)",
        -2 => "the driver does not run XeSS frame generation",
        -11 => "XeSS frame generation could not load a library of its own",
        -15 | -16 => "Xe Low Latency is missing or refused",
        -18 => "DXGI refused the call (a full-screen exclusive state?)",
        -21 => "a call out of the runtime's order",
        _ => "XeSS frame generation failed",
    }
}

pub(super) fn version_text(v: Version) -> Option<String> {
    (v != Version::default()).then(|| format!("{}.{}.{}", v.major, v.minor, v.patch))
}

pub(super) fn sleep_params(mode: u32) -> SleepParams {
    let modes = match mode {
        0 => 0,
        1 => LOW_LATENCY_MODE,
        _ => LOW_LATENCY_MODE | LOW_LATENCY_BOOST,
    };
    SleepParams {
        minimum_interval_us: 0,
        modes,
    }
}

pub(super) fn rows(m: &[[f32; 4]; 4]) -> [f32; 16] {
    let mut out = [0.0; 16];
    for (i, row) in m.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(row);
    }
    out
}

fn load_library(path: &Path) -> Result<usize, String> {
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
        return Err(format!("no runtime at {}", path.display()));
    }
    Ok(module as usize)
}

fn export(module: usize, name: &CStr) -> Result<usize, String> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    match unsafe { GetProcAddress(module as _, name.as_ptr().cast()) } {
        Some(f) => Ok(f as usize),
        None => Err(format!("the runtime has no {}", name.to_string_lossy())),
    }
}

pub(super) fn load_fg(folder: &Path) -> Result<Fg, String> {
    let module = load_library(&folder.join(FRAME_GENERATION))?;
    let f = |name: &CStr| export(module, name);
    unsafe {
        Ok(Fg {
            module,
            create: std::mem::transmute::<usize, FgCreate>(f(c"xefgSwapChainD3D12CreateContext")?),
            init_from_desc: std::mem::transmute::<usize, FgInitFromDesc>(f(
                c"xefgSwapChainD3D12InitFromSwapChainDesc",
            )?),
            swap_chain_ptr: std::mem::transmute::<usize, FgSwapChainPtr>(f(
                c"xefgSwapChainD3D12GetSwapChainPtr",
            )?),
            init_params: std::mem::transmute::<usize, FgGetInit>(f(
                c"xefgSwapChainD3D12GetInitializationParameters",
            )?),
            tag: std::mem::transmute::<usize, FgTag>(f(c"xefgSwapChainD3D12TagFrameResource")?),
            constants: std::mem::transmute::<usize, FgConstants>(f(
                c"xefgSwapChainTagFrameConstants",
            )?),
            present_id: std::mem::transmute::<usize, FgSetOne>(f(c"xefgSwapChainSetPresentId")?),
            enabled: std::mem::transmute::<usize, FgSetOne>(f(c"xefgSwapChainSetEnabled")?),
            interpolated: std::mem::transmute::<usize, FgSetOne>(f(
                c"xefgSwapChainSetNumInterpolatedFrames",
            )?),
            status: std::mem::transmute::<usize, FgStatus>(f(
                c"xefgSwapChainGetLastPresentStatus",
            )?),
            destroy: std::mem::transmute::<usize, FgOnContext>(f(c"xefgSwapChainDestroy")?),
            latency: std::mem::transmute::<usize, FgLatency>(f(
                c"xefgSwapChainSetLatencyReduction",
            )?),
            logging: std::mem::transmute::<usize, FgLogging>(f(
                c"xefgSwapChainSetLoggingCallback",
            )?),
            version: std::mem::transmute::<usize, FgVersion>(f(c"xefgSwapChainGetVersion")?),
        })
    }
}

pub(super) fn load_xell(folder: &Path) -> Result<Xell, String> {
    let module = load_library(&folder.join(LOW_LATENCY))?;
    let f = |name: &CStr| export(module, name);
    unsafe {
        Ok(Xell {
            create: std::mem::transmute::<usize, XellCreate>(f(c"xellD3D12CreateContext")?),
            sleep_mode: std::mem::transmute::<usize, XellSleepMode>(f(c"xellSetSleepMode")?),
            sleep: std::mem::transmute::<usize, XellSleep>(f(c"xellSleep")?),
            marker: std::mem::transmute::<usize, XellMarker>(f(c"xellAddMarkerData")?),
            destroy: std::mem::transmute::<usize, XellOnContext>(f(c"xellDestroyContext")?),
            logging: std::mem::transmute::<usize, XellLogging>(f(c"xellSetLoggingCallback")?),
            version: std::mem::transmute::<usize, XellVersion>(f(c"xellGetVersion")?),
        })
    }
}
