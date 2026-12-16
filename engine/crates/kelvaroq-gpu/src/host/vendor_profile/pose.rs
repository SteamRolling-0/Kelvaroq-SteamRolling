// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use windows::Win32::Graphics::Dxgi::DXGI_ADAPTER_DESC1;

use super::{AMD, INTEL, Maker, NAVI_48, NVIDIA};

pub(crate) const SWITCH: &str = "KELVAROQ_VENDOR_AS";

const NAVI_21: u32 = 0x73bf;
const NAVI_31: u32 = 0x744c;
const RTX_5080: u32 = 0x2c02;
const ARC_B580: u32 = 0xe20b;

fn usual(vendor: u32) -> Option<u32> {
    match vendor {
        AMD => Some(NAVI_31),
        NVIDIA => Some(RTX_5080),
        INTEL => Some(ARC_B580),
        _ => None,
    }
}

pub(crate) fn asked(value: Option<&str>) -> Option<(u32, u32)> {
    let value = value?.trim().to_ascii_lowercase();
    let (maker, chip) = match value.split_once(':') {
        Some((maker, chip)) => (maker.trim(), Some(chip.trim())),
        None => (value.as_str(), None),
    };
    let hex = |s: &str| {
        u32::from_str_radix(s.strip_prefix("0x").unwrap_or(s), 16)
            .ok()
            .filter(|&id| id != 0 && id <= 0xffff)
    };
    let vendor = match maker {
        "" => return None,
        "amd" => AMD,
        "nvidia" => NVIDIA,
        "intel" => INTEL,
        id => hex(id)?,
    };
    let device = match chip {
        None => usual(vendor)?,
        Some("rdna2") if vendor == AMD => NAVI_21,
        Some("rdna3") if vendor == AMD => NAVI_31,
        Some("rdna4") if vendor == AMD => NAVI_48,
        Some(id) => hex(id)?,
    };
    Some((vendor, device))
}

pub(crate) fn pose() -> Option<(u32, u32)> {
    static POSE: OnceLock<Option<(u32, u32)>> = OnceLock::new();
    *POSE.get_or_init(|| {
        let value = std::env::var(SWITCH).ok();
        let pose = asked(value.as_deref());
        if pose.is_none()
            && let Some(value) = value.as_deref().map(str::trim).filter(|v| !v.is_empty())
        {
            tracing::warn!(
                target: "kelvaroq_gpu::host",
                "vendor profile: {SWITCH}={value} not understood (amd, nvidia, intel, amd:rdna2, amd:rdna3, \
                 amd:rdna4, or <vendor>:<device> in hex): the real card's profile"
            );
        }
        pose
    })
}

pub(crate) fn posed(vendor: u32, device: u32) -> (u32, u32) {
    posed_in(pose(), vendor, device)
}

pub(crate) fn posed_in(pose: Option<(u32, u32)>, vendor: u32, device: u32) -> (u32, u32) {
    pose.unwrap_or((vendor, device))
}

pub(crate) fn posed_description(mut desc: DXGI_ADAPTER_DESC1) -> DXGI_ADAPTER_DESC1 {
    (desc.VendorId, desc.DeviceId) = posed(desc.VendorId, desc.DeviceId);
    desc
}

pub(crate) fn line(pose: (u32, u32), real_vendor: u32) -> String {
    format!(
        "vendor profile: SIMULATED, {} [{:04x}:{:04x}] posed on a card of vendor [{real_vendor:04x}] ({SWITCH}, a \
         test's switch, unset by default): every rule by maker or chip follows the posed card; the adapter's \
         choice, the wave width, the makers' runtimes (DLSS, Streamline, Reflex, Frame Warp, Anti-Lag 2, XeLL, \
         XeFG, Ray Regeneration), the driver's version and memory budget keep the real card; the real driver \
         compiles and runs the posed maker's programs",
        Maker::of(pose.0).name(),
        pose.0,
        pose.1
    )
}
