// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::borrow::Cow;
use std::ffi::{c_ulong, c_void};
use std::path::{Path, PathBuf};

use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use super::{
    CLSID_DXC_VALIDATOR, CreateInstance, Guid, Hresult, IID_IDXC_VALIDATOR, Object, Validator, create_instance,
    switched_path,
};

const SDK_BIN: &str = r"C:\Program Files (x86)\Windows Kits\10\bin";

const IID_IUNKNOWN: Guid = Guid::from_u128(0x0000_0000_0000_0000_C000_0000_0000_0046);
const IID_IDXC_BLOB: Guid = Guid::from_u128(0x8BA5_FB08_5195_40E2_AC58_0D98_9C3A_0102);

const S_OK: Hresult = 0;
const E_NOINTERFACE: Hresult = 0x8000_4002_u32 as Hresult;

pub(super) fn default_path() -> Option<PathBuf> {
    switched_path().or_else(|| {
        std::fs::read_dir(SDK_BIN)
            .ok()?
            .filter_map(Result::ok)
            .map(|version| version.path().join(r"x64\dxil.dll"))
            .filter(|dll| dll.exists())
            .max()
    })
}

pub(super) fn load(path: Option<&Path>) -> Result<Validator, String> {
    let name = path.map_or(Cow::Borrowed("dxil.dll"), Path::to_string_lossy);
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let library = unsafe { LoadLibraryW(wide.as_ptr()) };
    if library.is_null() {
        return Err(format!("cannot load {}", String::from_utf16_lossy(&wide)));
    }
    let entry = unsafe { GetProcAddress(library, c"DxcCreateInstance".as_ptr().cast()) }
        .ok_or("dxil.dll lacks DxcCreateInstance")?;
    let create = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, CreateInstance>(entry) };
    let object = create_instance(create, &CLSID_DXC_VALIDATOR, &IID_IDXC_VALIDATOR, "validator")?;
    Ok(Validator { object })
}

#[repr(C)]
pub(super) struct Blob {
    vtable: &'static BlobVtable,
    bytes: *mut u8,
    len: usize,
}

#[repr(C)]
struct BlobVtable {
    query_interface: unsafe extern "system" fn(*mut Blob, *const Guid, *mut *mut c_void) -> Hresult,
    add_ref: extern "system" fn(*mut Blob) -> c_ulong,
    release: extern "system" fn(*mut Blob) -> c_ulong,
    get_buffer_pointer: unsafe extern "system" fn(*mut Blob) -> *mut c_void,
    get_buffer_size: unsafe extern "system" fn(*mut Blob) -> usize,
}

static BLOB_VTABLE: BlobVtable = BlobVtable {
    query_interface,
    add_ref: one_reference,
    release: one_reference,
    get_buffer_pointer,
    get_buffer_size,
};

impl Blob {
    pub(super) fn over(_: &Validator, container: &mut [u8]) -> Result<Self, String> {
        Ok(Blob { vtable: &BLOB_VTABLE, bytes: container.as_mut_ptr(), len: container.len() })
    }

    pub(super) fn object(&mut self) -> Object {
        std::ptr::from_mut(self).cast()
    }
}

unsafe extern "system" fn query_interface(this: *mut Blob, iid: *const Guid, out: *mut *mut c_void) -> Hresult {
    unsafe {
        let known = *iid == IID_IUNKNOWN || *iid == IID_IDXC_BLOB;
        *out = if known { this.cast() } else { std::ptr::null_mut() };
        if known { S_OK } else { E_NOINTERFACE }
    }
}

extern "system" fn one_reference(_: *mut Blob) -> c_ulong {
    1
}

unsafe extern "system" fn get_buffer_pointer(this: *mut Blob) -> *mut c_void {
    unsafe { (*this).bytes.cast() }
}

unsafe extern "system" fn get_buffer_size(this: *mut Blob) -> usize {
    unsafe { (*this).len }
}
