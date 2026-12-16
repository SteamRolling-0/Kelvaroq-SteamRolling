// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(super) mod draw;
pub(crate) mod gpu;
pub(crate) mod pacing;
mod rates;
mod scale;
pub(crate) mod system;
pub(super) mod ui;
mod warning;
pub(super) mod words;

use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{ID3D12GraphicsCommandList, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

use super::menu::font::{self, Font};
use super::perf;
use crate::presentation::window::Script;
use draw::DrawList;
use gpu::{Buffer, Painter};
use system::Sample;

const FADE: Duration = Duration::from_millis(160);
const FADE_FROM_HIDDEN: f32 = 0.0;
const FADE_FROM_OTHER_VIEW: f32 = 0.55;

pub(super) enum Making {
    Not,
    Under(Receiver<Option<Painter>>),
    Made(Painter),
    Failed,
}

pub(super) static PAINTER: Mutex<Making> = Mutex::new(Making::Not);

pub(super) fn painter(making: &mut Making, format: DXGI_FORMAT) -> Option<&mut Painter> {
    if let Making::Under(receive) = making {
        match receive.try_recv() {
            Ok(Some(p)) => *making = Making::Made(p),
            Ok(None) | Err(TryRecvError::Disconnected) => *making = Making::Failed,
            Err(TryRecvError::Empty) => {}
        }
    }
    if let Making::Not = making {
        let (send, receive) = std::sync::mpsc::channel();
        let started = std::thread::Builder::new().name("kelvaroq-painter".into()).spawn(move || {
            let made = crate::host::host().and_then(|host| {
                let mut p = Painter::new(host)
                    .map_err(|e| tracing::warn!(error = %e, "overlay: no shaders, neither the panel nor the menu is drawn"))
                    .ok()?;
                p.pipeline(host, format);
                Some(p)
            });
            let _ = send.send(made);
        });
        *making = if started.is_ok() { Making::Under(receive) } else { Making::Failed };
    }
    match making {
        Making::Made(p) => Some(p),
        _ => None,
    }
}

pub(super) type Glyphs = (Arc<Font>, Arc<Buffer>);

#[derive(Default)]
pub(super) struct Fonts {
    have: Vec<Glyphs>,
    building: Option<((f32, Script), Receiver<Result<Glyphs, String>>)>,
    refused: Option<(f32, Script)>,
}

fn glyphs(scale: f32, script: Script) -> Result<Glyphs, String> {
    let font = font::build(scale, script).map_err(|e| e.to_string())?;
    tracing::info!(
        scale,
        ?script,
        height = font.pixels.len() / font.width.max(1) as usize,
        "overlay: the glyphs drawn"
    );
    let host = crate::host::host().ok_or("no host device")?;
    let atlas = gpu::atlas(host, &font).ok_or("no upload buffer for the atlas")?;
    Ok((Arc::new(font), Arc::new(atlas)))
}

impl Fonts {
    pub(super) fn at(&mut self, scale: f32) -> Option<Glyphs> {
        let script = crate::presentation::window::script();
        if let Some((at, receive)) = &self.building {
            match receive.try_recv() {
                Ok(Ok(glyphs)) => {
                    self.have.push(glyphs);
                    if self.have.len() > 2 {
                        self.have.remove(0);
                    }
                    self.building = None;
                }
                Ok(Err(e)) => {
                    tracing::warn!(error = %e, scale = at.0, script = ?at.1, "overlay: the glyphs could not be drawn");
                    self.refused = Some(*at);
                    self.building = None;
                }
                Err(TryRecvError::Disconnected) => self.building = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(found) = self
            .have
            .iter()
            .rev()
            .find(|(f, _)| f.scale == scale && f.script == script)
        {
            return Some(found.clone());
        }
        if self.building.is_none() && self.refused != Some((scale, script)) {
            let (send, receive) = std::sync::mpsc::channel();
            let started = std::thread::Builder::new()
                .name("kelvaroq-glyphs".into())
                .spawn(move || {
                    let _ = send.send(glyphs(scale, script));
                });
            if started.is_ok() {
                self.building = Some(((scale, script), receive));
            }
        }
        self.have
            .iter()
            .rev()
            .find(|(f, _)| f.script == script)
            .cloned()
    }
}

#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Default))]
struct Key {
    size: [u32; 2],
    advanced: bool,
    hidden: u8,
    revision: u64,
    per_second: [Option<u32>; 3],
    card: Option<u32>,
    opacity: u8,
    corner: usize,
    simple_top_center: bool,
    bench: Option<(u64, usize)>,
    scale: u8,
    fading: bool,
}

struct Laid {
    key: Key,
    font: Arc<Font>,
    sample: Arc<Sample>,
    buffer: Arc<Buffer>,
    quads: usize,
    graph: Option<ui::GraphAt>,
}

struct State {
    fonts: Fonts,
    view: Option<bool>,
    changed: Option<Instant>,
    fade_from: f32,
    graph_top: f32,
    unit: [f32; 2],
    laid: Option<Laid>,
    layout: DrawList,
    graph: DrawList,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

pub(super) fn record(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    size: [u32; 2],
) -> Option<Vec<Arc<Buffer>>> {
    let mut held = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let st = held.get_or_insert_with(|| State {
        fonts: Fonts::default(),
        view: None,
        changed: None,
        fade_from: FADE_FROM_HIDDEN,
        graph_top: 0.0,
        unit: scale::FIRST_UNIT,
        laid: None,
        layout: DrawList::new(),
        graph: DrawList::new(),
    });
    let now = Instant::now();
    let mut making = PAINTER.lock().unwrap_or_else(|e| e.into_inner());
    let Some(painter) = painter(&mut making, format) else {
        super::BLENDING.store(!matches!(*making, Making::Failed), std::sync::atomic::Ordering::Relaxed);
        return None;
    };
    super::BLENDING.store(true, std::sync::atomic::Ordering::Relaxed);
    let Some(sample) = system::latest() else {
        st.view = None;
        return None;
    };
    let factor = super::panel_scale();
    let advanced = perf::advanced();
    let bench = super::bench_runs();
    let band_scale = (!bench
        && !advanced
        && super::SIMPLE_TOP_CENTER.load(std::sync::atomic::Ordering::Relaxed))
    .then(|| scale::requested(size, sample.dpi, factor).clamp(0.5, 4.0))
    .filter(|&s| ui::band::fits(size, s));
    let scale = band_scale.unwrap_or_else(|| scale::scale_for(size, sample.dpi, factor, st.unit));
    let (font, atlas) = st.fonts.at(scale)?;
    let pipeline = painter.pipeline(host, format)?;
    if st.view != Some(advanced) {
        st.fade_from = if st.view.is_none() { FADE_FROM_HIDDEN } else { FADE_FROM_OTHER_VIEW };
        st.changed = Some(now);
        st.view = Some(advanced);
    }
    let t = st.changed.map_or(1.0, |at| (now.duration_since(at).as_secs_f32() / FADE.as_secs_f32()).min(1.0));
    let ease = 1.0 - (1.0 - t).powi(3);
    let fade = st.fade_from + (1.0 - st.fade_from) * ease;
    let (fps, frame_ms, displayed, revision) =
        perf::with_frames(|f| (f.fps, f.frame_ms, f.displayed, f.revision)).unwrap_or_default();
    let per_second = perf::per_second();
    let [card, _] = perf::card_time();
    let background = if advanced || super::bench_runs() {
        &super::OPACITY
    } else {
        &super::SIMPLE_OPACITY
    };
    let opacity = background.load(std::sync::atomic::Ordering::Relaxed);
    let key = Key {
        size,
        advanced,
        hidden: perf::hidden(),
        revision,
        per_second: per_second.map(|v| v.map(f32::to_bits)),
        card: card.map(f32::to_bits),
        opacity,
        corner: super::CORNER.load(std::sync::atomic::Ordering::Relaxed),
        simple_top_center: band_scale.is_some(),
        bench: bench.then(|| {
            (
                super::bench::revision(),
                super::BENCH_PLACE.load(std::sync::atomic::Ordering::Relaxed),
            )
        }),
        scale: (factor * 100.0).round() as u8,
        fading: t < 1.0,
    };
    let stale = st
        .laid
        .as_ref()
        .is_none_or(|l| l.key != key || !Arc::ptr_eq(&l.font, &font) || !Arc::ptr_eq(&l.sample, &sample));
    if key.fading || stale {
        let out = &mut st.layout;
        out.clear();
        let (rect, graph) = ui::corner(
            out,
            &ui::Inputs {
                font: &font,
                sample: &sample,
                info: system::info(),
                fps,
                frame_ms,
                displayed,
                per_second,
                card,
                advanced,
                hidden: key.hidden,
                output: (size[0], size[1]),
                opacity: f32::from(opacity) / 100.0,
                corner: key.corner,
                simple_top_center: key.simple_top_center,
                ease,
                fade,
            },
        );
        if !key.simple_top_center {
            st.unit = [rect.w / font.scale, rect.h / font.scale];
        }
        let quads = out.quads();
        st.laid = painter.upload(host, &out.verts).map(|buffer| Laid {
            key,
            font: font.clone(),
            sample: sample.clone(),
            buffer,
            quads,
            graph,
        });
    }
    let laid = st.laid.as_ref()?;
    let mut graph = None;
    if let Some(at) = laid.graph {
        let out = &mut st.graph;
        out.clear();
        out.fade = fade;
        let median = sample.pacing.map(|p| p.median_ms);
        let top = &mut st.graph_top;
        perf::with_frames(|f| ui::graph(out, &font, &sample.words, &f.times, at, f.frame_ms, median, top));
        if out.quads() > 0 {
            graph = painter.upload(host, &out.verts).map(|b| (b, out.quads()));
        }
    }
    let mut quads = vec![(&*laid.buffer, laid.quads)];
    if let Some((buffer, n)) = &graph {
        quads.push((&**buffer, *n));
    }
    painter.draw(host, list, back, format, size, &pipeline, &atlas, font.width, &quads);
    let mut kept = vec![atlas, laid.buffer.clone()];
    kept.extend(graph.map(|(b, _)| b));
    Some(kept)
}
