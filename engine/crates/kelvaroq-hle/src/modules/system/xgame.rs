// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::{CStr, c_char, c_void};

use crate::modules::system::xgameruntime::{
    Guid, HRESULT, Interface, Methods, Object, S_OK, add_ref, missing, put, text, token,
};
use crate::runtime;

pub const TITLE_PROVIDER: Guid = Guid::new(
    0x973a_344e,
    0x24bf,
    0x4d0f,
    [0x84, 0x57, 0x56, 0xc5, 0x34, 0x89, 0x2b, 0x29],
);
pub const TITLE_IID: Guid = Guid::new(
    0x2549_f142,
    0x6419,
    0x4a06,
    [0x97, 0xb5, 0x93, 0x1a, 0xab, 0x7c, 0x2f, 0x34],
);
pub const FEATURES: Guid = Guid::new(
    0x8836_fe87,
    0xedb9,
    0x4fe3,
    [0x8d, 0xad, 0x05, 0xf0, 0xd2, 0xcd, 0x5b, 0x40],
);
pub const INVITES: Guid = Guid::new(
    0x0651_aae2,
    0x4012,
    0x4077,
    [0xbf, 0x84, 0x8b, 0x90, 0x97, 0x09, 0x0e, 0x2c],
);
pub const EVENTS: Guid = Guid::new(
    0xbbfb_dcc7,
    0xbfe7,
    0x409b,
    [0xa5, 0xca, 0xed, 0xf0, 0x54, 0x96, 0x0b, 0x4d],
);

pub static TITLE_OBJECT: Object = Object::new("title", &TITLE_METHODS);
pub static FEATURES_OBJECT: Object = Object::new("features", &FEATURES_METHODS);
pub static INVITES_OBJECT: Object = Object::new("invites", &INVITES_METHODS);
pub static EVENTS_OBJECT: Object = Object::new("events", &EVENTS_METHODS);

pub const INTERFACES: &[Interface] = &[
    (TITLE_PROVIDER, TITLE_IID, &TITLE_OBJECT),
    (FEATURES, FEATURES, &FEATURES_OBJECT),
    (INVITES, INVITES, &INVITES_OBJECT),
    (EVENTS, EVENTS, &EVENTS_OBJECT),
];

type This = *const Object;

extern "system" fn get_xbox_title_id(_: This, out: *mut u32) -> HRESULT {
    put(out, runtime::title().id)
}

extern "system" fn launch_new_game(
    _: This,
    exe: *const c_char,
    args: *const c_char,
    _user: *const c_void,
) {
    let (exe, args) = (text(exe).unwrap_or_default(), text(args).unwrap_or_default());
    tracing::info!(exe, args, "XLaunchNewGame: relaunching");
    let current = runtime::main_image()
        .and_then(runtime::image_path)
        .unwrap_or_default();
    let ours: Vec<_> = std::env::args_os().skip(1).collect();
    let command = build_relaunch_command(ours, current.as_os_str(), &exe, &args);
    crate::modules::system::lifecycle::shutdown::quit_then(
        crate::modules::system::lifecycle::Quit::NewGame,
        Box::new(move || crate::modules::system::lifecycle::spawn_relaunch(command)),
    );
    loop {
        std::thread::park();
    }
}

fn build_relaunch_command(
    ours: Vec<std::ffi::OsString>,
    current: &std::ffi::OsStr,
    exe: &str,
    args: &str,
) -> Vec<std::ffi::OsString> {
    let mut words = ours.into_iter();
    let mut out: Vec<_> = words.by_ref().take_while(|a| a != "--").collect();
    let is_image = |arg: &std::ffi::OsString| {
        arg.as_os_str() == current || std::path::absolute(arg).is_ok_and(|path| path.as_os_str() == current)
    };
    let slot = out.iter().position(is_image);
    let delimited_image = slot.is_none() && words.next().as_ref().is_some_and(is_image);
    if delimited_image {
        out.push("--".into());
        out.push(if exe.is_empty() { current.into() } else { exe.into() });
    } else if let Some(slot) = slot {
        if !exe.is_empty() {
            out[slot] = exe.into();
        }
    }
    if !args.trim().is_empty() {
        if !delimited_image {
            out.push("--".into());
        }
        out.extend(args.split_whitespace().map(Into::into));
    }
    out
}

const PRESENT_FEATURES: [u32; 20] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 18, 19, 20,
];

extern "system" fn is_feature_available(_: This, feature: u32) -> bool {
    PRESENT_FEATURES.contains(&feature)
}

extern "system" fn register_for_event(
    _: This,
    _queue: *const c_void,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    put(out, token())
}
extern "system" fn unregister_for_event(_: This, _token: u64, _wait: bool) -> bool {
    true
}

extern "system" fn write_event(
    _: This,
    _user: *const c_void,
    _service_config: *const c_char,
    _session: *const c_char,
    name: *const c_char,
    _dimensions: *const c_char,
    _measurements: *const c_char,
) -> HRESULT {
    if !name.is_null() {
        let name = unsafe { CStr::from_ptr(name) }.to_string_lossy();
        tracing::trace!(%name, "game event: dropped");
    }
    S_OK
}

static TITLE_METHODS: Methods<5> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    get_xbox_title_id as *const (),
    launch_new_game as *const (),
]);

static FEATURES_METHODS: Methods<4> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    is_feature_available as *const (),
]);

static INVITES_METHODS: Methods<5> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    register_for_event as *const (),
    unregister_for_event as *const (),
]);

static EVENTS_METHODS: Methods<4> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    write_event as *const (),
]);
