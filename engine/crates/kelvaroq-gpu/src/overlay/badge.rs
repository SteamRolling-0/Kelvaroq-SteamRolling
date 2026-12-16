// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod timing;

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::{ID3D12GraphicsCommandList, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

use super::design::dark;
use super::kit::{self, Surface};
use super::menu::font::{Font, Style};
use super::menu::icon::{self, Icon};
use super::panel::draw::{DrawList, Rect};
use super::panel::gpu::Buffer;
use super::panel::{Fonts, PAINTER, painter};
use timing::Timing;

const OPACITY: f32 = 0.82;
const MARGIN: f32 = 18.0;
const HEIGHT: f32 = 28.0;
const WORDS: &str = "Compiling shaders\u{2026} {0}";

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("KELVAROQ_SHADER_BADGE").is_ok_and(|v| v.trim() == "0"))
}

static ON: AtomicBool = AtomicBool::new(true);

pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

struct State {
    timing: Timing,
    shown_at: Option<Instant>,
}

static STATE: Mutex<State> = Mutex::new(State { timing: Timing::new(), shown_at: None });
static IDLE: AtomicBool = AtomicBool::new(true);
static ALPHA: AtomicU32 = AtomicU32::new(0);
static COUNT: AtomicU64 = AtomicU64::new(0);

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn held() -> Option<&'static str> {
    if crate::presentation::splash::showing() {
        Some("card")
    } else if super::curtain::holds() {
        Some("curtain")
    } else if super::menu_visible() {
        Some("menu")
    } else {
        None
    }
}

pub(crate) fn frame() {
    if !ON.load(Ordering::Relaxed) || !enabled() {
        if !IDLE.load(Ordering::Acquire) {
            let mut st = lock();
            st.timing.reset();
            hide(&mut st, Instant::now(), "off");
            IDLE.store(true, Ordering::Release);
        }
        return;
    }
    let pending = crate::pipeline::waited_for();
    if pending == 0 && IDLE.load(Ordering::Acquire) {
        return;
    }
    let why = held();
    let now = Instant::now();
    let mut st = lock();
    match st.timing.step(now, pending, why.is_none()) {
        Some(look) => {
            ALPHA.store(look.alpha.to_bits(), Ordering::Relaxed);
            COUNT.store(look.count, Ordering::Relaxed);
            if st.shown_at.is_none() {
                st.shown_at = Some(now);
                tracing::info!("shader badge: shown ({pending} pipelines to make)");
                super::set_shown(super::Place::Badge, true);
            }
        }
        None => hide(&mut st, now, why.unwrap_or("all made")),
    }
    IDLE.store(st.timing.idle(), Ordering::Release);
}

fn hide(st: &mut State, now: Instant, why: &str) {
    ALPHA.store(0f32.to_bits(), Ordering::Relaxed);
    if let Some(at) = st.shown_at.take() {
        super::set_shown(super::Place::Badge, false);
        tracing::info!("shader badge: gone after {:.1} s ({why})", now.saturating_duration_since(at).as_secs_f32());
    }
}

#[derive(Clone, PartialEq)]
struct Key {
    size: [u32; 2],
    scale: u32,
    text: String,
    count: u64,
    alpha: u8,
    right: bool,
}

struct Laid {
    key: Key,
    font: Arc<Font>,
    buffer: Arc<Buffer>,
    quads: usize,
}

struct Drawing {
    fonts: Fonts,
    laid: Option<Laid>,
    out: DrawList,
}

static DRAWING: Mutex<Option<Drawing>> = Mutex::new(None);

fn scale_for(height: u32) -> f32 {
    ((height as f32 / 1080.0 * 4.0).round() / 4.0).clamp(0.5, 4.0)
}

fn words() -> String {
    let words = super::perf::translated("shaders.compiling");
    if words == "shaders.compiling" { WORDS.to_owned() } else { words }
}

pub(super) fn record(
    host: &crate::host::Host,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    format: DXGI_FORMAT,
    size: [u32; 2],
) -> Option<Vec<Arc<Buffer>>> {
    if size[0] == 0 || size[1] == 0 {
        return None;
    }
    let alpha = f32::from_bits(ALPHA.load(Ordering::Relaxed));
    let mut drawing = DRAWING.lock().unwrap_or_else(|e| e.into_inner());
    let d = drawing.get_or_insert_with(|| Drawing { fonts: Fonts::default(), laid: None, out: DrawList::new() });
    let mut making = PAINTER.lock().unwrap_or_else(|e| e.into_inner());
    let painter = painter(&mut making, format)?;
    let pipeline = painter.pipeline(host, format)?;
    let (font, atlas) = d.fonts.at(scale_for(size[1]))?;
    if alpha <= 0.0 {
        return None;
    }
    let ease = 1.0 - (1.0 - alpha.min(1.0)).powi(3);
    let key = Key {
        size,
        scale: font.scale.to_bits(),
        text: words(),
        count: COUNT.load(Ordering::Relaxed),
        alpha: (ease * 255.0).round() as u8,
        right: super::CORNER.load(Ordering::Relaxed) == 2,
    };
    let fresh = d.laid.as_ref().is_some_and(|l| l.key == key && Arc::ptr_eq(&l.font, &font));
    if !fresh {
        let out = &mut d.out;
        out.clear();
        lay_out(out, &font, &key.text, key.count, size, key.right, f32::from(key.alpha) / 255.0);
        d.laid = painter.upload(host, &out.verts).map(|buffer| Laid { key, font: font.clone(), buffer, quads: out.quads() });
    }
    let laid = d.laid.as_ref()?;
    painter.draw(host, list, back, format, size, &pipeline, &atlas, font.width, &[(&*laid.buffer, laid.quads)]);
    Some(vec![atlas, laid.buffer.clone()])
}

fn lay_out(out: &mut DrawList, font: &Font, text: &str, count: u64, size: [u32; 2], right: bool, fade: f32) {
    let s = font.scale;
    let small = font.face(Style::Small);
    let count = count.to_string();
    let bar = (super::design::tokens::shape::TOAST_BAR * s).max(2.0).round();
    let (pad, mark, gap) = (11.0 * s, (15.0 * s).round(), 8.0 * s);
    let h = (HEIGHT * s).round();
    let w = (bar + pad + mark + gap + kit::sentence_width(font, Style::Small, text, &count) + pad).ceil();
    let margin = MARGIN * s;
    let slide = (1.0 - fade) * 6.0 * s;
    let x = if right { size[0] as f32 - margin - w } else { margin }.round();
    let y = (size[1] as f32 - margin - h + slide).round();
    let mid = y + h / 2.0;
    let start = out.verts.len();
    out.fade = fade;
    icon::draw(out, Icon::Loader, (x + bar + pad).round(), (mid - mark / 2.0).round(), mark, kit::ink(dark::AMBER, 1.0));
    let tx = x + bar + pad + mark + gap;
    kit::sentence(out, font, Style::Small, tx, mid + small.cap / 2.0, text, &count, kit::ink(dark::INK, 0.95), kit::ink(dark::AMBER, 1.0));
    let look = Surface { bar: Some(dark::AMBER), shadow: [12.0, 4.0, 0.4], ..Surface::TOAST };
    kit::body(out, start, Rect::new(x, y, w, h), s, OPACITY, fade, &look);
    out.fade = 1.0;
}
