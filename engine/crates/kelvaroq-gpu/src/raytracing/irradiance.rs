// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use crate::submission::barriers::{GlobalBarrier, ORDER_ALL};

pub(crate) const GATHER_WITH_FAR: &str = "b58eb3ca6ee46427";
pub(crate) const PRIMARY_WITH_FAR: &str = "3592426e3e9142d8";

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct GatherBarriers {
    pub(crate) before: Option<GlobalBarrier>,
    pub(crate) after: Option<GlobalBarrier>,
}

fn affected_vendor(vendor: u32) -> bool {
    matches!(vendor, 0x1002 | 0x8086)
}

fn extend_ordering() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_RT_GATHER_ALL").is_some_and(|v| v == "1"))
}

fn enabled(setting: Option<&str>, automatic: bool) -> bool {
    match setting.map(str::trim) {
        Some("0") => false,
        Some("1") => true,
        _ => automatic,
    }
}

pub(super) fn ordering(
    vendor: u32,
    device: u32,
    extend: bool,
    gather: Option<&str>,
    primary: Option<&str>,
) -> [bool; 2] {
    let both = extend && affected_vendor(vendor);
    let [by_chip, isolated_chip] = crate::host::vendor_profile::rt_gathers(vendor, device);
    let regular = enabled(gather, both || by_chip)
        || (gather.map(str::trim) == Some("auto+rdna3")
            && crate::pipeline::is_rdna3(vendor, device));
    let isolate = both || (regular && isolated_chip);
    [regular, enabled(primary, isolate)]
}

fn requested() -> [bool; 2] {
    static ON: OnceLock<[bool; 2]> = OnceLock::new();
    *ON.get_or_init(|| {
        let (vendor, device) = crate::host::profile_card();
        let gather = std::env::var("KELVAROQ_RT_GATHER_BARRIER").ok();
        let primary = std::env::var("KELVAROQ_RT_PRIMARY_ISOLATE").ok();
        let [regular, isolate] = ordering(
            vendor,
            device,
            extend_ordering(),
            gather.as_deref(),
            primary.as_deref(),
        );
        tracing::info!(
            on = regular,
            "host ray tracing: regular gather barriers on [{vendor:04x}:{device:04x}] \
             (KELVAROQ_RT_GATHER_BARRIER)"
        );
        tracing::info!(
            on = isolate,
            "host ray tracing: primary gather isolation on [{vendor:04x}:{device:04x}] \
             (KELVAROQ_RT_PRIMARY_ISOLATE)"
        );
        [regular, isolate]
    })
}

pub(crate) fn recover(setting: Option<&str>, vendor: u32, lost: bool) -> bool {
    lost && affected_vendor(vendor) && setting.map(str::trim) == Some("1")
}

fn recovery_requested() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let (vendor, device) = crate::host::profile_card();
        let lost = crate::host::lost_before();
        let setting = std::env::var("KELVAROQ_RT_GATHER_RECOVERY").ok();
        let on = recover(setting.as_deref(), vendor, lost);
        tracing::info!(
            on,
            lost,
            "host ray tracing: separate gather uploads on [{vendor:04x}:{device:04x}] \
             (KELVAROQ_RT_GATHER_RECOVERY)"
        );
        on
    })
}

fn live_gather(hash: &str, traces: bool) -> bool {
    traces && matches!(hash, PRIMARY_WITH_FAR | GATHER_WITH_FAR)
}

pub(crate) fn prepare(list: &crate::host::HostList, hash: &str, traces: bool) -> GatherBarriers {
    if live_gather(hash, traces) && recovery_requested() {
        list.require_gather_recovery();
    }
    indirect_barriers(hash, traces, || requested()[0], || requested()[1])
}

pub(super) fn indirect_barriers(
    hash: &str,
    traces: bool,
    gather: impl FnOnce() -> bool,
    primary: impl FnOnce() -> bool,
) -> GatherBarriers {
    if traces && hash == PRIMARY_WITH_FAR && primary() {
        return GatherBarriers {
            before: Some(ORDER_ALL),
            after: Some(ORDER_ALL),
        };
    }
    gather_barriers(hash, traces, gather)
}

fn gather_barriers(hash: &str, traces: bool, on: impl FnOnce() -> bool) -> GatherBarriers {
    if !live_gather(hash, traces) || !on() {
        return GatherBarriers::default();
    }
    GatherBarriers {
        before: Some(ORDER_ALL),
        after: (hash == GATHER_WITH_FAR).then_some(ORDER_ALL),
    }
}
