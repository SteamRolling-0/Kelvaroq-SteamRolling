// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) mod light;
pub(crate) mod sky;

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;

fn tier_cap() -> Option<i32> {
    static CAP: OnceLock<Option<i32>> = OnceLock::new();
    *CAP.get_or_init(|| {
        let cap = parse_cap(std::env::var("KELVAROQ_RT_TIER").ok().as_deref());
        if let Some(cap) = cap {
            tracing::info!(
                cap = format_args!("{}.{}", cap / 10, cap % 10),
                "host ray tracing: the device's tier is capped (KELVAROQ_RT_TIER)"
            );
        }
        cap
    })
}

fn parse_cap(value: Option<&str>) -> Option<i32> {
    match value.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        Some("0" | "none") => Some(0),
        Some("10" | "1.0") => Some(D3D12_RAYTRACING_TIER_1_0.0),
        _ => None,
    }
}

pub(crate) fn device_tier(device: &ID3D12Device) -> i32 {
    device_tier_with(device, tier_cap())
}

fn device_tier_with(device: &ID3D12Device, cap: Option<i32>) -> i32 {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS5::default();
    let asked = unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_D3D12_OPTIONS5,
            (&raw mut options).cast(),
            size_of_val(&options) as u32,
        )
    };
    let tier = if asked.is_ok() {
        options.RaytracingTier.0
    } else {
        0
    };
    capped(tier, cap)
}

fn capped(tier: i32, cap: Option<i32>) -> i32 {
    cap.map_or(tier, |cap| tier.min(cap))
}

pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = !std::env::var("KELVAROQ_RT_ABSENT").is_ok_and(|v| v.trim() == "0");
        if !on {
            tracing::info!(
                "host ray tracing: the path without it is the former one (KELVAROQ_RT_ABSENT=0)"
            );
        }
        on
    })
}

pub(crate) fn lowers_structures() -> bool {
    static LOWERS: OnceLock<bool> = OnceLock::new();
    on() && *LOWERS
        .get_or_init(|| !std::env::var("KELVAROQ_RT_ABSENT_BVH").is_ok_and(|v| v.trim() == "0"))
}

pub(crate) fn device_lacks_queries() -> bool {
    crate::raytracing::structures::device_tier()
        .is_some_and(|tier| tier < D3D12_RAYTRACING_TIER_1_1.0)
}

pub(crate) fn strips_barriers() -> bool {
    static STRIPS: OnceLock<bool> = OnceLock::new();
    if let Some(&strips) = STRIPS.get() {
        return strips;
    }
    let Some(tier) = crate::raytracing::structures::device_tier() else {
        return false;
    };
    *STRIPS.get_or_init(|| {
        let strips = on() && tier == D3D12_RAYTRACING_TIER_NOT_SUPPORTED.0;
        if strips {
            tracing::info!(
                "host ray tracing: none on this device, the title's barriers are given without \
                 their ray-tracing stages and accesses (KELVAROQ_RT_ABSENT)"
            );
        }
        strips
    })
}

const RT_SYNC: u32 = D3D12_BARRIER_SYNC_RAYTRACING.0 as u32
    | D3D12_BARRIER_SYNC_EMIT_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO.0 as u32
    | D3D12_BARRIER_SYNC_BUILD_RAYTRACING_ACCELERATION_STRUCTURE.0 as u32
    | D3D12_BARRIER_SYNC_COPY_RAYTRACING_ACCELERATION_STRUCTURE.0 as u32;

const RT_ACCESS: u32 = D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ.0 as u32
    | D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_WRITE.0 as u32;

static STRIPPED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn without_ray_tracing(sync: [u32; 2], access: [u32; 2]) -> ([u32; 2], [u32; 2]) {
    if sync.iter().all(|s| s & RT_SYNC == 0) && access.iter().all(|a| a & RT_ACCESS == 0) {
        return (sync, access);
    }
    if STRIPPED.fetch_add(1, Ordering::Relaxed) == 0 {
        tracing::info!(
            sync_before = format_args!("{:#x}", sync[0]),
            sync_after = format_args!("{:#x}", sync[1]),
            "host ray tracing: none, a title barrier named ray-tracing stages or accesses; given \
             without them (said once)"
        );
    }
    let sync = sync.map(|s| s & !RT_SYNC);
    let access = access.map(|a| a & !RT_ACCESS);
    (sync, access)
}

pub(crate) const INDIRECT_WALKS: [&str; 3] =
    ["f22a76fcb967ee59", "b58eb3ca6ee46427", "f607780aa8e502d0"];

fn walks_skipped_by_switch() -> bool {
    static SKIP: OnceLock<bool> = OnceLock::new();
    *SKIP.get_or_init(|| {
        !std::env::var("KELVAROQ_RT_ABSENT_WALKS")
            .is_ok_and(|v| v.trim().eq_ignore_ascii_case("run"))
    })
}

pub(crate) fn may_skip_walks() -> bool {
    walks_skipped_by_switch() && on() && light_level().is_some()
}

pub(crate) fn walk_skipped(hash: &str) -> bool {
    walks_left_out() && INDIRECT_WALKS.iter().any(|w| hash.eq_ignore_ascii_case(w))
}

pub(crate) fn walks_left_out() -> bool {
    may_skip_walks() && walks_out() == Some(true)
}

fn walks_out() -> Option<bool> {
    static ABSENT: OnceLock<bool> = OnceLock::new();
    if let Some(&absent) = ABSENT.get() {
        return Some(absent);
    }
    let absent = if !crate::raytracing::structures::requested() {
        true
    } else {
        crate::raytracing::structures::device_tier()? < D3D12_RAYTRACING_TIER_1_1.0
    };
    Some(*ABSENT.get_or_init(|| {
        if absent && may_skip_walks() {
            tracing::info!(
                programs = ?INDIRECT_WALKS,
                "host ray tracing: none, the indirect-light programs that only walk structures are \
                 left out (KELVAROQ_RT_ABSENT_WALKS=run keeps them)"
            );
        }
        absent
    }))
}

pub(crate) const RESOLVE: &str = "34fb51b8a0312e82";

const LIGHT_LEVEL: f32 = 1.5;

const LIGHT_TINT: [f32; 3] = [1.0, 0.95, 0.88];

pub fn configure_light(uniform: bool) {
    let _ = startup_level(uniform);
}

pub(crate) fn light_level() -> Option<f32> {
    startup_level(true)
}

fn startup_level(uniform: bool) -> Option<f32> {
    static LEVEL: OnceLock<Option<f32>> = OnceLock::new();
    *LEVEL.get_or_init(|| {
        let env = std::env::var_os("KELVAROQ_RT_ABSENT_LIGHT");
        let level = selected_level(
            uniform,
            env.as_deref().map(|v| v.to_str().unwrap_or_default()),
        );
        tracing::info!(
            rt_off_light = if level.is_some() { "uniform" } else { "off" },
            level = level.unwrap_or_default(),
            forced = env.is_some(),
            "host ray tracing: fallback lighting when rays are absent (KELVAROQ_RT_ABSENT_LIGHT)"
        );
        level
    })
}

fn selected_level(uniform: bool, env: Option<&str>) -> Option<f32> {
    parse_level(env.or((!uniform).then_some("0")))
}

fn parse_level(value: Option<&str>) -> Option<f32> {
    match value.map(str::trim) {
        Some("0" | "off") => None,
        Some(v) => Some(
            v.parse::<f32>()
                .ok()
                .filter(|l| (0.05..=8.0).contains(l))
                .unwrap_or(LIGHT_LEVEL),
        ),
        None => Some(LIGHT_LEVEL),
    }
}

pub(crate) fn uniform_light(hash: &str) -> Option<u32> {
    if !walks_left_out() || !hash.eq_ignore_ascii_case(RESOLVE) {
        return None;
    }
    light_level().map(|level| light_word(level, sky_share()))
}

pub(crate) fn light_word(level: f32, share: f32) -> u32 {
    let lit = level * share;
    rgb9e5(LIGHT_TINT.map(|c| c * lit))
}

static CLOCK: OnceLock<fn() -> Option<[u8; 32]>> = OnceLock::new();

pub fn set_clock_source(read: fn() -> Option<[u8; 32]>) {
    let _ = CLOCK.set(read);
}

fn sky_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = sky::sky_on(
            std::env::var("KELVAROQ_RT_ABSENT_LIGHT_SKY")
                .ok()
                .as_deref(),
        );
        tracing::info!(
            sky = on,
            clock = CLOCK.get().is_some(),
            "uniform light: {} (KELVAROQ_RT_ABSENT_LIGHT_SKY)",
            if on {
                "its level follows the title's sky, noon's level at most"
            } else {
                "its level is fixed at every hour, as in the 42"
            }
        );
        on
    })
}

static SHARE: Mutex<Option<(f32, f64)>> = Mutex::new(None);

static SAID: AtomicU32 = AtomicU32::new(u32::MAX);

static NO_CLOCK: AtomicU64 = AtomicU64::new(0);
static UNREAD: AtomicU64 = AtomicU64::new(0);

static STARTED: OnceLock<Instant> = OnceLock::new();

pub(crate) fn sky_share() -> f32 {
    if !sky_on() {
        return 1.0;
    }
    let Some(read) = CLOCK.get() else {
        if NO_CLOCK.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::info!(
                "uniform light: no clock of the title for this build, its level stays noon's at \
                 every hour"
            );
        }
        return 1.0;
    };
    let mut held = SHARE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(time) = read().and_then(|clock| sky::title_time(&clock)) else {
        if UNREAD.fetch_add(1, Ordering::Relaxed) == 0 {
            tracing::info!(
                "uniform light: the title's clock is not set yet, the level stays as it was \
                 (said once)"
            );
        }
        return held.map_or(1.0, |(share, _)| share);
    };
    let now = STARTED.get_or_init(Instant::now).elapsed().as_secs_f64();
    let height = sky::sun_height(time);
    let share = sky::smoothed(*held, sky::daylight(height), now);
    *held = Some((share, now));
    drop(held);
    say_share(share, time, height);
    share
}

fn say_share(share: f32, time: sky::TitleTime, height: f32) {
    let quarter = (share * 4.0).round() as u32;
    if SAID.swap(quarter, Ordering::Relaxed) != quarter {
        tracing::info!(
            share = format_args!("{share:.3}"),
            day = time.day,
            hours = format_args!("{:.2}", time.hours),
            sun_height_deg = format_args!("{:.1}", height.clamp(-1.0, 1.0).asin().to_degrees()),
            "uniform light: the sky's share of noon's level"
        );
    }
}

const RGB9E5_MAX: f32 = 511.0 / 512.0 * 65_536.0;

pub(crate) fn rgb9e5(colour: [f32; 3]) -> u32 {
    let c = colour.map(|v| {
        if v.is_finite() {
            v.clamp(0.0, RGB9E5_MAX)
        } else {
            0.0
        }
    });
    let largest = c[0].max(c[1]).max(c[2]);
    if largest <= 0.0 {
        return 0;
    }
    let mut exponent = (largest.log2().floor() as i32).max(-16) + 1;
    let mut step = 2f32.powi(exponent - 9);
    if (largest / step + 0.5).floor() >= 512.0 {
        exponent += 1;
        step *= 2.0;
    }
    let m = c.map(|v| ((v / step + 0.5).floor() as u32).min(511));
    m[0] | m[1] << 9 | m[2] << 18 | ((exponent + 15) as u32) << 27
}
