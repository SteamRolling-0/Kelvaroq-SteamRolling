// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::{c_ulong, c_void};
use std::path::{Path, PathBuf};

type Hresult = i32;

type Object = *mut *const usize;

pub fn required() -> bool {
    std::env::var_os("KELVAROQ_DXIL_REQUIRED").is_some_and(|v| v == "1")
}

pub struct Validator {
    object: Object,
    #[cfg(target_os = "linux")]
    utils: Object,
}

unsafe impl Send for Validator {}

impl Validator {
    pub fn default_path() -> Option<PathBuf> {
        host::default_path()
    }

    pub fn load(path: Option<&Path>) -> Result<Self, String> {
        host::load(path)
    }

    pub fn validate(&mut self, container: &mut [u8]) -> Result<(), String> {
        let mut blob = host::Blob::over(self, container)?;
        unsafe { self.check(blob.object()) }
    }

    unsafe fn check(&mut self, blob: Object) -> Result<(), String> {
        type Validate = unsafe extern "system" fn(Object, Object, u32, *mut Object) -> Hresult;
        let mut result: Object = std::ptr::null_mut();
        let hr = unsafe { method::<Validate>(self.object, VALIDATE)(self.object, blob, IN_PLACE_EDIT, &mut result) };
        if hr < 0 || result.is_null() {
            if !result.is_null() {
                unsafe { release(result) };
            }
            return Err(format!("Validate failed: {hr:#x}"));
        }
        unsafe {
            let outcome = outcome_of(result);
            release(result);
            outcome
        }
    }
}

impl Drop for Validator {
    fn drop(&mut self) {
        unsafe {
            release(self.object);
            #[cfg(target_os = "linux")]
            release(self.utils);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

impl Guid {
    const fn from_u128(v: u128) -> Self {
        Guid { data1: (v >> 96) as u32, data2: (v >> 80) as u16, data3: (v >> 64) as u16, data4: (v as u64).to_be_bytes() }
    }
}

const CLSID_DXC_VALIDATOR: Guid = Guid::from_u128(0x8CA3_E215_F728_4CF3_8CDD_88AF_9175_87A1);
const IID_IDXC_VALIDATOR: Guid = Guid::from_u128(0xA6E8_2BD2_1FD7_4826_9811_2857_E797_F49A);

const IN_PLACE_EDIT: u32 = 1;

type CreateInstance = unsafe extern "system" fn(*const Guid, *const Guid, *mut *mut std::ffi::c_void) -> Hresult;

const RELEASE: usize = 2;
const VALIDATE: usize = 3;
const GET_STATUS: usize = 3;
const GET_ERROR_BUFFER: usize = 5;
const GET_BUFFER_POINTER: usize = 3;
const GET_BUFFER_SIZE: usize = 4;

unsafe fn method<F: Copy>(object: Object, index: usize) -> F {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    unsafe { std::mem::transmute_copy::<usize, F>(&*(*object).add(index)) }
}

unsafe fn release(object: Object) {
    unsafe { method::<unsafe extern "system" fn(Object) -> c_ulong>(object, RELEASE)(object) };
}

unsafe fn outcome_of(result: Object) -> Result<(), String> {
    type GetStatus = unsafe extern "system" fn(Object, *mut Hresult) -> Hresult;
    type GetErrorBuffer = unsafe extern "system" fn(Object, *mut Object) -> Hresult;
    let mut status: Hresult = 0;
    unsafe { method::<GetStatus>(result, GET_STATUS)(result, &mut status) };
    if status >= 0 {
        return Ok(());
    }
    let mut errors: Object = std::ptr::null_mut();
    let hr = unsafe { method::<GetErrorBuffer>(result, GET_ERROR_BUFFER)(result, &mut errors) };
    let text = if hr >= 0 && !errors.is_null() {
        unsafe {
            let text = blob_text(errors);
            release(errors);
            text
        }
    } else {
        String::new()
    };
    Err(if text.is_empty() { format!("rejected ({status:#x})") } else { text })
}

unsafe fn blob_text(blob: Object) -> String {
    type GetBufferPointer = unsafe extern "system" fn(Object) -> *const c_void;
    type GetBufferSize = unsafe extern "system" fn(Object) -> usize;
    let bytes = unsafe {
        let at = method::<GetBufferPointer>(blob, GET_BUFFER_POINTER)(blob);
        let size = method::<GetBufferSize>(blob, GET_BUFFER_SIZE)(blob);
        if at.is_null() { &[][..] } else { std::slice::from_raw_parts(at.cast::<u8>(), size) }
    };
    String::from_utf8_lossy(bytes).trim_end_matches('\0').trim().to_owned()
}

#[cfg(any(windows, target_os = "linux"))]
fn switched_path() -> Option<PathBuf> {
    std::env::var_os("KELVAROQ_DXIL").map(PathBuf::from)
}

#[cfg(any(windows, target_os = "linux"))]
fn create_instance(create: CreateInstance, class: &Guid, iid: &Guid, what: &str) -> Result<Object, String> {
    let mut object: *mut c_void = std::ptr::null_mut();
    let hr = unsafe { create(class, iid, &mut object) };
    if hr < 0 || object.is_null() {
        return Err(format!("DxcCreateInstance({what}) failed: {hr:#x}"));
    }
    Ok(object.cast())
}

#[cfg(windows)]
mod win32;
#[cfg(windows)]
use win32 as host;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as host;

#[cfg(not(any(windows, target_os = "linux")))]
mod host {
    use std::convert::Infallible;
    use std::path::{Path, PathBuf};

    use super::{Object, Validator};

    pub(super) fn default_path() -> Option<PathBuf> {
        None
    }

    pub(super) fn load(_: Option<&Path>) -> Result<Validator, String> {
        Err("no DXIL validator on this system".into())
    }

    pub(super) struct Blob(Infallible);

    impl Blob {
        pub(super) fn over(_: &Validator, _: &mut [u8]) -> Result<Self, String> {
            Err("no DXIL validator on this system".into())
        }

        pub(super) fn object(&mut self) -> Object {
            match self.0 {}
        }
    }
}

#[cfg(test)]
mod contract_tests;
