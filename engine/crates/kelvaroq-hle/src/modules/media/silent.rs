// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use super::audio_endpoint::{Guid, guid};
use crate::modules::system::xgameruntime::{HRESULT, Methods, S_OK};

const IID_UNKNOWN: Guid = guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_DEVICE: Guid =
    guid(0xD666_063F, 0x1587, 0x4E43, [0x81, 0xF1, 0xB9, 0x48, 0xE8, 0x07, 0x36, 0x3F]);
const IID_AUDIO_CLIENT: Guid =
    guid(0x1CB9_AD4C, 0xDBFA, 0x4C32, [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2]);
const IID_SPATIAL_CLIENT: Guid =
    guid(0xBBF8_E066, 0xAAAA, 0x49BE, [0x9A, 0x4D, 0xFD, 0x2A, 0x85, 0x8E, 0xA2, 0x7F]);

const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;
const E_POINTER: HRESULT = 0x8000_4003_u32 as i32;
const E_NOTIMPL: HRESULT = 0x8000_4001_u32 as i32;
const E_OUTOFMEMORY: HRESULT = 0x8007_000E_u32 as i32;

pub(super) const ID: &str = "kelvaroq-silent-output";
const FRAMES: u32 = 480;

fn format(channels: u16) -> [u8; 40] {
    let mut f = [0u8; 40];
    let block = channels * 4;
    let mask: u32 = match channels {
        1 => 0x4,
        2 => 0x3,
        6 => 0x3F,
        8 => 0x63F,
        _ => 0,
    };
    f[0..2].copy_from_slice(&0xFFFEu16.to_le_bytes());
    f[2..4].copy_from_slice(&channels.to_le_bytes());
    f[4..8].copy_from_slice(&48_000u32.to_le_bytes());
    f[8..12].copy_from_slice(&(48_000 * u32::from(block)).to_le_bytes());
    f[12..14].copy_from_slice(&block.to_le_bytes());
    f[14..16].copy_from_slice(&32u16.to_le_bytes());
    f[16..18].copy_from_slice(&22u16.to_le_bytes());
    f[18..20].copy_from_slice(&32u16.to_le_bytes());
    f[20..24].copy_from_slice(&mask.to_le_bytes());
    f[24..40].copy_from_slice(&guid(0x0000_0003, 0x0000, 0x0010, [0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71]));
    f
}

static OBJECT_FORMAT: OnceLock<[u8; 40]> = OnceLock::new();

fn co_task_mem_alloc(bytes: usize) -> *mut u8 {
    static ALLOC: OnceLock<Option<usize>> = OnceLock::new();
    match *ALLOC.get_or_init(|| crate::host::function("combase.dll", "CoTaskMemAlloc")) {
        Some(f) => unsafe { std::mem::transmute::<usize, extern "system" fn(usize) -> *mut u8>(f)(bytes) },
        None => std::ptr::null_mut(),
    }
}

#[repr(C)]
struct Object<T> {
    vtable: *const *const (),
    refs: AtomicU32,
    state: T,
}

fn new<T, const N: usize>(vtable: &'static Methods<N>, state: T) -> *mut c_void {
    Box::into_raw(Box::new(Object { vtable: vtable.0.as_ptr(), refs: AtomicU32::new(1), state })).cast()
}

fn state<'a, T>(this: *mut c_void) -> &'a T {
    unsafe { &(*this.cast::<Object<T>>()).state }
}

extern "system" fn add_ref<T>(this: *mut c_void) -> u32 {
    unsafe { (*this.cast::<Object<T>>()).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

extern "system" fn release<T>(this: *mut c_void) -> u32 {
    let left = unsafe { (*this.cast::<Object<T>>()).refs.fetch_sub(1, Ordering::AcqRel) } - 1;
    if left == 0 {
        drop(unsafe { Box::from_raw(this.cast::<Object<T>>()) });
    }
    left
}

fn query<T>(this: *mut c_void, asked: *const Guid, out: *mut *mut c_void, iid: &Guid) -> HRESULT {
    if asked.is_null() || out.is_null() {
        return E_POINTER;
    }
    let asked = unsafe { *asked };
    let found = asked == IID_UNKNOWN || asked == *iid;
    unsafe { out.write(if found { this } else { std::ptr::null_mut() }) };
    if !found {
        return E_NOINTERFACE;
    }
    add_ref::<T>(this);
    S_OK
}

fn put<V>(out: *mut V, value: V) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    unsafe { out.write(value) };
    S_OK
}

macro_rules! table {
    ($($f:expr),* $(,)?) => {
        Methods([$($f as *const ()),*])
    };
}

pub(super) fn device(channels: u16) -> *mut c_void {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        tracing::warn!(
            "audio output: Windows has no playback device: the game plays into a silent one until one is plugged in"
        );
    }
    new(&DEVICE, channels)
}

static DEVICE: Methods<7> = table![
    device_query,
    add_ref::<u16>,
    release::<u16>,
    device_activate,
    device_property_store,
    device_get_id,
    device_get_state,
];

extern "system" fn device_query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> HRESULT {
    query::<u16>(this, iid, out, &IID_DEVICE)
}

extern "system" fn device_activate(
    this: *mut c_void,
    iid: *const Guid,
    _context: u32,
    _params: *mut c_void,
    out: *mut *mut c_void,
) -> HRESULT {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let iid = unsafe { *iid };
    let channels = *state::<u16>(this);
    let object = if iid == IID_AUDIO_CLIENT {
        new(&AUDIO_CLIENT, channels)
    } else if iid == IID_SPATIAL_CLIENT {
        new(&SPATIAL_CLIENT, ())
    } else {
        unsafe { out.write(std::ptr::null_mut()) };
        return E_NOINTERFACE;
    };
    put(out, object)
}

extern "system" fn device_property_store(_: *mut c_void, _access: u32, out: *mut *mut c_void) -> HRESULT {
    put(out, std::ptr::null_mut());
    E_NOTIMPL
}

extern "system" fn device_get_id(_: *mut c_void, out: *mut *mut u16) -> HRESULT {
    let wide: Vec<u16> = ID.encode_utf16().chain([0]).collect();
    let p = co_task_mem_alloc(wide.len() * 2).cast::<u16>();
    if p.is_null() {
        return E_OUTOFMEMORY;
    }
    unsafe { p.copy_from_nonoverlapping(wide.as_ptr(), wide.len()) };
    put(out, p)
}

extern "system" fn device_get_state(_: *mut c_void, out: *mut u32) -> HRESULT {
    put(out, 1)
}

static AUDIO_CLIENT: Methods<15> = table![
    client_query,
    add_ref::<u16>,
    release::<u16>,
    client_unused6,
    client_frames,
    client_latency,
    client_frames,
    client_unused3,
    client_mix_format,
    client_period,
    client_unused0,
    client_unused0,
    client_unused0,
    client_unused1,
    client_unused2,
];

extern "system" fn client_query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> HRESULT {
    query::<u16>(this, iid, out, &IID_AUDIO_CLIENT)
}

extern "system" fn client_mix_format(this: *mut c_void, out: *mut *mut u8) -> HRESULT {
    let f = format(*state::<u16>(this));
    let p = co_task_mem_alloc(f.len());
    if p.is_null() {
        return E_OUTOFMEMORY;
    }
    unsafe { p.copy_from_nonoverlapping(f.as_ptr(), f.len()) };
    put(out, p)
}

extern "system" fn client_frames(_: *mut c_void, out: *mut u32) -> HRESULT {
    put(out, 0)
}

extern "system" fn client_latency(_: *mut c_void, out: *mut i64) -> HRESULT {
    put(out, 0)
}

extern "system" fn client_period(_: *mut c_void, default: *mut i64, minimum: *mut i64) -> HRESULT {
    if !minimum.is_null() {
        put(minimum, 100_000);
    }
    put(default, 100_000)
}

extern "system" fn client_unused0(_: *mut c_void) -> HRESULT {
    E_NOTIMPL
}
extern "system" fn client_unused1(_: *mut c_void, _: usize) -> HRESULT {
    E_NOTIMPL
}
extern "system" fn client_unused2(_: *mut c_void, _: usize, _: usize) -> HRESULT {
    E_NOTIMPL
}
extern "system" fn client_unused3(_: *mut c_void, _: usize, _: usize, _: usize) -> HRESULT {
    E_NOTIMPL
}
extern "system" fn client_unused6(_: *mut c_void, _: usize, _: usize, _: usize, _: usize, _: usize, _: usize) -> HRESULT {
    E_NOTIMPL
}

static SPATIAL_CLIENT: Methods<11> = table![
    spatial_query,
    add_ref::<()>,
    release::<()>,
    spatial_position,
    spatial_native_mask,
    spatial_max_dynamic,
    spatial_formats,
    spatial_max_frames,
    spatial_format_supported,
    spatial_available,
    spatial_activate,
];

extern "system" fn spatial_query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> HRESULT {
    query::<()>(this, iid, out, &IID_SPATIAL_CLIENT)
}

extern "system" fn spatial_position(_: *mut c_void, _type: u32, x: *mut f32, y: *mut f32, z: *mut f32) -> HRESULT {
    for p in [x, y, z] {
        if !p.is_null() {
            put(p, 0.0);
        }
    }
    S_OK
}

extern "system" fn spatial_native_mask(_: *mut c_void, out: *mut u32) -> HRESULT {
    put(out, 0x6)
}

extern "system" fn spatial_max_dynamic(_: *mut c_void, out: *mut u32) -> HRESULT {
    put(out, 0)
}

extern "system" fn spatial_formats(_: *mut c_void, out: *mut *mut c_void) -> HRESULT {
    put(out, new(&FORMATS, ()))
}

extern "system" fn spatial_max_frames(_: *mut c_void, _format: *const u8, out: *mut u32) -> HRESULT {
    put(out, FRAMES)
}

extern "system" fn spatial_format_supported(_: *mut c_void, format: *const u8) -> HRESULT {
    if format.is_null() { E_POINTER } else { S_OK }
}

extern "system" fn spatial_available(_: *mut c_void, _iid: *const Guid, _params: *const c_void) -> HRESULT {
    S_OK
}

extern "system" fn spatial_activate(_: *mut c_void, params: *const u8, _iid: *const Guid, out: *mut *mut c_void) -> HRESULT {
    if params.is_null() || out.is_null() {
        return E_POINTER;
    }
    let (size, blob) = unsafe {
        (
            params.add(8).cast::<u32>().read_unaligned(),
            params.add(16).cast::<*const u8>().read_unaligned(),
        )
    };
    if size < 32 || blob.is_null() {
        return 0x8007_0057_u32 as i32;
    }
    let event = unsafe { blob.add(24).cast::<usize>().read_unaligned() };
    let stream = Arc::new(Stream {
        event: AtomicUsize::new(event),
        running: AtomicBool::new(false),
        alive: AtomicBool::new(true),
    });
    put(out, new(&STREAM_METHODS, stream))
}

static FORMATS: Methods<5> = table![formats_query, add_ref::<()>, release::<()>, formats_count, formats_get];

extern "system" fn formats_query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> HRESULT {
    const IID: Guid = guid(0xDCDA_A858, 0x895A, 0x4A22, [0xA5, 0xEB, 0x67, 0xBD, 0xA5, 0x06, 0x09, 0x6D]);
    query::<()>(this, iid, out, &IID)
}

extern "system" fn formats_count(_: *mut c_void, out: *mut u32) -> HRESULT {
    put(out, 1)
}

extern "system" fn formats_get(_: *mut c_void, index: u32, out: *mut *const u8) -> HRESULT {
    if index != 0 {
        return 0x8007_0057_u32 as i32;
    }
    put(out, OBJECT_FORMAT.get_or_init(|| format(1)).as_ptr())
}

struct Stream {
    event: AtomicUsize,
    running: AtomicBool,
    alive: AtomicBool,
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Relaxed);
    }
}

type StreamState = Arc<Stream>;

static STREAM_METHODS: Methods<11> = table![
    stream_query,
    add_ref::<StreamState>,
    stream_release,
    stream_dynamic,
    stream_service,
    stream_start,
    stream_stop,
    stream_reset,
    stream_begin,
    stream_end,
    stream_object,
];

extern "system" fn stream_query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> HRESULT {
    const IID: Guid = guid(0xBAB5_F473, 0xB423, 0x477B, [0x85, 0xF5, 0xB5, 0xA3, 0x32, 0xA0, 0x41, 0x53]);
    query::<StreamState>(this, iid, out, &IID)
}

extern "system" fn stream_release(this: *mut c_void) -> u32 {
    let s = state::<StreamState>(this).clone();
    let left = release::<StreamState>(this);
    if left == 0 {
        s.running.store(false, Ordering::Relaxed);
        s.alive.store(false, Ordering::Relaxed);
    }
    left
}

extern "system" fn stream_dynamic(_: *mut c_void, out: *mut u32) -> HRESULT {
    put(out, 0)
}

extern "system" fn stream_service(_: *mut c_void, _iid: *const Guid, out: *mut *mut c_void) -> HRESULT {
    put(out, std::ptr::null_mut());
    E_NOINTERFACE
}

extern "system" fn stream_start(this: *mut c_void) -> HRESULT {
    let mine = state::<StreamState>(this);
    if mine.running.swap(true, Ordering::AcqRel) {
        return S_OK;
    }
    let s = mine.clone();
    let spawned = std::thread::Builder::new().name("kelvaroq silent output".into()).spawn(move || {
        use windows_sys::Win32::System::Threading::SetEvent;
        let mut next = std::time::Instant::now();
        while s.running.load(Ordering::Acquire) && s.alive.load(Ordering::Acquire) {
            next += std::time::Duration::from_millis(10);
            let event = s.event.load(Ordering::Relaxed);
            if event != 0 {
                unsafe { SetEvent(event as _) };
            }
            std::thread::sleep(next.saturating_duration_since(std::time::Instant::now()));
        }
    });
    if spawned.is_err() {
        mine.running.store(false, Ordering::Relaxed);
    }
    S_OK
}

extern "system" fn stream_stop(this: *mut c_void) -> HRESULT {
    state::<StreamState>(this).running.store(false, Ordering::Release);
    S_OK
}

extern "system" fn stream_reset(_: *mut c_void) -> HRESULT {
    S_OK
}

extern "system" fn stream_begin(_: *mut c_void, dynamic: *mut u32, frames: *mut u32) -> HRESULT {
    if !dynamic.is_null() {
        put(dynamic, 0);
    }
    put(frames, FRAMES)
}

extern "system" fn stream_end(_: *mut c_void) -> HRESULT {
    S_OK
}

extern "system" fn stream_object(_: *mut c_void, kind: u32, out: *mut *mut c_void) -> HRESULT {
    put(out, new(&OBJECT, BedObject { kind, buffer: vec![0f32; FRAMES as usize].into_boxed_slice() }))
}

struct BedObject {
    kind: u32,
    buffer: Box<[f32]>,
}

static OBJECT: Methods<9> = table![
    object_query,
    add_ref::<BedObject>,
    release::<BedObject>,
    object_buffer,
    object_end,
    object_active,
    object_kind,
    object_position,
    object_volume,
];

extern "system" fn object_query(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> HRESULT {
    const IID: Guid = guid(0xDDE2_8967, 0x521B, 0x46E5, [0x8F, 0x00, 0xBD, 0x6F, 0x2B, 0xC8, 0xAB, 0x1D]);
    query::<BedObject>(this, iid, out, &IID)
}

extern "system" fn object_buffer(this: *mut c_void, buffer: *mut *mut u8, length: *mut u32) -> HRESULT {
    let v = state::<BedObject>(this);
    if !length.is_null() {
        put(length, (v.buffer.len() * 4) as u32);
    }
    put(buffer, v.buffer.as_ptr().cast_mut().cast())
}

extern "system" fn object_end(_: *mut c_void, _frames: u32) -> HRESULT {
    S_OK
}

extern "system" fn object_active(_: *mut c_void, out: *mut i32) -> HRESULT {
    put(out, 1)
}

extern "system" fn object_kind(this: *mut c_void, out: *mut u32) -> HRESULT {
    put(out, state::<BedObject>(this).kind)
}

extern "system" fn object_position(_: *mut c_void, _x: f32, _y: f32, _z: f32) -> HRESULT {
    S_OK
}

extern "system" fn object_volume(_: *mut c_void, _volume: f32) -> HRESULT {
    S_OK
}
