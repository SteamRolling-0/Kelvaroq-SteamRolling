// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use Setting::{Auto, Off, On};

use crate::pipeline::AmdArch;

pub(crate) const AMD: u32 = 0x1002;

pub(crate) const INTEL: u32 = 0x8086;

pub(crate) const NVIDIA: u32 = 0x10de;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Maker {
    Amd,
    Intel,
    Nvidia,
    Other,
}

impl Maker {
    pub(crate) fn of(vendor: u32) -> Self {
        match vendor {
            AMD => Self::Amd,
            INTEL => Self::Intel,
            NVIDIA => Self::Nvidia,
            _ => Self::Other,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Amd => "amd",
            Self::Intel => "intel",
            Self::Nvidia => "nvidia",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Setting {
    On,
    Off,
    Auto,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Lever {
    AmdHeapFirst,
    AmdKillExit,
    AmdUavCoherence,
    AmdRoots,
    AmdCompilerGuard,
    AmdSkipUnbuilt,
    Dred,
    SendEarly,
    IndirectGuard,
    HeapReleaseThread,
    EvacuationApart,
    BarrierBracketInto,
    StagePublishOrder,
    SubmitHelps,
    PrecompileDriverBgFree,
    VendorLatency,
    ArcDred,
    ArcExposureWait,
    ArcTableAtomics,
    RtDropUnbuilt,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Row {
    pub(crate) lever: Lever,
    pub(crate) switch: &'static str,
    pub(crate) amd: Setting,
    pub(crate) intel: Setting,
    pub(crate) nvidia: Setting,
    pub(crate) other: Setting,
}

const fn row(lever: Lever, switch: &'static str, columns: [Setting; 4]) -> Row {
    Row {
        lever,
        switch,
        amd: columns[0],
        intel: columns[1],
        nvidia: columns[2],
        other: columns[3],
    }
}

#[rustfmt::skip]
pub(crate) const TABLE: [Row; 20] = [
    row(Lever::AmdHeapFirst, "KELVAROQ_AMD_HEAP_FIRST", [On, On, On, On]),
    row(Lever::AmdKillExit, "KELVAROQ_AMD_KILL_EXIT", [On, On, On, On]),
    row(Lever::AmdUavCoherence, "KELVAROQ_AMD_UAV_COHERENCE", [Off, Off, Off, Off]),
    row(Lever::AmdRoots, "KELVAROQ_AMD_ROOTS", [On, On, On, On]),
    row(Lever::AmdCompilerGuard, "KELVAROQ_AMD_COMPILER_GUARD", [On, On, On, On]),
    row(Lever::AmdSkipUnbuilt, "KELVAROQ_AMD_SKIP_UNBUILT", [On, On, On, On]),
    row(Lever::Dred, "KELVAROQ_D3D12_DRED", [Auto, Auto, Auto, Auto]),
    row(Lever::SendEarly, "KELVAROQ_SEND_EARLY", [Off, Off, Off, Off]),
    row(Lever::IndirectGuard, "KELVAROQ_INDIRECT_GUARD", [Off, Off, Off, Off]),
    row(Lever::HeapReleaseThread, "KELVAROQ_HEAP_RELEASE_THREAD", [On, On, On, On]),
    row(Lever::EvacuationApart, "KELVAROQ_EVACUATION_APART", [On, On, On, On]),
    row(Lever::BarrierBracketInto, "KELVAROQ_BARRIER_BRACKET_INTO", [On, On, On, On]),
    row(Lever::StagePublishOrder, "KELVAROQ_STAGE_PUBLISH_ORDER", [On, On, On, On]),
    row(Lever::SubmitHelps, "KELVAROQ_SUBMIT_HELPS", [On, On, On, On]),
    row(Lever::PrecompileDriverBgFree, "KELVAROQ_PRECOMPILE_DRIVER_BG_FREE", [Off, On, On, On]),
    row(Lever::VendorLatency, "KELVAROQ_VENDOR_LATENCY_DEFAULT", [Off, Off, Auto, Auto]),
    row(Lever::ArcDred, "KELVAROQ_ARC_DRED", [Off, On, Off, Off]),
    row(Lever::ArcExposureWait, "KELVAROQ_ARC_EXPOSURE_WAIT", [Off, On, Off, Off]),
    row(Lever::ArcTableAtomics, "KELVAROQ_ARC_TABLE_ATOMICS", [Off, On, Off, Off]),
    row(Lever::RtDropUnbuilt, "KELVAROQ_RT_DROP_UNBUILT", [On, Off, Off, Off]),
];

impl Lever {
    fn row(self) -> &'static Row {
        TABLE
            .iter()
            .find(|r| r.lever == self)
            .expect("every lever has a row in the table")
    }

    pub(crate) fn switch(self) -> &'static str {
        self.row().switch
    }
}

pub(crate) const TRIAL_SWITCH: &str = "KELVAROQ_AMD_TRIAL";

pub(crate) const TRIAL_LEVERS: [Lever; 11] = [
    Lever::AmdHeapFirst,
    Lever::AmdKillExit,
    Lever::AmdUavCoherence,
    Lever::AmdRoots,
    Lever::AmdCompilerGuard,
    Lever::AmdSkipUnbuilt,
    Lever::HeapReleaseThread,
    Lever::EvacuationApart,
    Lever::BarrierBracketInto,
    Lever::StagePublishOrder,
    Lever::SubmitHelps,
];

const TRIAL_DIALECT: u16 = 0b000_0011_1111;
const TRIAL_MEMORY: u16 = 0b111_1100_0000;

pub(crate) fn trial_of(value: Option<&str>) -> Option<u16> {
    let value = value?.trim();
    if value.is_empty() {
        return None;
    }
    let mut on = 0u16;
    for word in value.split([',', ';', ' ', '\t']).filter(|w| !w.is_empty()) {
        let word = word.to_ascii_uppercase();
        let word = word.strip_prefix("KELVAROQ_").unwrap_or(&word);
        on |= match word {
            "43" | "NONE" | "0" => 0,
            "DIALECT" => TRIAL_DIALECT,
            "MEMORY" => TRIAL_MEMORY,
            "ALL" => TRIAL_DIALECT | TRIAL_MEMORY,
            _ => {
                let place = word
                    .parse::<usize>()
                    .ok()
                    .filter(|n| (1..=TRIAL_LEVERS.len()).contains(n));
                let by_name = || {
                    TRIAL_LEVERS
                        .iter()
                        .position(|l| l.switch().strip_prefix("KELVAROQ_") == Some(word))
                };
                1 << (place.map(|n| n - 1).or_else(by_name)?)
            }
        };
    }
    Some(on)
}

fn trial() -> Option<u16> {
    static TRIAL: OnceLock<Option<u16>> = OnceLock::new();
    *TRIAL.get_or_init(|| trial_of(std::env::var(TRIAL_SWITCH).ok().as_deref()))
}

pub(crate) fn default_for(lever: Lever, vendor: u32) -> Setting {
    default_in(lever, vendor, trial())
}

pub(crate) fn default_in(lever: Lever, vendor: u32, trial: Option<u16>) -> Setting {
    if Maker::of(vendor) == Maker::Amd
        && let Some(on) = trial
        && let Some(k) = TRIAL_LEVERS.iter().position(|&l| l == lever)
    {
        return if on & 1 << k != 0 { On } else { Off };
    }
    let row = lever.row();
    match Maker::of(vendor) {
        Maker::Amd => row.amd,
        Maker::Intel => row.intel,
        Maker::Nvidia => row.nvidia,
        Maker::Other => row.other,
    }
}

pub(crate) fn asked(value: Option<&str>) -> Option<bool> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "0" | "off" => Some(false),
        "1" | "on" => Some(true),
        _ => None,
    }
}

pub(crate) fn state(lever: Lever, value: Option<&str>, vendor: u32) -> Option<bool> {
    state_in(lever, value, vendor, trial())
}

pub(crate) fn state_in(
    lever: Lever,
    value: Option<&str>,
    vendor: u32,
    trial: Option<u16>,
) -> Option<bool> {
    asked(value).or(match default_in(lever, vendor, trial) {
        On => Some(true),
        Off => Some(false),
        Auto => None,
    })
}

const NAVI_48: u32 = 0x7550;

pub(crate) mod pose;
pub(crate) use pose::{posed, posed_description};

/// The ray tracing gathers' ordering by default on a card of PCI vendor `vendor` and device
/// `device`: `[regular, isolate]`, the barriers around the live gathers
/// (`KELVAROQ_RT_GATHER_BARRIER`) and the primary gather's isolation, a full barrier before and
/// after it (`KELVAROQ_RT_PRIMARY_ISOLATE`). Both on RDNA 2 and RDNA 3: an RX 7900 GRE lost its
/// card on the primary gather's indirect execution with both off, in test.41 and test.43, the
/// dispatch after it inside the same barriers. RDNA 4: the barriers, the isolation on Navi 48
/// only. Intel, every chip: both. The same driver defect on Arc: with both off the device hangs
/// (`DXGI_ERROR_DEVICE_HUNG`) within a second of the first indirect primary gather, on entering
/// the world, the losses of the 43 to the 45. Older AMD chips and other makers: none.
pub(crate) fn rt_gathers(vendor: u32, device: u32) -> [bool; 2] {
    if vendor == INTEL {
        return [true, true];
    }
    if vendor != AMD {
        return [false, false];
    }
    match crate::pipeline::amd_arch(device) {
        AmdArch::Rdna2 | AmdArch::Rdna3 => [true, true],
        AmdArch::Rdna4 => [true, device == NAVI_48],
        AmdArch::Gcn | AmdArch::Rdna1 | AmdArch::Unknown => [false, false],
    }
}

static VENDOR: OnceLock<u32> = OnceLock::new();

pub(crate) fn settle(real: u32) {
    let vendor = posed(real, 0).0;
    let settled = *VENDOR.get_or_init(|| vendor);
    if settled != vendor {
        tracing::warn!(
            target: "kelvaroq_gpu::host",
            "vendor profile: the device is made on a card of vendor {vendor:#06x}, the profile follows {settled:#06x}, \
             read before the device"
        );
    }
    static SAID: OnceLock<()> = OnceLock::new();
    SAID.get_or_init(|| {
        tracing::info!(target: "kelvaroq_gpu::host", "{}", line(settled, |name| std::env::var(name).ok()));
        if let Some(pose) = pose::pose() {
            tracing::warn!(target: "kelvaroq_gpu::host", "{}", pose::line(pose, real));
        }
    });
}

pub(crate) fn vendor() -> u32 {
    *VENDOR.get_or_init(|| posed(super::adapter::device_vendor(), 0).0)
}

pub(crate) fn line(vendor: u32, value: impl Fn(&str) -> Option<String>) -> String {
    let asked_trial = value(TRIAL_SWITCH).filter(|v| !v.trim().is_empty());
    let trial = trial_of(asked_trial.as_deref());
    let levers: Vec<String> = TABLE
        .iter()
        .map(|row| {
            let value = value(row.switch);
            let shown = match state_in(row.lever, value.as_deref(), vendor, trial) {
                Some(true) => "1",
                Some(false) => "0",
                None => "auto",
            };
            let set = if asked(value.as_deref()).is_some() {
                "*"
            } else {
                ""
            };
            format!("{}={shown}{set}", row.switch)
        })
        .collect();
    let trial = match (Maker::of(vendor), asked_trial, trial) {
        (Maker::Amd, Some(asked), Some(_)) => format!(" trial {TRIAL_SWITCH}={}", asked.trim()),
        (Maker::Amd, Some(asked), None) => {
            format!(
                " trial {TRIAL_SWITCH}={} not understood, no trial",
                asked.trim()
            )
        }
        _ => String::new(),
    };
    let simulated = value(pose::SWITCH)
        .filter(|v| pose::asked(Some(v.as_str())).is_some())
        .map(|v| format!(" SIMULATED ({}={})", pose::SWITCH, v.trim()))
        .unwrap_or_default();
    format!(
        "vendor profile: {} [{vendor:#06x}]{simulated}{trial} ({}; a switch set to 0 or 1, marked *, wins over the profile)",
        Maker::of(vendor).name(),
        levers.join(" ")
    )
}
