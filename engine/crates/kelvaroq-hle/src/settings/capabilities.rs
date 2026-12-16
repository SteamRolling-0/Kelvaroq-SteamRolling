// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use kelvaroq_gpu::presentation::framegen::{
    absence::Why,
    dlssfg::{self, Generator},
    offer::{self, Multiplier},
};
use serde_json::{Map, Value, json};

pub(super) fn path() -> PathBuf {
    super::editor::path().with_file_name("capabilities.json")
}

fn write_lock() -> MutexGuard<'static, ()> {
    static WRITE: Mutex<()> = Mutex::new(());
    WRITE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn start() {
    let spawned = std::thread::Builder::new().name("kelvaroq-capabilities".into()).spawn(|| {
        for _ in 0..120 {
            if dlssfg::prepared() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        let path = path();
        let mut last: Option<Value> = None;
        let mut said = false;
        loop {
            let write = write_lock();
            let now = document();
            if last.as_ref() != Some(&now) {
                let mut written = now.clone();
                if let Some(o) = written.as_object_mut() {
                    o.insert("updated_at".into(), json!(super::editor::now_utc()));
                }
                let text = serde_json::to_string_pretty(&written).unwrap_or_default() + "\n";
                match super::editor::replace(&path, &text) {
                    Ok(()) if !said => {
                        said = true;
                        tracing::info!("frame generation: what it offers on this PC written to {}", path.display());
                    }
                    Ok(()) => {}
                    Err(e) if !said => {
                        said = true;
                        tracing::warn!("frame generation: {} not written: {e}", path.display());
                    }
                    Err(_) => {}
                }
                last = Some(now);
            }
            drop(write);
            std::thread::sleep(Duration::from_secs(10));
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("frame generation: no thread to write what it offers ({e})");
    }
}

pub(super) fn write_now() {
    let _write = write_lock();
    let mut written = document_for(kelvaroq_gpu::platform::device_made());
    if let Some(o) = written.as_object_mut() {
        o.insert("updated_at".into(), json!(super::editor::now_utc()));
    }
    let text = serde_json::to_string_pretty(&written).unwrap_or_default() + "\n";
    let path = path();
    match super::editor::replace(&path, &text) {
        Ok(()) => tracing::info!("platform: what this PC offers written to {}", path.display()),
        Err(e) => tracing::warn!("platform: {} not written: {e}", path.display()),
    }
}

pub(super) fn put_driver_cache_views(path: &Path) {
    let _write = write_lock();
    let Some(views) = super::driver_cache::value() else { return };
    let mut written = std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({ "format": "kelvaroq-capabilities", "version": 1 }));
    if let Some(o) = written.as_object_mut() {
        o.insert("driver_cache_views".into(), views);
        o.insert("updated_at".into(), json!(super::editor::now_utc()));
    }
    let text = serde_json::to_string_pretty(&written).unwrap_or_default() + "\n";
    if let Err(e) = super::editor::replace(path, &text) {
        static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !SAID.swap(true, std::sync::atomic::Ordering::Relaxed) {
            tracing::warn!("driver cache views: capabilities.json not written: {e}");
        }
    }
}

fn os() -> Value {
    use kelvaroq_gpu::platform;
    let w = platform::windows();
    let hags = platform::hags();
    let agility = platform::agility();
    let verdict = platform::verdict();
    let supported = verdict.map_or_else(|| w.supported(), Result::is_ok);
    let known = |text: &str| (!text.is_empty()).then(|| text.to_owned());
    let mut checks = Map::new();
    for (id, there) in platform::checks() {
        checks.insert(id.into(), json!(there));
    }
    let missing: Vec<Value> =
        platform::missing().into_iter().map(|(id, since)| json!({ "id": id, "since_build": since })).collect();
    json!({
        "build": w.build,
        "revision": w.revision,
        "release": known(&w.release),
        "edition": known(&w.edition),
        "n_edition": w.n_edition(),
        "windows11": w.windows11(),
        "supported": supported,
        "unsupported": !supported,
        "unsupported_reason": verdict.and_then(|v| v.as_ref().err()).map(|why| why.summary.clone()),
        "minimum": platform::MINIMUM,
        "hags": { "supported": hags.map(|h| h.supported), "enabled": hags.map(|h| h.enabled) },
        "hags_enabled": hags.is_some_and(|h| h.enabled),
        "agility": { "requested": agility.requested, "loaded": agility.loaded },
        "missing": missing,
        "missing_imports": platform::missing_imports(),
        "checks": checks,
    })
}

fn document() -> Value {
    document_for(true)
}

fn document_for(card: bool) -> Value {
    use kelvaroq_gpu::{overlay::adapter, presentation::reflex};
    let tier = if card { offer::tier().word() } else { "unknown" };
    let reflex_offered = card && reflex::offered_on(adapter::nvidia(offer::tier()));
    let video_memory_mb = if card { offer::video_memory_mb() } else { None };
    let base = offer::base_rate().map_or(Value::Null, |b| {
        json!({
            "run_average": round(b.run_average),
            "last_minute": round(b.last_minute),
            "stable_minute": b.stable_minute.map(round),
            "judged": b.judged().map(round),
            "seconds": b.seconds,
        })
    });
    let mut generators = Map::new();
    for generator in Generator::BOTH {
        let mut entry = generator_entry(generator);
        if card && *super::MFG_DRIVER && generator == Generator::Dlss {
            put_driver(&mut entry, adapter::nvidia_driver());
        }
        generators.insert(generator.word().into(), entry);
    }
    let running = match (dlssfg::running(), dlssfg::generated_each()) {
        (Some(g), n) if n > 0 => json!({
            "generator": g.word(),
            "multiplier": format!("{}x", n + 1),
            "dynamic": dlssfg::dynamic(),
        }),
        _ => Value::Null,
    };
    let mut document = json!({
        "format": "kelvaroq-capabilities",
        "version": 1,
        "card": { "tier": tier, "video_memory_mb": video_memory_mb },
        "base_fps": base,
        "frame_generation": {
            "engine_choice": dlssfg::engine_choice().map(Generator::word),
            "running": running,
            "reflex_forced": !*adapter::ENABLED || reflex_offered,
            "generators": generators,
            "xess": super::offered::xess_generation(),
            "auto": auto(&kelvaroq_gpu::presentation::framegen::automatic::report()),
        },
        "mfg_unlocker": mfg_unlocker(),
        "dlss_fg_rtx2030": dlss_fg_rtx2030(),
        "xefg_mfg": xefg_mfg(),
        "ray_tracing": ray_tracing(),
        "ray_reconstruction": ray_reconstruction(
            &kelvaroq_gpu::presentation::upscale::rr::report(),
            kelvaroq_gpu::presentation::upscale::rr::locked(),
        ),
        "upscalers": super::offered::upscalers(card),
        "anti_lag": super::offered::anti_lag(card),
        "low_latency": super::offered::low_latency(card),
        "dlc": dlc(),
        "os": os(),
        "title_own": super::title_own(),
    });
    if card && *adapter::ENABLED {
        document["card"]["device_id"] = json!(adapter::device_id());
        document["card"]["reflex_available"] = json!(reflex_offered);
        document["card"]["limit_mib"] = json!(adapter::limit_mib());
        document["card"]["budget_mib"] = json!(adapter::budget_mib());
    }
    if *FRAME_WARP_CAPS {
        document["frame_warp"] = frame_warp(&kelvaroq_gpu::presentation::framewarp::report());
    }

    if let Some(o) = document.as_object_mut() {
        o.insert("measured_with".into(), super::measured::value());
    }
    if let (Some(o), Some(views)) = (document.as_object_mut(), super::driver_cache::value()) {
        o.insert("driver_cache_views".into(), views);
    }
    document
}

static FRAME_WARP_CAPS: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
    std::env::var_os("KELVAROQ_FRAME_WARP_CAPS").is_none_or(|v| v != "0")
});

fn frame_warp(report: &kelvaroq_gpu::presentation::framewarp::Report) -> Value {
    json!({
        "available": report.unavailable.is_none(),
        "reason_id": report.unavailable.map(|why| why.word()),
        "version": report.version,
    })
}

fn dlc() -> Value {
    use crate::modules::online::xstore;
    let choices = xstore::dlc_at_start();
    let asked = xstore::asked();
    let addons: Vec<Value> = super::addons::FREE
        .iter()
        .zip(&asked)
        .enumerate()
        .map(|(i, (addon, asked))| {
            json!({
                "name": addon.name,
                "on": choices.owned(i),
                "asked": asked.is_some(),
                "store_id": asked.as_ref().map(|(id, _)| id.as_str()),
                "owned": asked.as_ref().is_some_and(|(_, owned)| *owned),
            })
        })
        .collect();
    json!({ "enabled": choices.enabled, "addons": addons })
}

fn ray_tracing() -> Value {
    use kelvaroq_gpu::raytracing::structures;
    ray_tracing_entry(
        structures::requested(),
        structures::standing(),
        structures::device_tier(),
    )
}

fn ray_tracing_entry(
    requested: bool,
    standing: kelvaroq_gpu::raytracing::structures::Standing,
    tier: Option<i32>,
) -> Value {
    use kelvaroq_gpu::raytracing::structures::Standing;
    let (reason_id, reason) = match standing {
        Standing::On => ("on", "host ray tracing on: the title's structures are built on the card".to_owned()),
        Standing::OffBySettings => ("off_by_player", "turned off in the settings (ray_tracing_mode \"off\")".to_owned()),
        Standing::BelowTier11(t) => (
            "no_dxr_1_1",
            format!("the card offers DXR tier {}, the engine needs 1.1: the game runs without ray tracing", tier_word(t)),
        ),
        Standing::SetupFailed => (
            "setup_failed",
            "the host's ray-tracing passes could not be made in this run: the game runs without ray tracing".to_owned(),
        ),
        Standing::NotAsked => ("not_asked", "no host device yet: checked when the game starts".to_owned()),
    };
    json!({
        "setting": if requested { "dxr" } else { "off" },
        "running": standing == Standing::On,
        "tier": tier.map(tier_word),
        "reason_id": reason_id,
        "reason": reason,
    })
}

fn tier_word(tier: i32) -> String {
    if tier <= 0 {
        "none".to_owned()
    } else {
        format!("{}.{}", tier / 10, tier % 10)
    }
}

fn mfg_unlocker() -> Value {
    use kelvaroq_gpu::presentation::framegen::unlocker;
    let most = |o: &unlocker::Outcome| {
        (o.loaded && unlocker::ceiling() > 0).then(|| format!("{}x", unlocker::ceiling() + 1))
    };
    match unlocker::outcome() {
        Some(o) => json!({
            "setting": unlocker::setting(),
            "loaded": o.loaded,
            "version": o.loaded.then_some(unlocker::VERSION),
            "reason_id": o.reason_id,
            "reason": o.reason,
            "tier": o.tier,
            "most": most(o),
        }),
        None => json!({
            "setting": unlocker::setting(),
            "loaded": false,
            "version": Value::Null,
            "reason_id": "not_asked",
            "reason": "NGX is not used in this run (the title's own upscaler without frame generation): MFG Unlocker is not loaded",
            "tier": Value::Null,
            "most": Value::Null,
        }),
    }
}

fn dlss_fg_rtx2030() -> Value {
    use kelvaroq_gpu::presentation::framegen::unlocker;
    let mut entry = route_entry(unlocker::route().as_ref(), unlocker::route_setting());
    put_display_elsewhere(&mut entry, unlocker::display_elsewhere());
    entry
}

fn put_display_elsewhere(entry: &mut Value, elsewhere: Option<bool>) {
    if let (Some(o), Some(elsewhere)) = (entry.as_object_mut(), elsewhere) {
        o.insert("display_elsewhere".into(), json!(elsewhere));
    }
}

fn route_entry(
    route: Option<&kelvaroq_gpu::presentation::framegen::unlocker::Route>,
    setting: bool,
) -> Value {
    use kelvaroq_gpu::presentation::framegen::unlocker::{self, RouteState};
    match route {
        Some(r) => {
            let most = (r.state == RouteState::Taken)
                .then(|| format!("{}x", unlocker::route_most() + 1));
            let said = (r.state == RouteState::Taken)
                .then(unlocker::route_said)
                .flatten()
                .map(|n| format!("{}x", n + 1));
            let mut entry = json!({
                "setting": setting,
                "state": match r.state {
                    RouteState::Off => "off",
                    RouteState::Taken => "on",
                    RouteState::Failed => "failed",
                },
                "reason_id": r.reason_id,
                "reason": r.reason,
                "tier": r.tier,
                "most": most,
                "experimental": true,
            });
            put_sl_result(&mut entry, r.streamline_code());
            put_step(&mut entry, r.step_word());
            if let (Some(o), Some(said)) = (entry.as_object_mut(), said) {
                o.insert("said".into(), json!(said));
            }
            entry
        }
        None => json!({
            "setting": setting,
            "state": "off",
            "reason_id": "not_asked",
            "reason": "not decided in this run",
            "tier": Value::Null,
            "most": Value::Null,
            "experimental": true,
        }),
    }
}

fn put_sl_result(entry: &mut Value, code: Option<i32>) {
    if let (Some(o), Some(code)) = (entry.as_object_mut(), code) {
        o.insert("sl_result".into(), json!(code));
    }
}

fn put_step(entry: &mut Value, step: Option<&'static str>) {
    if let (Some(o), Some(step)) = (entry.as_object_mut(), step) {
        o.insert("step".into(), json!(step));
    }
}

fn xefg_mfg() -> Value {
    use kelvaroq_gpu::presentation::framegen::xefg_mfg;
    xefg_mfg_entry(xefg_mfg::setting(), xefg_mfg::outcome())
}

fn xefg_mfg_entry(
    setting: bool,
    outcome: Option<&kelvaroq_gpu::presentation::framegen::xefg_mfg::Outcome>,
) -> Value {
    match outcome {
        Some(o) => json!({
            "setting": setting,
            "state": o.state(),
            "reason_id": o.reason_id,
            "reason": o.reason,
            "family": o.family,
            "runtime": o.runtime,
            "most": o.most().map(|most| format!("{}x", most + 1)),
            "ring": o.ring,
            "experimental": true,
        }),
        None => json!({
            "setting": setting,
            "state": "not_loaded",
            "reason_id": "not_asked",
            "reason": "XeSS frame generation was not loaded in this run",
            "family": Value::Null,
            "runtime": Value::Null,
            "most": Value::Null,
            "ring": false,
            "experimental": true,
        }),
    }
}

fn generator_entry(generator: Generator) -> Value {
    if !dlssfg::prepared() {
        return json!({
            "available": false,
            "reason": Value::Null,
            "reason_id": "not_asked",
            "most": Value::Null,
            "runtime_max_generated": Value::Null,
            "versions": Value::Null,
            "multipliers": Map::new(),
        });
    }
    let offered = dlssfg::offered_by(generator);
    let mut multipliers = Map::new();
    for m in Multiplier::ALL {
        let accepted = offer::accepts(generator, m);
        let warnings: Vec<&str> =
            if accepted.is_ok() { offer::warnings(generator, m).into_iter().map(offer::Warning::word).collect() } else { Vec::new() };
        multipliers.insert(
            m.word().into(),
            json!({
                "accepted": accepted.is_ok(),
                "reason": accepted.err().map(|r| r.text(generator)),
                "warning": !warnings.is_empty(),
                "warnings": warnings,
            }),
        );
    }
    let mut entry = json!({
        "available": offered.is_ok(),
        "reason": offered.as_ref().err(),
        "most": offered.as_ref().ok().map(|most| format!("{}x", most + 1)),
        "runtime_max_generated": match generator {
            Generator::Dlss => json!(dlssfg::ngx_most()),
            Generator::Fsr | Generator::Xess => Value::Null,
        },
        "versions": match generator {
            Generator::Dlss | Generator::Xess => Value::Null,
            Generator::Fsr => json!(dlssfg::fsr_versions()),
        },
        "multipliers": multipliers,
    });
    put_why(&mut entry, dlssfg::why_not(generator));
    entry
}

fn put_driver(entry: &mut Value, version: Option<&str>) {
    if let Some(version) = version {
        entry["driver_version"] = json!(version);
    }
}

fn put_why(entry: &mut Value, why: Option<Why>) {
    let Some(o) = entry.as_object_mut() else {
        return;
    };
    o.insert("reason_id".into(), json!(why.map(|w| w.id)));
    let Some(why) = why else { return };
    let codes = [
        ("ngx_result", why.ngx_result.map(i64::from)),
        ("init_result", why.init_result.map(i64::from)),
        (
            "gave_up_at_s",
            why.gave_up_at_s.and_then(|s| i64::try_from(s).ok()),
        ),
        ("sl_result", why.sl_result.map(i64::from)),
    ];
    for (key, code) in codes {
        if let Some(code) = code {
            o.insert(key.into(), json!(code));
        }
    }
}

fn auto(r: &kelvaroq_gpu::presentation::framegen::automatic::Report) -> Value {
    json!({
        "setting": r.setting,
        "state": r.state.word(),
        "reason_id": r.reason.map(|reason| reason.word()),
        "base_fps": r.base_fps.map(round),
        "suspended_s": r.suspended_s,
    })
}

fn ray_reconstruction(
    r: &kelvaroq_gpu::presentation::upscale::rr::Report,
    locked: Option<kelvaroq_gpu::presentation::upscale::rr::Reason>,
) -> Value {
    json!({
        "setting": r.setting,
        "switch": r.switch.word(),
        "available": r.available,
        "running": r.running,
        "reason_id": r.reason.word(),
        "reason": r.reason.english(),
        "locked_id": locked.map(|l| l.word()),
        "version": r.version,
        "preset": r.preset,
    })
}

fn round(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}
