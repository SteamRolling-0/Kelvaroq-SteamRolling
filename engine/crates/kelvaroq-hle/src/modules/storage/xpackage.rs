// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::{c_char, c_void};
use std::path::Path;
use std::sync::OnceLock;

use crate::modules::system::xasync::{self, AsyncBlock};
use crate::modules::system::xgameruntime::{
    Guid, HRESULT, Interface, Methods, Object, S_OK, add_ref, missing, put, put_string, text, token,
};
use crate::runtime;

pub const PROVIDER: Guid = Guid::new(
    0xaf40_6016,
    0xe850,
    0x4aa8,
    [0xa8, 0x8d, 0x2f, 0x3d, 0xcb, 0x9d, 0xac, 0x7e],
);

pub const IID_2026: Guid = Guid::new(
    0x0b9d_556e,
    0xab70,
    0x43f4,
    [0xba, 0xa0, 0x99, 0x99, 0xac, 0x4c, 0xb0, 0x40],
);

pub static OBJECT: Object = Object::new("package", &VTABLE);
pub const INTERFACES: &[Interface] = &[(PROVIDER, IID_2026, &OBJECT)];

pub const E_GAMEPACKAGE_NO_PACKAGE_IDENTIFIER: HRESULT = 0x8924_5208_u32 as i32;

pub fn identifier() -> String {
    format!("{:08X}", runtime::title().id)
}

fn names_guest_package(id: *const c_char) -> bool {
    text(id).is_some_and(|id| id == identifier())
}

fn measure_package() -> u64 {
    fn size(dir: &Path) -> u64 {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return 0;
        };
        entries
            .flatten()
            .map(|e| match e.metadata() {
                Ok(m) if m.is_dir() => size(&e.path()),
                Ok(m) => m.len(),
                Err(_) => 0,
            })
            .sum()
    }
    static BYTES: OnceLock<u64> = OnceLock::new();
    *BYTES.get_or_init(|| {
        let exe = runtime::main_image().and_then(runtime::image_path);
        exe.as_deref().and_then(Path::parent).map_or(0, size)
    })
}

type This = *const Object;

extern "system" fn get_current_process_package_identifier(_: This, size: usize, buffer: *mut u8) -> HRESULT {
    put_string(&identifier(), size, buffer, std::ptr::null_mut())
}

extern "system" fn is_packaged_process(_: This) -> bool {
    true
}

static SHARED_HANDLE: u8 = 0;
fn monitor() -> *const c_void {
    (&raw const SHARED_HANDLE).cast()
}

extern "system" fn create_installation_monitor(
    _: This,
    id: *const c_char,
    _selector_count: u32,
    _selectors: *const c_void,
    _interval_ms: u32,
    _queue: *const c_void,
    out: *mut *const c_void,
) -> HRESULT {
    if !names_guest_package(id) {
        return E_GAMEPACKAGE_NO_PACKAGE_IDENTIFIER;
    }
    put(out, monitor())
}
extern "system" fn close_installation_monitor_handle(_: This, _: *const c_void) {}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub total_bytes: u64,
    pub installed_bytes: u64,
    pub launch_bytes: u64,
    pub launchable: bool,
    pub completed: bool,
}

extern "system" fn progress(_: This, _: *const c_void, out: *mut Progress) {
    let bytes = measure_package();
    put(
        out,
        Progress {
            total_bytes: bytes,
            installed_bytes: bytes,
            launch_bytes: bytes,
            launchable: true,
            completed: true,
        },
    );
}

extern "system" fn register_installation_progress_changed(
    _: This,
    _monitor: *const c_void,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    put(out, token())
}

extern "system" fn find_chunk_availability(
    _: This,
    id: *const c_char,
    _selector_count: u32,
    _selectors: *const c_void,
    out: *mut u32,
) -> HRESULT {
    if !names_guest_package(id) {
        return E_GAMEPACKAGE_NO_PACKAGE_IDENTIFIER;
    }
    put(out, 0)
}

extern "system" fn change_chunk_install_order(
    _: This,
    id: *const c_char,
    _count: u32,
    _selectors: *const c_void,
) -> HRESULT {
    if names_guest_package(id) { S_OK } else { E_GAMEPACKAGE_NO_PACKAGE_IDENTIFIER }
}

static INSTALL: u8 = 0;

extern "system" fn install_chunks_async(
    _: This,
    id: *const c_char,
    _count: u32,
    _selectors: *const c_void,
    _interval_ms: u32,
    _suppress_confirmation: bool,
    block: *mut AsyncBlock,
) -> HRESULT {
    let result = if names_guest_package(id) {
        Ok(xasync::bytes(monitor()))
    } else {
        Err(E_GAMEPACKAGE_NO_PACKAGE_IDENTIFIER)
    };
    xasync::finished_with(block, (&raw const INSTALL).cast(), result)
}
extern "system" fn install_chunks_result(
    _: This,
    block: *mut AsyncBlock,
    out: *mut *const c_void,
) -> HRESULT {
    xasync::result(block, (&raw const INSTALL).cast(), out)
}

extern "system" fn estimate_download_size(
    _: This,
    id: *const c_char,
    _count: u32,
    _selectors: *const c_void,
    bytes: *mut u64,
    confirm: *mut bool,
) -> HRESULT {
    if !names_guest_package(id) {
        return E_GAMEPACKAGE_NO_PACKAGE_IDENTIFIER;
    }
    if !confirm.is_null() {
        unsafe { confirm.write(false) };
    }
    put(bytes, 0)
}

extern "system" fn uninstall_chunks(
    _: This,
    id: *const c_char,
    _count: u32,
    _selectors: *const c_void,
) -> HRESULT {
    if names_guest_package(id) { S_OK } else { E_GAMEPACKAGE_NO_PACKAGE_IDENTIFIER }
}

extern "system" fn get_mount_path(_: This, _: *const c_void, _: usize, _: *mut u8) -> HRESULT {
    xasync::E_INVALIDARG
}
extern "system" fn close_mount_handle(_: This, _: *const c_void) {}

extern "system" fn uninstall_package(_: This, id: *const c_char) -> bool {
    tracing::debug!(
        id = text(id).unwrap_or_default(),
        "package uninstall: refused"
    );
    false
}

static MOUNT_CALL: u8 = 0;

extern "system" fn mount_with_ui_async(_: This, id: *const c_char, block: *mut AsyncBlock) -> HRESULT {
    tracing::debug!(
        id = text(id).unwrap_or_default(),
        "package mount: not installed"
    );
    xasync::finished(block, (&raw const MOUNT_CALL).cast(), E_GAMEPACKAGE_NO_PACKAGE_IDENTIFIER)
}
extern "system" fn mount_with_ui_result(
    _: This,
    block: *mut AsyncBlock,
    out: *mut *const c_void,
) -> HRESULT {
    xasync::result(block, (&raw const MOUNT_CALL).cast(), out)
}

extern "system" fn enumerate(
    _: This,
    kind: u32,
    _scope: u32,
    _context: *mut c_void,
    _callback: *const c_void,
) -> HRESULT {
    tracing::debug!(kind, "packages: enumerated, none installed");
    S_OK
}

static VTABLE: Methods<40> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    get_current_process_package_identifier as *const (),
    is_packaged_process as *const (),
    create_installation_monitor as *const (),
    close_installation_monitor_handle as *const (),
    progress as *const (),
    missing::<8> as *const (),
    register_installation_progress_changed as *const (),
    missing::<10> as *const (),
    missing::<11> as *const (),
    find_chunk_availability as *const (),
    missing::<13> as *const (),
    change_chunk_install_order as *const (),
    missing::<15> as *const (),
    install_chunks_async as *const (),
    install_chunks_result as *const (),
    estimate_download_size as *const (),
    uninstall_chunks as *const (),
    missing::<20> as *const (),
    missing::<21> as *const (),
    missing::<22> as *const (),
    missing::<23> as *const (),
    missing::<24> as *const (),
    get_mount_path as *const (),
    close_mount_handle as *const (),
    missing::<27> as *const (),
    missing::<28> as *const (),
    missing::<29> as *const (),
    missing::<30> as *const (),
    missing::<31> as *const (),
    missing::<32> as *const (),
    missing::<33> as *const (),
    uninstall_package as *const (),
    missing::<35> as *const (),
    missing::<36> as *const (),
    mount_with_ui_async as *const (),
    mount_with_ui_result as *const (),
    enumerate as *const (),
]);
