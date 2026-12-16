// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Why {
    pub id: &'static str,
    pub ngx_result: Option<u32>,
    pub init_result: Option<i32>,
    pub gave_up_at_s: Option<u64>,
    pub sl_result: Option<i32>,
}

impl Why {
    pub const fn of(id: &'static str) -> Why {
        Why {
            id,
            ngx_result: None,
            init_result: None,
            gave_up_at_s: None,
            sl_result: None,
        }
    }
}

pub const REASON_IDS: [&str; 16] = [
    "not_asked",
    "no_camera_hook",
    "ngx_not_ready",
    "hags_off",
    "ngx_no_capabilities",
    "driver_too_old",
    "ngx_unavailable",
    "route_failed",
    "ffx_missing",
    "ffx_no_framegen",
    "route_blocks_fsr",
    "gave_up_no_fence",
    "gave_up_no_textures",
    "gave_up_list_not_run",
    "gave_up_failures",
    "gave_up_ngx_refused",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refused {
    pub why: Why,
    pub text: String,
}

pub(crate) fn refused(why: Why, text: impl Into<String>) -> Refused {
    Refused {
        why,
        text: text.into(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GiveUp {
    NoFence,
    NoTextures,
    ListNotRun,
    Failures,
    NgxRefused(u32),
}

impl GiveUp {
    pub(crate) fn why(self, at_s: u64) -> Why {
        let (id, ngx_result) = match self {
            GiveUp::NoFence => ("gave_up_no_fence", None),
            GiveUp::NoTextures => ("gave_up_no_textures", None),
            GiveUp::ListNotRun => ("gave_up_list_not_run", None),
            GiveUp::Failures => ("gave_up_failures", None),
            GiveUp::NgxRefused(result) => ("gave_up_ngx_refused", Some(result)),
        };
        Why {
            ngx_result,
            gave_up_at_s: Some(at_s),
            ..Why::of(id)
        }
    }
}

pub(crate) fn reason_of(
    hags_off: bool,
    gave_up: Option<Why>,
    route: Option<Why>,
    prepared: Option<Result<(), Why>>,
) -> Option<Why> {
    let found = gave_up.or(route).or(match prepared {
        Some(Ok(())) => None,
        Some(Err(why)) => Some(why),
        None => Some(Why::of("not_asked")),
    });
    if hags_off && found.is_some() {
        return Some(Why::of("hags_off"));
    }
    found
}
