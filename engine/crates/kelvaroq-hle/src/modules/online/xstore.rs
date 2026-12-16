// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::{c_char, c_void};
use std::sync::{Mutex, OnceLock};

use crate::settings::addons::{self, DlcSettings, FREE};

use crate::modules::system::xasync::{self, AsyncBlock, E_ILLEGAL_METHOD_CALL};
use crate::modules::system::xgameruntime::{
    Guid, HRESULT, Interface, Methods, Object, S_OK, add_ref, missing, put, put_string, text, token,
};
use crate::modules::storage::xpackage;
use crate::runtime;

pub const PROVIDER: Guid = Guid::new(
    0x0dd1_12ac,
    0x7c24,
    0x448c,
    [0xb9, 0x2b, 0x39, 0x60, 0xfb, 0x5b, 0xd3, 0x0c],
);
pub const IID_2026: Guid = Guid::new(
    0xb09d_803c,
    0x2414,
    0x4a05,
    [0x82, 0xc6, 0x66, 0xdf, 0xdc, 0x9e, 0x9a, 0x44],
);
pub const IID_WITH_DURABLES: Guid = Guid::new(
    0x2d42_fea5,
    0xe71d,
    0x4b76,
    [0x97, 0xcd, 0xc5, 0x0a, 0xfb, 0xb3, 0xae, 0x5d],
);

pub static OBJECT: Object = Object::new("store", &VTABLE);
pub const INTERFACES: &[Interface] = &[
    (PROVIDER, IID_2026, &OBJECT),
    (PROVIDER, IID_WITH_DURABLES, &OBJECT),
];

pub const E_GAMESTORE_NETWORK_ERROR: HRESULT = 0x8924_5301_u32 as i32;

type This = *const Object;
type Handle = *const c_void;

static CONTEXT: u8 = 0;
static QUERY: u8 = 0;
static VALID: u8 = 0;
static INVALID: u8 = 0;
fn handle(of: &'static u8) -> Handle {
    (of as *const u8).cast()
}

static FAILED: u8 = 0;
static QUERY_CALL: u8 = 0;
static LICENSE_CALL: u8 = 0;
static GAME_LICENSE_CALL: u8 = 0;

fn offline(block: *mut AsyncBlock, what: &str) -> HRESULT {
    tracing::debug!(what, "store call: offline");
    xasync::finished(block, (&raw const FAILED).cast(), E_GAMESTORE_NETWORK_ERROR)
}
extern "system" fn status(_: This, block: *mut AsyncBlock) -> HRESULT {
    xasync::XAsyncGetStatus(block, false)
}

extern "system" fn create_context(_: This, _user: *const c_void, out: *mut Handle) -> HRESULT {
    put(out, handle(&CONTEXT))
}
extern "system" fn close(_: This, _: Handle) {}

extern "system" fn query_associated_products_async(
    _: This,
    _: Handle,
    _kinds: u32,
    _per_page: u32,
    block: *mut AsyncBlock,
) -> HRESULT {
    offline(block, "associated products")
}

extern "system" fn query_entitled_products_async(
    _: This,
    _: Handle,
    _kinds: u32,
    _per_page: u32,
    block: *mut AsyncBlock,
) -> HRESULT {
    xasync::finished_with(
        block,
        (&raw const QUERY_CALL).cast(),
        Ok(xasync::bytes(handle(&QUERY))),
    )
}
extern "system" fn query_products_result(_: This, block: *mut AsyncBlock, out: *mut Handle) -> HRESULT {
    xasync::result(block, (&raw const QUERY_CALL).cast(), out)
}
extern "system" fn enumerate_products_query(
    _: This,
    _: Handle,
    _: *mut c_void,
    _: *const c_void,
) -> HRESULT {
    S_OK
}
extern "system" fn products_query_has_more_pages(_: This, _: Handle) -> bool {
    false
}
extern "system" fn products_query_next_page_async(_: This, _: Handle, block: *mut AsyncBlock) -> HRESULT {
    xasync::finished(block, (&raw const QUERY_CALL).cast(), E_ILLEGAL_METHOD_CALL)
}

fn complete_with_license(owned: bool, block: *mut AsyncBlock) -> HRESULT {
    let license = handle(if owned { &VALID } else { &INVALID });
    xasync::finished_with(
        block,
        (&raw const LICENSE_CALL).cast(),
        Ok(xasync::bytes(license)),
    )
}
extern "system" fn acquire_license_for_package_async(
    _: This,
    _: Handle,
    package: *const c_char,
    block: *mut AsyncBlock,
) -> HRESULT {
    let ours = text(package).is_some_and(|p| p == xpackage::identifier());
    complete_with_license(ours, block)
}
extern "system" fn acquire_license_for_durables_async(
    _: This,
    _: Handle,
    store_id: *const c_char,
    block: *mut AsyncBlock,
) -> HRESULT {
    let id = text(store_id).unwrap_or_default();
    let owned = match asked_addon(block, store_id) {
        Some(i) => grant(i, &id),
        None => {
            tracing::debug!(store_id = id, "store: durable not owned");
            false
        }
    };
    complete_with_license(owned, block)
}

pub fn dlc_at_start() -> DlcSettings {
    static AT_START: OnceLock<DlcSettings> = OnceLock::new();
    *AT_START.get_or_init(|| {
        let (dlc, from) = match dlc_forced() {
            Some(true) => (DlcSettings::default(), "KELVAROQ_DLC=1"),
            Some(false) => (DlcSettings { enabled: false, ..DlcSettings::default() }, "KELVAROQ_DLC=0"),
            None => (crate::settings::profile::current().dlc, "overlay.toml [dlc]"),
        };
        tracing::info!("dlc: {} ({from}); any other product of the store not owned", choices(&dlc));
        dlc
    })
}

pub fn dlc_forced() -> Option<bool> {
    match std::env::var("KELVAROQ_DLC").ok()?.trim().to_ascii_lowercase().as_str() {
        "1" | "on" => Some(true),
        "0" | "off" => Some(false),
        _ => None,
    }
}

fn choices(dlc: &DlcSettings) -> String {
    let each: Vec<String> = FREE
        .iter()
        .enumerate()
        .map(|(i, a)| format!("{} {}", a.name, if dlc.owned(i) { "owned" } else { "left out" }))
        .collect();
    format!(
        "the add-ons that come with the game on the console{}: {}",
        if dlc.enabled { "" } else { " all off" },
        each.join(", ")
    )
}

static ASKED: Mutex<[Option<(String, bool)>; FREE.len()]> = Mutex::new([const { None }; FREE.len()]);

pub fn asked() -> [Option<(String, bool)>; FREE.len()] {
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn grant(i: usize, store_id: &str) -> bool {
    let owned = dlc_at_start().owned(i);
    let new = {
        let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
        let new = asked[i].as_ref().is_none_or(|(id, _)| id != store_id);
        asked[i] = Some((store_id.to_owned(), owned));
        new
    };
    if new {
        let name = FREE[i].name;
        if owned {
            tracing::info!("dlc: {name} declared owned to the title (store id {store_id})");
        } else {
            tracing::info!("dlc: {name} asked for by the title (store id {store_id}), left out: not owned");
        }
    }
    owned
}

fn asked_addon(block: *mut AsyncBlock, store_id: *const c_char) -> Option<usize> {
    const SIZE: usize = 0x38;
    if block.is_null() || store_id.is_null() {
        return None;
    }
    let object = unsafe { (*block).context } as usize;
    if object == 0 || !readable(object, SIZE) {
        return None;
    }
    let (in_use, key, again, held, in_place) = unsafe {
        let at = object as *const u8;
        (
            at.read(),
            at.add(0x18).cast::<u32>().read_unaligned(),
            at.add(0x20).cast::<u32>().read_unaligned(),
            at.add(0x28).cast::<usize>().read_unaligned(),
            at.add(0x37).read() & 0x80 != 0,
        )
    };
    let named = if in_place { object + 0x28 } else { held };
    if in_use != 1 || key != again || named != store_id as usize {
        return None;
    }
    addons::by_key(key)
}

fn readable(at: usize, len: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, VirtualQuery,
    };
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let got = unsafe {
        VirtualQuery(
            at as *const c_void,
            &mut info,
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    got != 0
        && info.State == MEM_COMMIT
        && info.Protect != 0
        && info.Protect & (PAGE_GUARD | PAGE_NOACCESS) == 0
        && at
            .checked_add(len)
            .is_some_and(|end| end <= info.BaseAddress as usize + info.RegionSize)
}
extern "system" fn acquire_license_result(_: This, block: *mut AsyncBlock, out: *mut Handle) -> HRESULT {
    xasync::result(block, (&raw const LICENSE_CALL).cast(), out)
}
extern "system" fn is_license_valid(_: This, license: Handle) -> bool {
    license == handle(&VALID)
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct XStoreGameLicense {
    pub sku_store_id: [u8; 18],
    pub is_active: bool,
    pub is_trial_owned_by_this_user: bool,
    pub is_disc_license: bool,
    pub is_trial: bool,
    pub trial_seconds_remaining: u32,
    pub trial_unique_id: [u8; 64],
    pub expiration: i64,
}

fn build_game_license() -> XStoreGameLicense {
    let mut sku = [0u8; 18];
    let id = format!("{}/0010", runtime::title().store_id);
    let len = id.len().min(sku.len() - 1);
    sku[..len].copy_from_slice(&id.as_bytes()[..len]);
    XStoreGameLicense {
        sku_store_id: sku,
        is_active: true,
        is_trial_owned_by_this_user: false,
        is_disc_license: false,
        is_trial: false,
        trial_seconds_remaining: 0,
        trial_unique_id: [0; 64],
        expiration: 0,
    }
}

extern "system" fn query_game_license_async(_: This, _: Handle, block: *mut AsyncBlock) -> HRESULT {
    let license = xasync::bytes(build_game_license());
    xasync::finished_with(block, (&raw const GAME_LICENSE_CALL).cast(), Ok(license))
}
extern "system" fn query_game_license_result(
    _: This,
    block: *mut AsyncBlock,
    out: *mut XStoreGameLicense,
) -> HRESULT {
    xasync::result(block, (&raw const GAME_LICENSE_CALL).cast(), out)
}

extern "system" fn query_consumable_balance_async(
    _: This,
    _: Handle,
    _store_id: *const c_char,
    block: *mut AsyncBlock,
) -> HRESULT {
    offline(block, "consumable balance")
}
extern "system" fn report_consumable_fulfillment_async(
    _: This,
    _: Handle,
    _store_id: *const c_char,
    _quantity: u32,
    _tracking_id: *const c_void,
    block: *mut AsyncBlock,
) -> HRESULT {
    offline(block, "consumable fulfillment")
}
extern "system" fn get_user_store_id_async(
    _: This,
    _: Handle,
    _ticket: *const c_char,
    _publisher_user_id: *const c_char,
    block: *mut AsyncBlock,
) -> HRESULT {
    offline(block, "user store id")
}
extern "system" fn failed_size_result(_: This, block: *mut AsyncBlock, _out: *mut usize) -> HRESULT {
    xasync::XAsyncGetStatus(block, false)
}
extern "system" fn failed_string_result(
    _: This,
    block: *mut AsyncBlock,
    _: usize,
    _: *mut c_char,
) -> HRESULT {
    xasync::XAsyncGetStatus(block, false)
}
extern "system" fn failed_count_result(_: This, block: *mut AsyncBlock, _out: *mut u32) -> HRESULT {
    xasync::XAsyncGetStatus(block, false)
}
extern "system" fn failed_array_result(
    _: This,
    block: *mut AsyncBlock,
    _: u32,
    _: *mut c_void,
) -> HRESULT {
    xasync::XAsyncGetStatus(block, false)
}

extern "system" fn show_purchase_ui_async(
    _: This,
    _: Handle,
    _store_id: *const c_char,
    _name: *const c_char,
    _json: *const c_char,
    block: *mut AsyncBlock,
) -> HRESULT {
    offline(block, "purchase page")
}
extern "system" fn show_product_page_ui_async(
    _: This,
    _: Handle,
    _store_id: *const c_char,
    block: *mut AsyncBlock,
) -> HRESULT {
    offline(block, "product page")
}
extern "system" fn show_redeem_token_ui_async(
    _: This,
    _: Handle,
    _token: *const c_char,
    _allowed: *const *const c_char,
    _allowed_count: usize,
    _disallow_csv: bool,
    block: *mut AsyncBlock,
) -> HRESULT {
    offline(block, "redeem page")
}
extern "system" fn query_package_updates_async(_: This, _: Handle, block: *mut AsyncBlock) -> HRESULT {
    offline(block, "update check")
}
extern "system" fn download_and_install_async(
    _: This,
    _: Handle,
    _ids: *const *const c_char,
    _count: usize,
    block: *mut AsyncBlock,
) -> HRESULT {
    offline(block, "package download")
}

extern "system" fn query_package_identifier(
    _: This,
    store_id: *const c_char,
    size: usize,
    buffer: *mut u8,
) -> HRESULT {
    let title = runtime::title();
    match text(store_id) {
        Some(id) if !title.store_id.is_empty() && id == title.store_id => {
            put_string(&xpackage::identifier(), size, buffer, std::ptr::null_mut())
        }
        _ => xpackage::E_GAMEPACKAGE_NO_PACKAGE_IDENTIFIER,
    }
}

extern "system" fn register(
    _: This,
    _: Handle,
    _queue: *const c_void,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    put(out, token())
}
extern "system" fn unregister(_: This, _: Handle, _token: u64, _wait: bool) -> bool {
    true
}

static VTABLE: Methods<76> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    create_context as *const (),
    close as *const (),
    query_associated_products_async as *const (),
    query_products_result as *const (),
    missing::<7> as *const (),
    missing::<8> as *const (),
    query_entitled_products_async as *const (),
    query_products_result as *const (),
    missing::<11> as *const (),
    missing::<12> as *const (),
    missing::<13> as *const (),
    missing::<14> as *const (),
    enumerate_products_query as *const (),
    products_query_has_more_pages as *const (),
    products_query_next_page_async as *const (),
    query_products_result as *const (),
    close as *const (),
    acquire_license_for_package_async as *const (),
    acquire_license_result as *const (),
    is_license_valid as *const (),
    close as *const (),
    missing::<24> as *const (),
    missing::<25> as *const (),
    missing::<26> as *const (),
    missing::<27> as *const (),
    query_game_license_async as *const (),
    query_game_license_result as *const (),
    missing::<30> as *const (),
    missing::<31> as *const (),
    missing::<32> as *const (),
    query_consumable_balance_async as *const (),
    status as *const (),
    report_consumable_fulfillment_async as *const (),
    missing::<36> as *const (),
    get_user_store_id_async as *const (),
    failed_size_result as *const (),
    failed_string_result as *const (),
    get_user_store_id_async as *const (),
    failed_size_result as *const (),
    failed_string_result as *const (),
    missing::<43> as *const (),
    missing::<44> as *const (),
    missing::<45> as *const (),
    missing::<46> as *const (),
    missing::<47> as *const (),
    missing::<48> as *const (),
    show_purchase_ui_async as *const (),
    missing::<50> as *const (),
    missing::<51> as *const (),
    missing::<52> as *const (),
    show_redeem_token_ui_async as *const (),
    missing::<54> as *const (),
    query_package_updates_async as *const (),
    failed_count_result as *const (),
    failed_array_result as *const (),
    missing::<58> as *const (),
    missing::<59> as *const (),
    download_and_install_async as *const (),
    status as *const (),
    download_and_install_async as *const (),
    failed_count_result as *const (),
    failed_array_result as *const (),
    query_package_identifier as *const (),
    register as *const (),
    unregister as *const (),
    register as *const (),
    unregister as *const (),
    missing::<70> as *const (),
    acquire_license_for_durables_async as *const (),
    acquire_license_result as *const (),
    missing::<73> as *const (),
    missing::<74> as *const (),
    show_product_page_ui_async as *const (),
]);
