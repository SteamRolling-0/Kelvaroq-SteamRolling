// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::{c_char, c_void};

use crate::modules::system::xgameruntime::{
    Guid, HRESULT, Interface, Methods, NOT_SUPPORTED, Object, add_ref, missing, put, text,
};

pub const HDR_PROVIDER: Guid = Guid::new(
    0x03f0_fe74,
    0xfdd9,
    0x4e5c,
    [0xb6, 0x30, 0xf9, 0x33, 0x9c, 0x47, 0xac, 0xc5],
);
pub const HDR_IID: Guid = Guid::new(
    0x35f0_7670,
    0x706e,
    0x4bfb,
    [0x94, 0x76, 0x09, 0x07, 0x98, 0xc5, 0xeb, 0xf3],
);
pub const SHELL: Guid = Guid::new(
    0x1b33_9674,
    0x328d,
    0x4283,
    [0xa2, 0x00, 0x31, 0x71, 0xf1, 0x8d, 0x36, 0x39],
);
pub const CAPTURE_PROVIDER: Guid = Guid::new(
    0xa4f1_aee2,
    0x4bf1,
    0x4485,
    [0xb0, 0x08, 0xa7, 0xc2, 0x6d, 0x52, 0xac, 0x27],
);
pub const CAPTURE_IID_2026: Guid = Guid::new(
    0x22e6_72d7,
    0xb4e3,
    0x406c,
    [0xbd, 0x50, 0x8f, 0x0d, 0x25, 0x23, 0x6f, 0x9e],
);

pub static HDR_OBJECT: Object = Object::new("hdr", &HDR_METHODS);
pub static SHELL_OBJECT: Object = Object::new("shell", &SHELL_METHODS);
pub static CAPTURE_OBJECT: Object = Object::new("capture", &CAPTURE_METHODS);

pub const INTERFACES: &[Interface] = &[
    (HDR_PROVIDER, HDR_IID, &HDR_OBJECT),
    (SHELL, SHELL, &SHELL_OBJECT),
    (CAPTURE_PROVIDER, CAPTURE_IID_2026, &CAPTURE_OBJECT),
];

type This = *const Object;

const HDR_ENABLED: u32 = 1;
const HDR_DISABLED: u32 = 2;

extern "system" fn try_enable_hdr_mode(_: This, preference: u32, info: *mut c_void) -> u32 {
    tell_hdr(kelvaroq_gpu::presentation::hdr::answer(preference), info)
}

fn tell_hdr(given: Option<kelvaroq_gpu::presentation::hdr::Luminance>, info: *mut c_void) -> u32 {
    let Some(l) = given else { return HDR_DISABLED };
    if !info.is_null() {
        unsafe { info.cast::<[f32; 3]>().write_unaligned([l.min, l.max, l.full_frame]) };
    }
    HDR_ENABLED
}

extern "system" fn launch_uri(_: This, _user: *const c_void, uri: *const c_char) -> HRESULT {
    tracing::debug!(uri = text(uri).unwrap_or_default(), "URI: not launched");
    NOT_SUPPORTED
}

extern "system" fn acquire_timeout_deferral(_: This, out: *mut *mut c_void) -> HRESULT {
    use windows_sys::Win32::System::Power::PowerCreateRequest;
    use windows_sys::Win32::System::Threading::{
        POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT,
    };
    if out.is_null() {
        return crate::modules::system::xasync::E_INVALIDARG;
    }
    let mut reason: Vec<u16> = "Title display deferral\0".encode_utf16().collect();
    let mut context = REASON_CONTEXT {
        Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
        ..Default::default()
    };
    context.Reason.SimpleReasonString = reason.as_mut_ptr();
    let request = unsafe { PowerCreateRequest(&context) };
    if request as isize == -1 {
        return last_error_hresult();
    }
    if !crate::modules::system::lifecycle::awake::deferral_taken(request) {
        let hr = last_error_hresult();
        unsafe { windows_sys::Win32::Foundation::CloseHandle(request) };
        return hr;
    }
    put(out, request)
}

extern "system" fn close_timeout_deferral_handle(_: This, handle: *mut c_void) {
    use windows_sys::Win32::Foundation::CloseHandle;
    if !handle.is_null() {
        crate::modules::system::lifecycle::awake::deferral_closed(handle);
        unsafe { CloseHandle(handle) };
    }
}

fn last_error_hresult() -> HRESULT {
    let code = unsafe { windows_sys::Win32::Foundation::GetLastError() };
    (0x8007_0000 | (code & 0xffff)) as i32
}

extern "system" fn take_screenshot(_: This, _user: *const c_void, _result: *mut c_void) -> HRESULT {
    tracing::debug!("screenshot: not taken");
    NOT_SUPPORTED
}

static HDR_METHODS: Methods<5> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    missing::<3> as *const (),
    try_enable_hdr_mode as *const (),
]);

static SHELL_METHODS: Methods<6> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    launch_uri as *const (),
    acquire_timeout_deferral as *const (),
    close_timeout_deferral_handle as *const (),
]);

static CAPTURE_METHODS: Methods<6> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    missing::<3> as *const (),
    missing::<4> as *const (),
    take_screenshot as *const (),
]);
