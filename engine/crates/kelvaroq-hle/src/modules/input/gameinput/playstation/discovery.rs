// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::LazyLock;

use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData, HidD_GetAttributes,
    HidD_GetFeature, HidD_GetHidGuid, HidD_GetPreparsedData, HidD_GetSerialNumberString,
    HidP_GetCaps,
};
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

use super::super::dualsense;
use super::{DONGLE, Sony};

fn fallback(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

pub(super) struct Device<H> {
    pub handle: H,
    pub pad: Sony,
    pub product: u16,
    pub bluetooth: bool,
    pub reports: Reports,
    pub mac: Option<[u8; 6]>,
    pub firmware: Option<u16>,
}

pub(super) struct Reports {
    pub input: Vec<u8>,
    pub output: usize,
    pub input_only: bool,
    feature: Vec<u8>,
}

impl Reports {
    pub fn keep_reading(&mut self, device: &impl Collection, pad: Sony) -> bool {
        if self.input_only {
            device.ids().and_then(|(v, p)| Sony::of(v, p)) == Some(pad)
        } else {
            device.feature(pad.full_reports_feature(), &mut self.feature)
        }
    }
}

pub(super) trait Collection {
    fn ids(&self) -> Option<(u16, u16)>;
    fn caps(&self) -> Option<HIDP_CAPS>;
    fn feature(&self, id: u8, buffer: &mut [u8]) -> bool;
    fn serial(&self) -> Option<[u8; 6]>;
}

pub(super) fn open(path: &[u16]) -> Option<Device<OwnedHandle>> {
    static FALLBACK: LazyLock<bool> =
        LazyLock::new(|| fallback(std::env::var("KELVAROQ_PS_HID_FALLBACK").ok().as_deref()));
    let name = String::from_utf16_lossy(path);
    let wide = LazyLock::new(|| {
        let mut wide = path.to_vec();
        wide.push(0);
        wide
    });
    discover(&name, *FALLBACK, |access| {
        let raw = unsafe {
            CreateFileW(
                wide.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            )
        };
        if raw == INVALID_HANDLE_VALUE {
            return None;
        }
        Some(unsafe { OwnedHandle::from_raw_handle(raw) })
    })
}

fn discover<H: Collection>(
    path: &str,
    fallback: bool,
    mut open: impl FnMut(u32) -> Option<H>,
) -> Option<Device<H>> {
    let path = path.to_ascii_lowercase();
    let service = path.contains("{00001124-");
    let (handle, writable) = if let Some((vendor, product)) = ids_in_path(&path) {
        Sony::of(vendor, product)?;
        match open(GENERIC_READ | GENERIC_WRITE) {
            Some(handle) => (handle, true),
            None if fallback => (open(GENERIC_READ)?, false),
            None => return None,
        }
    } else {
        if !fallback || !service {
            return None;
        }
        let (vendor, product) = open(0)?.ids()?;
        Sony::of(vendor, product)?;
        (open(GENERIC_READ)?, false)
    };
    let (vendor, product) = handle.ids()?;
    let pad = Sony::of(vendor, product)?;
    let caps = handle.caps()?;
    let input = usize::from(caps.InputReportByteLength);
    let bluetooth = service
        || input > 64
        || (fallback && (path.contains("vid&") || (pad == Sony::DualSense && input == 10)));
    if input == 0 {
        return None;
    }
    let mut feature = vec![0; usize::from(caps.FeatureReportByteLength)];
    let calibrated =
        writable && !feature.is_empty() && handle.feature(pad.full_reports_feature(), &mut feature);
    if !calibrated {
        let gamepad = caps.UsagePage == 1 && matches!(caps.Usage, 4 | 5);
        if !fallback || !gamepad || product == DONGLE || input < 10 {
            return None;
        }
        tracing::debug!(
            pad = pad.name(),
            bluetooth,
            writable,
            feature_bytes = feature.len(),
            "PlayStation pad: reading input without calibration"
        );
    }
    let mac = if !calibrated || (bluetooth && pad == Sony::DualShock4) {
        handle.serial()
    } else {
        handle
            .feature(pad.pairing_feature(), &mut feature)
            .then(|| mac(&feature))
            .flatten()
    };
    let firmware = if calibrated
        && pad == Sony::DualSense
        && handle.feature(dualsense::FIRMWARE_REPORT, &mut feature)
    {
        dualsense::firmware(&feature)
    } else {
        None
    };
    let reports = Reports {
        input: vec![0; input],
        feature,
        output: if calibrated {
            usize::from(caps.OutputReportByteLength)
        } else {
            0
        },
        input_only: !calibrated,
    };
    Some(Device {
        handle,
        pad,
        product,
        bluetooth,
        reports,
        mac,
        firmware,
    })
}

impl Collection for OwnedHandle {
    fn ids(&self) -> Option<(u16, u16)> {
        let mut attrs = HIDD_ATTRIBUTES {
            Size: size_of::<HIDD_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        unsafe { HidD_GetAttributes(self.as_raw_handle(), &mut attrs) }
            .then_some((attrs.VendorID, attrs.ProductID))
    }

    fn caps(&self) -> Option<HIDP_CAPS> {
        let mut data = 0;
        if !unsafe { HidD_GetPreparsedData(self.as_raw_handle(), &mut data) } {
            return None;
        }
        let mut caps = HIDP_CAPS::default();
        let status = unsafe { HidP_GetCaps(data, &mut caps) };
        unsafe { HidD_FreePreparsedData(data) };
        (status == HIDP_STATUS_SUCCESS).then_some(caps)
    }

    fn feature(&self, id: u8, buffer: &mut [u8]) -> bool {
        buffer.fill(0);
        let Some(first) = buffer.first_mut() else {
            return false;
        };
        *first = id;
        unsafe {
            HidD_GetFeature(
                self.as_raw_handle(),
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
            )
        }
    }

    fn serial(&self) -> Option<[u8; 6]> {
        let mut serial = [0u16; 128];
        let ok = unsafe {
            HidD_GetSerialNumberString(
                self.as_raw_handle(),
                serial.as_mut_ptr().cast(),
                size_of_val(&serial) as u32,
            )
        };
        let end = serial.iter().position(|&c| c == 0).unwrap_or(serial.len());
        ok.then(|| serial_mac(&String::from_utf16_lossy(&serial[..end])))
            .flatten()
    }
}

fn ids_in_path(path: &str) -> Option<(u16, u16)> {
    let hex = |key: &str| -> Option<u16> {
        let at = path.find(key)? + key.len();
        u16::from_str_radix(path.get(at..at + 4)?, 16).ok()
    };
    let vendor = hex("vid_").or_else(|| hex("vid&0002"))?;
    let product = hex("pid_").or_else(|| hex("pid&"))?;
    Some((vendor, product))
}

impl Sony {
    fn full_reports_feature(self) -> u8 {
        match self {
            Sony::DualShock4 => 0x02,
            Sony::DualSense => 0x05,
        }
    }

    fn pairing_feature(self) -> u8 {
        match self {
            Sony::DualShock4 => 0x12,
            Sony::DualSense => 0x09,
        }
    }
}

fn mac(pairing: &[u8]) -> Option<[u8; 6]> {
    let mac: [u8; 6] = pairing.get(1..7)?.try_into().ok()?;
    (mac != [0; 6]).then_some(mac)
}

fn serial_mac(serial: &str) -> Option<[u8; 6]> {
    let digits: Vec<u8> = serial
        .bytes()
        .filter(|c| !matches!(c, b':' | b'-'))
        .map(|c| char::from(c).to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    if digits.len() != 12 {
        return None;
    }
    let mut mac = [0u8; 6];
    for (byte, pair) in mac.iter_mut().rev().zip(digits.chunks(2)) {
        *byte = pair[0] << 4 | pair[1];
    }
    (mac != [0; 6]).then_some(mac)
}

pub(super) fn hid_paths() -> Vec<Vec<u16>> {
    let mut paths = Vec::new();
    unsafe {
        let mut guid = std::mem::zeroed();
        HidD_GetHidGuid(&mut guid);
        let set = SetupDiGetClassDevsW(
            &guid,
            std::ptr::null(),
            std::ptr::null_mut(),
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        );
        if set == INVALID_HANDLE_VALUE as isize {
            return paths;
        }
        for index in 0.. {
            let mut interface = SP_DEVICE_INTERFACE_DATA {
                cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
                ..std::mem::zeroed()
            };
            if SetupDiEnumDeviceInterfaces(set, std::ptr::null(), &guid, index, &mut interface) == 0
            {
                break;
            }
            let mut size = 0;
            SetupDiGetDeviceInterfaceDetailW(
                set,
                &interface,
                std::ptr::null_mut(),
                0,
                &mut size,
                std::ptr::null_mut(),
            );
            if size == 0 {
                continue;
            }
            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            let detail = buffer
                .as_mut_ptr()
                .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            (*detail).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(
                set,
                &interface,
                detail,
                size,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ) == 0
            {
                continue;
            }
            let start = std::ptr::addr_of!((*detail).DevicePath).cast::<u16>();
            let room = (size as usize
                - std::mem::offset_of!(SP_DEVICE_INTERFACE_DETAIL_DATA_W, DevicePath))
                / 2;
            let wide = std::slice::from_raw_parts(start, room);
            let end = wide.iter().position(|&c| c == 0).unwrap_or(room);
            paths.push(wide[..end].to_vec());
        }
        SetupDiDestroyDeviceInfoList(set);
    }
    paths
}
