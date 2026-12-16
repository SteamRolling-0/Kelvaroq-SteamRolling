// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    XInput,
    PlayStation,
    Sdl,
}

impl Path {
    pub fn name(self) -> &'static str {
        match self {
            Path::XInput => "XInput",
            Path::PlayStation => "HID PS",
            Path::Sdl => "SDL",
        }
    }
}

pub const VALVE_VENDOR_ID: u16 = 0x28DE;
pub const STEAM_VIRTUAL: u16 = 0x11FF;
pub const SONY: u16 = 0x054C;
pub const DUALSHOCK4: [u16; 3] = [0x05C4, 0x09CC, 0x0BA0];
pub const DUALSENSE: [u16; 2] = [0x0CE6, 0x0DF2];

pub const HID_WHY: &str = "a DualShock 4 or DualSense, which our HID reader reads";

pub fn playstation_hid(vendor: u16, product: u16) -> bool {
    vendor == SONY && (DUALSHOCK4.contains(&product) || DUALSENSE.contains(&product))
}

pub const SDL_XINPUT: u8 = b'x';
pub const SDL_HIDAPI: u8 = b'h';

const TYPE_XBOX360: i32 = 2;
const TYPE_XBOXONE: i32 = 3;
const TYPE_PS3: i32 = 4;
const TYPE_PS5: i32 = 6;
const TYPE_SWITCH_PRO: i32 = 7;
const TYPE_JOYCON_PAIR: i32 = 10;
const TYPE_GAMECUBE: i32 = 11;
const TYPE_STEAM: i32 = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listed {
    pub driver: u8,
    pub kind: i32,
    pub vendor: u16,
    pub product: u16,
}

pub fn route(pad: Listed) -> (Path, &'static str) {
    if pad.vendor == VALVE_VENDOR_ID && pad.product == STEAM_VIRTUAL {
        return (Path::XInput, "Steam Input's virtual pad, an XInput device");
    }
    if pad.driver == SDL_XINPUT {
        return (Path::XInput, "an XInput device, which XInput reads");
    }
    if matches!(pad.kind, TYPE_XBOX360 | TYPE_XBOXONE) {
        return (Path::XInput, "an Xbox pad, which XInput reads");
    }
    if playstation_hid(pad.vendor, pad.product) {
        return (Path::PlayStation, HID_WHY);
    }
    let why = match pad.kind {
        TYPE_SWITCH_PRO..=TYPE_JOYCON_PAIR => "a Nintendo pad, which neither XInput nor our HID reader reads",
        TYPE_GAMECUBE => "a GameCube pad, which neither XInput nor our HID reader reads",
        TYPE_STEAM => "a Steam pad that Steam Input does not hold, which neither XInput nor our HID reader reads",
        TYPE_PS3..=TYPE_PS5 => "a PlayStation-type pad our HID reader does not read",
        _ if pad.driver == SDL_HIDAPI => "a pad SDL's HIDAPI drivers read, which neither XInput nor our HID reader reads",
        _ => "a DirectInput pad SDL has a mapping for, which neither XInput nor our HID reader reads",
    };
    (Path::Sdl, why)
}

pub fn xinput_why(ids: Option<(u16, u16)>) -> &'static str {
    let (vendor, product) = ids.unwrap_or_default();
    route(Listed { driver: SDL_XINPUT, kind: 0, vendor, product }).1
}

pub fn xinput_kind(subtype: u8) -> &'static str {
    match subtype {
        1 => "gamepad",
        2 => "wheel",
        3 => "arcade stick",
        4 => "flight stick",
        5 => "dance pad",
        6 | 7 | 11 => "guitar",
        8 => "drum kit",
        19 => "arcade pad",
        _ => "unknown kind",
    }
}

pub fn xinput_left_out(xinput: Option<(u16, u16)>, sdl: &[(u16, u16)]) -> bool {
    match xinput {
        Some((VALVE_VENDOR_ID, STEAM_VIRTUAL)) | None => false,
        Some(ids) => sdl.contains(&ids),
    }
}
