// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::camera::turned;
use super::feature::{Evaluation, Feature, Part};
use super::predict::{Limits, Predictor, Source};
use super::{Held, Standing, Unavailable};
use crate::host::{Host, HostList, transition};
use crate::submission::barriers::{ACCESS_SHADER_RESOURCE, bracket, record_textures};

const READ: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATES(
    D3D12_RESOURCE_STATE_COPY_SOURCE.0 | D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE.0,
);
const INPUT_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;

const LEAST_TURN: f64 = 0.01 * std::f64::consts::PI / 180.0;

const REPORT_EVERY: Duration = Duration::from_secs(5);

pub(crate) struct Shown<'a> {
    pub(crate) texture: &'a Arc<crate::textures::resource::HostTexture>,
    pub(crate) size: [u32; 2],
    pub(crate) format: DXGI_FORMAT,
    pub(crate) one_plane: bool,
    pub(crate) generating: bool,
}

#[derive(Default)]
struct Counts {
    warped: u64,
    held: [u64; 4],
    still: u64,
    cuts: u64,
    no_frame: u64,
    mouse: u64,
    stick: u64,
    turned_deg: f64,
    most_deg: f64,
    age_ms: f64,
}

struct Texture {
    texture: ID3D12Resource,
    size: [u32; 2],
    format: DXGI_FORMAT,
}

#[derive(Default)]
struct State {
    predictor: Predictor,
    feature: Option<Feature>,
    refused: Option<String>,
    input: Option<Texture>,
    output: Option<Texture>,
    margin: ([u32; 2], u32),
    counts: Counts,
    since: Option<Instant>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn state() -> MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn availability() -> Result<&'static super::runtime::Checked, (Unavailable, String)> {
    if crate::presentation::upscale::dlss::ngx().is_none() {
        return Err((
            Unavailable::NoNgx,
            "NGX is not ready on this card (no DLSS)".to_owned(),
        ));
    }
    if !crate::presentation::framegen::dlssfg::camera_known() {
        return Err((
            Unavailable::NoCamera,
            "no hook for this build's camera records".to_owned(),
        ));
    }
    if let Some(why) = state().as_ref().and_then(|s| s.refused.clone()) {
        return Err((Unavailable::Refused, why));
    }
    super::runtime::runtime().map_err(|(why, words)| (why, words.to_owned()))
}

pub(crate) fn record(host: &Host, list: &HostList, shown: &Shown<'_>) -> Option<ID3D12Resource> {
    if !super::setting() {
        super::input::want(false);
        super::stand(Standing::Off);
        return None;
    }
    let runtime = match availability() {
        Ok(runtime) => runtime,
        Err((why, words)) => {
            super::input::want(false);
            unavailable_once(why, &words);
            super::stand(Standing::Unavailable(why));
            return None;
        }
    };
    super::input::want(true);
    let mut guard = state();
    let s = guard.get_or_insert_with(State::default);
    s.report();
    if shown.generating {
        return s.held(Held::FrameGeneration);
    }
    let frame = crate::presentation::framegen::dlssfg::take_for_warp();
    let bare = crate::presentation::framegen::hudless::take(
        &shown.texture.texture,
        shown.one_plane,
        shown.size,
        shown.format,
        "Frame Warp",
    );
    if crate::overlay::menu_visible() {
        s.predictor = Predictor::default();
        return s.held(Held::Menu);
    }
    let Ok(frame) = frame else {
        s.counts.no_frame += 1;
        super::stand(Standing::Ready);
        return None;
    };
    if shown.one_plane && bare.is_none() {
        return s.held(Held::Interface);
    }
    if !writable(&host.device, shown.format) {
        return s.held(Held::Format);
    }
    let now = super::input::mark();
    let limits = Limits {
        reach: f64::from(super::reach()) / 10.0 * std::f64::consts::PI / 180.0,
        stick_pitch: stick_pitch(),
        stick_guard: stick_guard(),
    };
    let pred = s
        .predictor
        .predict(&frame.pose, &frame.mark, &now, frame.reset, limits);
    if pred.cut {
        s.counts.cuts += 1;
    }
    let size_turned = pred.turn[0].hypot(pred.turn[1]);
    if size_turned < LEAST_TURN {
        s.counts.still += 1;
        super::stand(Standing::Ready);
        return None;
    }
    let target = turned(&frame.pose, pred.turn[0], pred.turn[1]);
    let passes = match super::edges::passes(&host.device) {
        Ok(p) => p,
        Err(why) => return s.refuse(why.to_owned()),
    };
    let margin = match super::edges() {
        super::Edges::Mirror => s.margin(
            shown.size,
            super::edges::margin_for(
                limits.reach,
                frame.pose.fov,
                f64::from(frame.aspect),
                shown.size[0],
            ),
        ),
        super::Edges::Stretch => 0,
    };
    let outer = [shown.size[0] + 2 * margin, shown.size[1] + 2 * margin];
    let like = unsafe { shown.texture.texture.GetDesc() };
    let (Some(input), Some(output)) = (
        s.texture_in(like, true, outer, shown.format, INPUT_REST),
        s.texture_in(like, false, shown.size, shown.format, READ),
    ) else {
        return s.held(Held::Format);
    };
    if s.feature.is_none() {
        match Feature::new() {
            Ok(f) => s.feature = Some(f),
            Err(why) => return s.refuse(why),
        }
    }
    let raw: &ID3D12GraphicsCommandList = &list.list;
    let made = s.feature.as_mut().map_or_else(
        || Err("no feature".to_owned()),
        |f| f.made_for(raw, shown.size),
    );
    match made {
        Ok(false) => {}
        Ok(true) => {
            if let Err(why) = super::runtime::loaded_is_checked(runtime) {
                return s.refuse(why);
            }
            tracing::info!(
                width = shown.size[0],
                height = shown.size[1],
                runtime = %runtime.path.display(),
                version = runtime.version,
                edges = super::edges().word(),
                reach_deg = f64::from(super::reach()) / 10.0,
                "frame warp (Reflex 2): NGX feature 15 created"
            );
        }
        Err(why) => return s.refuse(why),
    }
    crate::diag::card_time::own(list, "layer: Frame Warp");
    let (there, back) = bracket(shown.texture, ACCESS_SHADER_RESOURCE);
    let source = bare.as_ref().map_or(&shown.texture.texture, |b| &b.texture);
    let on = super::edges::On {
        device: &host.device,
        list: raw,
    };
    let picture = super::edges::Frame {
        size: shown.size,
        format: shown.format,
    };
    unsafe {
        record_textures(raw, &there);
        raw.ResourceBarrier(&[transition(
            &input,
            INPUT_REST,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
        )]);
    }
    passes.pad(&on, source, &input, picture, margin);
    unsafe {
        raw.ResourceBarrier(&[
            transition(&input, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, INPUT_REST),
            transition(&output, READ, D3D12_RESOURCE_STATE_UNORDERED_ACCESS),
        ]);
    }
    let evaluation = Evaluation {
        colour: Part {
            texture: &input,
            rect: [margin, margin, shown.size[0], shown.size[1]],
        },
        depth: Part {
            texture: &frame.depth,
            rect: [0, 0, frame.depth_size[0], frame.depth_size[1]],
        },
        output: Part {
            texture: &output,
            rect: [0, 0, shown.size[0], shown.size[1]],
        },
        depth_inverted: frame.depth_inverted,
        drawn: &frame.pose,
        shown: &target,
    };
    let evaluated = s.feature.as_mut().map_or_else(
        || Err("no feature".to_owned()),
        |f| f.evaluate(raw, &evaluation),
    );
    if evaluated.is_ok()
        && let Some(bare) = &bare
    {
        unsafe { raw.ResourceBarrier(&[uav(&output)]) };
        passes.restore(&on, &bare.texture, &shown.texture.texture, &output, picture);
    }
    unsafe {
        raw.ResourceBarrier(&[transition(
            &output,
            D3D12_RESOURCE_STATE_UNORDERED_ACCESS,
            READ,
        )]);
        record_textures(raw, &back);
    }
    crate::diag::card_time::own(list, "layer: the present's copy");
    list.keep(&input);
    list.keep(&output);
    list.hold(Box::new(frame.keep.clone()));
    if let Some(bare) = bare {
        list.hold(Box::new(bare));
    }
    if let Err(why) = evaluated {
        return s.refuse(why);
    }
    let c = &mut s.counts;
    c.warped += 1;
    match pred.source {
        Some(Source::Mouse) => c.mouse += 1,
        Some(Source::Stick) => c.stick += 1,
        None => {}
    }
    let deg = size_turned.to_degrees();
    c.turned_deg += deg;
    c.most_deg = c.most_deg.max(deg);
    c.age_ms += pred.age.as_secs_f64() * 1000.0;
    super::stand(Standing::Warping);
    Some(output)
}

pub(crate) fn before_resize() {
    if let Some(s) = state().as_mut() {
        if let Some(f) = s.feature.as_mut() {
            f.release();
        }
        s.input = None;
        s.output = None;
    }
}

fn uav(resource: &ID3D12Resource) -> D3D12_RESOURCE_BARRIER {
    let same = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
    let mut barrier = transition(resource, same, same);
    barrier.Type = D3D12_RESOURCE_BARRIER_TYPE_UAV;
    barrier
}

fn writable(device: &ID3D12Device, format: DXGI_FORMAT) -> bool {
    !matches!(
        format,
        DXGI_FORMAT_R8G8B8A8_UNORM_SRGB | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB
    ) && crate::presentation::upscale::sharpen::supports_sample_and_store(device, format)
}

fn stick_pitch() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_FRAME_WARP_PITCH").is_ok_and(|v| v.trim() == "1"))
}

fn stick_guard() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("KELVAROQ_FRAME_WARP_STICK_GUARD")
            .ok()
            .is_none_or(|v| v.trim() != "0")
    })
}

fn unavailable_once(why: Unavailable, words: &str) {
    static SAID: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    let bit = 1u8 << (why as u8);
    if SAID.fetch_or(bit, std::sync::atomic::Ordering::Relaxed) & bit == 0 {
        tracing::warn!(
            reason = why.word(),
            "frame warp (Reflex 2): not available, frames are shown as drawn: {words}"
        );
    }
}

impl State {
    fn held(&mut self, why: Held) -> Option<ID3D12Resource> {
        self.counts.held[why as usize] += 1;
        super::stand(Standing::Held(why));
        None
    }

    fn refuse(&mut self, why: String) -> Option<ID3D12Resource> {
        tracing::warn!(
            "frame warp (Reflex 2): refused, frames are shown as drawn from now on: {why}"
        );
        self.refused = Some(why);
        super::stand(Standing::Unavailable(Unavailable::Refused));
        None
    }

    fn margin(&mut self, size: [u32; 2], needed: u32) -> u32 {
        if self.margin.0 != size {
            self.margin = (size, 0);
        }
        self.margin.1 = self.margin.1.max(needed);
        self.margin.1
    }

    fn texture_in(
        &mut self,
        like: D3D12_RESOURCE_DESC,
        input: bool,
        size: [u32; 2],
        format: DXGI_FORMAT,
        rest: D3D12_RESOURCE_STATES,
    ) -> Option<ID3D12Resource> {
        let slot = if input {
            &mut self.input
        } else {
            &mut self.output
        };
        if let Some(t) = slot
            .as_ref()
            .filter(|t| t.size == size && t.format == format)
        {
            return Some(t.texture.clone());
        }
        let mut desc = like;
        desc.Width = u64::from(size[0]);
        desc.Height = size[1];
        desc.Format = format;
        desc.Alignment = 0;
        desc.MipLevels = 1;
        desc.DepthOrArraySize = 1;
        desc.SampleDesc = DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        };
        desc.Layout = D3D12_TEXTURE_LAYOUT_UNKNOWN;
        desc.Flags = D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS;
        let made = crate::presentation::framegen::dlssfg::texture(&desc, rest)?;
        *slot = Some(Texture {
            texture: made.clone(),
            size,
            format,
        });
        Some(made)
    }

    fn report(&mut self) {
        let now = Instant::now();
        let since = *self.since.get_or_insert(now);
        if now.duration_since(since) < REPORT_EVERY {
            return;
        }
        self.since = Some(now);
        let c = std::mem::take(&mut self.counts);
        let mean = |sum: f64| {
            if c.warped == 0 {
                0.0
            } else {
                sum / c.warped as f64
            }
        };
        tracing::info!(
            warped = c.warped,
            by_mouse = c.mouse,
            by_stick = c.stick,
            still = c.still,
            cuts = c.cuts,
            without_inputs = c.no_frame,
            held_generation = c.held[Held::FrameGeneration as usize],
            held_menu = c.held[Held::Menu as usize],
            held_interface = c.held[Held::Interface as usize],
            held_format = c.held[Held::Format as usize],
            turn_mean_deg = format_args!("{:.3}", mean(c.turned_deg)),
            turn_most_deg = format_args!("{:.3}", c.most_deg),
            input_age_mean_ms = format_args!("{:.1}", mean(c.age_ms)),
            "frame warp (Reflex 2): telemetry, the last {} s",
            REPORT_EVERY.as_secs()
        );
    }
}
