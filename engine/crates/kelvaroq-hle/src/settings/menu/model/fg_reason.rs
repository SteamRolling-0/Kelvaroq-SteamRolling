// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::tr;
use crate::settings::locale;
use kelvaroq_gpu::presentation::framegen::{
    dlssfg,
    unlocker::{self, RouteState},
};

fn no_streamline() -> bool {
    matches!(unlocker::family(), "rtx20" | "rtx30")
}

pub(super) fn dlss_missing(own: String) -> String {
    match unlocker::route_state() {
        RouteState::Failed => route_text(no_streamline()).unwrap_or(own),
        RouteState::Off if no_streamline() => route_text(true).unwrap_or(own),
        _ => generator_reason(dlssfg::Generator::Dlss).unwrap_or(own),
    }
}

pub(super) fn generator_reason(generator: dlssfg::Generator) -> Option<String> {
    let why = dlssfg::why_not(generator)?;
    if why.id == "route_failed" {
        return route_text(false);
    }
    why_words(why.id, unlocker::family(), tr)
}

pub(super) fn none_offered() -> Option<String> {
    let each: Vec<String> = dlssfg::Generator::BOTH
        .into_iter()
        .filter_map(|g| {
            let own = dlssfg::offered_by(g).err()?;
            let why = generator_reason(g).unwrap_or(own);
            Some(locale::format(&tr("fg.why.generator"), &[g.name(), &why]))
        })
        .collect();
    (!each.is_empty()).then(|| each.join(" \u{b7} "))
}

fn why_key(id: &str) -> Option<&'static str> {
    Some(match id {
        "not_asked" => "fg.why.not_asked",
        "no_camera_hook" => "fg.why.no_camera_hook",
        "ngx_not_ready" => "fg.why.ngx_not_ready",
        "hags_off" => "fg.why.hags_off",
        "ngx_no_capabilities" => "fg.why.ngx_no_capabilities",
        "driver_too_old" => "fg.why.driver_too_old",
        "ngx_unavailable" => "fg.why.ngx_unavailable",
        "ffx_missing" => "fg.why.ffx_missing",
        "ffx_no_framegen" => "fg.why.ffx_no_framegen",
        "route_blocks_fsr" => "fg.route.fsr_off",
        "gave_up_no_fence" => "fg.why.gave_up_no_fence",
        "gave_up_no_textures" => "fg.why.gave_up_no_textures",
        "gave_up_list_not_run" => "fg.why.gave_up_list_not_run",
        "gave_up_failures" => "fg.why.gave_up_failures",
        "gave_up_ngx_refused" => "fg.why.gave_up_ngx_refused",
        _ => return None,
    })
}

fn names_no_card(id: &str) -> bool {
    matches!(
        id,
        "ngx_not_ready"
            | "ngx_no_capabilities"
            | "ngx_unavailable"
            | "ffx_no_framegen"
            | "gave_up_ngx_refused"
    )
}

fn why_words(id: &str, family: &str, text: impl Fn(&str) -> String) -> Option<String> {
    let said = text(why_key(id)?);
    match family_words(family, &text).filter(|_| names_no_card(id)) {
        Some(family) => Some(format!(
            "{said} {}",
            locale::format(&text("fg.card_family"), &[&family])
        )),
        None => Some(said),
    }
}

fn family_words(family: &str, text: impl Fn(&str) -> String) -> Option<String> {
    Some(match family {
        "rtx50" => "RTX 50".to_owned(),
        "rtx40" => "RTX 40".to_owned(),
        "rtx30" => "RTX 30".to_owned(),
        "rtx20" => "RTX 20".to_owned(),
        "nvidia" => text("fg.family.nvidia"),
        "amd" => text("fg.family.amd"),
        "intel" => text("fg.family.intel"),
        _ => return None,
    })
}

pub(super) const FG_ROUTE_ENV: &str = "KELVAROQ_DLSS_FG_RTX2030";

pub(super) fn fg_route_env() -> Option<String> {
    let word = std::env::var(FG_ROUTE_ENV)
        .ok()?
        .trim()
        .to_ascii_lowercase();
    matches!(
        word.as_str(),
        "0" | "off" | "false" | "no" | "1" | "on" | "true" | "yes" | "force"
    )
    .then_some(word)
}

pub(super) fn fg_route_shown() -> bool {
    route_row_shown(
        unlocker::family(),
        unlocker::route().map(|r| r.reason_id),
        fg_route_env().as_deref(),
    )
}

fn route_row_shown(family: &str, route_reason: Option<&str>, env: Option<&str>) -> bool {
    matches!(family, "rtx20" | "rtx30") || route_reason == Some("forced") || env == Some("force")
}

fn route_keys(
    state: RouteState,
    reason_id: &str,
    code: Option<i32>,
    files: bool,
    rtx2030: bool,
) -> Vec<&'static str> {
    let mut keys = match state {
        RouteState::Taken => return vec!["fg.route.on"],
        RouteState::Failed => vec![match (reason_id, code) {
            ("sr_failed", _) => "fg.route.sr_failed",
            ("streamline_refused", None) if files => "fg.route.sl_refused",
            ("streamline_refused", None) => "fg.route.streamline_refused",
            ("streamline_refused", Some(_)) => "fg.route.sl_refused",
            ("streamline_gave_up", None) => "fg.route.streamline_gave_up",
            ("streamline_gave_up", Some(_)) => "fg.route.sl_gave_up",
            (word, _) if word.starts_with("unlocker_") => "fg.route.unlocker_files",
            _ => "fg.route.failed",
        }],
        RouteState::Off if rtx2030 && reason_id == "off_after_failed_start" => vec!["fg.route.fallback"],
        RouteState::Off if rtx2030 && reason_id == "third_party_ngx" => vec!["fg.route.third_party"],
        RouteState::Off if rtx2030 => vec!["fg.no_streamline"],
        RouteState::Off => return Vec::new(),
    };
    if rtx2030 {
        keys.push("fg.fsr_here");
    }
    if state == RouteState::Off && matches!(reason_id, "off_by_player" | "off_after_failed_start") {
        keys.push("fg.route.turn_on");
    }
    keys
}

pub(super) fn route_fallback_text() -> Option<String> {
    unlocker::route()
        .filter(|r| r.state == RouteState::Off && r.reason_id == "off_after_failed_start")
        .map(|_| tr("fg.route.fallback"))
}

fn route_text(rtx2030: bool) -> Option<String> {
    let route = unlocker::route();
    let (state, reason_id, code, files) = route.as_ref().map_or((RouteState::Off, "", None, false), |r| {
        (r.state, r.reason_id, r.streamline_code(), r.refused_at().is_some_and(unlocker::Step::files))
    });
    let mut keys = route_keys(state, reason_id, code, files, rtx2030);
    with_hybrid(&mut keys, state, reason_id, files, unlocker::display_elsewhere() == Some(true));
    (!keys.is_empty()).then(|| {
        keys.iter()
            .map(|&key| match (key, code) {
                ("fg.route.turn_on", _) => locale::format(&tr(key), &[&tr("menu.dlss_fg_route")]),
                ("fg.route.sl_refused" | "fg.route.sl_gave_up", Some(code)) => locale::format(
                    &tr(key),
                    &[&sl_reason(code, unlocker::streamline_needs(), tr)],
                ),
                ("fg.route.sl_refused", None) => locale::format(&tr(key), &[&tr(FILES_REASON)]),
                _ => tr(key),
            })
            .collect::<Vec<_>>()
            .join(" ")
    })
}

fn with_hybrid(keys: &mut Vec<&'static str>, state: RouteState, reason_id: &str, files: bool, hybrid: bool) {
    let streamline = matches!(reason_id, "streamline_refused" | "streamline_gave_up");
    if hybrid && state == RouteState::Failed && streamline && !files && !keys.is_empty() {
        keys.insert(1, "fg.route.hybrid");
    }
}

const FILES_REASON: &str = "fg.route.sl.module";

fn sl_reason_key(code: i32) -> Option<&'static str> {
    match code {
        2 => Some("fg.route.sl.driver"),
        3 => Some("fg.route.sl.windows"),
        4 => Some("fg.route.sl.hags"),
        6 | 7 => Some("fg.route.sl.card"),
        8 | 34 | 36 => Some("fg.route.sl.module"),
        31 | 32 => Some("fg.route.sl.feature"),
        _ => None,
    }
}

fn sl_reason(code: i32, needs: Option<&unlocker::Needs>, text: impl Fn(&str) -> String) -> String {
    let versions = match code {
        2 => needs
            .and_then(|n| n.driver.as_ref())
            .map(|v| ("fg.route.sl.driver_versions", v)),
        3 => needs
            .and_then(|n| n.windows.as_ref())
            .map(|v| ("fg.route.sl.windows_versions", v)),
        _ => None,
    };
    if let Some((key, (required, installed))) = versions {
        return locale::format(&text(key), &[required.as_str(), installed.as_str()]);
    }
    match sl_reason_key(code) {
        Some(key) => text(key),
        None => locale::format(&text("fg.route.sl.code"), &[&code.to_string()]),
    }
}

pub(super) fn route_run_text() -> Option<String> {
    if unlocker::route_state() == RouteState::Off {
        return None;
    }
    route_text(no_streamline())
}
