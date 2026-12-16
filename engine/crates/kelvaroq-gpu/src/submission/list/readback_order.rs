// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use crate::submission::barriers::{
    ACCESS_COMMON, ACCESS_COPY_DEST, ACCESS_COPY_SOURCE, GlobalBarrier, SYNC_ALL, SYNC_COPY,
    layout_permits,
};

pub(super) fn for_layout(layout: u32) -> Option<[GlobalBarrier; 2]> {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    let enabled = *ENABLED.get_or_init(|| {
        let value = std::env::var_os("KELVAROQ_READBACK_COMMON_ORDER");
        let on = enabled_by(value.as_deref().and_then(std::ffi::OsStr::to_str));
        tracing::info!("readback: KELVAROQ_READBACK_COMMON_ORDER={}", u8::from(on));
        on
    });
    plan(layout, enabled)
}

fn enabled_by(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

fn plan(layout: u32, enabled: bool) -> Option<[GlobalBarrier; 2]> {
    if !enabled
        || !layout_permits(layout, ACCESS_COPY_SOURCE)
        || !layout_permits(layout, ACCESS_COPY_DEST)
    {
        return None;
    }
    Some([
        GlobalBarrier {
            sync: [SYNC_ALL, SYNC_COPY],
            access: [ACCESS_COMMON; 2],
        },
        GlobalBarrier {
            sync: [SYNC_COPY, SYNC_ALL],
            access: [ACCESS_COMMON; 2],
        },
    ])
}
