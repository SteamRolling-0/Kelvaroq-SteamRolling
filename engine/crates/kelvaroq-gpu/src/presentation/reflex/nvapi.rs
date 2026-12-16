// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Api, Calls, LatencyResult, Marker, SleepMode};
use std::ffi::c_void;
use windows::core::{Interface, w};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

type Query = unsafe extern "C" fn(u32) -> *mut c_void;
type Initialize = unsafe extern "C" fn() -> i32;
type Configure = unsafe extern "C" fn(*mut c_void, *mut SleepMode) -> i32;
type Sleep = unsafe extern "C" fn(*mut c_void) -> i32;
type SetMarker = unsafe extern "C" fn(*mut c_void, *mut Marker) -> i32;
type Latency = unsafe extern "C" fn(*mut c_void, *mut LatencyResult) -> i32;

fn interface() -> Result<Query, String> {
    unsafe {
        let library = LoadLibraryW(w!("nvapi64.dll").as_ptr());
        if library.is_null() {
            return Err("no nvapi64.dll: the card's driver is not NVIDIA's".into());
        }
        let symbol = GetProcAddress(library, c"nvapi_QueryInterface".as_ptr().cast())
            .ok_or("nvapi64.dll has no nvapi_QueryInterface")?;
        Ok(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            Query,
        >(symbol))
    }
}

pub(super) fn load(host: &crate::host::Host) -> Result<Api, String> {
    let query = interface()?;
    let entry = |id, name: &str| {
        let address = unsafe { query(id) };
        if address.is_null() {
            Err(format!("NVAPI has no {name}"))
        } else {
            Ok(address)
        }
    };
    let (initialize, calls) = unsafe {
        let initialize =
            std::mem::transmute::<*mut c_void, Initialize>(entry(0x0150_E828, "NvAPI_Initialize")?);
        let set_sleep_mode = std::mem::transmute::<*mut c_void, Configure>(entry(
            0xAC1C_A9E0,
            "NvAPI_D3D_SetSleepMode",
        )?);
        let sleep =
            std::mem::transmute::<*mut c_void, Sleep>(entry(0x852C_D1D2, "NvAPI_D3D_Sleep")?);
        let marker = std::mem::transmute::<*mut c_void, SetMarker>(entry(
            0xD998_4C05,
            "NvAPI_D3D_SetLatencyMarker",
        )?);
        let latency = entry(0x1A58_7F9C, "NvAPI_D3D_GetLatency")
            .ok()
            .map(|address| std::mem::transmute::<*mut c_void, Latency>(address));
        (
            initialize,
            Calls::Nvapi {
                set_sleep_mode,
                sleep,
                marker,
                latency,
            },
        )
    };
    let status = unsafe { initialize() };
    if status != 0 {
        return Err(format!("NvAPI_Initialize: status {status}"));
    }
    Ok(Api {
        device: host.device.as_raw() as usize,
        calls,
    })
}
