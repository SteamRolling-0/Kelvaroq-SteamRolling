// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Button {
    A,
    B,
    X,
    Y,
    LB,
    RB,
    LT,
    RT,
    LS,
    RS,
    View,
    Menu,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
}

pub const GUIDE_BIT: u32 = 0x4000;

pub const GUIDE_DOWN: u32 = 1 << Button::COUNT;

pub const PULL: f32 = 0.5;
pub const RELEASE: f32 = 0.35;

const ALIASES: [(&str, Button); 14] = [
    ("Cross", Button::A),
    ("Circle", Button::B),
    ("Square", Button::X),
    ("Triangle", Button::Y),
    ("L1", Button::LB),
    ("R1", Button::RB),
    ("L2", Button::LT),
    ("R2", Button::RT),
    ("L3", Button::LS),
    ("R3", Button::RS),
    ("Create", Button::View),
    ("Share", Button::View),
    ("Touchpad", Button::View),
    ("Options", Button::Menu),
];

const SYSTEM: [&str; 4] = ["PS", "Guide", "Home", "Xbox"];

impl Button {
    pub const COUNT: usize = 16;
    pub const ALL: [Button; Button::COUNT] = [
        Button::A,
        Button::B,
        Button::X,
        Button::Y,
        Button::LB,
        Button::RB,
        Button::LT,
        Button::RT,
        Button::LS,
        Button::RS,
        Button::View,
        Button::Menu,
        Button::DPadUp,
        Button::DPadDown,
        Button::DPadLeft,
        Button::DPadRight,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn name(self) -> &'static str {
        match self {
            Button::A => "A",
            Button::B => "B",
            Button::X => "X",
            Button::Y => "Y",
            Button::LB => "LB",
            Button::RB => "RB",
            Button::LT => "LT",
            Button::RT => "RT",
            Button::LS => "LS",
            Button::RS => "RS",
            Button::View => "View",
            Button::Menu => "Menu",
            Button::DPadUp => "DPadUp",
            Button::DPadDown => "DPadDown",
            Button::DPadLeft => "DPadLeft",
            Button::DPadRight => "DPadRight",
        }
    }

    pub const fn action_name(self) -> &'static str {
        match self {
            Button::DPadUp => "DpadUp",
            Button::DPadDown => "DpadDown",
            Button::DPadLeft => "DpadLeft",
            Button::DPadRight => "DpadRight",
            other => other.name(),
        }
    }

    pub fn of_name(word: &str) -> Option<Button> {
        let word = word.trim();
        Button::ALL
            .into_iter()
            .find(|b| b.name().eq_ignore_ascii_case(word))
            .or_else(|| ALIASES.iter().find(|(n, _)| n.eq_ignore_ascii_case(word)).map(|&(_, b)| b))
    }

    pub const fn is_trigger(self) -> bool {
        matches!(self, Button::LT | Button::RT)
    }

    pub const fn bit(self) -> u32 {
        match self {
            Button::Menu => 0x1,
            Button::View => 0x2,
            Button::A => 0x4,
            Button::B => 0x8,
            Button::X => 0x10,
            Button::Y => 0x20,
            Button::DPadUp => 0x40,
            Button::DPadDown => 0x80,
            Button::DPadLeft => 0x100,
            Button::DPadRight => 0x200,
            Button::LB => 0x400,
            Button::RB => 0x800,
            Button::LS => 0x1000,
            Button::RS => 0x2000,
            Button::LT | Button::RT => 0,
        }
    }
}

const BITS: u32 = {
    let mut all = 0;
    let mut i = 0;
    while i < Button::COUNT {
        all |= Button::ALL[i].bit();
        i += 1;
    }
    all
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PadMap {
    to: [Button; Button::COUNT],
}

impl Default for PadMap {
    fn default() -> Self {
        PadMap { to: Button::ALL }
    }
}

impl PadMap {
    pub fn target(&self, physical: Button) -> Button {
        self.to[physical.index()]
    }

    pub fn is_identity(&self) -> bool {
        self.to == Button::ALL
    }

    pub fn sources(&self, console: Button) -> impl Iterator<Item = Button> + '_ {
        Button::ALL.into_iter().filter(move |&p| self.target(p) == console)
    }

    pub fn assign(&mut self, console: Button, physical: Button) -> Option<Button> {
        let before = self.target(physical);
        if before == console {
            return None;
        }
        for to in &mut self.to {
            if *to == console {
                *to = before;
            }
        }
        self.to[physical.index()] = console;
        Some(before)
    }

    pub fn reset_one(&mut self, console: Button) {
        self.assign(console, console);
    }

    pub fn reset(&mut self) {
        *self = PadMap::default();
    }

    pub fn read_line(&mut self, physical: &str, console: &str) -> Result<(), String> {
        let named = |word: &str| -> Result<Button, String> {
            let word = word.trim();
            if SYSTEM.iter().any(|s| s.eq_ignore_ascii_case(word)) {
                return Err(format!("{word:?} is the guide button, which the system keeps"));
            }
            Button::of_name(word).ok_or_else(|| format!("{word:?} is not a pad button's name"))
        };
        let (from, to) = (named(physical)?, named(console)?);
        self.to[from.index()] = to;
        Ok(())
    }

    pub fn text(&self) -> String {
        let mut t = String::from(
            "[pad]\n\
             # The controller's buttons: physical button = \"console button it plays\". A swap is two lines (A = \"B\", B = \"A\").\n\
             # Names: A B X Y LB RB LT RT LS RS View Menu DPadUp DPadDown DPadLeft DPadRight (or Cross Circle Square Triangle\n\
             # L1 R1 L2 R2 L3 R3 Create Options). A button not listed plays its own; no line at all: the defaults.\n",
        );
        for p in Button::ALL {
            let to = self.target(p);
            if to != p {
                t += &format!("{} = \"{}\"\n", p.name(), to.name());
            }
        }
        t
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pulled([bool; 2]);

impl Pulled {
    pub fn update(&mut self, triggers: [f32; 2]) -> [bool; 2] {
        for (down, v) in self.0.iter_mut().zip(triggers) {
            if v >= PULL {
                *down = true;
            } else if v < RELEASE || v.is_nan() {
                *down = false;
            }
        }
        self.0
    }
}

pub fn down(buttons: u32, pulled: [bool; 2]) -> u32 {
    let mut out = Button::ALL
        .into_iter()
        .filter(|b| !b.is_trigger() && buttons & b.bit() != 0)
        .fold(0, |all, b| all | (1 << b.index()));
    if pulled[0] {
        out |= 1 << Button::LT.index();
    }
    if pulled[1] {
        out |= 1 << Button::RT.index();
    }
    if buttons & GUIDE_BIT != 0 {
        out |= GUIDE_DOWN;
    }
    out
}

pub fn apply(map: &PadMap, buttons: u32, triggers: [f32; 2], pulled: [bool; 2]) -> (u32, [f32; 2]) {
    if map.is_identity() {
        return (buttons, triggers);
    }
    let mut out = buttons & !BITS;
    let mut analog = [0.0_f32; 2];
    for p in Button::ALL {
        let (pressed, value) = match p {
            Button::LT => (pulled[0], triggers[0]),
            Button::RT => (pulled[1], triggers[1]),
            _ => {
                let on = buttons & p.bit() != 0;
                (on, f32::from(u8::from(on)))
            }
        };
        match map.target(p) {
            Button::LT => analog[0] = analog[0].max(value),
            Button::RT => analog[1] = analog[1].max(value),
            to if pressed => out |= to.bit(),
            _ => {}
        }
    }
    (out, analog)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capture {
    pub console: Button,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Kept,
    Swapped { physical: Button, with: Button },
    Cancelled,
}

impl Capture {
    pub fn press(&self, pressed: u32, map: &mut PadMap) -> Option<Outcome> {
        if pressed & GUIDE_DOWN != 0 {
            return Some(Outcome::Cancelled);
        }
        let physical = Button::ALL.into_iter().find(|b| pressed & (1 << b.index()) != 0)?;
        Some(match map.assign(self.console, physical) {
            None => Outcome::Kept,
            Some(with) => Outcome::Swapped { physical, with },
        })
    }
}
