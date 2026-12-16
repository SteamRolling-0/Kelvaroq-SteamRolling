// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::{c_ulong, c_void};
use std::path::{Path, PathBuf};

type Hresult = i32;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const CLSID_DXC_VALIDATOR: Guid = Guid(
    0x8ca3_e215,
    0xf728,
    0x4cf3,
    [0x8c, 0xdd, 0x88, 0xaf, 0x91, 0x75, 0x87, 0xa1],
);
const IID_IDXC_VALIDATOR: Guid = Guid(
    0xa6e8_2bd2,
    0x1fd7,
    0x4826,
    [0x98, 0x11, 0x28, 0x57, 0xe7, 0x97, 0xf4, 0x9a],
);
const IN_PLACE_EDIT: u32 = 1;

type CreateInstance =
    unsafe extern "system" fn(*const Guid, *const Guid, *mut *mut c_void) -> Hresult;

type Object = *mut *const usize;

unsafe fn method<F: Copy>(obj: Object, slot: usize) -> F {
    unsafe { std::mem::transmute_copy(&*(*obj).add(slot)) }
}

unsafe fn release(obj: Object) {
    if !obj.is_null() {
        unsafe { method::<unsafe extern "system" fn(Object) -> c_ulong>(obj, 2)(obj) };
    }
}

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
        unsafe {
            let mut result: Object = std::ptr::null_mut();
            let validate: unsafe extern "system" fn(Object, Object, u32, *mut Object) -> Hresult =
                method(self.object, 3);
            let hr = validate(self.object, blob, IN_PLACE_EDIT, &mut result);
            if hr < 0 || result.is_null() {
                return Err(format!("Validate failed: {hr:#x}"));
            }
            let mut status = 0;
            let get_status: unsafe extern "system" fn(Object, *mut Hresult) -> Hresult =
                method(result, 3);
            get_status(result, &mut status);
            let mut text = String::new();
            if status < 0 {
                let mut errors: Object = std::ptr::null_mut();
                let get_errors: unsafe extern "system" fn(Object, *mut Object) -> Hresult =
                    method(result, 5);
                if get_errors(result, &mut errors) >= 0 && !errors.is_null() {
                    let ptr: unsafe extern "system" fn(Object) -> *const u8 = method(errors, 3);
                    let len: unsafe extern "system" fn(Object) -> usize = method(errors, 4);
                    let bytes = std::slice::from_raw_parts(ptr(errors), len(errors));
                    text = String::from_utf8_lossy(bytes)
                        .trim_end_matches('\0')
                        .trim()
                        .into();
                    release(errors);
                }
                if text.is_empty() {
                    text = format!("rejected ({status:#x})");
                }
            }
            release(result);
            if status < 0 { Err(text) } else { Ok(()) }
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

#[cfg(windows)]
mod host {
    use std::ffi::c_void;
    use std::path::{Path, PathBuf};

    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    use super::{
        CLSID_DXC_VALIDATOR, CreateInstance, Hresult, IID_IDXC_VALIDATOR, Object, Validator,
    };

    pub(super) fn default_path() -> Option<PathBuf> {
        if let Some(p) = std::env::var_os("KELVAROQ_DXIL") {
            return Some(p.into());
        }
        let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
        let mut versions: Vec<PathBuf> = std::fs::read_dir(&kits)
            .ok()?
            .filter_map(Result::ok)
            .map(|e| e.path().join(r"x64\dxil.dll"))
            .filter(|p| p.exists())
            .collect();
        versions.sort();
        versions.pop()
    }

    pub(super) fn load(path: Option<&Path>) -> Result<Validator, String> {
        let name: Vec<u16> = path
            .map_or_else(|| "dxil.dll".into(), |p| p.as_os_str().to_owned())
            .to_string_lossy()
            .encode_utf16()
            .chain([0])
            .collect();
        unsafe {
            let module = LoadLibraryW(name.as_ptr());
            if module.is_null() {
                return Err(format!("cannot load {}", String::from_utf16_lossy(&name)));
            }
            let create = GetProcAddress(module, c"DxcCreateInstance".as_ptr().cast())
                .ok_or("dxil.dll lacks DxcCreateInstance")?;
            let create: CreateInstance = std::mem::transmute(create);
            let mut object = std::ptr::null_mut();
            let hr = create(&CLSID_DXC_VALIDATOR, &IID_IDXC_VALIDATOR, &mut object);
            if hr < 0 || object.is_null() {
                return Err(format!("DxcCreateInstance(validator) failed: {hr:#x}"));
            }
            Ok(Validator {
                object: object.cast(),
            })
        }
    }

    #[repr(C)]
    pub(super) struct Blob {
        vtable: *const BlobVtable,
        data: *mut u8,
        len: usize,
    }

    impl Blob {
        pub(super) fn over(_: &Validator, container: &mut [u8]) -> Result<Self, String> {
            Ok(Blob {
                vtable: &BLOB_VTABLE,
                data: container.as_mut_ptr(),
                len: container.len(),
            })
        }

        pub(super) fn object(&mut self) -> Object {
            (self as *mut Self).cast()
        }
    }

    const IUNKNOWN: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46];
    const IDXC_BLOB: [u8; 16] = [
        0x08, 0xfb, 0xa5, 0x8b, 0x95, 0x51, 0xe2, 0x40, 0xac, 0x58, 0x0d, 0x98, 0x9c, 0x3a, 0x01,
        0x02,
    ];

    unsafe extern "system" fn blob_qi(
        this: *mut Blob,
        iid: *const [u8; 16],
        out: *mut *mut c_void,
    ) -> Hresult {
        unsafe {
            if *iid == IUNKNOWN || *iid == IDXC_BLOB {
                *out = this.cast();
                0
            } else {
                *out = std::ptr::null_mut();
                0x8000_4002_u32 as i32
            }
        }
    }
    unsafe extern "system" fn blob_ref(_: *mut Blob) -> u32 {
        1
    }
    unsafe extern "system" fn blob_ptr(this: *mut Blob) -> *mut u8 {
        unsafe { (*this).data }
    }
    unsafe extern "system" fn blob_len(this: *mut Blob) -> usize {
        unsafe { (*this).len }
    }

    #[repr(C)]
    struct BlobVtable {
        qi: unsafe extern "system" fn(*mut Blob, *const [u8; 16], *mut *mut c_void) -> Hresult,
        add_ref: unsafe extern "system" fn(*mut Blob) -> u32,
        release: unsafe extern "system" fn(*mut Blob) -> u32,
        ptr: unsafe extern "system" fn(*mut Blob) -> *mut u8,
        len: unsafe extern "system" fn(*mut Blob) -> usize,
    }

    static BLOB_VTABLE: BlobVtable = BlobVtable {
        qi: blob_qi,
        add_ref: blob_ref,
        release: blob_ref,
        ptr: blob_ptr,
        len: blob_len,
    };
}

#[cfg(target_os = "linux")]
mod host {
    use std::ffi::{CStr, CString, c_char, c_int, c_void};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    use super::{
        CLSID_DXC_VALIDATOR, CreateInstance, Guid, Hresult, IID_IDXC_VALIDATOR, Object, Validator,
        method, release,
    };

    const HOME_DIR: &str = "tools/dxc-1.8.2502";

    const CLSID_DXC_UTILS: Guid = Guid(
        0x6245_d6af,
        0x66e0,
        0x48fd,
        [0x80, 0xb4, 0x4d, 0x27, 0x17, 0x96, 0x74, 0x8c],
    );
    const IID_IDXC_UTILS: Guid = Guid(
        0x4605_c4cb,
        0x2019,
        0x492a,
        [0xad, 0xa4, 0x65, 0xf2, 0x0b, 0xb7, 0xd6, 0x7f],
    );
    const CP_BINARY: u32 = 0;

    const RTLD_NOW: c_int = 2;

    unsafe extern "C" {
        fn dlopen(file: *const c_char, mode: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
        fn dlerror() -> *mut c_char;
    }

    pub(super) fn default_path() -> Option<PathBuf> {
        if let Some(p) = std::env::var_os("KELVAROQ_DXIL") {
            return Some(p.into());
        }
        let p = PathBuf::from(std::env::var_os("HOME")?)
            .join(HOME_DIR)
            .join("libdxil.so");
        p.exists().then_some(p)
    }

    pub(super) fn load(path: Option<&Path>) -> Result<Validator, String> {
        let dxil = path.unwrap_or(Path::new("libdxil.so"));
        let object = create(dxil, &CLSID_DXC_VALIDATOR, &IID_IDXC_VALIDATOR, "validator")?;
        let compiler = dxil.with_file_name("libdxcompiler.so");
        match create(&compiler, &CLSID_DXC_UTILS, &IID_IDXC_UTILS, "utils") {
            Ok(utils) => Ok(Validator { object, utils }),
            Err(e) => {
                unsafe { release(object) };
                Err(e)
            }
        }
    }

    fn create(library: &Path, clsid: &Guid, iid: &Guid, what: &str) -> Result<Object, String> {
        let name = CString::new(library.as_os_str().as_bytes())
            .map_err(|_| format!("cannot load {}", library.display()))?;
        unsafe {
            let module = dlopen(name.as_ptr(), RTLD_NOW);
            if module.is_null() {
                let why = dlerror();
                let why = if why.is_null() {
                    String::new()
                } else {
                    CStr::from_ptr(why).to_string_lossy().into_owned()
                };
                return Err(format!("cannot load {}: {why}", library.display()));
            }
            let create = dlsym(module, c"DxcCreateInstance".as_ptr());
            if create.is_null() {
                return Err(format!("{} lacks DxcCreateInstance", library.display()));
            }
            let create = std::mem::transmute::<*mut c_void, CreateInstance>(create);
            let mut object = std::ptr::null_mut();
            let hr = create(clsid, iid, &mut object);
            if hr < 0 || object.is_null() {
                return Err(format!("DxcCreateInstance({what}) failed: {hr:#x}"));
            }
            Ok(object.cast())
        }
    }

    pub(super) struct Blob(Object);

    impl Blob {
        pub(super) fn over(v: &Validator, container: &mut [u8]) -> Result<Self, String> {
            let size =
                u32::try_from(container.len()).map_err(|_| "container over 4 GiB".to_string())?;
            unsafe {
                let mut blob: Object = std::ptr::null_mut();
                let pinned: unsafe extern "system" fn(
                    Object,
                    *const u8,
                    u32,
                    u32,
                    *mut Object,
                ) -> Hresult = method(v.utils, 4);
                let hr = pinned(v.utils, container.as_mut_ptr(), size, CP_BINARY, &mut blob);
                if hr < 0 || blob.is_null() {
                    return Err(format!("CreateBlobFromPinned failed: {hr:#x}"));
                }
                Ok(Blob(blob))
            }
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
}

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
