// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use crate::host::vendor_profile::{self, AMD, INTEL, Lever, NVIDIA};

pub const ONE_ROW: &str = "KELVAROQ_LATENCY_ONE_ROW";
pub const ANTI_LAG: &str = "KELVAROQ_ANTILAG2";
pub const XELL: &str = "KELVAROQ_XELL";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Row {
    Reflex,
    AntiLag,
    Xell,
}

impl Row {
    pub fn of_vendor(vendor: u32) -> Option<Self> {
        match vendor {
            NVIDIA => Some(Self::Reflex),
            AMD => Some(Self::AntiLag),
            INTEL => Some(Self::Xell),
            _ => None,
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Reflex => "panel.reflex",
            Self::AntiLag => "menu.antilag",
            Self::Xell => "menu.xell",
        }
    }

    pub fn help_key(self) -> &'static str {
        match self {
            Self::Reflex => "panel.help.reflex",
            Self::AntiLag => "menu.antilag.help",
            Self::Xell => "menu.xell.help",
        }
    }

    pub fn boost(self) -> bool {
        self != Self::AntiLag
    }

    pub fn own_switch(self) -> Option<&'static str> {
        match self {
            Self::Reflex => None,
            Self::AntiLag => Some(ANTI_LAG),
            Self::Xell => Some(XELL),
        }
    }
}

pub fn one_row() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| one_row_by(std::env::var(ONE_ROW).ok().as_deref()))
}

pub fn one_row_by(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub fn row() -> Option<Row> {
    Row::of_vendor(crate::host::made_vendor()?)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unarmed {
    Switched(&'static str),
    OnRequest(&'static str),
}

static REQUESTED: AtomicBool = AtomicBool::new(false);

pub fn set_requested(on: bool) {
    REQUESTED.store(on, Relaxed);
}

pub fn armed_by(
    row: Row,
    own: Option<&str>,
    requested: bool,
    profile: Option<&str>,
    vendor: u32,
) -> Result<(), Unarmed> {
    let Some(switch) = row.own_switch() else {
        return Ok(());
    };
    if Row::of_vendor(vendor) != Some(row) {
        return Err(Unarmed::OnRequest(switch));
    }
    match vendor_profile::asked(own) {
        Some(true) => Ok(()),
        Some(false) => Err(Unarmed::Switched(switch)),
        None if requested => Ok(()),
        None => match vendor_profile::state(Lever::VendorLatency, profile, vendor) {
            Some(true) => Ok(()),
            _ => Err(Unarmed::OnRequest(switch)),
        },
    }
}

fn armed_now(row: Row, vendor: u32) -> Result<(), Unarmed> {
    let own = row.own_switch().and_then(|s| std::env::var(s).ok());
    let profile = std::env::var(Lever::VendorLatency.switch()).ok();
    armed_by(
        row,
        own.as_deref(),
        REQUESTED.load(Relaxed),
        profile.as_deref(),
        vendor,
    )
}

pub fn anti_lag_armed() -> Result<(), Unarmed> {
    static ARMED: OnceLock<Result<(), Unarmed>> = OnceLock::new();
    *ARMED.get_or_init(|| armed_now(Row::AntiLag, crate::host::vendor()))
}

pub fn xell_armed() -> Result<(), Unarmed> {
    static ARMED: OnceLock<Result<(), Unarmed>> = OnceLock::new();
    *ARMED.get_or_init(|| {
        if one_row() {
            armed_now(Row::Xell, crate::host::vendor())
        } else {
            Err(Unarmed::Switched(ONE_ROW))
        }
    })
}

pub fn xell_unavailable() -> Option<&'static str> {
    super::framegen::xefg::low_latency::unavailable()
}

pub fn assignment(why: Unarmed) -> String {
    match why {
        Unarmed::Switched(switch) => format!("{switch}=0"),
        Unarmed::OnRequest(switch) => format!("{switch}=1"),
    }
}

pub fn level(row: Row, mode: u8) -> u8 {
    if mode >= 2 && !row.boost() {
        1
    } else {
        mode.min(2)
    }
}
