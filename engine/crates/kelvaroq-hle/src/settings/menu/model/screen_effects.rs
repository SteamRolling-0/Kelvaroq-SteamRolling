// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{Item, tr};
use crate::settings::{State, editor, locale};
use kelvaroq_gpu::overlay::menu::Control;

pub(super) const KICKER: &str = "menu.effects_kicker";

const CONSOLE: &str = "menu.effects.console";

const HELP: [Option<&str>; editor::SCREEN_EFFECTS.len()] = [
    Some("menu.vignette.help"),
    Some("menu.depth_of_field.help"),
    Some("menu.heat_haze.help"),
    Some("menu.dark_edges.help"),
    Some("menu.aim_vignette.help"),
    Some("menu.speed_vignette.help"),
];

pub(super) fn lock(at: u8) -> Option<String> {
    let name = editor::SCREEN_EFFECTS[usize::from(at)].1.switch_name();
    forced_by(name, std::env::var(name).ok().as_deref())
}

fn forced_by(name: &str, value: Option<&str>) -> Option<String> {
    value
        .is_some_and(|v| matches!(v.trim(), "0" | "1"))
        .then(|| locale::format(&tr("menu.status.forced"), &[name]))
}

pub(super) fn rows() -> impl Iterator<Item = Item> {
    let count = editor::SCREEN_EFFECTS.len() as u8;
    (0..count).map(Item::ScreenEffect)
}

fn label_key(at: u8) -> String {
    format!("menu.{}", editor::SCREEN_EFFECTS[usize::from(at)].0)
}

fn kept(s: &State, at: u8) -> bool {
    let next = s.menu.launch.unwrap_or_else(editor::startup);
    !next.effects_off[usize::from(at)]
}

pub(super) fn words(s: &State, at: u8) -> (String, String, String) {
    let label = tr(&label_key(at));
    let value = tr(if kept(s, at) { CONSOLE } else { "off" });
    let help = HELP[usize::from(at)].map_or_else(String::new, tr);
    (label, value, help)
}

pub(super) fn choices(s: &State, at: u8) -> Control {
    Control::Choices {
        names: vec![(tr("off"), true), (tr(CONSOLE), true)],
        picked: usize::from(kept(s, at)),
    }
}
