// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub const MENU: u32 = 0x1;
pub const VIEW: u32 = 0x2;
pub const A: u32 = 0x4;
pub const B: u32 = 0x8;
pub const X: u32 = 0x10;
pub const Y: u32 = 0x20;
pub const UP: u32 = 0x40;
pub const DOWN: u32 = 0x80;
pub const LEFT: u32 = 0x100;
pub const RIGHT: u32 = 0x200;
pub const LEFT_SHOULDER: u32 = 0x400;
pub const RIGHT_SHOULDER: u32 = 0x800;
pub const LEFT_STICK: u32 = 0x1000;
pub const RIGHT_STICK: u32 = 0x2000;
pub const GUIDE: u32 = 0x4000;

pub const BUTTONS: [(i32, u32); 16] = [
    (0, A),
    (1, B),
    (2, X),
    (3, Y),
    (4, VIEW),
    (5, GUIDE),
    (6, MENU),
    (7, LEFT_STICK),
    (8, RIGHT_STICK),
    (9, LEFT_SHOULDER),
    (10, RIGHT_SHOULDER),
    (11, UP),
    (12, DOWN),
    (13, LEFT),
    (14, RIGHT),
    (20, VIEW),
];

pub const AXIS_COUNT: usize = 6;
pub const TRIGGER_DOWN: i16 = 16384;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pad {
    pub buttons: u32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
}

pub fn buttons(down: impl Fn(i32) -> bool) -> u32 {
    BUTTONS.iter().filter(|&&(button, _)| down(button)).fold(0, |all, (_, bit)| all | bit)
}

pub fn state(buttons: u32, axes: [i16; AXIS_COUNT]) -> Pad {
    let [left_x, left_y, right_x, right_y, left_trigger, right_trigger] = axes.map(f32::from);
    let stick = |v: f32| (v / 32767.0).clamp(-1.0, 1.0);
    let trigger = |v: f32| (v / 32767.0).clamp(0.0, 1.0);
    Pad {
        buttons,
        left_trigger: trigger(left_trigger),
        right_trigger: trigger(right_trigger),
        left_x: stick(left_x),
        left_y: stick(-left_y),
        right_x: stick(right_x),
        right_y: stick(-right_y),
    }
}

pub fn triggers_down(axes: [i16; AXIS_COUNT]) -> [bool; 2] {
    [axes[4] >= TRIGGER_DOWN, axes[5] >= TRIGGER_DOWN]
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Family {
    #[default]
    Xbox = 0,
    PlayStation = 1,
    Nintendo = 2,
}

impl Family {
    pub fn of_byte(byte: u8) -> Family {
        match byte {
            1 => Family::PlayStation,
            2 => Family::Nintendo,
            _ => Family::Xbox,
        }
    }

    pub fn byte(self) -> u8 {
        self as u8
    }

    pub fn name(self) -> &'static str {
        match self {
            Family::Xbox => "Xbox",
            Family::PlayStation => "PlayStation",
            Family::Nintendo => "Nintendo",
        }
    }
}

const LABEL_A: i32 = 1;
const LABEL_B: i32 = 2;
const LABEL_CROSS: i32 = 5;

const TYPE_PS3: i32 = 4;
const TYPE_PS5: i32 = 6;
const TYPE_SWITCH_PRO: i32 = 7;
const TYPE_JOYCON_PAIR: i32 = 10;

pub fn family(kind: i32, south: i32, east: i32) -> Family {
    match (south, east) {
        (LABEL_CROSS, _) => Family::PlayStation,
        (LABEL_B, LABEL_A) => Family::Nintendo,
        (LABEL_A, _) => Family::Xbox,
        _ => match kind {
            TYPE_PS3..=TYPE_PS5 => Family::PlayStation,
            TYPE_SWITCH_PRO..=TYPE_JOYCON_PAIR => Family::Nintendo,
            _ => Family::Xbox,
        },
    }
}

pub fn type_name(kind: i32) -> &'static str {
    match kind {
        1 => "standard",
        2 => "Xbox 360",
        3 => "Xbox One",
        4 => "PS3",
        5 => "PS4",
        6 => "PS5",
        7 => "Switch Pro",
        8 => "Joy-Con (L)",
        9 => "Joy-Con (R)",
        10 => "Joy-Con pair",
        11 => "GameCube",
        12 => "Steam",
        _ => "unknown",
    }
}

pub fn label_name(label: i32) -> &'static str {
    match label {
        1 => "A",
        2 => "B",
        3 => "X",
        4 => "Y",
        5 => "Cross",
        6 => "Circle",
        7 => "Square",
        8 => "Triangle",
        _ => "?",
    }
}

pub fn hint_true(value: Option<&str>) -> bool {
    value.is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

pub fn steam_pad_driver(switch: Option<&str>, started: bool, set: bool) -> bool {
    switch.map(str::trim) != Some("0") && !started && !set
}
