// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

use super::audio_endpoint::{self as endpoint, Guid, Host, guid};
use crate::modules::system::xgameruntime::{HRESULT, S_OK};
use crate::{HleExport, HleModule};

const IID_UNKNOWN: Guid = guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_XAUDIO2: Guid =
    guid(0x2B02_E3CF, 0x2E0B, 0x4EC3, [0xBE, 0x45, 0x1B, 0x2A, 0x3F, 0xE7, 0x21, 0x0D]);

const E_POINTER: HRESULT = 0x8000_4003_u32 as i32;
const CO_E_NOTINITIALIZED: HRESULT = 0x8004_01F0_u32 as i32;

const ENGINE_FLAGS: u32 = 0x2000 | 0x8000 | 0x1_0000;
const MASTERING_FLAGS: u32 = 0x1_0000;
const GAME_EFFECTS: u32 = 6;

type Out = *mut *mut c_void;

pub extern "system" fn XAudio2Create(out: Out, flags: u32, processor: u32) -> HRESULT {
    static HOST: OnceLock<Option<usize>> = OnceLock::new();
    let Some(create) = *HOST.get_or_init(|| crate::host::function("xaudio2_9.dll", "XAudio2Create")) else {
        return 0x8007_007E_u32 as i32;
    };
    if out.is_null() {
        return E_POINTER;
    }
    if flags & !ENGINE_FLAGS != 0 {
        tracing::debug!(flags = format_args!("{flags:#x}"), "videos' audio: console engine flags dropped");
    }
    let create: extern "system" fn(Out, u32, u32) -> HRESULT = unsafe { std::mem::transmute(create) };
    let hr = create(out, flags & ENGINE_FLAGS, processor);
    let engine = unsafe { *out };
    if hr < 0 || engine.is_null() {
        tracing::warn!(hr = format_args!("{:#010x}", hr as u32), "videos' audio: no engine");
        return hr;
    }
    let proxy = Box::new(Engine {
        vtable: &ENGINE_METHODS,
        host: engine.cast(),
        refs: AtomicU32::new(1),
    });
    unsafe { out.write(Box::into_raw(proxy).cast()) };
    hr
}

#[repr(C)]
pub struct Engine {
    vtable: &'static EngineMethods,
    host: *mut Host,
    refs: AtomicU32,
}

#[repr(C)]
struct EngineMethods {
    query_interface: extern "system" fn(*mut Engine, *const Guid, Out) -> HRESULT,
    add_ref: extern "system" fn(*mut Engine) -> u32,
    release: extern "system" fn(*mut Engine) -> u32,
    register: extern "system" fn(*mut Engine, *mut c_void) -> HRESULT,
    unregister: extern "system" fn(*mut Engine, *mut c_void),
    source_voice: extern "system" fn(*mut Engine, Out, *const u8, u32, f32, *mut c_void, *const c_void, *const c_void) -> HRESULT,
    submix_voice: extern "system" fn(*mut Engine, Out, u32, u32, u32, u32, *const c_void, *const c_void) -> HRESULT,
    mastering_voice: extern "system" fn(*mut Engine, Out, u32, u32, u32, *const u16, *const c_void, u32) -> HRESULT,
    start: extern "system" fn(*mut Engine) -> HRESULT,
    stop: extern "system" fn(*mut Engine),
    commit: extern "system" fn(*mut Engine, u32) -> HRESULT,
    performance: extern "system" fn(*mut Engine, *mut c_void),
    debug: extern "system" fn(*mut Engine, *const c_void, *mut c_void),
}

static ENGINE_METHODS: EngineMethods = EngineMethods {
    query_interface: engine_query,
    add_ref: engine_add_ref,
    release: engine_release,
    register: engine_register,
    unregister: engine_unregister,
    source_voice: engine_source_voice,
    submix_voice: engine_submix_voice,
    mastering_voice: engine_mastering_voice,
    start: engine_start,
    stop: engine_stop,
    commit: engine_commit,
    performance: engine_performance,
    debug: engine_debug,
};

fn engine(this: *mut Engine) -> *mut Host {
    unsafe { (*this).host }
}

extern "system" fn engine_query(this: *mut Engine, iid: *const Guid, out: Out) -> HRESULT {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let asked = unsafe { *iid };
    if asked == IID_UNKNOWN || asked == IID_XAUDIO2 {
        engine_add_ref(this);
        unsafe { out.write(this.cast()) };
        return S_OK;
    }
    let host = engine(this);
    let f: extern "system" fn(*mut Host, *const Guid, Out) -> HRESULT = unsafe { Host::method(host, 0) };
    f(host, iid, out)
}

extern "system" fn engine_add_ref(this: *mut Engine) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

extern "system" fn engine_release(this: *mut Engine) -> u32 {
    let left = unsafe { (*this).refs.fetch_sub(1, Ordering::AcqRel) } - 1;
    if left == 0 {
        let proxy = unsafe { Box::from_raw(this) };
        Host::release(proxy.host);
    }
    left
}

extern "system" fn engine_register(this: *mut Engine, callback: *mut c_void) -> HRESULT {
    let host = engine(this);
    let f: extern "system" fn(*mut Host, *mut c_void) -> HRESULT = unsafe { Host::method(host, 3) };
    f(host, callback)
}

extern "system" fn engine_unregister(this: *mut Engine, callback: *mut c_void) {
    let host = engine(this);
    let f: extern "system" fn(*mut Host, *mut c_void) = unsafe { Host::method(host, 4) };
    f(host, callback)
}

#[allow(clippy::too_many_arguments)]
extern "system" fn engine_source_voice(
    this: *mut Engine,
    voice: Out,
    format: *const u8,
    flags: u32,
    ratio: f32,
    callback: *mut c_void,
    sends: *const c_void,
    effects: *const c_void,
) -> HRESULT {
    let host = engine(this);
    let f: extern "system" fn(*mut Host, Out, *const u8, u32, f32, *mut c_void, *const c_void, *const c_void) -> HRESULT =
        unsafe { Host::method(host, 5) };
    f(host, voice, format, flags, ratio, callback, sends, effects)
}

#[allow(clippy::too_many_arguments)]
extern "system" fn engine_submix_voice(
    this: *mut Engine,
    voice: Out,
    channels: u32,
    rate: u32,
    flags: u32,
    stage: u32,
    sends: *const c_void,
    effects: *const c_void,
) -> HRESULT {
    let host = engine(this);
    let f: extern "system" fn(*mut Host, Out, u32, u32, u32, u32, *const c_void, *const c_void) -> HRESULT =
        unsafe { Host::method(host, 6) };
    f(host, voice, channels, rate, flags, stage, sends, effects)
}

fn device_path() -> Option<(Vec<u16>, String)> {
    let (id, name) = endpoint::chosen()?;
    let listed = super::session::outputs()
        .into_iter()
        .find(|(o, _)| o.eq_ignore_ascii_case(&id))?;
    let path = format!(r"\\?\SWD#MMDEVAPI#{id}#{{e6327cad-dcec-4949-ae8a-991e976a79d2}}");
    let name = name.filter(|n| !n.is_empty()).unwrap_or(listed.1);
    Some((path.encode_utf16().chain([0]).collect(), name))
}

#[allow(clippy::too_many_arguments)]
extern "system" fn engine_mastering_voice(
    this: *mut Engine,
    voice: Out,
    channels: u32,
    rate: u32,
    flags: u32,
    _console_device: *const u16,
    effects: *const c_void,
    category: u32,
) -> HRESULT {
    let host = engine(this);
    let f: extern "system" fn(*mut Host, Out, u32, u32, u32, *const u16, *const c_void, u32) -> HRESULT =
        unsafe { Host::method(host, 7) };
    let flags = flags & MASTERING_FLAGS;
    let chosen = device_path();
    let id = chosen.as_ref().map_or(std::ptr::null(), |(path, _)| path.as_ptr());
    let mut hr = f(host, voice, channels, rate, flags, id, effects, category);
    if hr == CO_E_NOTINITIALIZED {
        if let Some(init) = crate::host::function("combase.dll", "CoInitializeEx") {
            let init: extern "system" fn(*const c_void, u32) -> HRESULT = unsafe { std::mem::transmute(init) };
            init(std::ptr::null(), 0);
        }
        hr = f(host, voice, channels, rate, flags, id, effects, category);
    }
    if hr < 0 && !id.is_null() {
        hr = f(host, voice, channels, rate, flags, std::ptr::null(), effects, category);
    }
    if hr < 0 {
        hr = f(host, voice, 0, 0, flags, std::ptr::null(), effects, GAME_EFFECTS);
    }
    if hr >= 0 && endpoint::silenced() && !voice.is_null() {
        let made: *mut Host = unsafe { *voice }.cast();
        if !made.is_null() {
            let set: extern "system" fn(*mut Host, f32, u32) -> HRESULT = unsafe { Host::method(made, 12) };
            set(made, 0.0, 0);
        }
    }
    static SAID: AtomicU32 = AtomicU32::new(0);
    if SAID.fetch_add(1, Ordering::Relaxed) < 8 {
        let on = chosen.as_ref().map_or("Windows' default", |(_, name)| name.as_str());
        tracing::info!(
            output = on,
            channels,
            rate,
            hr = format_args!("{:#010x}", hr as u32),
            "videos' audio: mastering voice (KELVAROQ_AUDIO_PROXY)"
        );
    }
    hr
}

extern "system" fn engine_start(this: *mut Engine) -> HRESULT {
    let host = engine(this);
    let f: extern "system" fn(*mut Host) -> HRESULT = unsafe { Host::method(host, 8) };
    f(host)
}

extern "system" fn engine_stop(this: *mut Engine) {
    let host = engine(this);
    let f: extern "system" fn(*mut Host) = unsafe { Host::method(host, 9) };
    f(host)
}

extern "system" fn engine_commit(this: *mut Engine, operation: u32) -> HRESULT {
    let host = engine(this);
    let f: extern "system" fn(*mut Host, u32) -> HRESULT = unsafe { Host::method(host, 10) };
    f(host, operation)
}

extern "system" fn engine_performance(this: *mut Engine, data: *mut c_void) {
    let host = engine(this);
    let f: extern "system" fn(*mut Host, *mut c_void) = unsafe { Host::method(host, 11) };
    f(host, data)
}

extern "system" fn engine_debug(this: *mut Engine, config: *const c_void, reserved: *mut c_void) {
    let host = engine(this);
    let f: extern "system" fn(*mut Host, *const c_void, *mut c_void) = unsafe { Host::method(host, 12) };
    f(host, config, reserved)
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "xaudio2",
        dlls: &["xaudio2_9.dll", "xaudio2_9redist.dll"],
        exports: if endpoint::on() {
            let address = XAudio2Create as *const () as usize;
            vec![HleExport { name: "#1", address }, HleExport { name: "XAudio2Create", address }]
        } else {
            Vec::new()
        },
    }
}
