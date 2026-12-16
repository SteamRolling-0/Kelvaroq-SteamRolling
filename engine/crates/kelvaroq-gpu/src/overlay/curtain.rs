// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(super) mod drawing;
pub(super) mod preparation;
pub(super) use drawing::record_curtain;
pub use preparation::{prep_override, set_prep_fullscreen};
use preparation::Progress;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

pub(super) const WORLD_DRAWS: u64 = 500;
const DARK_DRAWS: u64 = 8;
const DARK_FRAMES: u32 = 10;
const LEAST: Duration = Duration::from_secs(3);
const QUIET_REHYDRATES: u64 = 8;
const QUIET_SECONDS: u32 = 3;
const CLEAN_IN_A_ROW: u32 = 4;
const CLEAN_SCORE: f32 = 1.06;
const CONTROLS: [f32; 4] = [0.83, 0.91, 1.09, 1.21];
const PEAK_OVER_CONTROLS: f32 = 1.03;
const SETTLE_SECONDS: usize = 3;
const SETTLE_STEP: f32 = 0.03;
const PIPELINES_LEFT: u64 = 16;
const PIPELINES_UP: u64 = 64;
const AFTER_MADE: Duration = Duration::from_secs(60);
const MOST_EARLY: Duration = Duration::from_secs(15 * 60);
const MOST: Duration = Duration::from_secs(25);
const MOST_UP: Duration = Duration::from_secs(120);
const FADE_IN: Duration = Duration::from_millis(150);
const FADE_OUT: Duration = Duration::from_millis(500);
const EVERY: u64 = 8;
const ROWS: u32 = 48;
const TILE: f32 = 16.0;
const RENDER_SCALES: [f32; 5] = [1.0, 2.0 / 3.0, 0.58, 0.5, 1.0 / 3.0];

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("KELVAROQ_WORLD_CURTAIN").is_ok_and(|v| v.trim() == "0"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Before,
    Watching,
    Up,
    Down,
    Done,
}

struct State {
    phase: Phase,
    progress: Progress,
    dark: u32,
    watched_at: Option<Instant>,
    up_at: Option<Instant>,
    game_at: Option<Instant>,
    down_at: Option<Instant>,
    second: (Instant, u64),
    quiet: u32,
    clean: u32,
    scores: Vec<f32>,
    controls: Vec<f32>,
    medians: Vec<f32>,
    said_at: Option<Instant>,
    waited_for_pipelines: bool,
    early: bool,
    lit: u32,
    made_at: Option<Instant>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static DRAWN: AtomicBool = AtomicBool::new(false);
static PENDING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn frame(draws: u64) {
    if !enabled() {
        return;
    }
    let now = Instant::now();
    let rehydrated = crate::raytracing::structures::REHYDRATED.load(Ordering::Relaxed);
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let s = s.get_or_insert_with(|| initial(now, rehydrated));
    if s.phase == Phase::Done {
        return;
    }
    let pending = crate::pipeline::waited_for();
    PENDING.store(pending, Ordering::Relaxed);
    let previous = s.phase;
    advance(
        s,
        now,
        draws,
        pending,
        rehydrated,
        crate::presentation::splash::showing(),
    );
    preparation::publish(s.view(now, preparation::fullscreen()));
    if s.phase != previous {
        if s.phase == Phase::Down {
            crate::presentation::splash::tell_launcher("world");
        }
        show(matches!(s.phase, Phase::Watching | Phase::Up | Phase::Down));
    }
}

fn initial(now: Instant, rehydrated: u64) -> State {
    State {
        phase: Phase::Before,
        progress: Progress::default(),
        dark: 0,
        watched_at: None,
        up_at: None,
        game_at: None,
        down_at: None,
        second: (now, rehydrated),
        quiet: 0,
        clean: 0,
        scores: Vec::new(),
        controls: Vec::new(),
        medians: Vec::new(),
        said_at: None,
        waited_for_pipelines: false,
        early: false,
        lit: 0,
        made_at: None,
    }
}

fn advance(s: &mut State, now: Instant, draws: u64, pending: u64, rehydrated: u64, splash: bool) {
    match s.phase {
        Phase::Before | Phase::Watching
            if draws < DARK_DRAWS
                && s.dark + 1 >= DARK_FRAMES
                && pending > PIPELINES_UP
                && !splash =>
        {
            s.dark += 1;
            s.early = s.phase == Phase::Before;
            s.phase = Phase::Up;
            s.lit = 0;
            s.up_at = Some(now);
            s.second = (now, rehydrated);
            s.quiet = 0;
            tracing::info!(dark_frames = s.dark, pipelines = pending, "world curtain: up");
        }
        Phase::Before => {
            s.dark = if draws < DARK_DRAWS { s.dark + 1 } else { 0 };
            if draws >= WORLD_DRAWS {
                s.phase = Phase::Watching;
                s.dark = 0;
                s.watched_at = Some(now);
            }
        }
        Phase::Watching => {
            if draws >= WORLD_DRAWS {
                s.dark = 0;
            } else if draws < DARK_DRAWS {
                s.dark += 1;
                if s.dark >= DARK_FRAMES {
                    s.phase = Phase::Up;
                    s.up_at = Some(now);
                    s.second = (now, rehydrated);
                    s.quiet = 0;
                    tracing::info!(dark_frames = s.dark, "world curtain: up");
                }
            }
        }
        Phase::Up => {
            if s.game_at.is_none() && draws >= WORLD_DRAWS {
                s.game_at = Some(now);
                tracing::info!("world curtain: the game's first frame came, the curtain waits for its shadows to settle");
            }
            if s.early {
                s.dark = if draws < DARK_DRAWS { s.dark + 1 } else { 0 };
                if s.dark == DARK_FRAMES && s.game_at.is_some() {
                    s.game_at = None;
                    s.clean = 0;
                    s.medians.clear();
                    tracing::info!("world curtain: a fade after the first frames of the world; it waits for the game's first frame again");
                }
            }
            if s.early && s.game_at.is_none() {
                s.lit = if (DARK_DRAWS..WORLD_DRAWS).contains(&draws) { s.lit + 1 } else { 0 };
                if s.lit >= DARK_FRAMES && pending <= PIPELINES_LEFT {
                    s.phase = Phase::Before;
                    s.early = false;
                    s.dark = 0;
                    s.up_at = None;
                    s.progress = Progress::default();
                    tracing::info!("world curtain: back to waiting (a lit picture, the pipelines made, no world yet)");
                    return;
                }
            }
            if now.duration_since(s.second.0) >= Duration::from_secs(1) {
                let n = rehydrated.saturating_sub(s.second.1);
                s.quiet = if n < QUIET_REHYDRATES { s.quiet + 1 } else { 0 };
                s.second = (now, rehydrated);
            }
            if s.said_at.is_none_or(|at| now.duration_since(at) >= Duration::from_secs(1)) && !s.scores.is_empty() {
                let most = s.scores.iter().copied().fold(0.0f32, f32::max);
                let control = s.controls.iter().copied().fold(0.0f32, f32::max);
                let median = median(&s.scores);
                if s.game_at.is_some() && s.quiet > 0 {
                    s.medians.push(median);
                    let keep = s.medians.len().saturating_sub(SETTLE_SECONDS);
                    s.medians.drain(..keep);
                } else {
                    s.medians.clear();
                }
                tracing::info!(
                    score = format_args!("{most:.3}"),
                    control = format_args!("{control:.3}"),
                    median = format_args!("{median:.3}"),
                    settled = settled(&s.medians),
                    looks = s.scores.len(),
                    clean_in_a_row = s.clean,
                    quiet_seconds = s.quiet,
                    pipelines = pending,
                    "world curtain: the picture's tile score (clean under {CLEAN_SCORE}, or within {PEAK_OVER_CONTROLS}x the score at \
                     periods off the grid, the control; or settled: its median within {SETTLE_STEP} for {SETTLE_SECONDS} quiet seconds)"
                );
                s.scores.clear();
                s.controls.clear();
                s.said_at = Some(now);
            }
            if s.early && s.game_at.is_none() {
                s.made_at = if pending <= PIPELINES_LEFT { s.made_at.or(Some(now)) } else { None };
            }
            let waits_for_world = s.early
                && s.game_at.is_none()
                && s.made_at.is_none_or(|at| now.duration_since(at) < AFTER_MADE);
            let up_for = s.up_at.map_or(Duration::ZERO, |at| now.duration_since(at));
            let no_tiles = s.clean >= CLEAN_IN_A_ROW;
            let without_tiles = no_tiles || settled(&s.medians);
            let why = match s.game_at.map(|at| now.duration_since(at)) {
                Some(d) if s.ready(d, pending, without_tiles) => {
                    Some(if no_tiles { "calm rehydrations, a picture without tiles" } else { "calm rehydrations, a settled picture" })
                }
                Some(d) if d >= MOST => Some("cap"),
                _ if up_for >= MOST_UP && ((pending <= PIPELINES_LEFT && !waits_for_world) || up_for >= MOST_EARLY) => {
                    Some("cap, no game frame")
                }
                _ => None,
            };
            if why.is_none()
                && !s.waited_for_pipelines
                && s.game_at.is_some_and(|at| now.duration_since(at) >= LEAST)
                && s.quiet >= QUIET_SECONDS
                && without_tiles
            {
                s.waited_for_pipelines = true;
                tracing::info!(pipelines = pending, "world curtain: the picture has settled; it waits for the pipelines the title asked for to be made");
            }
            if let Some(why) = why {
                s.phase = Phase::Down;
                s.down_at = Some(now);
                tracing::info!(
                    after_s = format_args!("{:.1}", up_for.as_secs_f32()),
                    after_game_s = format_args!("{:.1}", s.game_at.map_or(0.0, |at| now.duration_since(at).as_secs_f32())),
                    "world curtain: down after {:.1} s ({why})",
                    up_for.as_secs_f32()
                );
            }
        }
        Phase::Down => {
            if s.down_at.is_some_and(|at| now.duration_since(at) >= FADE_OUT) {
                s.phase = Phase::Done;
            }
        }
        Phase::Done => {}
    }
    if matches!(s.phase, Phase::Up | Phase::Down) {
        s.update_progress(now, draws, pending);
    }
}

fn show(on: bool) {
    DRAWN.store(on, Ordering::Release);
    super::set_shown(super::Place::Curtain, on);
}

pub(crate) fn drawn() -> bool {
    DRAWN.load(Ordering::Acquire)
}

pub(crate) fn opaque() -> bool {
    drawn() && preparation::current().opaque()
}

pub(crate) fn holds() -> bool {
    drawn()
        && STATE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_none_or(|s| {
            s.phase != Phase::Watching || s.watched_at.is_none_or(|at| at.elapsed() < MOST_UP)
        })
}

pub(crate) fn wanted(frame: u64) -> bool {
    drawn()
        && frame.is_multiple_of(EVERY)
        && STATE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.phase == Phase::Up && s.game_at.is_some())
}

pub(crate) struct Look {
    buffer: ID3D12Resource,
    format: DXGI_FORMAT,
    width: u32,
    pitch: u64,
    rows: u32,
    periods: Vec<f32>,
    pq_white: Option<f32>,
}

fn periods(width: u32, source: [u32; 2]) -> Vec<f32> {
    let [out_w, out_h] = source;
    let out_w = if out_w == 0 { width } else { out_w };
    let to_picture = width as f32 / out_w as f32;
    if crate::presentation::upscale::dlss::on() {
        let (render, _) = crate::presentation::upscale::dlss::render_size(out_w as i32, out_h.max(1) as i32);
        if render > 0 {
            return vec![TILE * out_w as f32 / render as f32 * to_picture];
        }
    }
    RENDER_SCALES.iter().map(|s| TILE / s * to_picture).collect()
}

static BUFFER: Mutex<Option<(u64, ID3D12Resource)>> = Mutex::new(None);

fn bytes_per_pixel(format: DXGI_FORMAT) -> Option<u64> {
    match format {
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_R10G10B10A2_UNORM => Some(4),
        DXGI_FORMAT_R16G16B16A16_FLOAT => Some(8),
        _ => None,
    }
}

pub(crate) fn record(
    device: &ID3D12Device,
    list: &ID3D12GraphicsCommandList,
    back: &ID3D12Resource,
    area: [u32; 4],
    source: [u32; 2],
) -> Option<Look> {
    let d = unsafe { back.GetDesc() };
    let bpp = bytes_per_pixel(d.Format)?;
    let [left, top] = [area[0].min(d.Width as u32 - 1), area[1].min(d.Height - 1)];
    let [width, height] = [area[2].clamp(2, d.Width as u32 - left), area[3].clamp(1, d.Height - top)];
    let pitch = (u64::from(width) * bpp).next_multiple_of(u64::from(D3D12_TEXTURE_DATA_PLACEMENT_ALIGNMENT));
    let size = pitch * u64::from(ROWS);
    let buffer = {
        let mut kept = BUFFER.lock().unwrap_or_else(|e| e.into_inner());
        if kept.as_ref().is_none_or(|(len, _)| *len < size) {
            *kept = read_back_buffer(device, size).map(|b| (size, b));
        }
        kept.as_ref()?.1.clone()
    };
    for r in 0..ROWS {
        let y = top + ((2 * r + 1) as u64 * u64::from(height) / u64::from(2 * ROWS)) as u32;
        let to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: unsafe { std::mem::transmute_copy(&buffer) },
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: pitch * u64::from(r),
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: d.Format, Width: width, Height: 1, Depth: 1, RowPitch: pitch as u32 },
                },
            },
        };
        let from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: unsafe { std::mem::transmute_copy(back) },
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let row = D3D12_BOX { left, top: y, front: 0, right: left + width, bottom: y + 1, back: 1 };
        unsafe { list.CopyTextureRegion(&to, 0, 0, 0, &from, Some(&row)) };
    }
    let pq_white = crate::diag::capture::pq_white(d.Format);
    Some(Look { buffer, format: d.Format, width, pitch, rows: ROWS, periods: periods(width, source), pq_white })
}

fn read_back_buffer(device: &ID3D12Device, size: u64) -> Option<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
    let mut buffer: Option<ID3D12Resource> = None;
    unsafe {
        device
            .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut buffer)
            .map_err(|e| tracing::warn!(error = %e, "world curtain: no read-back buffer to look at the picture"))
            .ok()?;
    }
    let buffer = buffer?;
    crate::memory::host_pools::committed(crate::memory::host_pools::Pool::ReadBack, &heap, &buffer);
    Some(buffer)
}

pub(crate) fn read(look: &Look) {
    let mut data = std::ptr::null_mut();
    let score = unsafe {
        if look.buffer.Map(0, None, Some(&mut data)).is_err() {
            return;
        }
        let bytes = std::slice::from_raw_parts(data.cast::<u8>(), (look.pitch * u64::from(look.rows)) as usize);
        let scored = as_scored(bytes, look.format, look.width, look.pitch as usize, look.rows, look.pq_white);
        let score = scored.as_ref().and_then(|(rows, format, pitch)| score(rows, *format, look.width, *pitch, look.rows, &look.periods));
        let control = scored.as_ref().and_then(|(rows, format, pitch)| control_score(rows, *format, look.width, *pitch, look.rows, &look.periods));
        look.buffer.Unmap(0, None);
        score.map(|score| (score, control))
    };
    let Some((score, control)) = score else { return };
    let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = s.as_mut() else { return };
    s.scores.push(score);
    s.controls.push(control.unwrap_or(0.0));
    s.clean = if clean(score, control) { s.clean + 1 } else { 0 };
}

fn as_scored(bytes: &[u8], format: DXGI_FORMAT, width: u32, pitch: usize, rows: u32, pq_white: Option<f32>) -> Option<(std::borrow::Cow<'_, [u8]>, DXGI_FORMAT, usize)> {
    match (format, pq_white) {
        (DXGI_FORMAT_R10G10B10A2_UNORM, Some(white)) => {
            let rgba = crate::diag::capture::pq_rows_to_rgba8(width, rows, pitch, bytes, white)?;
            Some((std::borrow::Cow::Owned(rgba), DXGI_FORMAT_R8G8B8A8_UNORM, 4 * width as usize))
        }
        _ => Some((std::borrow::Cow::Borrowed(bytes), format, pitch)),
    }
}

fn clean(score: f32, control: Option<f32>) -> bool {
    score < CLEAN_SCORE || control.is_some_and(|c| score <= c * PEAK_OVER_CONTROLS)
}

fn settled(medians: &[f32]) -> bool {
    medians.len() >= SETTLE_SECONDS
        && medians[medians.len() - SETTLE_SECONDS..].windows(2).all(|w| (w[1] - w[0]).abs() <= SETTLE_STEP)
}

fn median(values: &[f32]) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted.get(sorted.len() / 2).copied().unwrap_or(0.0)
}

fn control_score(bytes: &[u8], format: DXGI_FORMAT, width: u32, pitch: usize, rows: u32, periods: &[f32]) -> Option<f32> {
    let mut all: Vec<f32> = periods
        .iter()
        .flat_map(|&p| CONTROLS.iter().map(move |k| p * k))
        .filter_map(|p| score(bytes, format, width, pitch, rows, &[p]))
        .collect();
    if all.is_empty() {
        return None;
    }
    all.sort_by(f32::total_cmp);
    Some(all[all.len() / 2])
}

fn score(bytes: &[u8], format: DXGI_FORMAT, width: u32, pitch: usize, rows: u32, periods: &[f32]) -> Option<f32> {
    let width = width as usize;
    let mut steps = vec![0.0f32; width.saturating_sub(1)];
    let mut row = vec![0.0f32; width];
    for r in 0..rows as usize {
        let line = &bytes[r * pitch..];
        for (x, v) in row.iter_mut().enumerate() {
            *v = brightness(line, x, format);
        }
        for (x, s) in steps.iter_mut().enumerate() {
            *s += (row[x + 1] - row[x]).abs();
        }
    }
    let mut best: Option<f32> = None;
    for &period in periods {
        let (mut on, mut n_on, mut off, mut n_off) = (0.0f64, 0u32, 0.0f64, 0u32);
        for (x, &s) in steps.iter().enumerate() {
            let phase = ((x + 1) as f32 / period).fract();
            let distance = phase.min(1.0 - phase) * period;
            if distance < 0.5 {
                on += f64::from(s);
                n_on += 1;
            } else if distance > 1.5 {
                off += f64::from(s);
                n_off += 1;
            }
        }
        if n_on == 0 || n_off == 0 || off <= 0.0 {
            continue;
        }
        let ratio = ((on / f64::from(n_on)) / (off / f64::from(n_off))) as f32;
        best = Some(best.map_or(ratio, |b| b.max(ratio)));
    }
    best
}

fn brightness(line: &[u8], x: usize, format: DXGI_FORMAT) -> f32 {
    match format {
        DXGI_FORMAT_R10G10B10A2_UNORM => {
            let p = &line[4 * x..4 * x + 4];
            let v = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
            let (r, g, b) = ((v & 0x3ff) as f32, ((v >> 10) & 0x3ff) as f32, ((v >> 20) & 0x3ff) as f32);
            (0.25 * r + 0.5 * g + 0.25 * b) * 255.0 / 1023.0
        }
        DXGI_FORMAT_R16G16B16A16_FLOAT => {
            let p = &line[8 * x..8 * x + 8];
            let c = |i: usize| half(u16::from_le_bytes([p[2 * i], p[2 * i + 1]])).clamp(0.0, 1.0).powf(1.0 / 2.2);
            (0.25 * c(0) + 0.5 * c(1) + 0.25 * c(2)) * 255.0
        }
        _ => {
            let p = &line[4 * x..4 * x + 4];
            0.25 * f32::from(p[0]) + 0.5 * f32::from(p[1]) + 0.25 * f32::from(p[2])
        }
    }
}

fn half(h: u16) -> f32 {
    let exp = i32::from((h >> 10) & 0x1f);
    if exp == 0 || exp == 0x1f || h & 0x8000 != 0 {
        return 0.0;
    }
    (1.0 + f32::from(h & 0x3ff) / 1024.0) * 2f32.powi(exp - 15)
}
