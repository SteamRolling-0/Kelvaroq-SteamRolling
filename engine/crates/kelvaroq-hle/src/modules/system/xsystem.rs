// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use crate::modules::system::xgameruntime::{
    Guid, HRESULT, Interface, Methods, Object, add_ref, missing, put_string,
};

pub const PROVIDER: Guid = Guid::new(
    0xe349_bd1a,
    0xfc20,
    0x4e40,
    [0xb9, 0x9c, 0x41, 0x78, 0xcc, 0x6b, 0x40, 0x9f],
);

pub const IID: Guid = Guid::new(
    0x6fd7_1f09,
    0x7513,
    0x49f0,
    [0x89, 0xbc, 0xbf, 0xaf, 0x5d, 0xf6, 0xf8, 0x52],
);

pub const ANALYTICS_PROVIDER: Guid = Guid::new(
    0xb884_675d,
    0xb738,
    0x4a9c,
    [0x81, 0x5d, 0x9a, 0x9a, 0x1e, 0x0c, 0x6c, 0x9b],
);

const FIXED_CONSOLE_ID: &str = "00000000000000000000000000000000000001";
const RETAIL_SANDBOX: &str = "RETAIL";
const FIXED_DEVICE_ID: &str = "VkljdG9yeSBvZmZsaW5lIGRldmljZSBpZGVudGl0eSE=";

pub static OBJECT: Object = Object::new("system", &SYSTEM_METHODS);
pub static ANALYTICS_OBJECT: Object = Object::new("analytics", &ANALYTICS_METHODS);

pub const IID_2026: Guid = Guid::new(
    0x1861_cf2e,
    0xe18b,
    0x4834,
    [0xa9, 0xf5, 0xb4, 0xa4, 0xe6, 0xef, 0xb4, 0xcf],
);

pub const INTERFACES: &[Interface] = &[
    (PROVIDER, IID, &OBJECT),
    (PROVIDER, IID_2026, &OBJECT),
    (ANALYTICS_PROVIDER, ANALYTICS_PROVIDER, &ANALYTICS_OBJECT),
];

type This = *const Object;

extern "system" fn get_console_id(_: This, size: usize, buffer: *mut u8, used: *mut usize) -> HRESULT {
    put_string(FIXED_CONSOLE_ID, size, buffer, used)
}
extern "system" fn get_xbox_live_sandbox_id(_: This, size: usize, buffer: *mut u8, used: *mut usize) -> HRESULT {
    put_string(RETAIL_SANDBOX, size, buffer, used)
}
extern "system" fn get_app_specific_device_id(_: This, size: usize, buffer: *mut u8, used: *mut usize) -> HRESULT {
    put_string(FIXED_DEVICE_ID, size, buffer, used)
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XVersion {
    pub major: u16,
    pub minor: u16,
    pub build: u16,
    pub revision: u16,
}

#[repr(C)]
pub struct XSystemAnalyticsInfo {
    pub os: XVersion,
    pub hosting_os: XVersion,
    pub family: [u8; 64],
    pub form: [u8; 64],
}

const OS: XVersion = XVersion {
    major: 10,
    minor: 0,
    build: 22000,
    revision: 0,
};

fn padded_field(s: &str) -> [u8; 64] {
    let mut out = [0; 64];
    out[..s.len()].copy_from_slice(s.as_bytes());
    out
}

extern "system" fn get_analytics_info(_: This, out: *mut XSystemAnalyticsInfo) -> *mut XSystemAnalyticsInfo {
    let info = XSystemAnalyticsInfo {
        os: OS,
        hosting_os: OS,
        family: padded_field("Xbox"),
        form: padded_field(kelvaroq_gpu::device::console::current().name()),
    };
    unsafe { out.write(info) };
    out
}

static SYSTEM_METHODS: Methods<6> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    get_console_id as *const (),
    get_xbox_live_sandbox_id as *const (),
    get_app_specific_device_id as *const (),
]);

static ANALYTICS_METHODS: Methods<4> = Methods([
    missing::<0> as *const (),
    add_ref as *const (),
    add_ref as *const (),
    get_analytics_info as *const (),
]);

mod device_type {
    #![allow(non_snake_case)]

    use std::ffi::c_void;

    use kelvaroq_gpu::device::console::{self, Console};

    use crate::modules::storage::files::host;
    use crate::{HleModule, hle_export};

    type Key = *mut c_void;
    const HKEY_LOCAL_MACHINE: Key = 0xffff_ffff_8000_0002_u64 as Key;
    const KEY: &str = r"Software\Microsoft\Windows NT\CurrentVersion\OEM";
    const CONSOLE_MODE_VALUE: &str = "ConsoleMode";
    const ERROR_SUCCESS: u32 = 0;
    const ERROR_FILE_NOT_FOUND: u32 = 2;
    const ERROR_INVALID_PARAMETER: u32 = 87;
    const ERROR_MORE_DATA: u32 = 234;
    const REG_DWORD: u32 = 4;

    static OEM: u8 = 0;
    fn oem() -> Key {
        (&raw const OEM).cast_mut().cast()
    }

    pub(super) fn console_mode_value(console: Console) -> u32 {
        match console {
            Console::SeriesX => 0x64,
            Console::SeriesS => 0x60,
        }
    }

    fn is(text: *const u16, expected: &str) -> bool {
        if text.is_null() {
            return false;
        }
        let text = unsafe {
            let len = (0..).take_while(|&i| *text.add(i) != 0).count();
            String::from_utf16_lossy(std::slice::from_raw_parts(text, len))
        };
        text.eq_ignore_ascii_case(expected)
    }

    fn open(root: Key, sub: *const u16, out: *mut Key) -> Option<u32> {
        if root == oem() {
            return Some(ERROR_FILE_NOT_FOUND);
        }
        if root == HKEY_LOCAL_MACHINE && is(sub, KEY) && !out.is_null() {
            unsafe { out.write(oem()) };
            return Some(ERROR_SUCCESS);
        }
        None
    }

    pub extern "system" fn RegOpenKeyW(root: Key, sub: *const u16, out: *mut Key) -> u32 {
        open(root, sub, out).unwrap_or_else(|| {
            host!("advapi32.dll", "RegOpenKeyW": extern "system" fn(Key, *const u16, *mut Key) -> u32)(
                root, sub, out,
            )
        })
    }

    pub extern "system" fn RegOpenKeyExW(
        root: Key,
        sub: *const u16,
        options: u32,
        access: u32,
        out: *mut Key,
    ) -> u32 {
        open(root, sub, out).unwrap_or_else(|| {
            host!("advapi32.dll", "RegOpenKeyExW": extern "system" fn(
                Key, *const u16, u32, u32, *mut Key,
            ) -> u32)(root, sub, options, access, out)
        })
    }

    pub extern "system" fn RegQueryValueExW(
        key: Key,
        name: *const u16,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32 {
        if key != oem() {
            return host!("advapi32.dll", "RegQueryValueExW": extern "system" fn(
                Key, *const u16, *mut u32, *mut u32, *mut u8, *mut u32,
            ) -> u32)(key, name, reserved, kind, data, size);
        }
        if !is(name, CONSOLE_MODE_VALUE) {
            return ERROR_FILE_NOT_FOUND;
        }
        if !data.is_null() && size.is_null() {
            return ERROR_INVALID_PARAMETER;
        }
        unsafe {
            if !kind.is_null() {
                kind.write(REG_DWORD);
            }
            if size.is_null() {
                return ERROR_SUCCESS;
            }
            let room = size.read();
            size.write(4);
            if data.is_null() {
                return ERROR_SUCCESS;
            }
            if room < 4 {
                return ERROR_MORE_DATA;
            }
            data.cast::<u32>()
                .write_unaligned(console_mode_value(console::current()));
        }
        tracing::debug!(console = console::current().name(), "device type: read");
        ERROR_SUCCESS
    }

    pub extern "system" fn RegCloseKey(key: Key) -> u32 {
        if key == oem() {
            return ERROR_SUCCESS;
        }
        host!("advapi32.dll", "RegCloseKey": extern "system" fn(Key) -> u32)(key)
    }

    pub(crate) fn module() -> HleModule {
        HleModule {
            name: "device type",
            dlls: &["advapi32.dll", "api-ms-win-core-registry-*"],
            exports: vec![
                hle_export!(RegOpenKeyW),
                hle_export!(RegOpenKeyExW),
                hle_export!(RegQueryValueExW),
                hle_export!(RegCloseKey),
            ],
        }
    }

}
pub(crate) use device_type::module;
