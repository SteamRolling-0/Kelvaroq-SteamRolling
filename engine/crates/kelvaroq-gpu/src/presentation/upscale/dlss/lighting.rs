// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::{Kind, history, succeeded};
use crate::host::HostList;
use crate::presentation::framegen::dlssfg::Dispatched;
use crate::presentation::upscale::rr;

pub(in crate::presentation::upscale) mod pass;

pub(super) struct Filter(Option<Box<Mutex<State>>>);

#[derive(Default)]
struct State {
    pass: Option<pass::Pass>,
    previous: Option<history::Sample>,
    motion: bool,
    failed: bool,
    runs: u64,
    reused: u64,
}

fn standard(kind: Kind, flags: u32, negated: bool) -> bool {
    kind == Kind::Super
        && flags == (super::FFX_HDR | super::FFX_DEPTH_INVERTED | super::FFX_AUTO_EXPOSURE)
        && !negated
}

fn allowed(value: Option<&str>, kind: Kind, flags: u32, negated: bool) -> bool {
    value.map(str::trim) == Some("1") && standard(kind, flags, negated)
}

fn motion_on(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off")
    )
}

fn motion_allowed(
    value: Option<&str>,
    kind: Kind,
    flags: u32,
    negated: bool,
    continuous: bool,
) -> bool {
    !continuous && motion_on(value) && standard(kind, flags, negated)
}

fn motion_reset(reset: u8, swapped: bool, discard: bool, generating: bool) -> bool {
    reset == 1 && !swapped && discard && !generating
}

struct Plan {
    delta: Option<[f32; 2]>,
    projection: Option<history::Reprojection>,
}

fn plan(
    motion: bool,
    discard: bool,
    now: &mut history::Sample,
    before: Option<&history::Sample>,
) -> Option<Plan> {
    let projection = if motion {
        match now.motion_step(before) {
            history::MotionStep::Wait => return None,
            history::MotionStep::Seed => None,
            history::MotionStep::Project(view) => Some(view),
        }
    } else {
        None
    };
    let delta = history_delta(discard && projection.is_none(), now, before);
    Some(Plan { delta, projection })
}

pub(super) struct Inputs<'a> {
    pub textures: [&'a ID3D12Resource; 3],
    pub dispatch: &'a Dispatched,
    pub flags: u32,
    pub reset: u8,
    pub swapped: bool,
    pub optional: [bool; 3],
    pub pre_exposure: f32,
}

impl Filter {
    pub(super) fn new(kind: Kind, flags: u32, negated: bool) -> Self {
        static SWITCH: OnceLock<Option<String>> = OnceLock::new();
        let value = SWITCH.get_or_init(|| std::env::var("KELVAROQ_DLSS_LIGHTING_FILTER").ok());
        let active = allowed(value.as_deref(), kind, flags, negated);
        static MOTION: OnceLock<Option<String>> = OnceLock::new();
        let value = MOTION.get_or_init(|| {
            let value = std::env::var("KELVAROQ_DLSS_MOTION_LIGHTING").ok();
            tracing::info!(
                on = motion_on(value.as_deref()),
                continuous_history = history::requested(),
                "DLSS: motion lighting on by default (KELVAROQ_DLSS_MOTION_LIGHTING=0 turns it off)"
            );
            value
        });
        let motion =
            !active && motion_allowed(value.as_deref(), kind, flags, negated, history::requested());
        if active || motion {
            tracing::info!(active, motion, "DLSS: temporal lighting filter requested");
        }
        Self((active || motion).then(|| {
            Box::new(Mutex::new(State {
                motion,
                ..State::default()
            }))
        }))
    }

    pub(super) fn evaluate(
        &self,
        list: &HostList,
        inputs: &Inputs<'_>,
        discard: bool,
        sample: impl FnOnce() -> Option<history::Sample>,
        evaluate: impl FnOnce(*mut c_void, bool) -> u32,
    ) -> u32 {
        let original = inputs.textures[0].as_raw();
        let Some(slot) = &self.0 else {
            return evaluate(original, false);
        };
        let mut state = slot.lock().unwrap_or_else(|e| e.into_inner());
        let eligible = !state.motion
            || motion_reset(
                inputs.reset,
                inputs.swapped,
                discard,
                crate::presentation::framegen::xefg::asked(),
            );
        let Some(mut now) = (!state.failed && eligible && compatible(inputs))
            .then(sample)
            .flatten()
        else {
            state.previous = None;
            return evaluate(original, false);
        };
        let motion = state.motion;
        let Some(Plan {
            mut delta,
            projection,
        }) = plan(motion, discard, &mut now, state.previous.as_ref())
        else {
            let result = evaluate(original, false);
            state.previous = succeeded(result).then_some(now);
            return result;
        };
        let size = inputs.dispatch.render;
        if state.pass.as_ref().is_none_or(|p| p.size != size) {
            delta = None;
            state.previous = None;
            let bytes = u64::from(size[0]) * u64::from(size[1]) * 24;
            if !rr::keeps_spare(bytes) {
                return evaluate(original, false);
            }
            match pass::Pass::new(size) {
                Ok(p) => state.pass = Some(p),
                Err(error) => {
                    state.failed = true;
                    tracing::warn!(%error, "DLSS: lighting filter unavailable");
                    return evaluate(original, false);
                }
            }
        }
        let Some(pass) = state.pass.as_mut() else {
            return evaluate(original, false);
        };
        let result = match pass.record(list, inputs.textures, delta, projection) {
            Ok(_) if motion && delta.is_none() => evaluate(original, false),
            Ok(filtered) => evaluate(filtered, delta.is_some()),
            Err(error) => {
                state.failed = true;
                state.previous = None;
                tracing::warn!(%error, "DLSS: lighting filter stopped");
                return evaluate(original, false);
            }
        };
        state.previous = succeeded(result).then_some(now);
        state.runs += 1;
        state.reused += u64::from(delta.is_some());
        if state.runs == 1 || state.runs.is_multiple_of(120) {
            tracing::info!(
                runs = state.runs,
                reprojected = state.reused,
                motion,
                ?size,
                "DLSS: lighting filter"
            );
        }
        result
    }
}

pub(super) fn history_delta(
    discard: bool,
    now: &history::Sample,
    before: Option<&history::Sample>,
) -> Option<[f32; 2]> {
    let before = before?;
    if discard || !now.adjacent(before) {
        return None;
    }
    Some(std::array::from_fn(|i| now.jitter[i] - before.jitter[i]))
}

fn without_rr_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = without_rr(std::env::var("KELVAROQ_DLSS_FILTER_WITHOUT_RR").ok().as_deref());
        tracing::info!(
            on,
            "DLSS: the lighting filter answers Super Resolution while Ray Reconstruction is asked for and not running \
             (KELVAROQ_DLSS_FILTER_WITHOUT_RR=0 turns it off)"
        );
        on
    })
}

fn without_rr(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

fn held_off_by_rr(asked: bool, without: bool) -> bool {
    asked && !without
}

fn compatible(inputs: &Inputs<'_>) -> bool {
    let d = inputs.dispatch;
    inputs.reset <= 1
        && history::standard_dispatch(
            inputs.flags,
            inputs.pre_exposure,
            inputs.optional,
            crate::presentation::framegen::dlssfg::requested(),
        )
        && !held_off_by_rr(rr::asked(), without_rr_on())
        && !d.vectors_at_output
        && !d.vectors_jittered
        && d.depth_inverted
        && d.render[0] <= 2560
        && d.render[1] <= 1440
        && view_formats(
            inputs.textures.map(|t| {
                unsafe { t.GetDesc() }
            }),
            d.render,
        )
        .is_some()
}

pub(in crate::presentation::upscale) fn view_formats(desc: [D3D12_RESOURCE_DESC; 3], size: [u32; 2]) -> Option<[DXGI_FORMAT; 3]> {
    if size.contains(&0)
        || desc.iter().any(|d| {
            d.Dimension != D3D12_RESOURCE_DIMENSION_TEXTURE2D
                || d.DepthOrArraySize != 1
                || d.SampleDesc.Count != 1
                || d.Width != u64::from(size[0])
                || d.Height != size[1]
                || d.Flags.0 & D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE.0 != 0
        })
    {
        return None;
    }
    let depth = match desc[1].Format {
        DXGI_FORMAT_R32G8X24_TYPELESS => DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_R32_FLOAT => DXGI_FORMAT_R32_FLOAT,
        _ => return None,
    };
    if !matches!(
        desc[0].Format,
        DXGI_FORMAT_R16G16B16A16_FLOAT | DXGI_FORMAT_R16G16B16A16_TYPELESS
    ) || !matches!(
        desc[2].Format,
        DXGI_FORMAT_R16G16_FLOAT | DXGI_FORMAT_R16G16_TYPELESS
    ) {
        return None;
    }
    Some([
        DXGI_FORMAT_R16G16B16A16_FLOAT,
        depth,
        DXGI_FORMAT_R16G16_FLOAT,
    ])
}

impl Inputs<'_> {
    pub(super) fn trace(
        &self,
        kind: Kind,
        discard: bool,
        mask: bool,
        reprojected: bool,
        result: u32,
    ) {
        static TRACE: OnceLock<bool> = OnceLock::new();
        if !*TRACE
            .get_or_init(|| std::env::var("KELVAROQ_DLSS_LIGHTING_TRACE").as_deref() == Ok("1"))
        {
            return;
        }
        let d = self.dispatch;
        let phase = history::phase_of(d).map_or(-1, |(i, _)| i as i32);
        let [color, depth, motion] = self.textures.map(|t| {
            unsafe { t.GetDesc().Format.0 }
        });
        tracing::info!(
            frame = crate::submission::frame::current(),
            ok = succeeded(result),
            rr = kind == Kind::Reconstruction,
            render = format_args!("{}x{}", d.render[0], d.render[1]),
            output = format_args!("{}x{}", d.upscale[0], d.upscale[1]),
            color,
            depth,
            motion,
            phase,
            scale_x = d.vectors_scale[0],
            scale_y = d.vectors_scale[1],
            jitter_x = d.jitter[0],
            jitter_y = d.jitter[1],
            reactive = self.optional[1],
            mask,
            composition = self.optional[2],
            reset = self.reset,
            discard,
            reprojected,
            "DLSS: lighting inputs"
        );
    }
}
