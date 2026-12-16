// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use super::{
    CLSID_DXC_VALIDATOR, CreateInstance, Guid, Hresult, IID_IDXC_VALIDATOR, Object, Validator, create_instance, method,
    release, switched_path,
};

unsafe extern "C" {
    fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    fn dlerror() -> *mut c_char;
}

const RTLD_NOW: c_int = 2;

const RELEASE_COPY: &str = "tools/dxc-1.8.2502/libdxil.so";

const CLSID_DXC_UTILS: Guid = Guid::from_u128(0x6245_D6AF_66E0_48FD_80B4_4D27_1796_748C);
const IID_IDXC_UTILS: Guid = Guid::from_u128(0x4605_C4CB_2019_492A_ADA4_65F2_0BB7_D67F);

const CREATE_BLOB_FROM_PINNED: usize = 4;
const DXC_CP_ACP: u32 = 0;

pub(super) fn default_path() -> Option<PathBuf> {
    switched_path().or_else(|| {
        let copy = PathBuf::from(std::env::var_os("HOME")?).join(RELEASE_COPY);
        copy.exists().then_some(copy)
    })
}

pub(super) fn load(path: Option<&Path>) -> Result<Validator, String> {
    let validator_library = path.unwrap_or(Path::new("libdxil.so"));
    let compiler_library = validator_library.with_file_name("libdxcompiler.so");
    let object = create_instance(entry_point(validator_library)?, &CLSID_DXC_VALIDATOR, &IID_IDXC_VALIDATOR, "validator")?;
    let utils = entry_point(&compiler_library)
        .and_then(|create| create_instance(create, &CLSID_DXC_UTILS, &IID_IDXC_UTILS, "utils"));
    match utils {
        Ok(utils) => Ok(Validator { object, utils }),
        Err(e) => {
            unsafe { release(object) };
            Err(e)
        }
    }
}

fn entry_point(library: &Path) -> Result<CreateInstance, String> {
    let name = CString::new(library.as_os_str().as_bytes()).map_err(|_| format!("cannot load {}", library.display()))?;
    let handle = unsafe { dlopen(name.as_ptr(), RTLD_NOW) };
    if handle.is_null() {
        let why = unsafe {
            let text = dlerror();
            if text.is_null() { String::new() } else { CStr::from_ptr(text).to_string_lossy().into_owned() }
        };
        return Err(format!("cannot load {}: {why}", library.display()));
    }
    let entry = unsafe { dlsym(handle, c"DxcCreateInstance".as_ptr()) };
    if entry.is_null() {
        return Err(format!("{} lacks DxcCreateInstance", library.display()));
    }
    Ok(unsafe { std::mem::transmute::<*mut c_void, CreateInstance>(entry) })
}

pub(super) struct Blob(Object);

impl Blob {
    pub(super) fn over(v: &Validator, container: &mut [u8]) -> Result<Self, String> {
        type CreateBlobFromPinned = unsafe extern "system" fn(Object, *const c_void, u32, u32, *mut Object) -> Hresult;
        let len = u32::try_from(container.len()).map_err(|_| "container over 4 GiB".to_owned())?;
        let mut blob: Object = std::ptr::null_mut();
        let hr = unsafe {
            method::<CreateBlobFromPinned>(v.utils, CREATE_BLOB_FROM_PINNED)(
                v.utils,
                container.as_ptr().cast(),
                len,
                DXC_CP_ACP,
                &mut blob,
            )
        };
        if hr < 0 || blob.is_null() {
            return Err(format!("CreateBlobFromPinned failed: {hr:#x}"));
        }
        Ok(Blob(blob))
    }

    pub(super) fn object(&mut self) -> Object {
        self.0
    }
}

impl Drop for Blob {
    fn drop(&mut self) {
        unsafe { release(self.0) };
    }
}
