// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::{ID3D12GraphicsCommandList, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

use super::design::dark;
use super::kit::{self, Surface};
use super::menu::font::{Font, Mark, Style};
use super::panel::draw::{DrawList, Rect};
use super::panel::gpu::Buffer;
use super::panel::{Fonts, PAINTER, painter};

const SHOWN_FOR: Duration = Duration::from_secs(8);
const AGAIN: Duration = Duration::from_secs(3);
const FADE_IN: Duration = Duration::from_millis(250);
const FADE_OUT: Duration = Duration::from_millis(600);
const SETTLE: Duration = Duration::from_secs(6);
const WORLD_DRAWS: u64 = super::curtain::WORLD_DRAWS;
const BREAK_FRAMES: u32 = 10;
const WIDEST: f32 = 520.0;
const LINES: usize = 2;
const TOP: f32 = 26.0;
const OPACITY: f32 = 0.92;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub id: String,
    pub version: String,
    pub texts: Vec<(String, String)>,
}

pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("KELVAROQ_NOTICES").is_ok_and(|v| v.trim() == "0"))
}

pub fn on_shown(f: fn(&str)) {
    let _ = ON_SHOWN.set(f);
}

static ON_SHOWN: OnceLock<fn(&str)> = OnceLock::new();

pub(crate) fn pick<'a>(texts: &'a [(String, String)], code: &str) -> Option<&'a str> {
    let primary = |c: &str| c.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    let usable = |t: &&(String, String)| !t.1.trim().is_empty();
    let exact = |c: &str| texts.iter().filter(usable).find(|(l, _)| l.eq_ignore_ascii_case(c));
    let near = |c: &str| texts.iter().filter(usable).find(|(l, _)| primary(l.as_str()) == primary(c));
    exact(code)
        .or_else(|| near(code))
        .or_else(|| exact("en"))
        .or_else(|| texts.iter().find(usable))
        .map(|(_, t)| t.trim())
}

static WORLD_SINCE: AtomicU64 = AtomicU64::new(0);
static UNDER: AtomicU32 = AtomicU32::new(0);
static EPOCH: OnceLock<Instant> = OnceLock::new();

fn ms(at: Instant) -> u64 {
    at.saturating_duration_since(*EPOCH.get_or_init(Instant::now)).as_millis() as u64 + 1
}

static PENDING: AtomicBool = AtomicBool::new(false);
static DREW: AtomicBool = AtomicBool::new(false);

pub(crate) fn frame(draws: u64) {
    if !enabled() {
        return;
    }
    if draws >= WORLD_DRAWS {
        UNDER.store(0, Ordering::Relaxed);
        if WORLD_SINCE.load(Ordering::Relaxed) == 0 {
            WORLD_SINCE.store(ms(Instant::now()), Ordering::Relaxed);
        }
    } else {
        let under = UNDER.load(Ordering::Relaxed);
        if under < BREAK_FRAMES {
            UNDER.store(under + 1, Ordering::Relaxed);
            if under + 1 == BREAK_FRAMES {
                WORLD_SINCE.store(0, Ordering::Relaxed);
            }
        }
    }
    if PENDING.load(Ordering::Acquire) {
        step(Instant::now());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Waiting,
    Showing,
    Leaving,
    Ending,
}

struct Toast {
    notice: Notice,
    phase: Phase,
    text: String,
    language: String,
    alpha: f32,
    shown_for: Duration,
    said: Option<&'static str>,
    seen: bool,
    held_at: Option<Instant>,
    last: Instant,
}

impl Toast {
    fn new(notice: Notice) -> Toast {
        Toast {
            notice,
            phase: Phase::Waiting,
            text: String::new(),
            language: String::new(),
            alpha: 0.0,
            shown_for: Duration::ZERO,
            said: None,
            seen: false,
            held_at: None,
            last: Instant::now(),
        }
    }
}

struct State {
    toast: Option<Toast>,
    next: Option<Notice>,
    done: Vec<String>,
}

static STATE: Mutex<State> = Mutex::new(State { toast: None, next: None, done: Vec::new() });

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn offer(notice: Notice) {
    if !enabled() {
        return;
    }
    let mut st = lock();
    let State { toast, next, done } = &mut *st;
    if done.contains(&notice.id)
        || toast.as_ref().is_some_and(|t| t.notice.id == notice.id)
        || next.as_ref().is_some_and(|n| n.id == notice.id)
    {
        return;
    }
    match toast {
        Some(t) if t.phase != Phase::Waiting => *next = Some(notice),
        _ => *toast = Some(Toast::new(notice)),
    }
    PENDING.store(true, Ordering::Release);
}

pub fn withdraw(id: &str) {
    let mut st = lock();
    let State { toast, next, .. } = &mut *st;
    if next.as_ref().is_some_and(|n| n.id == id) {
        *next = None;
    }
    if toast.as_ref().is_some_and(|t| t.notice.id == id && t.phase == Phase::Waiting) {
        *toast = next.take().map(Toast::new);
        PENDING.store(toast.is_some(), Ordering::Release);
    }
}

fn held() -> Option<&'static str> {
    if super::curtain::holds() {
        Some("curtain")
    } else if super::menu_visible() {
        Some("menu")
    } else {
        None
    }
}

fn settled(now: Instant, held_at: Option<Instant>) -> bool {
    let since = WORLD_SINCE.load(Ordering::Relaxed);
    since != 0
        && ms(now).saturating_sub(since) >= SETTLE.as_millis() as u64
        && held_at.is_none_or(|at| now.saturating_duration_since(at) >= SETTLE)
}

fn step(now: Instant) {
    let mut seen_now = None;
    {
        let mut st = lock();
        let State { toast, next, done } = &mut *st;
        let Some(t) = toast.as_mut() else {
            PENDING.store(false, Ordering::Release);
            return;
        };
        let dt = now.saturating_duration_since(t.last).min(Duration::from_millis(100));
        t.last = now;
        let hold = held();
        if hold.is_some() {
            t.held_at = Some(now);
        }
        let why = hold.or_else(|| (!settled(now, t.held_at)).then_some("world"));
        match t.phase {
            Phase::Waiting => match why {
                Some(why) => {
                    if t.said != Some(why) {
                        t.said = Some(why);
                        tracing::info!("notice: waiting ({why}) id={}", t.notice.id);
                    }
                }
                None => {
                    let language = crate::presentation::window::language().unwrap_or_else(|| "en".to_owned());
                    t.text = pick(&t.notice.texts, &language).unwrap_or_default().to_owned();
                    t.language = language;
                    t.phase = Phase::Showing;
                    t.said = None;
                    DREW.store(false, Ordering::Release);
                    super::set_shown(super::Place::Toast, true);
                }
            },
            Phase::Showing => {
                if let Some(why) = why {
                    t.phase = Phase::Leaving;
                    tracing::info!("notice: held back ({why}) id={} after {:.1} s shown", t.notice.id, t.shown_for.as_secs_f32());
                } else if DREW.load(Ordering::Acquire) {
                    if !t.seen {
                        t.seen = true;
                        tracing::info!(
                            "notice: shown id={} version={} language={}",
                            t.notice.id,
                            t.notice.version,
                            t.language
                        );
                        seen_now = Some(t.notice.id.clone());
                    }
                    t.alpha = (t.alpha + dt.as_secs_f32() / FADE_IN.as_secs_f32()).min(1.0);
                    t.shown_for += dt;
                    if t.shown_for >= SHOWN_FOR {
                        t.phase = Phase::Ending;
                    }
                }
            }
            Phase::Leaving | Phase::Ending => {
                t.alpha = (t.alpha - dt.as_secs_f32() / FADE_OUT.as_secs_f32()).max(0.0);
                if t.alpha <= 0.0 {
                    super::set_shown(super::Place::Toast, false);
                    if t.phase == Phase::Ending {
                        tracing::info!("notice: done id={} after {:.1} s shown", t.notice.id, t.shown_for.as_secs_f32());
                        done.push(t.notice.id.clone());
                        *toast = next.take().map(|n| Toast { held_at: Some(now), ..Toast::new(n) });
                        PENDING.store(toast.is_some(), Ordering::Release);
                    } else {
                        t.phase = Phase::Waiting;
                        t.said = None;
                        t.shown_for = t.shown_for.min(SHOWN_FOR.saturating_sub(AGAIN));
                    }
                }
            }
        }
    }
    if let (Some(id), Some(f)) = (seen_now, ON_SHOWN.get()) {
        f(&id);
    }
}

#[derive(Clone, PartialEq)]
struct Key {
    size: [u32; 2],
    scale: u32,
    text: String,
    alpha: u8,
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
    ((height as f32 / 1080.0 * 1.25 * 4.0).round() / 4.0).clamp(0.5, 4.0)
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
    let (text, alpha) = {
        let st = lock();
        let t = st.toast.as_ref()?;
        (t.text.clone(), t.alpha)
    };
    let mut drawing = DRAWING.lock().unwrap_or_else(|e| e.into_inner());
    let d = drawing.get_or_insert_with(|| Drawing { fonts: Fonts::default(), laid: None, out: DrawList::new() });
    let mut making = PAINTER.lock().unwrap_or_else(|e| e.into_inner());
    let painter = painter(&mut making, format)?;
    let pipeline = painter.pipeline(host, format)?;
    let (font, atlas) = d.fonts.at(scale_for(size[1]))?;
    DREW.store(true, Ordering::Release);
    if alpha <= 0.0 || text.is_empty() {
        return None;
    }
    let ease = 1.0 - (1.0 - alpha).powi(3);
    let key = Key { size, scale: font.scale.to_bits(), text, alpha: (ease * 255.0).round() as u8 };
    let fresh = d.laid.as_ref().is_some_and(|l| l.key == key && Arc::ptr_eq(&l.font, &font));
    if !fresh {
        let out = &mut d.out;
        out.clear();
        lay_out(out, &font, &key.text, size, f32::from(key.alpha) / 255.0);
        d.laid = painter.upload(host, &out.verts).map(|buffer| Laid { key, font: font.clone(), buffer, quads: out.quads() });
    }
    let laid = d.laid.as_ref()?;
    painter.draw(host, list, back, format, size, &pipeline, &atlas, font.width, &[(&*laid.buffer, laid.quads)]);
    Some(vec![atlas, laid.buffer.clone()])
}

fn lay_out(out: &mut DrawList, font: &Font, text: &str, size: [u32; 2], fade: f32) {
    let s = font.scale;
    let face = font.face(Style::Strong);
    let mark = *font.mark(Mark::Small);
    let bar = (super::design::tokens::shape::TOAST_BAR * s).max(2.0).round();
    let (pad_x, pad_y, gap) = (18.0 * s, 13.0 * s, 12.0 * s);
    let leading = (face.ascent + face.descent + 4.0 * s).ceil();
    let room = (size[0] as f32 - 2.0 * pad_x - mark.advance - gap - 48.0 * s).max(80.0 * s);
    let lines = wrap(font, Style::Strong, text, (WIDEST * s).min(room));
    let text_w = lines.iter().map(|l| font.measure(Style::Strong, l, 0.0)).fold(0.0f32, f32::max);
    let text_h = leading * lines.len() as f32 - 4.0 * s;
    let w = (bar + pad_x + mark.advance + gap + text_w + pad_x).ceil();
    let h = (2.0 * pad_y + text_h.max(mark.height as f32)).ceil();
    let slide = (1.0 - fade) * -8.0 * s;
    let (x, y) = (((size[0] as f32 - w) / 2.0).round(), (TOP * s + slide).round());
    let start = out.verts.len();
    out.fade = fade;
    out.mark(font, Mark::Small, x + bar + pad_x, y + (h - mark.height as f32) / 2.0, kit::ink(dark::ACCENT, 1.0));
    let tx = x + bar + pad_x + mark.advance + gap;
    let mut baseline = y + (h - text_h) / 2.0 + face.ascent;
    for line in &lines {
        out.text(font, Style::Strong, tx, baseline, line, kit::ink(dark::INK, 1.0), 0.0);
        baseline += leading;
    }
    kit::body(out, start, Rect::new(x, y, w, h), s, OPACITY, fade, &Surface::TOAST);
    out.fade = 1.0;
}

pub(super) fn wrap(font: &Font, style: Style, text: &str, widest: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split(' ').filter(|w| !w.is_empty()) {
        let longer = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
        if line.is_empty() || font.measure(style, &longer, 0.0) <= widest || lines.len() + 1 == LINES {
            line = longer;
        } else {
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines.into_iter().map(|l| fit(font, style, l, widest)).collect()
}

fn fit(font: &Font, style: Style, line: String, widest: f32) -> String {
    if font.measure(style, &line, 0.0) <= widest {
        return line;
    }
    let mut chars: Vec<char> = line.chars().collect();
    while chars.pop().is_some() {
        let cut: String = chars.iter().collect::<String>().trim_end().to_owned() + "\u{2026}";
        if font.measure(style, &cut, 0.0) <= widest {
            return cut;
        }
    }
    "\u{2026}".to_owned()
}
