// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::ID3D12Device;

use crate::submission::barriers::{GlobalBarrier, ORDER_ALL};

pub(crate) mod commands;
pub(crate) mod exposure;
pub(crate) mod load;

#[derive(Debug, PartialEq, Eq)]
struct Policy {
    sync: bool,
    watch: bool,
    recovering: bool,
}

static POLICY: OnceLock<Policy> = OnceLock::new();

const BATTLEMAGE: [u32; 2] = [0xe20b, 0xe20c];

const ALCHEMIST: [u32; 25] = [
    0x56a0, 0x56a1, 0x56a2, 0x56be, 0x56bf, 0x5690, 0x5691, 0x5692, 0x56a5, 0x56a6, 0x56b0, 0x56b1,
    0x56ba, 0x56bb, 0x56bc, 0x56bd, 0x5693, 0x5694, 0x5695, 0x56a3, 0x56a4, 0x56b2, 0x56b3, 0x5696,
    0x5697,
];

const ALCHEMIST_42: u32 = 0x56a1;

fn alchemist_asked(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_none_or(|v| v != "0")
}

fn model(device: u32, alchemist: bool) -> bool {
    BATTLEMAGE.contains(&device)
        || if alchemist {
            ALCHEMIST.contains(&device)
        } else {
            device == ALCHEMIST_42
        }
}

fn select(
    vendor: u32,
    device: u32,
    lost: bool,
    sync: bool,
    watch: bool,
    alchemist: bool,
) -> Option<Policy> {
    (vendor == 0x8086 && model(device, alchemist)).then_some(Policy {
        sync,
        watch,
        recovering: watch && lost,
    })
}

pub(crate) fn configure(vendor: u32, device: u32, lost: bool) {
    commands::configure(vendor);
    let sync = std::env::var_os("KELVAROQ_ARC_SYNC").is_some_and(|v| v == "1");
    let watch = std::env::var_os("KELVAROQ_ARC_RECOVERY").is_some_and(|v| v == "1");
    let alchemist = alchemist_asked(std::env::var_os("KELVAROQ_ARC_ALCHEMIST").as_deref());
    if let Some(selected) = select(vendor, device, lost, sync, watch, alchemist) {
        let policy = POLICY.get_or_init(|| selected);
        tracing::info!(
            target: "kelvaroq_gpu::host",
            ?policy,
            device = format_args!("{device:#06x}"),
            alchemist,
            "Arc submission policy (KELVAROQ_ARC_ALCHEMIST: every Alchemist unless 0)"
        );
    }
}

pub fn on_discrete_arc() -> bool {
    POLICY.get().is_some()
}

pub(super) fn inline_batches() -> bool {
    POLICY
        .get()
        .is_some_and(|p| p.recovering || (p.sync && crate::pipeline::prepare::recording_only()))
}

pub(super) fn copy_lists() -> bool {
    POLICY.get().is_some_and(|p| p.sync || p.recovering)
}

pub(crate) fn before_indirect(
    counted: bool,
    compute: bool,
    structures: bool,
) -> Option<GlobalBarrier> {
    (POLICY.get()?.sync && (counted || (compute && !structures))).then_some(ORDER_ALL)
}

pub(crate) fn after_dispatch(hash: &str) -> Option<GlobalBarrier> {
    (POLICY.get()?.sync && hash == "741447eb077ae6d3").then_some(ORDER_ALL)
}

pub(super) fn upload_failed(device: &ID3D12Device) {
    if POLICY.get().is_some_and(|p| p.watch) {
        mark_removal(device, super::removal::leave_dred_mark);
    }
}

fn mark_removal(device: &ID3D12Device, mark: impl FnOnce()) {
    static MARKED: OnceLock<()> = OnceLock::new();
    if MARKED.get().is_none()
        && let Err(reason) = unsafe { device.GetDeviceRemovedReason() }
    {
        MARKED.get_or_init(|| {
            mark();
            tracing::warn!(target: "kelvaroq_gpu::host", %reason, "Arc device lost during upload");
        });
    }
}
