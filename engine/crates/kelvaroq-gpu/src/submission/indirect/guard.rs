// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::host::HostList;
use crate::host::vendor_profile::{self, Lever};
use crate::submission::barriers::{
    ACCESS_INDIRECT_ARGUMENT, ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS, GlobalBarrier,
    SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT,
};

const DISPATCH: u32 = 2;

pub(crate) const BEFORE: GlobalBarrier = GlobalBarrier {
    sync: [
        SYNC_COMPUTE_SHADING,
        SYNC_COMPUTE_SHADING | SYNC_EXECUTE_INDIRECT,
    ],
    access: [
        ACCESS_UNORDERED_ACCESS,
        ACCESS_SHADER_RESOURCE | ACCESS_INDIRECT_ARGUMENT,
    ],
};

pub(crate) static OFF: AtomicBool = AtomicBool::new(false);

static ON: OnceLock<bool> = OnceLock::new();

#[cfg(test)]
pub(crate) static CARD_FOR_TESTS: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0);

#[cfg(test)]
pub(crate) static CALLS: [std::sync::atomic::AtomicU32; 2] =
    [const { std::sync::atomic::AtomicU32::new(0) }; 2];

pub(crate) fn wanted(value: Option<&str>, vendor: u32) -> bool {
    vendor_profile::state(Lever::IndirectGuard, value, vendor) == Some(true)
}

pub(crate) fn decided() -> bool {
    if let Some(&on) = ON.get() {
        return on;
    }
    let value = std::env::var("KELVAROQ_INDIRECT_GUARD").ok();
    let Some(vendor) = crate::host::made_profile_vendor() else {
        return wanted(value.as_deref(), 0);
    };
    #[cfg(test)]
    let vendor = match CARD_FOR_TESTS.load(Relaxed) {
        0 => vendor,
        other => other,
    };
    *ON.get_or_init(|| {
        let on = wanted(value.as_deref(), vendor);
        OFF.store(!on, Relaxed);
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            vendor = %format!("{vendor:#06x}"),
            "indirect guard: {} ({})",
            if on {
                "a barrier ahead of compute and counted executions, dispatch records bounded"
            } else {
                "off"
            },
            if vendor_profile::asked(value.as_deref()).is_some() {
                "KELVAROQ_INDIRECT_GUARD set"
            } else {
                "auto: on Radeon cards, off on the others; KELVAROQ_INDIRECT_GUARD=0 or 1 decides"
            }
        );
        on
    })
}

pub(crate) fn guard(
    list: &HostList,
    (kind, stride, max): (u32, u32, u32),
    records: (&ID3D12Resource, u64),
    count: Option<(&ID3D12Resource, u64)>,
    in_parts: bool,
    ordered: bool,
) -> Option<(ID3D12Resource, u64)> {
    #[cfg(test)]
    CALLS[0].fetch_add(1, Relaxed);
    if !decided() {
        return None;
    }
    let dispatch = kind == DISPATCH;
    if !ordered && (dispatch || count.is_some()) {
        #[cfg(feature = "diagnostics")]
        list.note_op(|| format!("wait (ours, indirect guard): global {}", BEFORE.text()));
        list.list7.global_barrier(BEFORE);
        #[cfg(test)]
        CALLS[1].fetch_add(1, Relaxed);
    }
    if !dispatch || in_parts {
        return None;
    }
    let spec = (kind, stride, max);
    let bytes = super::check_record_layout(spec, records.1, count.map(|(_, at)| at))?;
    let (clamp, budget) = (super::clamp()?, list.budget()?);
    let (scratch, at) = list.indirect_slot(bytes)?;
    let how = super::FLAG_GUARDED;
    super::clamp_with_barrier(
        list,
        clamp,
        (&scratch, at),
        budget,
        records,
        count,
        spec,
        how,
    )
    .then_some((scratch, at))
}
