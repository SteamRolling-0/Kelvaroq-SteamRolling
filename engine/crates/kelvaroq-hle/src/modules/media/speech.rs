// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::{c_char, c_void};

use crate::modules::system::xgameruntime::{
    Guid, HRESULT, Interface, Methods, Object, S_OK, add_ref, missing, put, text,
};

pub const PROVIDER: Guid = Guid::new(
    0x3e24_1977,
    0x6237,
    0x41e9,
    [0x85, 0x59, 0x10, 0x2c, 0x2d, 0x99, 0x83, 0xf1],
);
pub const IID: Guid = Guid::new(
    0xd722_b373,
    0x8c4d,
    0x4692,
    [0x9e, 0x51, 0xd6, 0xad, 0x9b, 0x37, 0xaa, 0x7d],
);

pub static OBJECT: Object = Object::new("accessibility", &VTABLE);
pub const INTERFACES: &[Interface] = &[(PROVIDER, IID, &OBJECT)];

const EMPTY_WAVE: [u8; 44] =
    *b"RIFF\x24\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data\0\0\0\0";

static SYNTHESIZER_HANDLE: u8 = 0;
static STREAM_HANDLE: u8 = 0;

type This = *const Object;

extern "system" fn enumerate_installed_voices(
    _: This,
    _context: *mut c_void,
    _callback: *const c_void,
) -> HRESULT {
    S_OK
}
extern "system" fn create(_: This, out: *mut *const u8) -> HRESULT {
    put(out, &raw const SYNTHESIZER_HANDLE)
}
extern "system" fn close(_: This, _: *const u8) -> HRESULT {
    S_OK
}
extern "system" fn set_default_voice(_: This, _: *const u8) -> HRESULT {
    S_OK
}
extern "system" fn set_custom_voice(_: This, _: *const u8, _voice: *const c_char) -> HRESULT {
    S_OK
}
extern "system" fn create_stream(
    _: This,
    _: *const u8,
    words: *const c_char,
    out: *mut *const u8,
) -> HRESULT {
    tracing::debug!(text = text(words).unwrap_or_default(), "speech: silent");
    put(out, &raw const STREAM_HANDLE)
}
extern "system" fn get_stream_data_size(_: This, _: *const u8, out: *mut usize) -> HRESULT {
    put(out, EMPTY_WAVE.len())
}
extern "system" fn get_stream_data(
    _: This,
    _: *const u8,
    size: usize,
    buffer: *mut u8,
    used: *mut usize,
) -> HRESULT {
    if buffer.is_null() || size < EMPTY_WAVE.len() {
        return crate::modules::system::xasync::E_NOT_SUFFICIENT_BUFFER;
    }
    unsafe { buffer.copy_from_nonoverlapping(EMPTY_WAVE.as_ptr(), EMPTY_WAVE.len()) };
    if !used.is_null() {
        unsafe { used.write(EMPTY_WAVE.len()) };
    }
    S_OK
}

static VTABLE: Methods<22> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    missing::<3> as *const (),
    missing::<4> as *const (),
    missing::<5> as *const (),
    missing::<6> as *const (),
    missing::<7> as *const (),
    enumerate_installed_voices as *const (),
    create as *const (),
    close as *const (),
    set_default_voice as *const (),
    set_custom_voice as *const (),
    create_stream as *const (),
    close as *const (),
    get_stream_data_size as *const (),
    get_stream_data as *const (),
    missing::<17> as *const (),
    missing::<18> as *const (),
    missing::<19> as *const (),
    missing::<20> as *const (),
    create_stream as *const (),
]);
