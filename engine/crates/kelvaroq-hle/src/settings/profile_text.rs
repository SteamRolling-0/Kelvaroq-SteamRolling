// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub use super::addons::DlcSettings;
use super::bindings::{self, Action, Bindings, Context, Layouts};
use super::padmap::PadMap;
use std::time::{Duration, Instant, SystemTime};

pub const INSERT: u8 = 0x2d;
pub const F9: u8 = 0x78;

pub fn simple_close_enabled() -> bool {
    static ENABLED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        std::env::var("KELVAROQ_F9_SIMPLE_CLOSE").as_deref() != Ok("0")
    });
    *ENABLED
}

pub static SIMPLE_BACKGROUND: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
    std::env::var_os("KELVAROQ_SIMPLE_BACKGROUND").is_none_or(|v| v != "0")
});

pub fn opacity_percent(value: i32) -> u8 {
    value.clamp(if *SIMPLE_BACKGROUND { 0 } else { 40 }, 100) as u8
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    pub keys: Bindings,
    pub layouts: Layouts,
    pub pad: PadMap,
    pub advanced: bool,
    pub simple_close: bool,
    pub hidden: u8,
    pub opacity: u8,
    pub simple_background: bool,
    pub hotkey: u8,
    pub cycle_key: u8,
    pub scale: u8,
    pub corner: usize,
    pub simple_top_center: bool,
    pub bench_place: usize,
    pub bench_full: bool,
    pub shader_badge: bool,
    pub prep_fullscreen: bool,
    pub mouse: MouseSettings,
    pub dualsense: PadEffectSettings,
    pub prompts: PromptStyle,
    pub dlc: DlcSettings,
    pub menu_open: MenuOpen,
    pub ignore_kbm: bool,
    pub native: NativeKeys,
}

pub const NATIVE_KBM_DEFAULT: bool = false;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NativeKeys {
    pub pressure: u8,
    pub enabled: bool,
}

impl NativeKeys {
    pub const SECTION: &'static str = "keys.native";
    pub const PRESSURE: u8 = 0xA4;

    pub fn read_line(&mut self, key: &str, value: &str) {
        match key.trim() {
            "pressure" => {
                let value = value.trim();
                if value.is_empty() {
                    self.pressure = 0;
                } else if let Some(vk) = bindings::parse_key(value) {
                    self.pressure = vk;
                }
            }
            "enabled" => {
                if let Some(on) = switch(value) {
                    self.enabled = on;
                }
            }
            _ => {}
        }
    }

    pub fn text(&self) -> String {
        if *self == NativeKeys::default() {
            return String::new();
        }
        let mut text = format!(
            "[{}]\n\
             # The native keyboard's own keys. A key not listed has its default.\n",
            NativeKeys::SECTION
        );
        if self.pressure != NativeKeys::PRESSURE {
            let name = if self.pressure == 0 { String::new() } else { bindings::key_name(self.pressure) };
            text.push_str(&format!("pressure = \"{name}\"\n"));
        }
        if self.enabled != NATIVE_KBM_DEFAULT {
            text.push_str(&format!("enabled = {}\n", self.enabled));
        }
        text
    }
}

impl Default for NativeKeys {
    fn default() -> Self {
        NativeKeys { pressure: NativeKeys::PRESSURE, enabled: NATIVE_KBM_DEFAULT }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuOpen {
    #[default]
    Auto,
    Guide,
    ViewMenu,
    Off,
}

impl MenuOpen {
    pub const ALL: [MenuOpen; 4] = [MenuOpen::Auto, MenuOpen::Guide, MenuOpen::ViewMenu, MenuOpen::Off];

    pub fn word(self) -> &'static str {
        match self {
            MenuOpen::Auto => "auto",
            MenuOpen::Guide => "guide",
            MenuOpen::ViewMenu => "view_menu",
            MenuOpen::Off => "off",
        }
    }

    pub fn of_word(word: &str) -> Option<MenuOpen> {
        MenuOpen::ALL.into_iter().find(|m| m.word().eq_ignore_ascii_case(word.trim().trim_matches('"')))
    }

    pub fn ways(self, guide_sure: bool) -> (bool, bool) {
        match self {
            MenuOpen::Auto => (true, !guide_sure),
            MenuOpen::Guide => (true, false),
            MenuOpen::ViewMenu => (false, true),
            MenuOpen::Off => (false, false),
        }
    }

    pub fn text(self) -> String {
        format!(
            "# The layer's menu from a pad: auto (the PS or Home button held 0.5 s; View and Menu held together 1 s on\n\
             # the pads whose guide button the engine may not get, such as Xbox pads), guide, view_menu or off.\n\
             menu_open = \"{}\"\n",
            self.word()
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PadEffectSettings {
    pub adaptive_triggers: bool,
    pub trigger_intensity: u8,
    pub light_bar: bool,
    pub haptics: bool,
    pub vibration_intensity: u8,
}

impl PadEffectSettings {
    pub const STEPS: [u8; 4] = [25, 50, 75, 100];

    pub fn nearest(percent: u8) -> u8 {
        *Self::STEPS.iter().min_by_key(|&&s| s.abs_diff(percent)).unwrap_or(&100)
    }

    pub fn step(intensity: u8, d: i32) -> u8 {
        let steps = &Self::STEPS;
        let at = if d > 0 {
            steps.iter().position(|&s| s > intensity).unwrap_or(steps.len() - 1)
        } else {
            steps.iter().rposition(|&s| s < intensity).unwrap_or(0)
        };
        steps[at]
    }

    pub fn read_line(&mut self, key: &str, value: &str) {
        match key.trim() {
            "adaptive_triggers" => {
                if let Some(on) = switch(value) {
                    self.adaptive_triggers = on;
                }
            }
            "trigger_intensity" => {
                if let Some(v) = Self::percent(value) {
                    self.trigger_intensity = v;
                }
            }
            "haptics" => {
                if let Some(on) = switch(value) {
                    self.haptics = on;
                }
            }
            "vibration_intensity" => {
                if let Some(v) = Self::percent(value) {
                    self.vibration_intensity = v;
                }
            }
            "light_bar" => {
                if let Some(on) = switch(value) {
                    self.light_bar = on;
                }
            }
            _ => {}
        }
    }

    fn percent(value: &str) -> Option<u8> {
        let v = value.trim().trim_end_matches('%').trim().parse::<f32>().ok().filter(|v| v.is_finite())?;
        Some(Self::nearest(v.round().clamp(0.0, 100.0) as u8))
    }

    pub fn text(&self) -> String {
        format!(
            "[dualsense]\n\
             # A DualSense's effects: its triggers play the title's resistances and vibrations (adaptive_triggers), at\n\
             # trigger_intensity percent of their force (25, 50, 75 or 100), and its light bar the title's colours (light_bar).\n\
             # Its actuators play the title's vibration natively (haptics), at vibration_intensity percent of its strength.\n\
             adaptive_triggers = {}\n\
             trigger_intensity = {}\n\
             light_bar = {}\n\
             haptics = {}\n\
             vibration_intensity = {}\n",
            self.adaptive_triggers, self.trigger_intensity, self.light_bar, self.haptics, self.vibration_intensity
        )
    }
}

impl Default for PadEffectSettings {
    fn default() -> Self {
        PadEffectSettings {
            adaptive_triggers: true,
            trigger_intensity: 100,
            light_bar: true,
            haptics: true,
            vibration_intensity: 100,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PromptStyle {
    #[default]
    Auto,
    Xbox,
    PlayStation,
    Keyboard,
}

impl PromptStyle {
    pub const ALL: [PromptStyle; 4] = [PromptStyle::Auto, PromptStyle::Xbox, PromptStyle::PlayStation, PromptStyle::Keyboard];

    pub fn word(self) -> &'static str {
        match self {
            PromptStyle::Auto => "auto",
            PromptStyle::Xbox => "xbox",
            PromptStyle::PlayStation => "playstation",
            PromptStyle::Keyboard => "keyboard",
        }
    }

    pub fn of_word(word: &str) -> Option<PromptStyle> {
        PromptStyle::ALL.into_iter().find(|s| s.word().eq_ignore_ascii_case(word.trim()))
    }

    pub fn text(self) -> String {
        format!(
            "[prompts]\n\
             # The title's button symbols: auto (the pad or the keyboard used last), xbox, playstation or keyboard.\n\
             style = \"{}\"\n",
            self.word()
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseSettings {
    pub enabled: bool,
    pub sensitivity: u16,
    pub invert_y: bool,
    pub wheel_invert: bool,
    pub wheel_zoom: bool,
    pub vehicle_camera: VehicleCamera,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VehicleCamera {
    #[default]
    Auto,
    Free,
    Console,
}

impl VehicleCamera {
    pub const ALL: [VehicleCamera; 3] = [VehicleCamera::Auto, VehicleCamera::Free, VehicleCamera::Console];

    pub fn word(self) -> &'static str {
        match self {
            VehicleCamera::Auto => "auto",
            VehicleCamera::Free => "free",
            VehicleCamera::Console => "console",
        }
    }

    pub fn of_word(word: &str) -> Option<VehicleCamera> {
        VehicleCamera::ALL.into_iter().find(|m| m.word().eq_ignore_ascii_case(word.trim().trim_matches('"')))
    }
}

impl MouseSettings {
    pub const SENSITIVITY: std::ops::RangeInclusive<u16> = 10..=1000;
    pub const STEPS: [u16; 13] = [25, 40, 50, 65, 80, 100, 125, 150, 200, 250, 300, 400, 600];

    pub fn factor(&self) -> f32 {
        f32::from(self.sensitivity) / 100.0
    }

    pub fn step(sensitivity: u16, d: i32) -> u16 {
        let steps = &Self::STEPS;
        let at = if d > 0 {
            steps.iter().position(|&s| s > sensitivity).unwrap_or(steps.len() - 1)
        } else {
            steps.iter().rposition(|&s| s < sensitivity).unwrap_or(0)
        };
        steps[at]
    }

    pub fn read_line(&mut self, key: &str, value: &str) {
        match key.trim() {
            "enabled" => {
                if let Some(on) = switch(value) {
                    self.enabled = on;
                }
            }
            "sensitivity" => {
                if let Ok(v) = value.trim().parse::<f32>()
                    && v.is_finite()
                {
                    let (lo, hi) = (*Self::SENSITIVITY.start(), *Self::SENSITIVITY.end());
                    self.sensitivity = (v * 100.0).round().clamp(f32::from(lo), f32::from(hi)) as u16;
                }
            }
            "invert_y" => {
                if let Some(on) = switch(value) {
                    self.invert_y = on;
                }
            }
            "wheel_invert" => {
                if let Some(on) = switch(value) {
                    self.wheel_invert = on;
                }
            }
            "wheel_zoom" => {
                if let Some(on) = switch(value) {
                    self.wheel_zoom = on;
                }
            }
            "vehicle_camera" => {
                if let Some(mode) = VehicleCamera::of_word(value) {
                    self.vehicle_camera = mode;
                }
            }
            _ => {}
        }
    }

    pub fn text(&self) -> String {
        format!(
            "[mouse]\n\
             # The mouse (on unless disabled): in the world the cursor is hidden and the mouse turns the camera; on the\n\
             # title's menus and map it points. sensitivity: 0.1 to 10 (1 by default); invert_y = true: up looks down;\n\
             # wheel_invert = true: the wheel's notches the other way round. wheel_zoom = false: the wheel presses its\n\
             # keys through a scope or binoculars too. vehicle_camera: auto (the camera stays where the mouse put it\n\
             # 1.5 s, then goes back behind the vehicle), free (it stays), console (it goes back).\n\
             enabled = {}\n\
             sensitivity = {}\n\
             invert_y = {}\n\
             wheel_invert = {}\n\
             wheel_zoom = {}\n\
             vehicle_camera = \"{}\"\n",
            self.enabled,
            f32::from(self.sensitivity) / 100.0,
            self.invert_y,
            self.wheel_invert,
            self.wheel_zoom,
            self.vehicle_camera.word()
        )
    }
}

impl Default for MouseSettings {
    fn default() -> Self {
        MouseSettings {
            enabled: true,
            sensitivity: 100,
            invert_y: false,
            wheel_invert: false,
            wheel_zoom: true,
            vehicle_camera: VehicleCamera::Auto,
        }
    }
}

impl Profile {
    fn prep_overlay(&self) -> &'static str {
        if self.prep_fullscreen { "\"fullscreen\"" } else { "\"badge\"" }
    }
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            keys: Bindings::default(),
            layouts: Layouts::default(),
            pad: PadMap::default(),
            hotkey: INSERT,
            cycle_key: F9,
            scale: 100,
            advanced: false,
            simple_close: false,
            hidden: 0,
            opacity: 88,
            simple_background: true,
            corner: 0,
            simple_top_center: false,
            bench_place: 0,
            bench_full: false,
            shader_badge: true,
            prep_fullscreen: false,
            mouse: MouseSettings::default(),
            dualsense: PadEffectSettings::default(),
            prompts: PromptStyle::Auto,
            dlc: DlcSettings::default(),
            menu_open: MenuOpen::Auto,
            ignore_kbm: false,
            native: NativeKeys::default(),
        }
    }
}

pub const SECTIONS: [&str; 7] = ["pacing", "graph", "cpu", "gpu", "memory", "config", "pools"];
impl Profile {
    pub fn layout(&self, context: Context) -> &Bindings {
        self.layouts.get(context).unwrap_or(&self.keys)
    }

    pub fn layout_mut(&mut self, context: Context) -> &mut Bindings {
        match self.layouts.get_mut(context) {
            Some(keys) => keys,
            None => &mut self.keys,
        }
    }

    pub fn opens_wide(&self, bench: bool) -> bool {
        if bench { self.bench_full } else { self.advanced }
    }
}

pub fn scale_step(percent: u16) -> u8 {
    ((percent.clamp(50, 200) + 12) / 25 * 25) as u8
}

pub const CORNERS: [&str; 4] = ["top-left", "top-right", "bottom-left", "bottom-right"];
pub const BENCH_PLACES: [&str; 6] = ["top-left", "top-right", "bottom-left", "bottom-right", "top-center", "bottom-center"];
pub const BENCH_SIZES: [&str; 2] = ["compact", "full"];

pub fn hotkey_allowed(vk: u8) -> bool {
    matches!(vk, 0x2d | 0x70..=0x75 | F9 | 0x7b..=0x87 | 0xba..=0xc0 | 0xdb..=0xde)
}

pub fn hotkey_refused(vk: u8, keys: &Bindings) -> bool {
    !hotkey_allowed(vk) || keys.holder(vk, None).is_some()
}

pub fn panel_key_refused(vk: u8, other: u8, keys: &Bindings) -> bool {
    hotkey_refused(vk, keys) || vk == other
}

pub(crate) fn switch(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "on" | "1" | "yes" => Some(true),
        "false" | "off" | "0" | "no" => Some(false),
        _ => None,
    }
}

pub fn parse(text: &str) -> Profile {
    parse_with(text, |_, _, _| {})
}

pub fn parse_with(text: &str, skipped: impl FnMut(&str, &str, String)) -> Profile {
    parse_for(text, simple_close_enabled(), skipped)
}

pub(crate) fn parse_for(
    text: &str,
    enabled: bool,
    mut skipped: impl FnMut(&str, &str, String),
) -> Profile {
    let mut profile = Profile::default();
    let mut section = "";
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if let Some(name) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = name.trim();
        } else if let Some((key, value)) = line.split_once('=') {
            let raw = value.trim();
            let value = raw.trim_matches('"');
            match (section, key.trim()) {
                ("overlay", "simple_close") if enabled => profile.simple_close = raw == "true",
                ("keys", action) => {
                    profile.keys.read_line(action, value);
                }
                (NativeKeys::SECTION, key) => profile.native.read_line(key, value),
                (name, action) if name.starts_with("keys.") => {
                    if let Some(context) = Context::of_section(name) {
                        profile.layout_mut(context).read_line(action, value);
                    }
                }
                ("mouse", key) => profile.mouse.read_line(key, value),
                ("dualsense", key) => profile.dualsense.read_line(key, value),
                ("dlc", key) => profile.dlc.read_line(key, value),
                ("prompts", "style") => {
                    if let Some(style) = PromptStyle::of_word(value) {
                        profile.prompts = style;
                    }
                }
                ("pad", "menu_open") => {
                    if let Some(way) = MenuOpen::of_word(value) {
                        profile.menu_open = way;
                    }
                }
                ("pad", key) if key.eq_ignore_ascii_case("ignore_kbm") => {
                    profile.ignore_kbm = switch(value).unwrap_or(false);
                }
                ("pad", button) => {
                    if let Err(why) = profile.pad.read_line(button, value) {
                        skipped(button, value, why);
                    }
                }
                ("overlay", "view") => profile.advanced = value.eq_ignore_ascii_case("advanced"),
                ("overlay", "hidden") => {
                    for section in value.split(',') {
                        if let Some(i) = SECTIONS.iter().position(|k| k.eq_ignore_ascii_case(section.trim())) {
                            profile.hidden |= 1 << i;
                        }
                    }
                }
                ("overlay", "opacity") => {
                    if let Ok(v) = value.trim_end_matches('%').trim().parse::<i32>() {
                        profile.opacity = opacity_percent(v);
                    }
                }
                ("overlay", "simple_background") if *SIMPLE_BACKGROUND => {
                    if let Some(on) = switch(value) {
                        profile.simple_background = on;
                    }
                }
                ("overlay", "key") => {
                    if let Some(vk) = bindings::parse_key(value).filter(|vk| hotkey_allowed(*vk)) {
                        profile.hotkey = vk;
                    }
                }
                ("overlay", "scale") => {
                    if let Ok(v) = value.trim_end_matches('%').trim().parse::<u16>() {
                        profile.scale = scale_step(v);
                    }
                }
                ("overlay", "cycle_key") => {
                    if let Some(vk) = bindings::parse_key(value).filter(|vk| hotkey_allowed(*vk)) {
                        profile.cycle_key = vk;
                    }
                }
                ("overlay", "corner") => profile.corner = CORNERS.iter().position(|&s| s == value).unwrap_or(0),
                ("overlay", "simple_top_center") => profile.simple_top_center = raw == "true",
                ("overlay", "bench_position") => {
                    profile.bench_place = BENCH_PLACES.iter().position(|s| s.eq_ignore_ascii_case(value)).unwrap_or(0);
                }
                ("overlay", "bench_size") => profile.bench_full = value.eq_ignore_ascii_case(BENCH_SIZES[1]),
                ("overlay", "prep_overlay") => profile.prep_fullscreen = raw == "\"fullscreen\"",
                ("overlay", "shader_badge") => {
                    if let Some(on) = switch(value) {
                        profile.shader_badge = on;
                    }
                }
                _ => {}
            }
        }
    }
    profile
}

pub fn write(old: &str, p: &Profile) -> String {
    write_for(old, p, simple_close_enabled())
}

pub(crate) fn write_for(old: &str, p: &Profile, enabled: bool) -> String {
    let old = with_field(old, "prep_overlay", p.prep_overlay());
    let mut lines = Vec::new();
    let mut section = "";
    let mut has_overlay = false;
    let key = format!("key = \"{}\"", bindings::key_name(p.hotkey));
    let cycle_key = format!("cycle_key = \"{}\"", bindings::key_name(p.cycle_key));
    let scale = format!("scale = {}", p.scale);
    let corner = format!("corner = \"{}\"", CORNERS[p.corner.min(CORNERS.len() - 1)]);
    let view = format!("view = \"{}\"", if p.advanced { "advanced" } else { "simple" });
    let opacity = format!("opacity = {}", p.opacity);
    let hidden = format!(
        "hidden = \"{}\"",
        SECTIONS
            .iter()
            .enumerate()
            .filter(|(i, _)| p.hidden & (1 << i) != 0)
            .map(|(_, s)| *s)
            .collect::<Vec<_>>()
            .join(",")
    );
    let shader_badge = format!("shader_badge = {}", p.shader_badge);
    let bench_position = format!(
        "bench_position = \"{}\"",
        BENCH_PLACES[p.bench_place.min(BENCH_PLACES.len() - 1)]
    );
    let bench_size = format!(
        "bench_size = \"{}\"",
        BENCH_SIZES[usize::from(p.bench_full)]
    );
    let band = band_enabled();
    let mut overlay = vec![
        key,
        cycle_key,
        scale,
        corner,
        view,
        opacity,
        hidden,
        shader_badge,
        bench_position,
        bench_size,
    ];
    if enabled {
        overlay.push(format!("simple_close = {}", p.simple_close));
    }
    if *SIMPLE_BACKGROUND {
        overlay.push(format!("simple_background = {}", p.simple_background));
    }
    if band {
        overlay.push(format!("simple_top_center = {}", p.simple_top_center));
    }
    let written: [(&str, String); 6] = [
        ("keys", p.keys.text()),
        ("pad", p.pad.text() + &p.menu_open.text() + &format!("ignore_kbm = {}\n", p.ignore_kbm)),
        ("mouse", p.mouse.text()),
        ("dualsense", p.dualsense.text()),
        ("prompts", p.prompts.text()),
        ("dlc", p.dlc.text()),
    ];
    let mut kept: Vec<(&str, &str, Vec<&str>)> = Vec::new();
    let mut comments: Vec<&str> = Vec::new();
    for line in old.trim_start_matches('\u{feff}').lines() {
        let clean = line.split('#').next().unwrap_or("").trim();
        if let Some(name) = clean.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            section = name.trim();
            comments.clear();
            if section == "overlay" {
                has_overlay = true;
                lines.push(line.to_owned());
                lines.extend(overlay.clone());
                continue;
            }
        }
        if section == NativeKeys::SECTION
            || (section != "keys" && Context::of_section(section).is_some())
        {
            continue;
        }
        if let Some((_, text)) = written.iter().find(|(name, _)| *name == section) {
            match clean.split_once('=') {
                Some((key, value)) if !read_by_engine(section, key.trim(), value) => {
                    let key = key.trim();
                    kept.retain(|&(s, k, _)| (s, k) != (section, key));
                    let mut block: Vec<&str> = comments.drain(..).filter(|c| !text.lines().any(|t| t == c.trim())).collect();
                    block.push(line);
                    kept.push((section, key, block));
                }
                None if clean.is_empty() && line.trim_start().starts_with('#') => comments.push(line),
                _ => comments.clear(),
            }
            continue;
        }
        if section == "overlay"
            && clean.split_once('=').is_some_and(|(k, _)| {
                if (enabled && k.trim() == "simple_close") || (band && k.trim() == "simple_top_center") {
                    return true;
                }
                matches!(
                    k.trim(),
                    "key"
                        | "cycle_key"
                        | "scale"
                        | "corner"
                        | "view"
                        | "opacity"
                        | "hidden"
                        | "shader_badge"
                        | "bench_position"
                        | "bench_size"
                ) || (*SIMPLE_BACKGROUND && k.trim() == "simple_background")
            })
        {
            continue;
        }
        lines.push(line.to_owned());
    }
    if !has_overlay {
        lines.push("[overlay]".into());
        lines.extend(overlay);
    }
    for (name, mut text) in written {
        for (_, _, block) in kept.iter().filter(|(section, ..)| *section == name) {
            for line in block {
                text.push_str(line);
                text.push('\n');
            }
        }
        lines.push(text);
        if name == "keys" {
            for more in [p.layouts.text(), p.native.text()] {
                if !more.is_empty() {
                    lines.push(more);
                }
            }
        }
    }
    lines.join("\n")
}

fn read_by_engine(section: &str, key: &str, value: &str) -> bool {
    match section {
        "keys" => Action::of_name(key).is_some(),
        "pad" => {
            let button = |word: &str| super::padmap::Button::of_name(word.trim().trim_matches('"')).is_some();
            key == "menu_open"
                || key.eq_ignore_ascii_case("ignore_kbm")
                || button(key)
                || button(value.split('#').next().unwrap_or(""))
        }
        "mouse" => matches!(key, "enabled" | "sensitivity" | "invert_y" | "wheel_invert" | "wheel_zoom" | "vehicle_camera"),
        "dualsense" => {
            matches!(key, "adaptive_triggers" | "trigger_intensity" | "light_bar" | "haptics" | "vibration_intensity")
        }
        "prompts" => key == "style",
        "dlc" => matches!(key, "enabled" | "disabled"),
        _ => true,
    }
}

pub fn edit(
    old: Option<&str>,
    active: &Profile,
    change: impl FnOnce(&mut Profile),
) -> (Profile, String) {
    let before = old.map_or(*active, parse);
    let mut p = before;
    change(&mut p);
    let text = match old {
        Some(text)
            if p.prep_fullscreen != before.prep_fullscreen
                && p == (Profile { prep_fullscreen: p.prep_fullscreen, ..before }) =>
        {
            with_field(text, "prep_overlay", p.prep_overlay())
        }
        Some(text)
            if simple_close_enabled()
                && p.simple_close != before.simple_close
                && p == (Profile {
                    simple_close: p.simple_close,
                    ..before
                }) =>
        {
            write_simple_close(text, p.simple_close)
        }
        Some(text) if band_enabled() && p == before => text.to_owned(),
        Some(text)
            if band_enabled()
                && p == (Profile {
                    simple_top_center: p.simple_top_center,
                    ..before
                }) =>
        {
            with_field(text, "simple_top_center", &p.simple_top_center.to_string())
        }
        Some(text)
            if band_enabled()
                && p == (Profile {
                    corner: p.corner,
                    ..before
                }) =>
        {
            let corner = CORNERS[p.corner.min(CORNERS.len() - 1)];
            with_field(text, "corner", &format!("\"{corner}\""))
        }
        _ => write(old.unwrap_or(""), &p),
    };
    (p, text)
}

pub(crate) fn write_simple_close(text: &str, close: bool) -> String {
    with_field(text, "simple_close", if close { "true" } else { "false" })
}

pub fn band_enabled() -> bool {
    static ENABLED: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| std::env::var("KELVAROQ_F9_BAND").as_deref() != Ok("0"));
    *ENABLED
}

fn with_field(old: &str, key: &str, value: &str) -> String {
    let newline = if old.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::new();
    let mut overlay = false;
    let mut inserted = false;
    let entry = format!("{key} = {value}{newline}");
    for line in old.split_inclusive('\n') {
        let clean = line
            .trim_start_matches('\u{feff}')
            .split('#')
            .next()
            .unwrap_or("")
            .trim();
        if let Some(name) = clean.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            overlay = name.trim() == "overlay";
            if overlay && !inserted {
                out.push_str(line);
                if !line.ends_with('\n') {
                    out.push_str(newline);
                }
                out.push_str(&entry);
                inserted = true;
                continue;
            }
        } else if overlay && clean.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            continue;
        }
        out.push_str(line);
    }
    if !inserted {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(newline);
        }
        out.push_str("[overlay]");
        out.push_str(newline);
        out.push_str(&entry);
    }
    out
}

pub fn panel_key_held(held: &[u8], hotkey: u8) -> bool {
    hotkey != 0 && held.contains(&hotkey)
}

pub fn action_held(keys: &Bindings, action: Action, down: impl Fn(u8) -> bool) -> bool {
    keys.keys(action).iter().any(|&vk| vk != 0 && down(vk))
}

#[derive(Debug, Default)]
pub struct Watch {
    seen: Option<(Instant, Option<SystemTime>)>,
}

impl Watch {
    pub const EVERY: Duration = Duration::from_secs(1);

    pub const fn new() -> Watch {
        Watch { seen: None }
    }

    pub fn look(&mut self, now: Instant, stamp: impl FnOnce() -> Option<SystemTime>) -> Option<Option<SystemTime>> {
        if self.seen.is_some_and(|(at, _)| now.saturating_duration_since(at) < Self::EVERY) {
            return None;
        }
        let time = stamp();
        match self.seen.replace((now, time)) {
            Some((_, before)) if before != time => Some(before),
            _ => None,
        }
    }

    pub fn noted(&mut self, now: Instant, stamp: Option<SystemTime>) {
        self.seen = Some((now, stamp));
    }

    pub fn unread(&mut self, before: Option<SystemTime>) {
        if let Some((at, _)) = self.seen {
            self.seen = Some((at, before));
        }
    }
}
