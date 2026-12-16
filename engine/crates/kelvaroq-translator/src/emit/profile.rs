// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Vendor {
    Other = 0,
    Nvidia = 1,
    Amd = 2,
    Intel = 3,
}

impl Vendor {
    pub const ALL: [Vendor; 4] = [Vendor::Other, Vendor::Nvidia, Vendor::Amd, Vendor::Intel];

    pub fn from_pci(id: u32) -> Vendor {
        match id {
            0x10DE => Vendor::Nvidia,
            0x1002 | 0x1022 => Vendor::Amd,
            0x8086 => Vendor::Intel,
            _ => Vendor::Other,
        }
    }

    pub fn parse(text: &str) -> Option<Vendor> {
        let t = text.trim().to_ascii_lowercase();
        match t.as_str() {
            "nvidia" => Some(Vendor::Nvidia),
            "amd" => Some(Vendor::Amd),
            "intel" => Some(Vendor::Intel),
            "other" => Some(Vendor::Other),
            hex => u32::from_str_radix(hex.strip_prefix("0x").unwrap_or(hex), 16).ok().map(Vendor::from_pci),
        }
    }

    fn code(self) -> u8 {
        self as u8
    }

    fn of_code(code: u8) -> Vendor {
        Vendor::ALL.get(usize::from(code)).copied().unwrap_or(Vendor::Other)
    }
}

static VENDOR: AtomicU8 = AtomicU8::new(0);

pub fn set_host_vendor(vendor: Vendor) {
    VENDOR.store(vendor.code(), Ordering::Relaxed);
}

pub fn host_vendor() -> Vendor {
    #[cfg(test)]
    if let Some(v) = TEST_VENDOR.get() {
        return v;
    }
    Vendor::of_code(VENDOR.load(Ordering::Relaxed))
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_VENDOR: std::cell::Cell<Option<Vendor>> = const { std::cell::Cell::new(None) };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HostProfile {
    pub vendor: Vendor,
    pub wave32: bool,
}

impl HostProfile {
    pub fn key(self) -> u8 {
        u8::from(self.wave32) | self.vendor.code() << 1
    }
}

pub fn host_profile() -> HostProfile {
    HostProfile {
        vendor: host_vendor(),
        wave32: super::host_uses_wave32(),
    }
}
