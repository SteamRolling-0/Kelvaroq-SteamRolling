// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sony {
    DualShock4,
    DualSense,
}

pub const EDGE: u16 = 0x0DF2;

pub const FIRMWARE_REPORT: u8 = 0x20;

pub const IMPROVED_FROM: u16 = 0x0224;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Haptics {
    #[default]
    Classic,
    Improved,
    Audio,
}

pub fn firmware(report: &[u8]) -> Option<u16> {
    if report.first() != Some(&FIRMWARE_REPORT) {
        return None;
    }
    let version = report.get(44..46)?;
    Some(u16::from_le_bytes([version[0], version[1]]))
}

pub fn emulation(product: u16, firmware: Option<u16>) -> Haptics {
    if product == EDGE || firmware.is_some_and(|version| version >= IMPROVED_FROM) { Haptics::Improved } else { Haptics::Classic }
}

pub const ZONES: usize = 10;

pub const FORCE_MAX: u8 = 8;

pub const PAD_BLUE: [u8; 3] = [0x00, 0x00, 0x40];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pull {
    #[default]
    Free,
    Resist {
        from: u8,
        force: u8,
    },
    Catch {
        start: u8,
        end: u8,
        force: u8,
    },
    Buzz {
        from: u8,
        amplitude: u8,
        hz: u8,
    },
    ResistZones([u8; ZONES]),
    Ramp {
        start: u8,
        end: u8,
        start_force: u8,
        end_force: u8,
    },
    BuzzZones {
        hz: u8,
        amplitudes: [u8; ZONES],
    },
    Rumble {
        amplitude: u8,
        hz: u8,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Trigger(Side, Pull),
    RumbleEnd(Side),
    Light(Option<[u8; 3]>),
    Motors,
    Unknown,
}

const TARGET_LEFT_TRIGGER: u32 = 2;
const TARGET_RIGHT_TRIGGER: u32 = 3;
const TARGET_LIGHT: u32 = 4;

pub const KIND_RUMBLE: u8 = 6;

pub fn ask(kind: u8, target: u32, values: &[u8]) -> Ask {
    let at = |i: usize| values.get(i).copied();
    let zones = |from: usize| -> Option<[u8; ZONES]> { values.get(from..from + ZONES)?.try_into().ok() };
    let side = match target {
        0 | 1 => return if matches!(kind, 0 | 2 | 10) { Ask::Motors } else { Ask::Unknown },
        TARGET_LEFT_TRIGGER => Side::Left,
        TARGET_RIGHT_TRIGGER => Side::Right,
        TARGET_LIGHT => {
            return match kind {
                1 => match (at(0), at(1), at(2)) {
                    (Some(r), Some(g), Some(b)) => Ask::Light(Some([r, g, b])),
                    _ => Ask::Unknown,
                },
                2 => Ask::Light(None),
                _ => Ask::Unknown,
            };
        }
        _ => return Ask::Unknown,
    };
    if kind == KIND_RUMBLE {
        let Some(level) = values.get(..4).and_then(|b| <[u8; 4]>::try_from(b).ok()) else {
            return Ask::Unknown;
        };
        return rumble(f32::from_le_bytes(level)).map_or(Ask::RumbleEnd(side), |pull| Ask::Trigger(side, pull));
    }
    let pull = match kind {
        2 => Some(Pull::Free),
        3 => at(0).zip(at(1)).map(|(from, force)| Pull::Resist { from, force }),
        4 => match (at(0), at(1), at(2)) {
            (Some(start), Some(end), Some(force)) => Some(Pull::Catch { start, end, force }),
            _ => None,
        },
        5 => match (at(0), at(1), at(2)) {
            (Some(from), Some(amplitude), Some(hz)) => Some(Pull::Buzz { from, amplitude, hz }),
            _ => None,
        },
        7 => zones(0).map(Pull::ResistZones),
        8 => match (at(0), at(1), at(2), at(3)) {
            (Some(start), Some(end), Some(start_force), Some(end_force)) => Some(Pull::Ramp { start, end, start_force, end_force }),
            _ => None,
        },
        9 => at(0).zip(zones(1)).map(|(hz, amplitudes)| Pull::BuzzZones { hz, amplitudes }),
        _ => None,
    };
    pull.map_or(Ask::Unknown, |pull| Ask::Trigger(side, pull))
}

pub fn rumble(level: f32) -> Option<Pull> {
    if level.is_nan() || level <= 0.0 {
        return None;
    }
    let amplitude = (level.min(1.0) * f32::from(FORCE_MAX)).round() as u8;
    if amplitude == 0 {
        return None;
    }
    let hz = 28 + (u16::from(amplitude - 1) * 52 / u16::from(FORCE_MAX - 1)) as u8;
    Some(Pull::Rumble { amplitude, hz })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    pub left: Pull,
    pub right: Pull,
    pub left_rumble: Pull,
    pub right_rumble: Pull,
    pub light: Option<[u8; 3]>,
    pub light_driven: bool,
}

impl Asked {
    pub const NONE: Asked =
        Asked { left: Pull::Free, right: Pull::Free, left_rumble: Pull::Free, right_rumble: Pull::Free, light: None, light_driven: false };

    pub fn take(&mut self, ask: Ask) -> bool {
        let before = *self;
        match ask {
            Ask::Trigger(side, pull @ Pull::Rumble { .. }) => *self.rumble_of(side) = pull,
            Ask::Trigger(Side::Left, pull) => self.left = pull,
            Ask::Trigger(Side::Right, pull) => self.right = pull,
            Ask::RumbleEnd(side) => *self.rumble_of(side) = Pull::Free,
            Ask::Light(colour) => {
                self.light = colour;
                self.light_driven = true;
            }
            Ask::Motors | Ask::Unknown => {}
        }
        *self != before
    }

    fn rumble_of(&mut self, side: Side) -> &mut Pull {
        if side == Side::Left { &mut self.left_rumble } else { &mut self.right_rumble }
    }

    pub fn played(&self) -> (Pull, Pull) {
        let one = |effect: Pull, rumble: Pull| if trigger_bytes(effect, 100) == FREE { rumble } else { effect };
        (one(self.left, self.left_rumble), one(self.right, self.right_rumble))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub triggers: bool,
    pub percent: u8,
    pub light: bool,
}

impl Default for Choice {
    fn default() -> Self {
        Choice { triggers: true, percent: 100, light: true }
    }
}

pub fn scaled(force: u8, percent: u8) -> u8 {
    if force == 0 || percent == 0 {
        return 0;
    }
    let force = u16::from(force.min(FORCE_MAX));
    let share = u16::from(percent.min(100));
    ((force * share + 50) / 100).clamp(1, u16::from(FORCE_MAX)) as u8
}

pub const FREE: [u8; 11] = [0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

fn by_zone(mode: u8, forces: &[u8; ZONES]) -> [u8; 11] {
    let mut marked = 0u16;
    let mut packed = 0u32;
    for (zone, &force) in forces.iter().enumerate() {
        if force == 0 {
            continue;
        }
        marked |= 1 << zone;
        packed |= u32::from(force.min(FORCE_MAX) - 1) << (3 * zone);
    }
    if marked == 0 {
        return FREE;
    }
    let mut bytes = [0u8; 11];
    bytes[0] = mode;
    bytes[1..3].copy_from_slice(&marked.to_le_bytes());
    bytes[3..7].copy_from_slice(&packed.to_le_bytes());
    bytes
}

fn from_zone(from: u8, force: u8) -> [u8; ZONES] {
    let mut forces = [0u8; ZONES];
    if usize::from(from) < ZONES {
        forces[usize::from(from)..].fill(force);
    }
    forces
}

pub fn trigger_bytes(pull: Pull, percent: u8) -> [u8; 11] {
    let s = |force: u8| scaled(force, percent);
    match pull {
        Pull::Free => FREE,
        Pull::Resist { from, force } => by_zone(0x21, &from_zone(from, s(force))),
        Pull::ResistZones(forces) => by_zone(0x21, &forces.map(s)),
        Pull::Ramp { start, end, start_force, end_force } => {
            let end = end.min(ZONES as u8 - 1);
            if end <= start {
                return FREE;
            }
            let mut forces = [0u8; ZONES];
            let span = i32::from(end - start);
            for (zone, force) in forces.iter_mut().enumerate().skip(usize::from(start)) {
                let step = (zone as i32 - i32::from(start)).min(span);
                let along = i32::from(start_force) * span + (i32::from(end_force) - i32::from(start_force)) * step;
                *force = s(((along + span / 2) / span).clamp(0, i32::from(FORCE_MAX)) as u8);
            }
            by_zone(0x21, &forces)
        }
        Pull::Catch { start, end, force } => {
            let force = s(force);
            if force == 0 || !(2..=7).contains(&start) || end <= start || end > 8 {
                return FREE;
            }
            let mut bytes = [0u8; 11];
            bytes[0] = 0x25;
            bytes[1..3].copy_from_slice(&((1u16 << start) | (1u16 << end)).to_le_bytes());
            bytes[3] = force - 1;
            bytes
        }
        Pull::Buzz { from, amplitude, hz } => buzz(&from_zone(from, s(amplitude)), hz),
        Pull::BuzzZones { hz, amplitudes } => buzz(&amplitudes.map(s), hz),
        Pull::Rumble { amplitude, hz } => buzz(&from_zone(0, s(amplitude)), hz),
    }
}

fn buzz(amplitudes: &[u8; ZONES], hz: u8) -> [u8; 11] {
    if hz == 0 {
        return FREE;
    }
    let mut bytes = by_zone(0x26, amplitudes);
    if bytes[0] == 0x26 {
        bytes[9] = hz;
    }
    bytes
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Out {
    pub low: u8,
    pub high: u8,
    pub left: Option<[u8; 11]>,
    pub right: Option<[u8; 11]>,
    pub light: Option<[u8; 3]>,
    pub light_setup: bool,
    pub haptics: Haptics,
}

const BLUETOOTH: usize = 78;
const CRC_AT: usize = 74;

pub fn report(pad: Sony, bluetooth: bool, sequence: u8, length: usize, out: &Out) -> Vec<u8> {
    let shortest = match (pad, bluetooth) {
        (_, true) => BLUETOOTH,
        (Sony::DualSense, false) => 48,
        (Sony::DualShock4, false) => 32,
    };
    let mut r = vec![0u8; shortest];
    let at = match (pad, bluetooth) {
        (Sony::DualSense, false) => {
            r[0] = 0x02;
            1
        }
        (Sony::DualSense, true) => {
            r[0] = 0x31;
            r[1] = (sequence & 0x0F) << 4;
            r[2] = 0x10;
            3
        }
        (Sony::DualShock4, false) => {
            r[0] = 0x05;
            1
        }
        (Sony::DualShock4, true) => {
            r[0] = 0x11;
            r[1] = 0xC0;
            3
        }
    };
    match pad {
        Sony::DualSense => {
            match out.haptics {
                Haptics::Classic => r[at] = 0x03,
                Haptics::Improved => {
                    r[at] = 0x02;
                    r[at + 38] |= 0x04;
                }
                Haptics::Audio => {}
            }
            if out.haptics != Haptics::Audio {
                r[at + 2] = out.high;
                r[at + 3] = out.low;
            }
            if let Some(bytes) = out.right {
                r[at] |= 0x04;
                r[at + 10..at + 21].copy_from_slice(&bytes);
            }
            if let Some(bytes) = out.left {
                r[at] |= 0x08;
                r[at + 21..at + 32].copy_from_slice(&bytes);
            }
            if let Some(colour) = out.light {
                r[at + 1] |= 0x04;
                r[at + 44..at + 47].copy_from_slice(&colour);
            }
            if out.light_setup {
                r[at + 38] |= 0x02;
                r[at + 41] = 0x02;
            }
        }
        Sony::DualShock4 => {
            r[at] = 0x01;
            r[at + 3] = out.high;
            r[at + 4] = out.low;
            if let Some(colour) = out.light {
                r[at] |= 0x02;
                r[at + 5..at + 8].copy_from_slice(&colour);
            }
        }
    }
    if bluetooth {
        let crc = crc32(&[&[0xA2], &r[..CRC_AT]]);
        r[CRC_AT..BLUETOOTH].copy_from_slice(&crc.to_le_bytes());
    }
    if length > r.len() {
        r.resize(length, 0);
    }
    r
}

pub fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = !0u32;
    for &byte in parts.iter().flat_map(|part| part.iter()) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let low = crc & 1;
            crc >>= 1;
            if low != 0 {
                crc ^= 0xEDB8_8320;
            }
        }
    }
    !crc
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sent {
    pub low: u8,
    pub high: u8,
    pub left: Option<[u8; 11]>,
    pub right: Option<[u8; 11]>,
    pub light: Option<[u8; 3]>,
    pub light_set_up: bool,
    pub haptics: Option<Haptics>,
    pub sequence: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hold {
    pub motors: (u8, u8),
    pub left: [u8; 11],
    pub right: [u8; 11],
    pub light: Option<[u8; 3]>,
    pub haptics: Haptics,
    pub light_ready: bool,
    pub light_stale: bool,
}

impl Sent {
    pub fn next(&self, hold: &Hold) -> Option<(Out, Sent)> {
        let (low, high) = hold.motors;
        let mut out = Out { low, high, haptics: hold.haptics, ..Out::default() };
        let mut after = Sent { low, high, haptics: Some(hold.haptics), ..*self };
        let mut changed = (low, high) != (self.low, self.high) || self.haptics != Some(hold.haptics);
        if self.left != Some(hold.left) {
            out.left = Some(hold.left);
            after.left = Some(hold.left);
            changed = true;
        }
        if self.right != Some(hold.right) {
            out.right = Some(hold.right);
            after.right = Some(hold.right);
            changed = true;
        }
        match (hold.light, self.light) {
            (Some(_), _) if !self.light_set_up => {
                if hold.light_ready {
                    out.light_setup = true;
                    after.light_set_up = true;
                    changed = true;
                }
            }
            (Some(colour), sent) if sent != Some(colour) || hold.light_stale => {
                out.light = Some(colour);
                after.light = Some(colour);
                changed = true;
            }
            (None, Some(_)) => {
                out.light = Some(PAD_BLUE);
                after.light = None;
                changed = true;
            }
            _ => {}
        }
        if !changed {
            return None;
        }
        after.sequence = (self.sequence + 1) & 0x0F;
        Some((out, after))
    }
}

pub fn wanted(asked: &Asked, title: bool, levels: (f32, f32), choice: Choice) -> ([u8; 11], [u8; 11], Option<[u8; 3]>) {
    let _ = levels;
    let (left, right) = if !choice.triggers || !title {
        (FREE, FREE)
    } else {
        let (left, right) = asked.played();
        (trigger_bytes(left, choice.percent), trigger_bytes(right, choice.percent))
    };
    let light = (choice.light && asked.light_driven).then(|| asked.light.unwrap_or(PAD_BLUE));
    (left, right, light)
}
