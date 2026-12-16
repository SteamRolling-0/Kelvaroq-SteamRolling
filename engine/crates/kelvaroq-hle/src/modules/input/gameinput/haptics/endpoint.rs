// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::sync::{Mutex, MutexGuard, Once, PoisonError};
use std::time::Duration;

use crate::modules::media::audio_endpoint::{CLSID_ENUMERATOR, Guid, Host, IID_ENUMERATOR, guid};
use crate::modules::media::session;
use crate::modules::system::xgameruntime::HRESULT;

const IID_ENDPOINT_VOLUME: Guid = guid(
    0x5CDF_2C82,
    0x841E,
    0x4546,
    [0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A],
);
const ALL: u32 = 0x17;
const EVERY: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heard {
    Pending,
    Audible,
    Silent,
    Unreadable,
}

static STATE: Mutex<(Option<String>, Heard)> = Mutex::new((None, Heard::Pending));

fn state() -> MutexGuard<'static, (Option<String>, Heard)> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn watch(name: Option<&str>) {
    {
        let mut state = state();
        if state.0.as_deref() == name {
            return;
        }
        *state = (name.map(str::to_owned), Heard::Pending);
    }
    if name.is_some() {
        static STARTED: Once = Once::new();
        STARTED.call_once(|| {
            if let Err(error) = std::thread::Builder::new().name("kelvaroq-pad-volume".into()).spawn(run) {
                tracing::warn!(%error, "DualSense vibration: Windows' volume of the pad is not read");
                state().1 = Heard::Unreadable;
            }
        });
    }
}

pub(super) fn audible() -> Option<bool> {
    match state().1 {
        Heard::Pending => None,
        Heard::Audible | Heard::Unreadable => Some(true),
        Heard::Silent => Some(false),
    }
}

fn combase<F: Copy>(name: &str) -> Option<F> {
    let address = crate::host::function("combase.dll", name)?;
    Some(unsafe { std::mem::transmute_copy(&address) })
}

fn run() {
    type Init = extern "system" fn(*const c_void, u32) -> HRESULT;
    type Create =
        extern "system" fn(*const Guid, *mut c_void, u32, *const Guid, *mut *mut c_void) -> HRESULT;
    let (Some(init), Some(create)) = (
        combase::<Init>("CoInitializeEx"),
        combase::<Create>("CoCreateInstance"),
    ) else {
        state().1 = Heard::Unreadable;
        return;
    };
    init(std::ptr::null(), 0);
    let mut enumerator: *mut c_void = std::ptr::null_mut();
    if create(
        &CLSID_ENUMERATOR,
        std::ptr::null_mut(),
        ALL,
        &IID_ENUMERATOR,
        &mut enumerator,
    ) < 0
        || enumerator.is_null()
    {
        state().1 = Heard::Unreadable;
        return;
    }
    let enumerator: *mut Host = enumerator.cast();
    let mut said: Option<(String, Heard)> = None;
    loop {
        let watched = state().0.clone();
        if let Some(name) = watched {
            let heard = read(enumerator, &name);
            let mut state = state();
            if state.0.as_deref() == Some(name.as_str()) {
                state.1 = heard;
            }
            drop(state);
            if said.as_ref() != Some(&(name.clone(), heard)) {
                if heard == Heard::Silent {
                    tracing::info!(device = %name, "DualSense vibration: Windows mutes the pad's audio, which its actuators play");
                }
                said = Some((name, heard));
            }
        }
        std::thread::sleep(EVERY);
    }
}

fn read(enumerator: *mut Host, name: &str) -> Heard {
    let ids: Vec<String> = session::outputs()
        .into_iter()
        .filter(|(_, n)| n == name)
        .map(|(id, _)| id)
        .collect();
    let [id] = ids.as_slice() else {
        return Heard::Unreadable;
    };
    let id: Vec<u16> = id.encode_utf16().chain([0]).collect();
    let mut device: *mut c_void = std::ptr::null_mut();
    let get: extern "system" fn(*mut Host, *const u16, *mut *mut c_void) -> HRESULT =
        unsafe { Host::method(enumerator, 5) };
    if get(enumerator, id.as_ptr(), &mut device) < 0 || device.is_null() {
        return Heard::Unreadable;
    }
    let device: *mut Host = device.cast();
    let mut volume: *mut c_void = std::ptr::null_mut();
    let activate: extern "system" fn(
        *mut Host,
        *const Guid,
        u32,
        *mut c_void,
        *mut *mut c_void,
    ) -> HRESULT = unsafe { Host::method(device, 3) };
    let hr = activate(
        device,
        &IID_ENDPOINT_VOLUME,
        ALL,
        std::ptr::null_mut(),
        &mut volume,
    );
    Host::release(device);
    if hr < 0 || volume.is_null() {
        return Heard::Unreadable;
    }
    let volume: *mut Host = volume.cast();
    let (master_of, channel_of, mute_of) = unsafe {
        (
            Host::method::<extern "system" fn(*mut Host, *mut f32) -> HRESULT>(volume, 9),
            Host::method::<extern "system" fn(*mut Host, u32, *mut f32) -> HRESULT>(volume, 13),
            Host::method::<extern "system" fn(*mut Host, *mut i32) -> HRESULT>(volume, 15),
        )
    };
    let (mut master, mut muted, mut actuators) = (0.0f32, 0i32, [0.0f32; 2]);
    let read = master_of(volume, &mut master) >= 0
        && mute_of(volume, &mut muted) >= 0
        && channel_of(volume, 2, &mut actuators[0]) >= 0
        && channel_of(volume, 3, &mut actuators[1]) >= 0;
    Host::release(volume);
    if !read {
        Heard::Unreadable
    } else if super::heard(muted != 0, master, actuators) {
        Heard::Audible
    } else {
        Heard::Silent
    }
}
