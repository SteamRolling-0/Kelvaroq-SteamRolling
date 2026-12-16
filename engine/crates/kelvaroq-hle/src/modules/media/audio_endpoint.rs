// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use super::{output_watch, realtime, realtime_host};
use crate::modules::system::xgameruntime::{HRESULT, S_OK};
use crate::{HleModule, hle_export};

pub(crate) type Guid = [u8; 16];

pub(crate) const fn guid(a: u32, b: u16, c: u16, d: [u8; 8]) -> Guid {
    let (a, b, c) = (a.to_le_bytes(), b.to_le_bytes(), c.to_le_bytes());
    [
        a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d[0], d[1], d[2], d[3], d[4], d[5], d[6],
        d[7],
    ]
}

const IID_UNKNOWN: Guid = guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
pub(crate) const CLSID_ENUMERATOR: Guid =
    guid(0xBCDE_0395, 0xE52F, 0x467C, [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E]);
pub(crate) const IID_ENUMERATOR: Guid =
    guid(0xA956_64D2, 0x9614, 0x4F35, [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6]);
const IID_DEVICE: Guid =
    guid(0xD666_063F, 0x1587, 0x4E43, [0x81, 0xF1, 0xB9, 0x48, 0xE8, 0x07, 0x36, 0x3F]);
const IID_NOTIFICATION: Guid =
    guid(0x7991_EEC9, 0x7E89, 0x4D85, [0x83, 0x90, 0x6C, 0x70, 0x3C, 0xEC, 0x60, 0xC0]);
const IID_AUDIO_CLIENT: Guid =
    guid(0x1CB9_AD4C, 0xDBFA, 0x4C32, [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2]);
const IID_SPATIAL_CLIENT: Guid =
    guid(0xBBF8_E066, 0xAAAA, 0x49BE, [0x9A, 0x4D, 0xFD, 0x2A, 0x85, 0x8E, 0xA2, 0x7F]);
const IID_RENDER_STREAM: Guid =
    guid(0xBAB5_F473, 0xB423, 0x477B, [0x85, 0xF5, 0xB5, 0xA3, 0x32, 0xA0, 0x41, 0x53]);
const IID_RENDER_STREAM_BASE: Guid =
    guid(0xFEAA_F403, 0xC1D8, 0x450D, [0xAA, 0x05, 0xE0, 0xCC, 0xEE, 0x75, 0x02, 0xA8]);
const IID_OBJECT: Guid = guid(0xDDE2_8967, 0x521B, 0x46E5, [0x8F, 0x00, 0xBD, 0x6F, 0x2B, 0xC8, 0xAB, 0x1D]);
const IID_OBJECT_BASE: Guid = guid(0xCCE0_B8F2, 0x8D4D, 0x4EFB, [0xA8, 0xCF, 0x3D, 0x6E, 0xCF, 0x1C, 0x30, 0xE0]);

fn spatial_bed() -> u8 {
    static BED: OnceLock<u8> = OnceLock::new();
    *BED.get_or_init(|| match std::env::var("KELVAROQ_AUDIO_SPATIAL_BED").ok().as_deref().map(str::trim) {
        Some("1") => 1,
        Some("force") => 2,
        _ => 0,
    })
}

fn reported(device: *mut Host) -> Option<(u16, u32)> {
    if let Some(speakers) = lock(&CHOICE).channels.speakers() {
        return Some(speakers);
    }
    let bed = spatial_bed();
    if bed == 0 {
        return None;
    }
    const BED: (u16, u32) = (12, 0x2_D63F);
    if bed == 2 {
        return Some(BED);
    }
    let mut spatial: *mut c_void = std::ptr::null_mut();
    let activate: extern "system" fn(*mut Host, *const Guid, u32, *mut c_void, Out) -> HRESULT =
        unsafe { Host::method(device, 3) };
    if activate(device, &IID_SPATIAL_CLIENT, 1, std::ptr::null_mut(), &mut spatial) < 0 || spatial.is_null() {
        return None;
    }
    let spatial: *mut Host = spatial.cast();
    let mut dynamic = 0u32;
    let f: extern "system" fn(*mut Host, *mut u32) -> HRESULT = unsafe { Host::method(spatial, 5) };
    let active = f(spatial, &mut dynamic) >= 0 && dynamic > 0;
    Host::release(spatial);
    tracing::info!(dynamic, bed = active, "audio output: spatial sound on this output (KELVAROQ_AUDIO_SPATIAL_BED)");
    active.then_some(BED)
}

const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;
const E_POINTER: HRESULT = 0x8000_4003_u32 as i32;

pub(super) const RENDER: u32 = 0;
pub(super) const CONSOLE: u32 = 0;
const ACTIVE: u32 = 1;

pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_AUDIO_PROXY").is_none_or(|v| v != "0"))
}

pub(super) fn silenced() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_AUDIO_SILENT").is_some_and(|v| v == "1");
        if on {
            tracing::info!("audio output: silent (KELVAROQ_AUDIO_SILENT=1, the prepare pass)");
        }
        on
    })
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Channels {
    #[default]
    Auto,
    Stereo,
    Surround51,
    Surround71,
}

impl Channels {
    pub fn of_word(word: &str) -> Option<Channels> {
        Some(match word.trim().to_ascii_lowercase().as_str() {
            "auto" => Channels::Auto,
            "stereo" => Channels::Stereo,
            "5.1" => Channels::Surround51,
            "7.1" => Channels::Surround71,
            _ => return None,
        })
    }

    pub fn word(self) -> &'static str {
        match self {
            Channels::Auto => "auto",
            Channels::Stereo => "stereo",
            Channels::Surround51 => "5.1",
            Channels::Surround71 => "7.1",
        }
    }

    fn speakers(self) -> Option<(u16, u32)> {
        match self {
            Channels::Auto => None,
            Channels::Stereo => Some((2, 0x3)),
            Channels::Surround51 => Some((6, 0x3F)),
            Channels::Surround71 => Some((8, 0x63F)),
        }
    }
}

struct Choice {
    device: Option<Vec<u16>>,
    id: Option<String>,
    name: Option<String>,
    channels: Channels,
}

static CHOICE: Mutex<Choice> = Mutex::new(Choice {
    device: None,
    id: None,
    name: None,
    channels: Channels::Auto,
});

pub fn chosen() -> Option<(String, Option<String>)> {
    let choice = lock(&CHOICE);
    choice.id.clone().map(|id| (id, choice.name.clone()))
}

pub fn channels() -> Channels {
    lock(&CHOICE).channels
}

fn wide_lower(s: &str) -> Vec<u16> {
    s.encode_utf16()
        .map(|c| if (b'A' as u16..=b'Z' as u16).contains(&c) { c + 32 } else { c })
        .collect()
}

pub fn configure(device: Option<&str>, name: Option<&str>, channels: Channels) {
    let mut choice = lock(&CHOICE);
    choice.device = device.map(wide_lower);
    choice.id = device.map(str::to_owned);
    choice.name = device.and(name).map(str::to_owned);
    choice.channels = channels;
    if on() {
        tracing::info!(
            device = device.unwrap_or("Windows' default"),
            channels = channels.word(),
            "audio output: the player's choices (KELVAROQ_AUDIO_PROXY)"
        );
    }
}

pub fn set_device(device: Option<(&str, &str)>) {
    let wanted = device.map(|(id, _)| wide_lower(id));
    let changed = {
        let mut choice = lock(&CHOICE);
        choice.id = device.map(|(id, _)| id.to_owned());
        choice.name = device.map(|(_, name)| name.to_owned());
        std::mem::replace(&mut choice.device, wanted.clone()) != wanted
    };
    if changed {
        restart("the player's device");
    }
}

pub fn set_channels(channels: Channels) {
    if std::mem::replace(&mut lock(&CHOICE).channels, channels) != channels {
        restart("the player's channel layout");
    }
}

struct Watch {
    clients: Vec<(usize, usize)>,
    current: Option<Vec<u16>>,
    restarts: u32,
}

static WATCH: Mutex<Watch> = Mutex::new(Watch {
    clients: Vec::new(),
    current: None,
    restarts: 0,
});

pub fn take_restarts() -> u32 {
    std::mem::take(&mut lock(&WATCH).restarts)
}

pub(super) fn current() -> Option<Vec<u16>> {
    lock(&WATCH).current.clone()
}

fn restart(why: &'static str) {
    if !on() {
        return;
    }
    let clients: Vec<usize> = {
        let mut watch = lock(&WATCH);
        watch.restarts += 1;
        watch.clients.iter().map(|&(c, _)| c).collect()
    };
    if clients.is_empty() {
        return;
    }
    tracing::info!(why, clients = clients.len(), "audio output: the title opens its stream again");
    let spawned = std::thread::Builder::new()
        .name("kelvaroq audio restart".into())
        .spawn(move || {
            let empty = [0u16];
            for client in clients {
                unsafe {
                    let f: extern "system" fn(*mut Host, u32, u32, *const u16) -> HRESULT =
                        Host::method(client as *mut Host, 6);
                    f(client as *mut Host, RENDER, CONSOLE, empty.as_ptr());
                }
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("audio output: the title's stream not restarted ({e})");
    }
}

fn id_of(id: *const u16) -> Option<Vec<u16>> {
    if id.is_null() {
        return None;
    }
    let len = (0..).take_while(|&i| unsafe { id.add(i).read() } != 0).count();
    let s = unsafe { std::slice::from_raw_parts(id, len) };
    Some(s.iter().map(|&c| if (b'A' as u16..=b'Z' as u16).contains(&c) { c + 32 } else { c }).collect())
}

#[repr(C)]
pub(crate) struct Host {
    vtable: *const usize,
}

impl Host {
    pub(crate) unsafe fn method<F: Copy>(this: *mut Host, n: usize) -> F {
        unsafe { std::mem::transmute_copy(&*(*this).vtable.add(n)) }
    }

    fn query(this: *mut Host, iid: &Guid, out: *mut *mut c_void) -> HRESULT {
        let f: extern "system" fn(*mut Host, *const Guid, *mut *mut c_void) -> HRESULT =
            unsafe { Host::method(this, 0) };
        f(this, iid, out)
    }

    fn add_ref(this: *mut Host) -> u32 {
        let f: extern "system" fn(*mut Host) -> u32 = unsafe { Host::method(this, 1) };
        f(this)
    }

    pub(crate) fn release(this: *mut Host) -> u32 {
        let f: extern "system" fn(*mut Host) -> u32 = unsafe { Host::method(this, 2) };
        f(this)
    }
}

fn co_task_mem_free(p: *mut c_void) {
    static FREE: OnceLock<Option<usize>> = OnceLock::new();
    if let Some(free) = *FREE.get_or_init(|| crate::host::function("combase.dll", "CoTaskMemFree")) {
        let free: extern "system" fn(*mut c_void) = unsafe { std::mem::transmute(free) };
        free(p);
    }
}

fn device_id(device: *mut Host) -> Option<Vec<u16>> {
    let mut id: *mut u16 = std::ptr::null_mut();
    let f: extern "system" fn(*mut Host, *mut *mut u16) -> HRESULT = unsafe { Host::method(device, 5) };
    if f(device, &mut id) < 0 || id.is_null() {
        return None;
    }
    let out = id_of(id);
    co_task_mem_free(id.cast());
    out
}

fn device_state(device: *mut Host) -> u32 {
    let mut state = 0;
    let f: extern "system" fn(*mut Host, *mut u32) -> HRESULT = unsafe { Host::method(device, 6) };
    if f(device, &mut state) < 0 { 0 } else { state }
}

fn release_proxy<T>(this: *mut T, refs: &AtomicU32, drop: impl FnOnce(Box<T>)) -> u32 {
    let left = refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        drop(unsafe { Box::from_raw(this) });
    }
    left
}

#[repr(C)]
pub struct Enumerator {
    vtable: &'static EnumeratorMethods,
    host: *mut Host,
    refs: AtomicU32,
}

type Out = *mut *mut c_void;

#[repr(C)]
struct EnumeratorMethods {
    query_interface: extern "system" fn(*mut Enumerator, *const Guid, Out) -> HRESULT,
    add_ref: extern "system" fn(*mut Enumerator) -> u32,
    release: extern "system" fn(*mut Enumerator) -> u32,
    enum_endpoints: extern "system" fn(*mut Enumerator, u32, u32, Out) -> HRESULT,
    default_endpoint: extern "system" fn(*mut Enumerator, u32, u32, Out) -> HRESULT,
    device: extern "system" fn(*mut Enumerator, *const u16, Out) -> HRESULT,
    register: extern "system" fn(*mut Enumerator, *mut Host) -> HRESULT,
    unregister: extern "system" fn(*mut Enumerator, *mut Host) -> HRESULT,
}

static ENUMERATOR_METHODS: EnumeratorMethods = EnumeratorMethods {
    query_interface: enumerator_query,
    add_ref: enumerator_add_ref,
    release: enumerator_release,
    enum_endpoints: enumerator_endpoints,
    default_endpoint: enumerator_default,
    device: enumerator_device,
    register: enumerator_register,
    unregister: enumerator_unregister,
};

fn enumerator_host(this: *mut Enumerator) -> *mut Host {
    unsafe { (*this).host }
}

extern "system" fn enumerator_query(this: *mut Enumerator, iid: *const Guid, out: Out) -> HRESULT {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let iid = unsafe { *iid };
    if iid == IID_UNKNOWN || iid == IID_ENUMERATOR {
        enumerator_add_ref(this);
        unsafe { out.write(this.cast()) };
        return S_OK;
    }
    Host::query(enumerator_host(this), &iid, out)
}

extern "system" fn enumerator_add_ref(this: *mut Enumerator) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

extern "system" fn enumerator_release(this: *mut Enumerator) -> u32 {
    let refs = unsafe { &(*this).refs };
    release_proxy(this, refs, |proxy| {
        Host::release(proxy.host);
    })
}

extern "system" fn enumerator_endpoints(this: *mut Enumerator, flow: u32, mask: u32, out: Out) -> HRESULT {
    let host = enumerator_host(this);
    let f: extern "system" fn(*mut Host, u32, u32, Out) -> HRESULT = unsafe { Host::method(host, 3) };
    f(host, flow, mask, out)
}

extern "system" fn enumerator_device(this: *mut Enumerator, id: *const u16, out: Out) -> HRESULT {
    let host = enumerator_host(this);
    let f: extern "system" fn(*mut Host, *const u16, Out) -> HRESULT = unsafe { Host::method(host, 5) };
    f(host, id, out)
}

extern "system" fn enumerator_default(this: *mut Enumerator, flow: u32, role: u32, out: Out) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    let host = enumerator_host(this);
    let windows: extern "system" fn(*mut Host, u32, u32, Out) -> HRESULT = unsafe { Host::method(host, 4) };
    if flow != RENDER {
        return windows(host, flow, role, out);
    }
    if silenced() {
        let channels = lock(&CHOICE).channels.speakers().map_or(2, |(n, _)| n);
        lock(&WATCH).current = Some(wide_lower(super::silent::ID));
        unsafe { out.write(super::silent::device(channels)) };
        return S_OK;
    }
    let mut device: *mut c_void = std::ptr::null_mut();
    let wanted = lock(&CHOICE).device.clone();
    if let Some(id) = &wanted {
        let id: Vec<u16> = id.iter().copied().chain([0]).collect();
        if enumerator_device(this, id.as_ptr(), &mut device) >= 0 && !device.is_null() {
            if device_state(device.cast()) != ACTIVE {
                Host::release(device.cast());
                device = std::ptr::null_mut();
            }
        } else {
            device = std::ptr::null_mut();
        }
        if device.is_null() {
            static SAID: AtomicU32 = AtomicU32::new(0);
            if SAID.fetch_add(1, Ordering::Relaxed) < 4 {
                tracing::info!("audio output: the player's device is not plugged in or off: Windows' default is used");
            }
        }
    }
    if device.is_null() {
        let hr = windows(host, flow, role, &mut device);
        if hr < 0 || device.is_null() {
            let channels = lock(&CHOICE).channels.speakers().map_or(2, |(n, _)| n);
            lock(&WATCH).current = Some(wide_lower(super::silent::ID));
            unsafe { out.write(super::silent::device(channels)) };
            return S_OK;
        }
    }
    let id = device_id(device.cast());
    lock(&WATCH).current = id;
    super::session::start();
    let proxy = Box::new(Device {
        vtable: &DEVICE_METHODS,
        host: device.cast(),
        refs: AtomicU32::new(1),
    });
    unsafe { out.write(Box::into_raw(proxy).cast()) };
    S_OK
}

extern "system" fn enumerator_register(this: *mut Enumerator, client: *mut Host) -> HRESULT {
    if client.is_null() {
        return E_POINTER;
    }
    Host::add_ref(client);
    let wrapper = Box::into_raw(Box::new(Notify {
        vtable: &NOTIFY_METHODS,
        title: client,
        refs: AtomicU32::new(1),
    }));
    let host = enumerator_host(this);
    let f: extern "system" fn(*mut Host, *mut Notify) -> HRESULT = unsafe { Host::method(host, 6) };
    let hr = f(host, wrapper);
    if hr < 0 {
        notify_release(wrapper);
        return hr;
    }
    lock(&WATCH).clients.push((client as usize, wrapper as usize));
    hr
}

extern "system" fn enumerator_unregister(this: *mut Enumerator, client: *mut Host) -> HRESULT {
    let wrapper = {
        let mut watch = lock(&WATCH);
        let Some(at) = watch.clients.iter().position(|&(c, _)| c == client as usize) else {
            return 0x8007_0490_u32 as i32;
        };
        watch.clients.remove(at).1 as *mut Notify
    };
    let host = enumerator_host(this);
    let f: extern "system" fn(*mut Host, *mut Notify) -> HRESULT = unsafe { Host::method(host, 7) };
    let hr = f(host, wrapper);
    notify_release(wrapper);
    hr
}

#[repr(C)]
pub struct Device {
    vtable: &'static DeviceMethods,
    host: *mut Host,
    refs: AtomicU32,
}

#[repr(C)]
struct DeviceMethods {
    query_interface: extern "system" fn(*mut Device, *const Guid, Out) -> HRESULT,
    add_ref: extern "system" fn(*mut Device) -> u32,
    release: extern "system" fn(*mut Device) -> u32,
    activate: extern "system" fn(*mut Device, *const Guid, u32, *mut c_void, Out) -> HRESULT,
    open_property_store: extern "system" fn(*mut Device, u32, Out) -> HRESULT,
    get_id: extern "system" fn(*mut Device, *mut *mut u16) -> HRESULT,
    get_state: extern "system" fn(*mut Device, *mut u32) -> HRESULT,
}

static DEVICE_METHODS: DeviceMethods = DeviceMethods {
    query_interface: device_query,
    add_ref: device_add_ref,
    release: device_release,
    activate: device_activate,
    open_property_store: device_property_store,
    get_id: device_get_id,
    get_state: device_get_state,
};

fn device_host(this: *mut Device) -> *mut Host {
    unsafe { (*this).host }
}

extern "system" fn device_query(this: *mut Device, iid: *const Guid, out: Out) -> HRESULT {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let iid = unsafe { *iid };
    if iid == IID_UNKNOWN || iid == IID_DEVICE {
        device_add_ref(this);
        unsafe { out.write(this.cast()) };
        return S_OK;
    }
    Host::query(device_host(this), &iid, out)
}

extern "system" fn device_add_ref(this: *mut Device) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

extern "system" fn device_release(this: *mut Device) -> u32 {
    let refs = unsafe { &(*this).refs };
    release_proxy(this, refs, |proxy| {
        Host::release(proxy.host);
    })
}

extern "system" fn device_activate(this: *mut Device, iid: *const Guid, context: u32, params: *mut c_void, out: Out) -> HRESULT {
    let host = device_host(this);
    let f: extern "system" fn(*mut Host, *const Guid, u32, *mut c_void, Out) -> HRESULT =
        unsafe { Host::method(host, 3) };
    let hr = f(host, iid, context, params, out);
    if hr < 0 || iid.is_null() || out.is_null() {
        return hr;
    }
    let (iid, object) = unsafe { (*iid, *out) };
    if object.is_null() {
        return hr;
    }
    if iid == IID_AUDIO_CLIENT
        && let Some(speakers) = reported(host)
    {
        let proxy = Box::new(AudioClient {
            vtable: &AUDIO_CLIENT_METHODS,
            host: object.cast(),
            refs: AtomicU32::new(1),
            speakers,
        });
        unsafe { out.write(Box::into_raw(proxy).cast()) };
    } else if iid == IID_SPATIAL_CLIENT {
        let proxy = Box::new(Spatial {
            vtable: &SPATIAL_METHODS,
            host: object.cast(),
            refs: AtomicU32::new(1),
        });
        unsafe { out.write(Box::into_raw(proxy).cast()) };
    }
    hr
}

extern "system" fn device_property_store(this: *mut Device, access: u32, out: Out) -> HRESULT {
    let host = device_host(this);
    let f: extern "system" fn(*mut Host, u32, Out) -> HRESULT = unsafe { Host::method(host, 4) };
    f(host, access, out)
}

extern "system" fn device_get_id(this: *mut Device, out: *mut *mut u16) -> HRESULT {
    let host = device_host(this);
    let f: extern "system" fn(*mut Host, *mut *mut u16) -> HRESULT = unsafe { Host::method(host, 5) };
    f(host, out)
}

extern "system" fn device_get_state(this: *mut Device, out: *mut u32) -> HRESULT {
    let host = device_host(this);
    let f: extern "system" fn(*mut Host, *mut u32) -> HRESULT = unsafe { Host::method(host, 6) };
    f(host, out)
}

#[repr(C)]
pub struct AudioClient {
    vtable: &'static AudioClientMethods,
    host: *mut Host,
    refs: AtomicU32,
    speakers: (u16, u32),
}

type Wfx = *mut u8;

#[repr(C)]
struct AudioClientMethods {
    query_interface: extern "system" fn(*mut AudioClient, *const Guid, Out) -> HRESULT,
    add_ref: extern "system" fn(*mut AudioClient) -> u32,
    release: extern "system" fn(*mut AudioClient) -> u32,
    initialize: extern "system" fn(*mut AudioClient, u32, u32, i64, i64, *const u8, *const Guid) -> HRESULT,
    buffer_size: extern "system" fn(*mut AudioClient, *mut u32) -> HRESULT,
    stream_latency: extern "system" fn(*mut AudioClient, *mut i64) -> HRESULT,
    current_padding: extern "system" fn(*mut AudioClient, *mut u32) -> HRESULT,
    is_format_supported: extern "system" fn(*mut AudioClient, u32, *const u8, *mut Wfx) -> HRESULT,
    mix_format: extern "system" fn(*mut AudioClient, *mut Wfx) -> HRESULT,
    device_period: extern "system" fn(*mut AudioClient, *mut i64, *mut i64) -> HRESULT,
    start: extern "system" fn(*mut AudioClient) -> HRESULT,
    stop: extern "system" fn(*mut AudioClient) -> HRESULT,
    reset: extern "system" fn(*mut AudioClient) -> HRESULT,
    set_event_handle: extern "system" fn(*mut AudioClient, *mut c_void) -> HRESULT,
    service: extern "system" fn(*mut AudioClient, *const Guid, Out) -> HRESULT,
}

static AUDIO_CLIENT_METHODS: AudioClientMethods = AudioClientMethods {
    query_interface: client_query,
    add_ref: client_add_ref,
    release: client_release,
    initialize: client_initialize,
    buffer_size: client_buffer_size,
    stream_latency: client_stream_latency,
    current_padding: client_current_padding,
    is_format_supported: client_is_format_supported,
    mix_format: client_mix_format,
    device_period: client_device_period,
    start: client_start,
    stop: client_stop,
    reset: client_reset,
    set_event_handle: client_set_event_handle,
    service: client_service,
};

fn client_host(this: *mut AudioClient) -> *mut Host {
    unsafe { (*this).host }
}

extern "system" fn client_query(this: *mut AudioClient, iid: *const Guid, out: Out) -> HRESULT {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let iid = unsafe { *iid };
    if iid == IID_UNKNOWN || iid == IID_AUDIO_CLIENT {
        client_add_ref(this);
        unsafe { out.write(this.cast()) };
        return S_OK;
    }
    Host::query(client_host(this), &iid, out)
}

extern "system" fn client_add_ref(this: *mut AudioClient) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

extern "system" fn client_release(this: *mut AudioClient) -> u32 {
    let refs = unsafe { &(*this).refs };
    release_proxy(this, refs, |proxy| {
        Host::release(proxy.host);
    })
}

extern "system" fn client_mix_format(this: *mut AudioClient, out: *mut Wfx) -> HRESULT {
    let host = client_host(this);
    let f: extern "system" fn(*mut Host, *mut Wfx) -> HRESULT = unsafe { Host::method(host, 8) };
    let hr = f(host, out);
    if hr < 0 || out.is_null() {
        return hr;
    }
    unsafe {
        let wfx = *out;
        let (count, mask) = (*this).speakers;
        if wfx.is_null() {
            return hr;
        }
        let u16_at = |at: usize| wfx.add(at).cast::<u16>().read_unaligned();
        let before = u16_at(2);
        let rate = wfx.add(4).cast::<u32>().read_unaligned();
        let block = count * (u16_at(14) / 8);
        wfx.add(2).cast::<u16>().write_unaligned(count);
        wfx.add(12).cast::<u16>().write_unaligned(block);
        wfx.add(8).cast::<u32>().write_unaligned(rate * u32::from(block));
        if u16_at(0) == 0xFFFE && u16_at(16) >= 22 {
            wfx.add(20).cast::<u32>().write_unaligned(mask);
        }
        static SAID: AtomicU32 = AtomicU32::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 4 {
            tracing::info!(device = before, given = count, "audio output: the mix format's channels as the player chose");
        }
    }
    hr
}

extern "system" fn client_initialize(
    this: *mut AudioClient,
    mode: u32,
    flags: u32,
    duration: i64,
    period: i64,
    format: *const u8,
    session: *const Guid,
) -> HRESULT {
    let host = client_host(this);
    let f: extern "system" fn(*mut Host, u32, u32, i64, i64, *const u8, *const Guid) -> HRESULT =
        unsafe { Host::method(host, 3) };
    f(host, mode, flags, duration, period, format, session)
}

extern "system" fn client_buffer_size(this: *mut AudioClient, out: *mut u32) -> HRESULT {
    let host = client_host(this);
    let f: extern "system" fn(*mut Host, *mut u32) -> HRESULT = unsafe { Host::method(host, 4) };
    f(host, out)
}

extern "system" fn client_stream_latency(this: *mut AudioClient, out: *mut i64) -> HRESULT {
    let host = client_host(this);
    let f: extern "system" fn(*mut Host, *mut i64) -> HRESULT = unsafe { Host::method(host, 5) };
    f(host, out)
}

extern "system" fn client_current_padding(this: *mut AudioClient, out: *mut u32) -> HRESULT {
    let host = client_host(this);
    let f: extern "system" fn(*mut Host, *mut u32) -> HRESULT = unsafe { Host::method(host, 6) };
    f(host, out)
}

extern "system" fn client_is_format_supported(this: *mut AudioClient, mode: u32, format: *const u8, closest: *mut Wfx) -> HRESULT {
    let host = client_host(this);
    let f: extern "system" fn(*mut Host, u32, *const u8, *mut Wfx) -> HRESULT = unsafe { Host::method(host, 7) };
    f(host, mode, format, closest)
}

extern "system" fn client_device_period(this: *mut AudioClient, default: *mut i64, minimum: *mut i64) -> HRESULT {
    let host = client_host(this);
    let f: extern "system" fn(*mut Host, *mut i64, *mut i64) -> HRESULT = unsafe { Host::method(host, 9) };
    f(host, default, minimum)
}

extern "system" fn client_start(this: *mut AudioClient) -> HRESULT {
    let host = client_host(this);
    let f: extern "system" fn(*mut Host) -> HRESULT = unsafe { Host::method(host, 10) };
    f(host)
}

extern "system" fn client_stop(this: *mut AudioClient) -> HRESULT {
    let host = client_host(this);
    let f: extern "system" fn(*mut Host) -> HRESULT = unsafe { Host::method(host, 11) };
    f(host)
}

extern "system" fn client_reset(this: *mut AudioClient) -> HRESULT {
    let host = client_host(this);
    let f: extern "system" fn(*mut Host) -> HRESULT = unsafe { Host::method(host, 12) };
    f(host)
}

extern "system" fn client_set_event_handle(this: *mut AudioClient, event: *mut c_void) -> HRESULT {
    let host = client_host(this);
    let f: extern "system" fn(*mut Host, *mut c_void) -> HRESULT = unsafe { Host::method(host, 13) };
    f(host, event)
}

extern "system" fn client_service(this: *mut AudioClient, iid: *const Guid, out: Out) -> HRESULT {
    let host = client_host(this);
    let f: extern "system" fn(*mut Host, *const Guid, Out) -> HRESULT = unsafe { Host::method(host, 14) };
    f(host, iid, out)
}

#[repr(C)]
pub struct Spatial {
    vtable: &'static SpatialMethods,
    host: *mut Host,
    refs: AtomicU32,
}

#[repr(C)]
struct SpatialMethods {
    query_interface: extern "system" fn(*mut Spatial, *const Guid, Out) -> HRESULT,
    add_ref: extern "system" fn(*mut Spatial) -> u32,
    release: extern "system" fn(*mut Spatial) -> u32,
    static_position: extern "system" fn(*mut Spatial, u32, *mut f32, *mut f32, *mut f32) -> HRESULT,
    native_mask: extern "system" fn(*mut Spatial, *mut u32) -> HRESULT,
    max_dynamic: extern "system" fn(*mut Spatial, *mut u32) -> HRESULT,
    formats: extern "system" fn(*mut Spatial, Out) -> HRESULT,
    max_frames: extern "system" fn(*mut Spatial, *const u8, *mut u32) -> HRESULT,
    format_supported: extern "system" fn(*mut Spatial, *const u8) -> HRESULT,
    available: extern "system" fn(*mut Spatial, *const Guid, *const c_void) -> HRESULT,
    activate: extern "system" fn(*mut Spatial, *const u8, *const Guid, Out) -> HRESULT,
}

static SPATIAL_METHODS: SpatialMethods = SpatialMethods {
    query_interface: spatial_query,
    add_ref: spatial_add_ref,
    release: spatial_release,
    static_position: spatial_static_position,
    native_mask: spatial_native_mask,
    max_dynamic: spatial_max_dynamic,
    formats: spatial_formats,
    max_frames: spatial_max_frames,
    format_supported: spatial_format_supported,
    available: spatial_available,
    activate: spatial_activate,
};

fn spatial_host(this: *mut Spatial) -> *mut Host {
    unsafe { (*this).host }
}

extern "system" fn spatial_query(this: *mut Spatial, iid: *const Guid, out: Out) -> HRESULT {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let iid = unsafe { *iid };
    if iid == IID_UNKNOWN || iid == IID_SPATIAL_CLIENT {
        spatial_add_ref(this);
        unsafe { out.write(this.cast()) };
        return S_OK;
    }
    Host::query(spatial_host(this), &iid, out)
}

extern "system" fn spatial_add_ref(this: *mut Spatial) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

extern "system" fn spatial_release(this: *mut Spatial) -> u32 {
    let refs = unsafe { &(*this).refs };
    release_proxy(this, refs, |proxy| {
        Host::release(proxy.host);
    })
}

extern "system" fn spatial_static_position(this: *mut Spatial, kind: u32, x: *mut f32, y: *mut f32, z: *mut f32) -> HRESULT {
    let host = spatial_host(this);
    let f: extern "system" fn(*mut Host, u32, *mut f32, *mut f32, *mut f32) -> HRESULT = unsafe { Host::method(host, 3) };
    f(host, kind, x, y, z)
}

extern "system" fn spatial_native_mask(this: *mut Spatial, out: *mut u32) -> HRESULT {
    let host = spatial_host(this);
    let f: extern "system" fn(*mut Host, *mut u32) -> HRESULT = unsafe { Host::method(host, 4) };
    f(host, out)
}

extern "system" fn spatial_max_dynamic(this: *mut Spatial, out: *mut u32) -> HRESULT {
    let host = spatial_host(this);
    let f: extern "system" fn(*mut Host, *mut u32) -> HRESULT = unsafe { Host::method(host, 5) };
    f(host, out)
}

extern "system" fn spatial_formats(this: *mut Spatial, out: Out) -> HRESULT {
    let host = spatial_host(this);
    let f: extern "system" fn(*mut Host, Out) -> HRESULT = unsafe { Host::method(host, 6) };
    f(host, out)
}

extern "system" fn spatial_max_frames(this: *mut Spatial, format: *const u8, out: *mut u32) -> HRESULT {
    let host = spatial_host(this);
    let f: extern "system" fn(*mut Host, *const u8, *mut u32) -> HRESULT = unsafe { Host::method(host, 7) };
    f(host, format, out)
}

extern "system" fn spatial_format_supported(this: *mut Spatial, format: *const u8) -> HRESULT {
    let host = spatial_host(this);
    let f: extern "system" fn(*mut Host, *const u8) -> HRESULT = unsafe { Host::method(host, 8) };
    f(host, format)
}

extern "system" fn spatial_available(this: *mut Spatial, iid: *const Guid, params: *const c_void) -> HRESULT {
    let host = spatial_host(this);
    let f: extern "system" fn(*mut Host, *const Guid, *const c_void) -> HRESULT = unsafe { Host::method(host, 9) };
    f(host, iid, params)
}

extern "system" fn spatial_activate(this: *mut Spatial, params: *const u8, iid: *const Guid, out: Out) -> HRESULT {
    let host = spatial_host(this);
    let f: extern "system" fn(*mut Host, *const u8, *const Guid, Out) -> HRESULT = unsafe { Host::method(host, 10) };
    let hr = f(host, params, iid, out);
    let (mut mask, mut dynamic, mut rate, mut float) = (0u32, 0u32, 0u32, false);
    if !params.is_null() {
        unsafe {
            let size = params.add(8).cast::<u32>().read_unaligned();
            let blob = params.add(16).cast::<*const u8>().read_unaligned();
            if !blob.is_null() && size >= 20 {
                mask = blob.add(8).cast::<u32>().read_unaligned();
                dynamic = blob.add(16).cast::<u32>().read_unaligned();
                let format = blob.cast::<*const u8>().read_unaligned();
                if !format.is_null() {
                    rate = format.add(4).cast::<u32>().read_unaligned();
                    let tag = format.cast::<u16>().read_unaligned();
                    let bits = format.add(14).cast::<u16>().read_unaligned();
                    float = bits == 32 && (tag == 3 || tag == 0xFFFE);
                }
            }
        }
    }
    if hr >= 0 && !iid.is_null() && !out.is_null() && !unsafe { *out }.is_null() {
        let (asked, object) = unsafe { (*iid, *out) };
        if asked == IID_RENDER_STREAM {
            let proxy = Box::new(Stream {
                vtable: &STREAM_METHODS,
                host: object.cast(),
                refs: AtomicU32::new(1),
                rate: if rate == 0 { 48_000 } else { rate },
                clock: realtime::FillClock::new(),
                watched: float && watch_on(),
                statics: mask.count_ones(),
                filled: Mutex::new(Vec::new()),
                mix: Mutex::new(output_watch::MixWatch::default()),
            });
            unsafe { out.write(Box::into_raw(proxy).cast()) };
        } else {
            static OTHER_SAID: OnceLock<()> = OnceLock::new();
            OTHER_SAID.get_or_init(|| {
                tracing::info!(iid = ?asked, "audio output: the title's stream is of another kind; its fills are not timed")
            });
        }
    }
    static SAID: AtomicU32 = AtomicU32::new(0);
    if SAID.fetch_add(1, Ordering::Relaxed) < 16 {
        tracing::info!(
            static_objects = mask.count_ones(),
            mask = format_args!("{mask:#x}"),
            dynamic,
            hr = format_args!("{:#010x}", hr as u32),
            "audio output: the title's spatial stream"
        );
    }
    hr
}

static FILLS: realtime::FillGaps = realtime::FillGaps::new();

pub fn take_fills() -> realtime::FillStats {
    FILLS.take()
}

fn fill_time() -> u64 {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed().as_nanos() as u64 + 1
}

#[repr(C)]
pub struct Stream {
    vtable: &'static StreamMethods,
    host: *mut Host,
    refs: AtomicU32,
    rate: u32,
    clock: realtime::FillClock,
    watched: bool,
    statics: u32,
    filled: Mutex<Vec<*mut Object>>,
    mix: Mutex<output_watch::MixWatch>,
}

#[repr(C)]
struct StreamMethods {
    query_interface: extern "system" fn(*mut Stream, *const Guid, Out) -> HRESULT,
    add_ref: extern "system" fn(*mut Stream) -> u32,
    release: extern "system" fn(*mut Stream) -> u32,
    dynamic_count: extern "system" fn(*mut Stream, *mut u32) -> HRESULT,
    service: extern "system" fn(*mut Stream, *const Guid, Out) -> HRESULT,
    start: extern "system" fn(*mut Stream) -> HRESULT,
    stop: extern "system" fn(*mut Stream) -> HRESULT,
    reset: extern "system" fn(*mut Stream) -> HRESULT,
    begin: extern "system" fn(*mut Stream, *mut u32, *mut u32) -> HRESULT,
    end: extern "system" fn(*mut Stream) -> HRESULT,
    activate_object: extern "system" fn(*mut Stream, u32, Out) -> HRESULT,
}

static STREAM_METHODS: StreamMethods = StreamMethods {
    query_interface: stream_query,
    add_ref: stream_add_ref,
    release: stream_release,
    dynamic_count: stream_dynamic_count,
    service: stream_service,
    start: stream_start,
    stop: stream_stop,
    reset: stream_reset,
    begin: stream_begin,
    end: stream_end,
    activate_object: stream_activate_object,
};

fn stream_host(this: *mut Stream) -> *mut Host {
    unsafe { (*this).host }
}

fn stream_clock<'a>(this: *mut Stream) -> &'a realtime::FillClock {
    unsafe { &(*this).clock }
}

extern "system" fn stream_query(this: *mut Stream, iid: *const Guid, out: Out) -> HRESULT {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let iid = unsafe { *iid };
    if iid == IID_UNKNOWN || iid == IID_RENDER_STREAM || iid == IID_RENDER_STREAM_BASE {
        stream_add_ref(this);
        unsafe { out.write(this.cast()) };
        return S_OK;
    }
    Host::query(stream_host(this), &iid, out)
}

extern "system" fn stream_add_ref(this: *mut Stream) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

extern "system" fn stream_release(this: *mut Stream) -> u32 {
    let refs = unsafe { &(*this).refs };
    release_proxy(this, refs, |proxy| {
        realtime_host::leave_output_thread();
        Host::release(proxy.host);
    })
}

extern "system" fn stream_dynamic_count(this: *mut Stream, out: *mut u32) -> HRESULT {
    let host = stream_host(this);
    let f: extern "system" fn(*mut Host, *mut u32) -> HRESULT = unsafe { Host::method(host, 3) };
    f(host, out)
}

extern "system" fn stream_service(this: *mut Stream, iid: *const Guid, out: Out) -> HRESULT {
    let host = stream_host(this);
    let f: extern "system" fn(*mut Host, *const Guid, Out) -> HRESULT = unsafe { Host::method(host, 4) };
    f(host, iid, out)
}

extern "system" fn stream_start(this: *mut Stream) -> HRESULT {
    let host = stream_host(this);
    let f: extern "system" fn(*mut Host) -> HRESULT = unsafe { Host::method(host, 5) };
    stream_clock(this).forget();
    f(host)
}

extern "system" fn stream_stop(this: *mut Stream) -> HRESULT {
    let host = stream_host(this);
    let f: extern "system" fn(*mut Host) -> HRESULT = unsafe { Host::method(host, 6) };
    let hr = f(host);
    stream_clock(this).forget();
    forget_filled(this);
    realtime_host::leave_output_thread();
    hr
}

extern "system" fn stream_reset(this: *mut Stream) -> HRESULT {
    let host = stream_host(this);
    let f: extern "system" fn(*mut Host) -> HRESULT = unsafe { Host::method(host, 7) };
    stream_clock(this).forget();
    forget_filled(this);
    f(host)
}

extern "system" fn stream_begin(this: *mut Stream, dynamic: *mut u32, frames: *mut u32) -> HRESULT {
    let now = fill_time();
    realtime_host::join_output_thread();
    let host = stream_host(this);
    let f: extern "system" fn(*mut Host, *mut u32, *mut u32) -> HRESULT = unsafe { Host::method(host, 8) };
    let hr = f(host, dynamic, frames);
    if hr >= 0 && !frames.is_null() {
        let (per_buffer, rate) = unsafe { (*frames, (*this).rate) };
        let period = u64::from(per_buffer) * 1_000_000_000 / u64::from(rate.max(1));
        FILLS.fill(stream_clock(this).tick(now), period);
    }
    hr
}

extern "system" fn stream_end(this: *mut Stream) -> HRESULT {
    watch_fill(this);
    let host = stream_host(this);
    let f: extern "system" fn(*mut Host) -> HRESULT = unsafe { Host::method(host, 9) };
    f(host)
}

extern "system" fn stream_activate_object(this: *mut Stream, kind: u32, out: Out) -> HRESULT {
    let host = stream_host(this);
    let f: extern "system" fn(*mut Host, u32, Out) -> HRESULT = unsafe { Host::method(host, 10) };
    let hr = f(host, kind, out);
    if hr >= 0 && unsafe { (*this).watched } && !out.is_null() && !unsafe { *out }.is_null() {
        stream_add_ref(this);
        let proxy = Box::new(Object {
            vtable: &OBJECT_METHODS,
            host: unsafe { *out }.cast(),
            refs: AtomicU32::new(1),
            kind,
            stream: this,
            buffer: std::sync::atomic::AtomicPtr::new(std::ptr::null_mut()),
            bytes: AtomicU32::new(0),
            watch: Mutex::new(output_watch::Watch::default()),
        });
        unsafe { out.write(Box::into_raw(proxy).cast()) };
    }
    hr
}

static SEEN: output_watch::Counts = output_watch::Counts::new();

pub fn take_seen() -> output_watch::Taken {
    SEEN.take()
}

fn watch_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_AUDIO_WATCH").map_or(true, |v| v.trim() != "0"))
}

fn watch_fill(this: *mut Stream) {
    let stream = unsafe { &*this };
    if !stream.watched {
        return;
    }
    let objects = std::mem::take(&mut *lock(&stream.filled));
    if objects.is_empty() {
        return;
    }
    let mut front: [Option<&[f32]>; 2] = [None, None];
    let (mut all_silent, mut any_sounds, mut looked) = (true, false, 0u32);
    for &object in &objects {
        let o = unsafe { &*object };
        let (buffer, bytes) = (o.buffer.load(Ordering::Relaxed), o.bytes.load(Ordering::Relaxed));
        if buffer.is_null() || bytes < 4 {
            continue;
        }
        let samples = unsafe { std::slice::from_raw_parts(buffer.cast::<f32>(), bytes as usize / 4) };
        let seen = lock(&o.watch).period(samples);
        looked += 1;
        all_silent &= seen.silent;
        any_sounds |= seen.sounds;
        SEEN.add(seen);
        match o.kind {
            FRONT_LEFT => front[0] = Some(samples),
            FRONT_RIGHT => front[1] = Some(samples),
            _ => {}
        }
    }
    if looked > 0 {
        let probe = output_watch::Probe {
            now: realtime::now_ns(),
            frames: kelvaroq_gpu::submission::frame::current(),
            mixer_consumed: realtime_host::last_mixer_consume(),
            rings_left_empty: super::audio::rings_left_empty(),
        };
        if let Some(facts) = lock(&stream.mix).fill(all_silent, any_sounds, probe) {
            SEEN.add_mix_gap(facts);
        }
    }
    Recorder::period(stream.statics, front);
    for object in objects {
        unsafe { (*object).buffer.store(std::ptr::null_mut(), Ordering::Relaxed) };
        object_release(object);
    }
}

fn forget_filled(this: *mut Stream) {
    let objects = std::mem::take(&mut *lock(unsafe { &(*this).filled }));
    for object in objects {
        object_release(object);
    }
}

const FRONT_LEFT: u32 = 0x2;
const FRONT_RIGHT: u32 = 0x4;

struct Recorder {
    file: std::io::BufWriter<std::fs::File>,
    frames: u64,
    most: u64,
    rate: u32,
    since_header: u64,
}

impl Recorder {
    fn slot() -> Option<&'static Mutex<Option<Recorder>>> {
        static REC: OnceLock<Option<Mutex<Option<Recorder>>>> = OnceLock::new();
        REC.get_or_init(|| {
            let path = std::env::var_os("KELVAROQ_AUDIO_RECORD")?;
            let seconds = std::env::var("KELVAROQ_AUDIO_RECORD_S").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(120);
            let mut file = match std::fs::File::create(&path) {
                Ok(f) => std::io::BufWriter::with_capacity(1 << 16, f),
                Err(e) => {
                    tracing::warn!(path = ?path, error = %e, "audio output: the recording could not be made (KELVAROQ_AUDIO_RECORD)");
                    return None;
                }
            };
            let rate = 48_000;
            if std::io::Write::write_all(&mut file, &wav_header(rate, 0)).is_err() {
                return None;
            }
            tracing::info!(path = ?path, seconds, "audio output: the title's front left and right recorded (KELVAROQ_AUDIO_RECORD)");
            Some(Mutex::new(Some(Recorder { file, frames: 0, most: seconds * u64::from(rate), rate, since_header: 0 })))
        })
        .as_ref()
    }

    fn period(statics: u32, front: [Option<&[f32]>; 2]) {
        static WIDEST: AtomicU32 = AtomicU32::new(0);
        let Some(slot) = Self::slot() else { return };
        if statics < WIDEST.fetch_max(statics, Ordering::Relaxed) {
            return;
        }
        let n = front.iter().flatten().map(|s| s.len()).max().unwrap_or(0);
        if n == 0 {
            return;
        }
        let mut guard = lock(slot);
        let Some(r) = guard.as_mut() else { return };
        let mut bytes = Vec::with_capacity(n * 8);
        for i in 0..n {
            for side in front {
                let v = side.and_then(|s| s.get(i)).copied().unwrap_or(0.0);
                bytes.extend_from_slice(&v.to_le_bytes());
            }
        }
        use std::io::{Seek, SeekFrom, Write};
        let mut ok = r.file.write_all(&bytes).is_ok();
        r.frames += n as u64;
        r.since_header += n as u64;
        let done = r.frames >= r.most;
        if ok && (done || r.since_header >= u64::from(r.rate)) {
            r.since_header = 0;
            let header = wav_header(r.rate, r.frames);
            ok = r.file.flush().is_ok()
                && r.file.get_mut().seek(SeekFrom::Start(0)).is_ok()
                && r.file.get_mut().write_all(&header).is_ok()
                && r.file.get_mut().seek(SeekFrom::End(0)).is_ok();
        }
        if done || !ok {
            tracing::info!(frames = r.frames, ok, "audio output: the recording ends (KELVAROQ_AUDIO_RECORD)");
            *guard = None;
        }
    }
}

fn wav_header(rate: u32, frames: u64) -> [u8; 44] {
    let data = u32::try_from(frames * 8).unwrap_or(u32::MAX - 36);
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36 + data).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&3u16.to_le_bytes());
    h[22..24].copy_from_slice(&2u16.to_le_bytes());
    h[24..28].copy_from_slice(&rate.to_le_bytes());
    h[28..32].copy_from_slice(&(rate * 8).to_le_bytes());
    h[32..34].copy_from_slice(&8u16.to_le_bytes());
    h[34..36].copy_from_slice(&32u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data.to_le_bytes());
    h
}

#[repr(C)]
pub struct Object {
    vtable: &'static ObjectMethods,
    host: *mut Host,
    refs: AtomicU32,
    kind: u32,
    stream: *mut Stream,
    buffer: std::sync::atomic::AtomicPtr<u8>,
    bytes: AtomicU32,
    watch: Mutex<output_watch::Watch>,
}

#[repr(C)]
struct ObjectMethods {
    query_interface: extern "system" fn(*mut Object, *const Guid, Out) -> HRESULT,
    add_ref: extern "system" fn(*mut Object) -> u32,
    release: extern "system" fn(*mut Object) -> u32,
    get_buffer: extern "system" fn(*mut Object, *mut *mut u8, *mut u32) -> HRESULT,
    end_of_stream: extern "system" fn(*mut Object, u32) -> HRESULT,
    is_active: extern "system" fn(*mut Object, *mut i32) -> HRESULT,
    kind: extern "system" fn(*mut Object, *mut u32) -> HRESULT,
    position: extern "system" fn(*mut Object, f32, f32, f32) -> HRESULT,
    volume: extern "system" fn(*mut Object, f32) -> HRESULT,
}

static OBJECT_METHODS: ObjectMethods = ObjectMethods {
    query_interface: object_query,
    add_ref: object_add_ref,
    release: object_release,
    get_buffer: object_get_buffer,
    end_of_stream: object_end_of_stream,
    is_active: object_is_active,
    kind: object_kind,
    position: object_position,
    volume: object_volume,
};

fn object_host(this: *mut Object) -> *mut Host {
    unsafe { (*this).host }
}

extern "system" fn object_query(this: *mut Object, iid: *const Guid, out: Out) -> HRESULT {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let iid = unsafe { *iid };
    if iid == IID_UNKNOWN || iid == IID_OBJECT || iid == IID_OBJECT_BASE {
        object_add_ref(this);
        unsafe { out.write(this.cast()) };
        return S_OK;
    }
    Host::query(object_host(this), &iid, out)
}

extern "system" fn object_add_ref(this: *mut Object) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

extern "system" fn object_release(this: *mut Object) -> u32 {
    let refs = unsafe { &(*this).refs };
    release_proxy(this, refs, |proxy| {
        Host::release(proxy.host);
        stream_release(proxy.stream);
    })
}

extern "system" fn object_get_buffer(this: *mut Object, buffer: *mut *mut u8, bytes: *mut u32) -> HRESULT {
    let host = object_host(this);
    let f: extern "system" fn(*mut Host, *mut *mut u8, *mut u32) -> HRESULT = unsafe { Host::method(host, 3) };
    let hr = f(host, buffer, bytes);
    if hr >= 0 && !buffer.is_null() && !bytes.is_null() {
        let (o, b, n) = unsafe { (&*this, *buffer, *bytes) };
        o.buffer.store(b, Ordering::Relaxed);
        o.bytes.store(n, Ordering::Relaxed);
        let stream = unsafe { &*o.stream };
        let mut filled = lock(&stream.filled);
        if !filled.contains(&this) {
            object_add_ref(this);
            filled.push(this);
        }
    }
    hr
}

extern "system" fn object_end_of_stream(this: *mut Object, frames: u32) -> HRESULT {
    let host = object_host(this);
    let f: extern "system" fn(*mut Host, u32) -> HRESULT = unsafe { Host::method(host, 4) };
    f(host, frames)
}

extern "system" fn object_is_active(this: *mut Object, out: *mut i32) -> HRESULT {
    let host = object_host(this);
    let f: extern "system" fn(*mut Host, *mut i32) -> HRESULT = unsafe { Host::method(host, 5) };
    f(host, out)
}

extern "system" fn object_kind(this: *mut Object, out: *mut u32) -> HRESULT {
    let host = object_host(this);
    let f: extern "system" fn(*mut Host, *mut u32) -> HRESULT = unsafe { Host::method(host, 6) };
    f(host, out)
}

extern "system" fn object_position(this: *mut Object, x: f32, y: f32, z: f32) -> HRESULT {
    let host = object_host(this);
    let f: extern "system" fn(*mut Host, f32, f32, f32) -> HRESULT = unsafe { Host::method(host, 7) };
    f(host, x, y, z)
}

extern "system" fn object_volume(this: *mut Object, volume: f32) -> HRESULT {
    let host = object_host(this);
    let f: extern "system" fn(*mut Host, f32) -> HRESULT = unsafe { Host::method(host, 8) };
    f(host, volume)
}

#[repr(C)]
pub struct Notify {
    vtable: &'static NotifyMethods,
    title: *mut Host,
    refs: AtomicU32,
}

#[repr(C)]
struct NotifyMethods {
    query_interface: extern "system" fn(*mut Notify, *const Guid, Out) -> HRESULT,
    add_ref: extern "system" fn(*mut Notify) -> u32,
    release: extern "system" fn(*mut Notify) -> u32,
    state_changed: extern "system" fn(*mut Notify, *const u16, u32) -> HRESULT,
    added: extern "system" fn(*mut Notify, *const u16) -> HRESULT,
    removed: extern "system" fn(*mut Notify, *const u16) -> HRESULT,
    default_changed: extern "system" fn(*mut Notify, u32, u32, *const u16) -> HRESULT,
    property_changed: extern "system" fn(*mut Notify, *const u16, *const c_void) -> HRESULT,
}

static NOTIFY_METHODS: NotifyMethods = NotifyMethods {
    query_interface: notify_query,
    add_ref: notify_add_ref,
    release: notify_release,
    state_changed: notify_state,
    added: notify_added,
    removed: notify_removed,
    default_changed: notify_default,
    property_changed: notify_property,
};

fn notify_title(this: *mut Notify) -> *mut Host {
    unsafe { (*this).title }
}

extern "system" fn notify_query(this: *mut Notify, iid: *const Guid, out: Out) -> HRESULT {
    if iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    let iid = unsafe { *iid };
    let found = iid == IID_UNKNOWN || iid == IID_NOTIFICATION;
    unsafe { out.write(if found { this.cast() } else { std::ptr::null_mut() }) };
    if !found {
        return E_NOINTERFACE;
    }
    notify_add_ref(this);
    S_OK
}

extern "system" fn notify_add_ref(this: *mut Notify) -> u32 {
    unsafe { (*this).refs.fetch_add(1, Ordering::Relaxed) + 1 }
}

extern "system" fn notify_release(this: *mut Notify) -> u32 {
    let refs = unsafe { &(*this).refs };
    release_proxy(this, refs, |wrapper| {
        Host::release(wrapper.title);
    })
}

unsafe fn title_slot<F: Copy>(this: *mut Notify, n: usize) -> F {
    unsafe { Host::method(notify_title(this), n) }
}

extern "system" fn notify_state(this: *mut Notify, id: *const u16, state: u32) -> HRESULT {
    let id = id_of(id);
    let current = lock(&WATCH).current.clone();
    let wanted = lock(&CHOICE).device.clone();
    if id.is_some() && id == current {
        lock(&WATCH).restarts += 1;
        let f: extern "system" fn(*mut Host, *const u16, u32) -> HRESULT = unsafe { title_slot(this, 3) };
        let wide: Vec<u16> = id.unwrap_or_default().into_iter().chain([0]).collect();
        return f(notify_title(this), wide.as_ptr(), state);
    }
    if state == ACTIVE && id.is_some() && id == wanted && current != wanted {
        tracing::info!("audio output: the player's device is back");
        restart("the player's device is back");
    } else if state == ACTIVE && !silenced() && current.as_deref() == Some(&wide_lower(super::silent::ID)[..]) {
        tracing::info!("audio output: a playback device is there again");
        restart("a playback device is there again");
    }
    S_OK
}

extern "system" fn notify_added(this: *mut Notify, id: *const u16) -> HRESULT {
    let f: extern "system" fn(*mut Host, *const u16) -> HRESULT = unsafe { title_slot(this, 4) };
    f(notify_title(this), id)
}

extern "system" fn notify_removed(this: *mut Notify, id: *const u16) -> HRESULT {
    let f: extern "system" fn(*mut Host, *const u16) -> HRESULT = unsafe { title_slot(this, 5) };
    f(notify_title(this), id)
}

extern "system" fn notify_default(this: *mut Notify, flow: u32, role: u32, id: *const u16) -> HRESULT {
    if flow != RENDER || role != CONSOLE {
        return S_OK;
    }
    let wanted = lock(&CHOICE).device.clone();
    let current = lock(&WATCH).current.clone();
    if wanted.is_some() && wanted == current {
        return S_OK;
    }
    lock(&WATCH).restarts += 1;
    let f: extern "system" fn(*mut Host, u32, u32, *const u16) -> HRESULT = unsafe { title_slot(this, 6) };
    f(notify_title(this), flow, role, id)
}

extern "system" fn notify_property(this: *mut Notify, id: *const u16, key: *const c_void) -> HRESULT {
    let f: extern "system" fn(*mut Host, *const u16, *const c_void) -> HRESULT = unsafe { title_slot(this, 7) };
    f(notify_title(this), id, key)
}

pub extern "system" fn CoCreateInstance(
    clsid: *const Guid,
    outer: *mut c_void,
    context: u32,
    iid: *const Guid,
    out: Out,
) -> HRESULT {
    static HOST: OnceLock<Option<usize>> = OnceLock::new();
    let Some(create) = *HOST.get_or_init(|| {
        crate::host::function("combase.dll", "CoCreateInstance")
            .or_else(|| crate::host::function("ole32.dll", "CoCreateInstance"))
    }) else {
        return 0x8004_0154_u32 as i32;
    };
    let create: extern "system" fn(*const Guid, *mut c_void, u32, *const Guid, Out) -> HRESULT =
        unsafe { std::mem::transmute(create) };
    let hr = create(clsid, outer, context, iid, out);
    if hr < 0 || clsid.is_null() || unsafe { *clsid } != CLSID_ENUMERATOR || out.is_null() || !outer.is_null() {
        return hr;
    }
    let object = unsafe { *out };
    if object.is_null() {
        return hr;
    }
    let mut enumerator: *mut c_void = std::ptr::null_mut();
    let asked = Host::query(object.cast(), &IID_ENUMERATOR, &mut enumerator);
    Host::release(object.cast());
    if asked < 0 || enumerator.is_null() {
        unsafe { out.write(std::ptr::null_mut()) };
        return if asked < 0 { asked } else { E_NOINTERFACE };
    }
    static SAID: OnceLock<()> = OnceLock::new();
    SAID.get_or_init(|| tracing::info!("audio output: the title's device enumerator is our proxy (KELVAROQ_AUDIO_PROXY)"));
    let proxy = Box::new(Enumerator {
        vtable: &ENUMERATOR_METHODS,
        host: enumerator.cast(),
        refs: AtomicU32::new(1),
    });
    unsafe { out.write(Box::into_raw(proxy).cast()) };
    hr
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "audio endpoint",
        dlls: &["api-ms-win-core-com-*", "ole32.dll", "combase.dll"],
        exports: if on() {
            vec![hle_export!(CoCreateInstance)]
        } else {
            Vec::new()
        },
    }
}
