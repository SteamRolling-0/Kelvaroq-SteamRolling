// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::{c_char, c_void};

use crate::modules::system::xasync::{self, AsyncBlock};
use crate::modules::system::xgameruntime::{
    Guid, HRESULT, Interface, Methods, Object, add_ref, missing, put, text, token,
};

pub const PROVIDER: Guid = Guid::new(
    0x37e5_6907,
    0x2f10,
    0x41e8,
    [0xb7, 0x2f, 0x36, 0xed, 0xb1, 0x85, 0x33, 0x1a],
);

pub const IID_2026: Guid = Guid::new(
    0xbf23_46b2,
    0x39af,
    0x4658,
    [0xb5, 0xea, 0x44, 0x71, 0x3c, 0x7e, 0x83, 0xb3],
);

pub static OBJECT: Object = Object::new("networking", &VTABLE);
pub const INTERFACES: &[Interface] =
    &[(PROVIDER, PROVIDER, &OBJECT), (PROVIDER, IID_2026, &OBJECT)];

pub const E_NETWORK_UNREACHABLE: HRESULT = 0x8007_04CF_u32 as i32;

const DEFAULT_MULTIPLAYER_PORT: u16 = 3074;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XNetworkingConnectivityHint {
    pub level: u32,
    pub cost: u32,
    pub interface_type: u32,
    pub initialized: bool,
    pub approaching_data_limit: bool,
    pub over_data_limit: bool,
    pub roaming: bool,
}

const OFFLINE: XNetworkingConnectivityHint = XNetworkingConnectivityHint {
    level: 1,
    cost: 0,
    interface_type: 0,
    initialized: true,
    approaching_data_limit: false,
    over_data_limit: false,
    roaming: false,
};

type This = *const Object;

extern "system" fn query_preferred_port(_: This, out: *mut u16) -> HRESULT {
    put(out, DEFAULT_MULTIPLAYER_PORT)
}

static PORT_QUERY: u8 = 0;

extern "system" fn query_preferred_port_async(_: This, block: *mut AsyncBlock) -> HRESULT {
    xasync::finished_with(block, (&raw const PORT_QUERY).cast(), Ok(xasync::bytes(DEFAULT_MULTIPLAYER_PORT)))
}
extern "system" fn query_preferred_port_result(_: This, block: *mut AsyncBlock, out: *mut u16) -> HRESULT {
    xasync::result(block, (&raw const PORT_QUERY).cast(), out)
}

static SECURITY_QUERY: u8 = 0;

extern "system" fn query_security_information_async(
    _: This,
    url: *const c_char,
    block: *mut AsyncBlock,
) -> HRESULT {
    tracing::debug!(
        url = text(url).unwrap_or_default(),
        "security information: offline"
    );
    xasync::finished(block, (&raw const SECURITY_QUERY).cast(), E_NETWORK_UNREACHABLE)
}
extern "system" fn query_security_information_result_size(_: This, block: *mut AsyncBlock, out: *mut usize) -> HRESULT {
    xasync::XAsyncGetResultSize(block, out)
}
extern "system" fn query_security_information_result(
    _: This,
    block: *mut AsyncBlock,
    size: usize,
    used: *mut usize,
    buffer: *mut u8,
    _info: *mut *const c_void,
) -> HRESULT {
    xasync::XAsyncGetResult(
        block,
        (&raw const SECURITY_QUERY).cast(),
        size,
        buffer.cast(),
        used,
    )
}

extern "system" fn verify_server_certificate(
    _: This,
    _request: *mut c_void,
    _info: *const c_void,
) -> HRESULT {
    E_NETWORK_UNREACHABLE
}

extern "system" fn get_connectivity_hint(_: This, out: *mut XNetworkingConnectivityHint) -> HRESULT {
    put(out, OFFLINE)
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

static VTABLE: Methods<18> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    query_preferred_port as *const (),
    query_preferred_port_async as *const (),
    query_preferred_port_result as *const (),
    missing::<6> as *const (),
    missing::<7> as *const (),
    query_security_information_async as *const (),
    query_security_information_result_size as *const (),
    query_security_information_result as *const (),
    missing::<11> as *const (),
    missing::<12> as *const (),
    missing::<13> as *const (),
    verify_server_certificate as *const (),
    get_connectivity_hint as *const (),
    register as *const (),
    unregister as *const (),
]);
