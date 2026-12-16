// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

mod assoc;

use std::ffi::{c_char, c_void};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use crate::modules::input::gameinput;
use crate::modules::system::xasync::{self, AsyncBlock, ProviderData};
use crate::modules::system::xgameruntime::{
    Guid, HRESULT, Interface, Methods, Object, S_OK, add_ref, missing, put, put_string, text, token,
};

pub const PROVIDER: Guid = Guid {
    data1: 0x01ac_d177,
    data2: 0x91f9,
    data3: 0x4763,
    data4: [0xa3, 0x8e, 0xcc, 0xbb, 0x55, 0xce, 0x32, 0xe0],
};

pub const IID: Guid = Guid {
    data1: 0xeb9b_f948,
    data2: 0x18dc,
    data3: 0x4d82,
    data4: [0xbb, 0xcc, 0x40, 0xe0, 0xa8, 0x09, 0xc4, 0xc0],
};

pub const GAMERTAG_IID: Guid = Guid {
    data1: 0xcef4_fac0,
    data2: 0x7676,
    data3: 0x4a94,
    data4: [0xa1, 0x19, 0x4c, 0x43, 0xf9, 0xeb, 0x5b, 0x74],
};

pub const DEVICE_PROVIDER: Guid = Guid::new(
    0x7d82_4997,
    0x10dc,
    0x45ab,
    [0x86, 0xb7, 0x27, 0x37, 0x76, 0x7c, 0x0b, 0xf1],
);

pub const DEVICE_IID: Guid = Guid::new(
    0x0cc6_a956,
    0xe7e1,
    0x4fdf,
    [0x93, 0x41, 0x9d, 0x5d, 0xa6, 0x49, 0xeb, 0xc8],
);

pub const E_GAMEUSER_USER_NOT_FOUND: HRESULT = 0x8924_5104_u32 as i32;

pub const XUID: u64 = 0x0009_0000_0000_0001;
pub const LOCAL_ID: u64 = 1;
const OFFLINE_GAMERTAG: &str = "Player";

pub struct User;
static LOCAL_USER: User = User;
type Handle = *const User;

fn user() -> Handle {
    &LOCAL_USER
}

fn found(found: bool, out: *mut Handle) -> HRESULT {
    if found {
        put(out, user())
    } else {
        E_GAMEUSER_USER_NOT_FOUND
    }
}

pub static OBJECT: Object = Object::new("user", &VTABLE);
pub static GAMERTAG_OBJECT: Object = Object::new("user gamertag", &GAMERTAG_METHODS);
pub static DEVICE_OBJECT: Object = Object::new("user devices", &USER_DEVICE_METHODS);

pub const INTERFACES: &[Interface] = &[
    (PROVIDER, IID, &OBJECT),
    (PROVIDER, PROVIDER, &OBJECT),
    (PROVIDER, GAMERTAG_IID, &GAMERTAG_OBJECT),
    (DEVICE_PROVIDER, DEVICE_IID, &DEVICE_OBJECT),
];

type This = *const Object;
extern "system" fn duplicate(_: This, _: Handle, out: *mut Handle) -> HRESULT {
    put(out, user())
}
extern "system" fn close(_: This, _: Handle) {}
extern "system" fn compare(_: This, a: Handle, b: Handle) -> i32 {
    i32::from(a != b)
}

extern "system" fn add_user_provider(op: u32, data: *const ProviderData) -> HRESULT {
    const BEGIN: u32 = 0;
    const GET_RESULT: u32 = 2;
    let data = unsafe { &*data };
    match op {
        BEGIN => xasync::XAsyncComplete(data.block, S_OK, size_of::<Handle>()),
        GET_RESULT => return put(data.buffer.cast::<Handle>(), user()),
        _ => {}
    }
    S_OK
}

static ADD: u8 = 0;

extern "system" fn add_user_async(_: This, options: u32, block: *mut AsyncBlock) -> HRESULT {
    tracing::debug!(options, "XUserAddAsync: the offline local user");
    let changes = lock(&ASSOCIATIONS).add_user();
    tell(&changes);
    xasync::XAsyncBegin(
        block,
        std::ptr::null_mut(),
        (&raw const ADD).cast(),
        std::ptr::null(),
        Some(add_user_provider),
    )
}
extern "system" fn add_user_result(_: This, block: *mut AsyncBlock, out: *mut Handle) -> HRESULT {
    xasync::XAsyncGetResult(
        block,
        (&raw const ADD).cast(),
        size_of::<Handle>(),
        out.cast(),
        std::ptr::null_mut(),
    )
}
extern "system" fn get_local_id(_: This, _: Handle, out: *mut u64) -> HRESULT {
    put(out, LOCAL_ID)
}
extern "system" fn find_user_by_local_id(_: This, id: u64, out: *mut Handle) -> HRESULT {
    found(id == LOCAL_ID, out)
}
extern "system" fn get_id(_: This, _: Handle, out: *mut u64) -> HRESULT {
    put(out, XUID)
}
extern "system" fn find_by_id(_: This, id: u64, out: *mut Handle) -> HRESULT {
    found(id == XUID, out)
}
extern "system" fn get_is_guest(_: This, _: Handle, out: *mut bool) -> HRESULT {
    put(out, false)
}
extern "system" fn get_state(_: This, _: Handle, out: *mut u32) -> HRESULT {
    put(out, 0)
}
extern "system" fn get_gamertag(
    _: This,
    _: Handle,
    component: u32,
    size: usize,
    buffer: *mut u8,
    used: *mut usize,
) -> HRESULT {
    const MODERN_SUFFIX: u32 = 2;
    let text = match component {
        MODERN_SUFFIX => "",
        _ => OFFLINE_GAMERTAG,
    };
    put_string(text, size, buffer, used)
}
extern "system" fn check_privilege(
    _: This,
    _: Handle,
    _options: u32,
    _privilege: u32,
    has: *mut bool,
    reason: *mut u32,
) -> HRESULT {
    if !reason.is_null() {
        unsafe { reason.write(0) };
    }
    put(has, true)
}

extern "system" fn get_age_group(_: This, _: Handle, out: *mut u32) -> HRESULT {
    put(out, 3)
}

static RESOLVE: u8 = 0;
static TOKEN_CALL: u8 = 0;

extern "system" fn resolve_privilege_with_ui_async(
    _: This,
    _: Handle,
    _options: u32,
    _privilege: u32,
    block: *mut AsyncBlock,
) -> HRESULT {
    xasync::finished(block, (&raw const RESOLVE).cast(), S_OK)
}
extern "system" fn resolve_privilege_with_ui_result(_: This, block: *mut AsyncBlock) -> HRESULT {
    let none = std::ptr::null_mut();
    xasync::XAsyncGetResult(block, (&raw const RESOLVE).cast(), 0, none, none.cast())
}

pub const E_GAMEUSER_FAILED_TO_GET_TOKEN: HRESULT = 0x8924_5111_u32 as i32;

#[allow(clippy::too_many_arguments)]
extern "system" fn get_token_and_signature_async(
    _: This,
    _: Handle,
    _options: u32,
    _method: *const c_char,
    url: *const c_char,
    _header_count: usize,
    _headers: *const c_void,
    _body_size: usize,
    _body: *const c_void,
    block: *mut AsyncBlock,
) -> HRESULT {
    tracing::debug!(
        url = text(url).unwrap_or_default(),
        "token and signature: offline"
    );
    xasync::finished(block, (&raw const TOKEN_CALL).cast(), E_GAMEUSER_FAILED_TO_GET_TOKEN)
}
extern "system" fn get_token_and_signature_result_size(_: This, block: *mut AsyncBlock, out: *mut usize) -> HRESULT {
    xasync::XAsyncGetResultSize(block, out)
}
extern "system" fn get_token_and_signature_result(
    _: This,
    block: *mut AsyncBlock,
    size: usize,
    buffer: *mut c_void,
    _data: *mut *const c_void,
    used: *mut usize,
) -> HRESULT {
    xasync::XAsyncGetResult(block, (&raw const TOKEN_CALL).cast(), size, buffer, used)
}

extern "system" fn register(
    _: This,
    _queue: *const c_void,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    put(out, token())
}
extern "system" fn unregister(_: This, _token: u64, _wait: bool) -> bool {
    true
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

static ASSOCIATIONS: LazyLock<Mutex<assoc::Associations>> =
    LazyLock::new(|| Mutex::new(assoc::Associations::new(LOCAL_ID)));

type AssociationCallback = extern "system" fn(*mut c_void, *const assoc::Change);

struct Listener {
    token: u64,
    queue: Arc<xasync::Queue>,
    context: usize,
    callback: usize,
}

static LISTENERS: Mutex<Vec<Listener>> = Mutex::new(Vec::new());

fn tell(changes: &[assoc::Change]) {
    if changes.is_empty() {
        return;
    }
    let listeners: Vec<(Arc<xasync::Queue>, usize, usize)> =
        lock(&LISTENERS).iter().map(|l| (l.queue.clone(), l.context, l.callback)).collect();
    tell_to(&listeners, changes);
}

fn tell_to(listeners: &[(Arc<xasync::Queue>, usize, usize)], changes: &[assoc::Change]) {
    for &change in changes {
        tracing::info!(
            device = ?gameinput::device_index(&change.device),
            listeners = listeners.len(),
            "XUser: a pad device is the user's: device association change told (no user -> user {})",
            change.new_user
        );
        for (queue, context, callback) in listeners {
            let (context, callback) = (*context, *callback);
            let run = Box::new(move || {
                let callback: AssociationCallback = unsafe { std::mem::transmute(callback) };
                callback(context as *mut c_void, &change);
            });
            xasync::on_completion(queue, run);
        }
    }
}

pub(crate) fn device_seated(device: [u8; 32]) {
    let changes = lock(&ASSOCIATIONS).seat(device);
    tell(&changes);
}

extern "system" fn find_for_device(_: This, device: *const [u8; 32], out: *mut Handle) -> HRESULT {
    let Some(device) = (unsafe { device.as_ref() }) else {
        return xasync::E_INVALIDARG;
    };
    let mine = lock(&ASSOCIATIONS).find(device);
    static SAID: Mutex<Vec<([u8; 32], bool)>> = Mutex::new(Vec::new());
    {
        let mut said = lock(&SAID);
        if !said.contains(&(*device, mine)) {
            said.push((*device, mine));
            tracing::info!(
                device = ?gameinput::device_index(device),
                "XUserFindForDevice: {}",
                if mine { "the user" } else { "no user" }
            );
        }
    }
    found(mine, out)
}

extern "system" fn register_associations(
    _: This,
    queue: *const c_void,
    context: *mut c_void,
    callback: Option<AssociationCallback>,
    out: *mut u64,
) -> HRESULT {
    let Some(callback) = callback else {
        return xasync::E_INVALIDARG;
    };
    let Some(queue) = xasync::hold_queue(queue) else {
        return xasync::E_INVALIDARG;
    };
    let token = token();
    let hr = put(out, token);
    if hr != S_OK {
        return hr;
    }
    let replay = lock(&ASSOCIATIONS).replay();
    let listener = (queue.clone(), context as usize, callback as usize);
    lock(&LISTENERS).push(Listener {
        token,
        queue,
        context: context as usize,
        callback: callback as usize,
    });
    tracing::info!(
        token,
        associations = replay.len(),
        "XUserRegisterForDeviceAssociationChanged: registered; the associations there are told now"
    );
    tell_to(&[listener], &replay);
    S_OK
}

extern "system" fn unregister_associations(_: This, token: u64, _wait: bool) -> bool {
    lock(&LISTENERS).retain(|l| l.token != token);
    true
}

static VTABLE: Methods<35> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    duplicate as *const (),
    close as *const (),
    compare as *const (),
    missing::<6> as *const (),
    add_user_async as *const (),
    add_user_result as *const (),
    get_local_id as *const (),
    find_user_by_local_id as *const (),
    get_id as *const (),
    find_by_id as *const (),
    get_is_guest as *const (),
    get_state as *const (),
    get_gamertag as *const (),
    missing::<16> as *const (),
    missing::<17> as *const (),
    missing::<18> as *const (),
    get_age_group as *const (),
    check_privilege as *const (),
    resolve_privilege_with_ui_async as *const (),
    resolve_privilege_with_ui_result as *const (),
    get_token_and_signature_async as *const (),
    get_token_and_signature_result_size as *const (),
    get_token_and_signature_result as *const (),
    missing::<26> as *const (),
    missing::<27> as *const (),
    missing::<28> as *const (),
    missing::<29> as *const (),
    missing::<30> as *const (),
    missing::<31> as *const (),
    missing::<32> as *const (),
    register as *const (),
    unregister as *const (),
]);

static GAMERTAG_METHODS: Methods<4> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    get_gamertag as *const (),
]);

static USER_DEVICE_METHODS: Methods<6> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    find_for_device as *const (),
    register_associations as *const (),
    unregister_associations as *const (),
]);
