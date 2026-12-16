// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::settings::bindings::Action;

pub(crate) const fn hash(name: &str) -> u32 {
    let bytes = name.as_bytes();
    let mut h: u32 = 0;
    let mut i = 0;
    while i < bytes.len() {
        h = h.wrapping_add(bytes[i].to_ascii_lowercase() as u32);
        h = h.wrapping_add(h << 10);
        h ^= h >> 6;
        i += 1;
    }
    h = h.wrapping_add(h << 3);
    h ^= h >> 11;
    h.wrapping_add(h << 15)
}

pub(crate) fn action_hash(name: &str) -> u32 {
    let mut full = String::with_capacity(6 + name.len());
    full.push_str("INPUT_");
    full.push_str(name);
    hash(&full)
}

pub(crate) const ANCHORS: [(Action, &str); 16] = [
    (Action::A, "SCRIPT_RDOWN"),
    (Action::B, "SCRIPT_RRIGHT"),
    (Action::X, "SCRIPT_RLEFT"),
    (Action::Y, "SCRIPT_RUP"),
    (Action::LeftShoulder, "SCRIPT_LB"),
    (Action::RightShoulder, "SCRIPT_RB"),
    (Action::LeftTrigger, "SCRIPT_LT"),
    (Action::RightTrigger, "SCRIPT_RT"),
    (Action::LeftStickClick, "SCRIPT_LS"),
    (Action::RightStickClick, "SCRIPT_RS"),
    (Action::View, "SCRIPT_SELECT"),
    (Action::Menu, "FRONTEND_PAUSE"),
    (Action::DpadUp, "SCRIPT_PAD_UP"),
    (Action::DpadDown, "SCRIPT_PAD_DOWN"),
    (Action::DpadLeft, "SCRIPT_PAD_LEFT"),
    (Action::DpadRight, "SCRIPT_PAD_RIGHT"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    Full(i8),
    Half,
    Press,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Up,
    Down,
    Left,
    Right,
}

pub(crate) const LEFT_STICK: &[(&str, Way, Axis)] = &[
    ("MOVE_UD", Way::Up, Axis::Full(-1)),
    ("MOVE_LR", Way::Right, Axis::Full(1)),
    ("MOVE_UP_ONLY", Way::Up, Axis::Half),
    ("MOVE_DOWN_ONLY", Way::Down, Axis::Half),
    ("MOVE_LEFT_ONLY", Way::Left, Axis::Half),
    ("MOVE_RIGHT_ONLY", Way::Right, Axis::Half),
    ("VEH_MOVE_UD", Way::Up, Axis::Full(-1)),
    ("VEH_MOVE_LR", Way::Right, Axis::Full(1)),
    ("VEH_MOVE_UP_ONLY", Way::Up, Axis::Half),
    ("VEH_MOVE_DOWN_ONLY", Way::Down, Axis::Half),
    ("VEH_MOVE_LEFT_ONLY", Way::Left, Axis::Half),
    ("VEH_MOVE_RIGHT_ONLY", Way::Right, Axis::Half),
    ("VEH_CAR_TURN_LR", Way::Right, Axis::Full(1)),
    ("VEH_CAR_TURN_LEFT_ONLY", Way::Left, Axis::Half),
    ("VEH_CAR_TURN_RIGHT_ONLY", Way::Right, Axis::Half),
    ("VEH_BOAT_TURN_LR", Way::Right, Axis::Full(1)),
    ("VEH_BOAT_TURN_LEFT_ONLY", Way::Left, Axis::Half),
    ("VEH_BOAT_TURN_RIGHT_ONLY", Way::Right, Axis::Half),
    ("VEH_SUB_TURN_LR", Way::Right, Axis::Full(1)),
    ("VEH_SUB_PITCH_UD", Way::Up, Axis::Full(-1)),
    ("VEH_FLY_ROLL_LR", Way::Right, Axis::Full(1)),
    ("VEH_FLY_ROLL_LEFT_ONLY", Way::Left, Axis::Half),
    ("VEH_FLY_ROLL_RIGHT_ONLY", Way::Right, Axis::Half),
    ("VEH_FLY_PITCH_UD", Way::Up, Axis::Full(-1)),
    ("VEH_FLY_PITCH_UP_ONLY", Way::Up, Axis::Half),
    ("VEH_FLY_PITCH_DOWN_ONLY", Way::Down, Axis::Half),
    ("VEH_PLANE_ROLL_LR", Way::Right, Axis::Full(1)),
    ("VEH_PLANE_ROLL_LEFT_ONLY", Way::Left, Axis::Half),
    ("VEH_PLANE_ROLL_RIGHT_ONLY", Way::Right, Axis::Half),
    ("VEH_PLANE_PITCH_UD", Way::Up, Axis::Full(-1)),
    ("VEH_PLANE_PITCH_UP_ONLY", Way::Up, Axis::Half),
    ("VEH_PLANE_PITCH_DOWN_ONLY", Way::Down, Axis::Half),
    ("PARACHUTE_TURN_LR", Way::Right, Axis::Full(1)),
    ("PARACHUTE_TURN_LEFT_ONLY", Way::Left, Axis::Half),
    ("PARACHUTE_TURN_RIGHT_ONLY", Way::Right, Axis::Half),
    ("PARACHUTE_PITCH_UD", Way::Up, Axis::Full(-1)),
    ("PARACHUTE_PITCH_UP_ONLY", Way::Up, Axis::Half),
    ("PARACHUTE_PITCH_DOWN_ONLY", Way::Down, Axis::Half),
    ("SCRIPT_LEFT_AXIS_X", Way::Right, Axis::Full(1)),
    ("SCRIPT_LEFT_AXIS_Y", Way::Up, Axis::Full(-1)),
    ("SCRIPTED_FLY_LR", Way::Right, Axis::Full(1)),
    ("SCRIPTED_FLY_UD", Way::Up, Axis::Full(-1)),
    ("FRONTEND_AXIS_X", Way::Right, Axis::Full(1)),
    ("FRONTEND_AXIS_Y", Way::Up, Axis::Full(-1)),
    ("GAME_MENU_LEFT_AXIS_X", Way::Right, Axis::Full(1)),
    ("GAME_MENU_LEFT_AXIS_Y", Way::Up, Axis::Full(-1)),
    ("SPORTS_LEFT_AXIS_X", Way::Right, Axis::Full(1)),
    ("SPORTS_LEFT_AXIS_Y", Way::Up, Axis::Full(-1)),
    ("LOCKPICK_LEFT_LR", Way::Right, Axis::Full(1)),
    ("LOCKPICK_LEFT_UD", Way::Up, Axis::Full(-1)),
    ("MINIGAME_MOVE_LR", Way::Right, Axis::Full(1)),
    ("MINIGAME_MOVE_UD", Way::Up, Axis::Full(-1)),
    ("MINIGAME_ROTATE_LEFT_STICK_X", Way::Right, Axis::Full(1)),
    ("MINIGAME_ROTATE_LEFT_STICK_Y", Way::Up, Axis::Full(-1)),
    ("INSPECT_LR", Way::Right, Axis::Full(1)),
    ("INSPECT_UD", Way::Up, Axis::Full(-1)),
    ("GAME_MENU_STICK_UP", Way::Up, Axis::Press),
    ("GAME_MENU_STICK_DOWN", Way::Down, Axis::Press),
    ("GAME_MENU_STICK_LEFT", Way::Left, Axis::Press),
    ("GAME_MENU_STICK_RIGHT", Way::Right, Axis::Press),
    ("FRONTEND_NAV_UP", Way::Up, Axis::Press),
    ("FRONTEND_NAV_DOWN", Way::Down, Axis::Press),
    ("FRONTEND_NAV_LEFT", Way::Left, Axis::Press),
    ("FRONTEND_NAV_RIGHT", Way::Right, Axis::Press),
    ("SHOP_MENU_STICK_LEFT", Way::Left, Axis::Press),
    ("SHOP_MENU_STICK_RIGHT", Way::Right, Axis::Press),
    ("HUD_QUICK_SELECT_STICK_UP", Way::Up, Axis::Press),
    ("HUD_QUICK_SELECT_STICK_DOWN", Way::Down, Axis::Press),
];

pub(crate) const RIGHT_STICK: &[(&str, Way, Axis)] = &[
    ("LOOK_LR", Way::Right, Axis::Full(1)),
    ("LOOK_UD", Way::Up, Axis::Full(-1)),
    ("LOOK_UP_ONLY", Way::Up, Axis::Half),
    ("LOOK_DOWN_ONLY", Way::Down, Axis::Half),
    ("LOOK_LEFT_ONLY", Way::Left, Axis::Half),
    ("LOOK_RIGHT_ONLY", Way::Right, Axis::Half),
    ("VEH_GUN_LR", Way::Right, Axis::Full(1)),
    ("VEH_GUN_UD", Way::Up, Axis::Full(-1)),
    ("SCRIPT_RIGHT_AXIS_X", Way::Right, Axis::Full(1)),
    ("SCRIPT_RIGHT_AXIS_Y", Way::Up, Axis::Full(-1)),
    ("FRONTEND_RIGHT_AXIS_X", Way::Right, Axis::Full(1)),
    ("FRONTEND_RIGHT_AXIS_Y", Way::Up, Axis::Full(-1)),
    ("GAME_MENU_RIGHT_AXIS_X", Way::Right, Axis::Full(1)),
    ("GAME_MENU_RIGHT_AXIS_Y", Way::Up, Axis::Full(-1)),
    ("SPORTS_RIGHT_AXIS_X", Way::Right, Axis::Full(1)),
    ("SPORTS_RIGHT_AXIS_Y", Way::Up, Axis::Full(-1)),
    ("LOCKPICK_RIGHT_LR", Way::Right, Axis::Full(1)),
    ("LOCKPICK_RIGHT_UD", Way::Up, Axis::Full(-1)),
    ("MINIGAME_ROTATE_RIGHT_STICK_X", Way::Right, Axis::Full(1)),
    ("MINIGAME_ROTATE_RIGHT_STICK_Y", Way::Up, Axis::Full(-1)),
    ("HUD_QUICK_SELECT_RIGHT_AXIS_X", Way::Right, Axis::Full(1)),
    ("HUD_QUICK_SELECT_RIGHT_AXIS_Y", Way::Up, Axis::Full(-1)),
];

pub(crate) const PRESSURE: &[&str] = &[
    "SCRIPT_LT",
    "SCRIPT_RT",
    "CONTEXT_LT",
    "CONTEXT_RT",
    "VEH_ACCELERATE",
    "VEH_CAR_ACCELERATE",
    "VEH_BOAT_ACCELERATE",
];

#[cfg(test)]
pub(crate) fn all() -> impl Iterator<Item = &'static str> {
    ANCHORS
        .iter()
        .map(|(_, n)| *n)
        .chain(LEFT_STICK.iter().map(|(n, _, _)| *n))
        .chain(RIGHT_STICK.iter().map(|(n, _, _)| *n))
        .chain(PRESSURE.iter().copied())
}
