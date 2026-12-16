// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub const SLOTS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Action {
    A,
    B,
    X,
    Y,
    LeftShoulder,
    RightShoulder,
    LeftTrigger,
    RightTrigger,
    LeftStickClick,
    RightStickClick,
    View,
    Menu,
    DpadUp,
    DpadDown,
    DpadLeft,
    DpadRight,
    MoveUp,
    MoveDown,
    MoveLeft,
    MoveRight,
    LookUp,
    LookDown,
    LookLeft,
    LookRight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Face,
    Shoulders,
    Buttons,
    Dpad,
    Move,
    Look,
}

impl Action {
    pub const COUNT: usize = 24;
    pub const ALL: [Action; Action::COUNT] = [
        Action::A,
        Action::B,
        Action::X,
        Action::Y,
        Action::LeftShoulder,
        Action::RightShoulder,
        Action::LeftTrigger,
        Action::RightTrigger,
        Action::LeftStickClick,
        Action::RightStickClick,
        Action::View,
        Action::Menu,
        Action::DpadUp,
        Action::DpadDown,
        Action::DpadLeft,
        Action::DpadRight,
        Action::MoveUp,
        Action::MoveDown,
        Action::MoveLeft,
        Action::MoveRight,
        Action::LookUp,
        Action::LookDown,
        Action::LookLeft,
        Action::LookRight,
    ];

    fn index(self) -> usize {
        self as usize
    }

    pub fn name(self) -> &'static str {
        match self {
            Action::A => "A",
            Action::B => "B",
            Action::X => "X",
            Action::Y => "Y",
            Action::LeftShoulder => "LB",
            Action::RightShoulder => "RB",
            Action::LeftTrigger => "LT",
            Action::RightTrigger => "RT",
            Action::LeftStickClick => "LS",
            Action::RightStickClick => "RS",
            Action::View => "View",
            Action::Menu => "Menu",
            Action::DpadUp => "DpadUp",
            Action::DpadDown => "DpadDown",
            Action::DpadLeft => "DpadLeft",
            Action::DpadRight => "DpadRight",
            Action::MoveUp => "MoveUp",
            Action::MoveDown => "MoveDown",
            Action::MoveLeft => "MoveLeft",
            Action::MoveRight => "MoveRight",
            Action::LookUp => "LookUp",
            Action::LookDown => "LookDown",
            Action::LookLeft => "LookLeft",
            Action::LookRight => "LookRight",
        }
    }

    pub fn of_name(word: &str) -> Option<Action> {
        let word = word.trim();
        Action::ALL.into_iter().find(|a| a.name().eq_ignore_ascii_case(word))
    }

    pub fn group(self) -> Group {
        use Action::*;
        match self {
            A | B | X | Y => Group::Face,
            LeftShoulder | RightShoulder | LeftTrigger | RightTrigger => Group::Shoulders,
            LeftStickClick | RightStickClick | View | Menu => Group::Buttons,
            DpadUp | DpadDown | DpadLeft | DpadRight => Group::Dpad,
            MoveUp | MoveDown | MoveLeft | MoveRight => Group::Move,
            LookUp | LookDown | LookLeft | LookRight => Group::Look,
        }
    }
}

#[derive(Clone, Copy)]
enum Def {
    Vk(u8),
    At(u16),
}

const CLASSIC: [[Option<Def>; SLOTS]; Action::COUNT] = {
    use Def::{At, Vk};
    const fn one(d: Def) -> [Option<Def>; SLOTS] {
        [Some(d), None]
    }
    [
        one(Vk(0x0D)),
        one(Vk(0x08)),
        one(At(0x2D)),
        one(At(0x15)),
        one(At(0x10)),
        one(At(0x12)),
        one(At(0x2C)),
        one(At(0x2E)),
        one(At(0x21)),
        one(At(0x23)),
        one(Vk(0x09)),
        one(Vk(0x1B)),
        one(Vk(0x26)),
        one(Vk(0x28)),
        one(Vk(0x25)),
        one(Vk(0x27)),
        one(At(0x11)),
        one(At(0x1F)),
        one(At(0x1E)),
        one(At(0x20)),
        one(At(0x17)),
        one(At(0x25)),
        one(At(0x24)),
        one(At(0x26)),
    ]
};

const ACTION: [[Option<Def>; SLOTS]; Action::COUNT] = {
    use Def::{At, Vk};
    const fn one(d: Def) -> [Option<Def>; SLOTS] {
        [Some(d), None]
    }
    const fn two(d: Def, e: Def) -> [Option<Def>; SLOTS] {
        [Some(d), Some(e)]
    }
    [
        two(Vk(0x0D), Vk(0x20)),
        two(Vk(0x08), Vk(0xA2)),
        one(At(0x13)),
        one(At(0x21)),
        two(Vk(0x09), Vk(0x05)),
        two(At(0x10), Vk(0x06)),
        one(Vk(0x02)),
        one(Vk(0x01)),
        one(Vk(0xA0)),
        two(At(0x2E), Vk(0x04)),
        one(At(0x2F)),
        two(Vk(0x1B), At(0x19)),
        one(Vk(0x26)),
        one(Vk(0x28)),
        two(Vk(0x25), Vk(WHEEL_UP)),
        two(Vk(0x27), Vk(WHEEL_DOWN)),
        one(At(0x11)),
        one(At(0x1F)),
        one(At(0x1E)),
        one(At(0x20)),
        one(At(0x17)),
        one(At(0x25)),
        one(At(0x24)),
        one(At(0x26)),
    ]
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Context {
    #[default]
    OnFoot = 0,
    Vehicle = 1,
    Boat = 2,
    Aircraft = 3,
    Passenger = 4,
    Menu = 5,
}

impl Context {
    pub const ALL: [Context; 6] =
        [Context::OnFoot, Context::Vehicle, Context::Boat, Context::Aircraft, Context::Passenger, Context::Menu];

    pub fn word(self) -> &'static str {
        match self {
            Context::OnFoot => "on_foot",
            Context::Vehicle => "vehicle",
            Context::Boat => "boat",
            Context::Aircraft => "aircraft",
            Context::Passenger => "passenger",
            Context::Menu => "menu",
        }
    }

    pub fn of_section(name: &str) -> Option<Context> {
        let name = name.trim();
        if name == "keys" {
            return Some(Context::OnFoot);
        }
        let word = name.strip_prefix("keys.")?;
        Context::ALL.into_iter().skip(1).find(|c| c.word() == word.trim())
    }

    pub fn section(self) -> String {
        if self == Context::OnFoot { "keys".to_owned() } else { format!("keys.{}", self.word()) }
    }

    fn table(self) -> &'static [[Option<Def>; SLOTS]; Action::COUNT] {
        match self {
            Context::OnFoot | Context::Passenger => &ACTION,
            Context::Vehicle | Context::Boat => &DRIVING,
            Context::Aircraft => &FLYING,
            Context::Menu => &MENUS,
        }
    }
}

pub fn contexts_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| contexts_switch(std::env::var("KELVAROQ_KEY_CONTEXTS").ok().as_deref()))
}

pub(crate) fn contexts_switch(value: Option<&str>) -> bool {
    !value.map(str::trim).is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("off"))
}

const DRIVING: [[Option<Def>; SLOTS]; Action::COUNT] = {
    use Def::{At, Vk};
    const fn one(d: Def) -> [Option<Def>; SLOTS] {
        [Some(d), None]
    }
    const fn two(d: Def, e: Def) -> [Option<Def>; SLOTS] {
        [Some(d), Some(e)]
    }
    [
        two(Vk(0x20), Vk(0x0D)),
        two(At(0x23), Vk(0x08)),
        one(At(0x13)),
        one(At(0x21)),
        two(Vk(0x02), Vk(0x09)),
        two(Vk(0x01), Vk(0x06)),
        one(At(0x1F)),
        one(At(0x11)),
        two(At(0x22), Vk(0xA0)),
        two(At(0x2E), Vk(0x04)),
        one(At(0x2F)),
        two(Vk(0x1B), At(0x19)),
        one(Vk(0x26)),
        one(Vk(0x28)),
        two(Vk(0x25), Vk(WHEEL_UP)),
        two(Vk(0x27), Vk(WHEEL_DOWN)),
        two(Vk(0xA0), Vk(0xA1)),
        two(Vk(0xA2), Vk(0xA3)),
        one(At(0x1E)),
        one(At(0x20)),
        one(At(0x17)),
        one(At(0x25)),
        one(At(0x24)),
        one(At(0x26)),
    ]
};

const FLYING: [[Option<Def>; SLOTS]; Action::COUNT] = {
    use Def::{At, Vk};
    const fn one(d: Def) -> [Option<Def>; SLOTS] {
        [Some(d), None]
    }
    const fn two(d: Def, e: Def) -> [Option<Def>; SLOTS] {
        [Some(d), Some(e)]
    }
    [
        one(Vk(0x0D)),
        one(At(0x20)),
        one(At(0x1E)),
        one(At(0x21)),
        two(Vk(0x02), Vk(0x09)),
        two(Vk(0x01), Vk(0x20)),
        one(At(0x1F)),
        one(At(0x11)),
        one(At(0x22)),
        two(At(0x2E), Vk(0x04)),
        one(At(0x2F)),
        two(Vk(0x1B), At(0x19)),
        one(Vk(0x26)),
        one(Vk(0x28)),
        two(Vk(0x25), Vk(WHEEL_UP)),
        two(Vk(0x27), Vk(WHEEL_DOWN)),
        two(Vk(0xA0), Vk(0x68)),
        two(Vk(0xA2), Vk(0x65)),
        two(At(0x10), Vk(0x64)),
        two(At(0x12), Vk(0x66)),
        one(At(0x17)),
        one(At(0x25)),
        one(At(0x24)),
        one(At(0x26)),
    ]
};

const MENUS: [[Option<Def>; SLOTS]; Action::COUNT] = {
    use Def::{At, Vk};
    let mut t = ACTION;
    t[Action::LeftShoulder as usize] = [Some(At(0x10)), Some(Vk(0x09))];
    t[Action::RightShoulder as usize] = [Some(At(0x12)), Some(Vk(0x06))];
    t
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Layouts {
    others: [Bindings; 5],
}

impl Default for Layouts {
    fn default() -> Self {
        Layouts { others: std::array::from_fn(|i| Bindings::of_context(Context::ALL[i + 1])) }
    }
}

impl Layouts {
    pub fn get(&self, context: Context) -> Option<&Bindings> {
        (context as usize).checked_sub(1).map(|i| &self.others[i])
    }

    pub fn get_mut(&mut self, context: Context) -> Option<&mut Bindings> {
        (context as usize).checked_sub(1).map(|i| &mut self.others[i])
    }

    pub fn text(&self) -> String {
        Context::ALL
            .into_iter()
            .filter_map(|c| self.get(c).and_then(|keys| keys.changed_text(c)))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

const QWERTY: [(u16, u8); 20] = [
    (0x10, b'Q'),
    (0x11, b'W'),
    (0x12, b'E'),
    (0x13, b'R'),
    (0x15, b'Y'),
    (0x19, b'P'),
    (0x17, b'I'),
    (0x1E, b'A'),
    (0x1F, b'S'),
    (0x20, b'D'),
    (0x21, b'F'),
    (0x22, b'G'),
    (0x23, b'H'),
    (0x24, b'J'),
    (0x25, b'K'),
    (0x26, b'L'),
    (0x2C, b'Z'),
    (0x2D, b'X'),
    (0x2E, b'C'),
    (0x2F, b'V'),
];

const _: () = {
    const TABLES: [&[[Option<Def>; SLOTS]; Action::COUNT]; 5] = [&CLASSIC, &ACTION, &DRIVING, &FLYING, &MENUS];
    let mut t = 0;
    while t < TABLES.len() {
        let mut i = 0;
        while i < Action::COUNT {
            let mut slot = 0;
            while slot < SLOTS {
                if let Some(Def::At(scan)) = TABLES[t][i][slot] {
                    let mut found = false;
                    let mut j = 0;
                    while j < QWERTY.len() {
                        found |= QWERTY[j].0 == scan;
                        j += 1;
                    }
                    assert!(found);
                }
                slot += 1;
            }
            i += 1;
        }
        t += 1;
    }
};

pub(crate) fn qwerty(scan: u16) -> u8 {
    QWERTY.iter().find(|&&(s, _)| s == scan).map_or(0, |&(_, vk)| vk)
}

pub(crate) fn at(scan: u16) -> u8 {
    #[cfg(all(windows, not(test)))]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VSC_TO_VK, MapVirtualKeyW};
        let vk = unsafe { MapVirtualKeyW(u32::from(scan), MAPVK_VSC_TO_VK) };
        if let Ok(vk) = u8::try_from(vk)
            && vk != 0
            && name(vk).is_some()
        {
            return vk;
        }
    }
    qwerty(scan)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Bindings {
    keys: [[u8; SLOTS]; Action::COUNT],
}

impl Default for Bindings {
    fn default() -> Self {
        Bindings::of(&ACTION)
    }
}

impl Bindings {
    pub fn action() -> Self {
        Bindings::of(&ACTION)
    }

    pub fn classic() -> Self {
        Bindings::of(&CLASSIC)
    }

    pub fn of_context(context: Context) -> Self {
        Bindings::of(context.table())
    }

    fn of(table: &[[Option<Def>; SLOTS]; Action::COUNT]) -> Self {
        Bindings::of_layout(table, at)
    }

    #[cfg(test)]
    pub(crate) fn action_with(at: impl Fn(u16) -> u8) -> Self {
        Bindings::of_layout(&ACTION, at)
    }

    #[cfg(test)]
    pub(crate) fn of_context_with(context: Context, at: impl Fn(u16) -> u8) -> Self {
        Bindings::of_layout(context.table(), at)
    }

    fn of_layout(table: &[[Option<Def>; SLOTS]; Action::COUNT], at: impl Fn(u16) -> u8) -> Self {
        let mut keys = [[0; SLOTS]; Action::COUNT];
        for (out, default) in keys.iter_mut().zip(table) {
            for (key, d) in out.iter_mut().zip(default) {
                *key = match *d {
                    None => 0,
                    Some(Def::Vk(vk)) => vk,
                    Some(Def::At(scan)) => at(scan),
                };
            }
        }
        Bindings { keys }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolve {
    Ask,
    Replace,
    Swap,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Reserved(Reserved),
    Taken { by: Action, slot: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reserved {
    Panel,
    Window,
    System,
}

impl Bindings {
    pub fn keys(&self, action: Action) -> [u8; SLOTS] {
        self.keys[action.index()]
    }

    pub fn holder(&self, vk: u8, but: Option<(Action, usize)>) -> Option<(Action, usize)> {
        if vk == 0 {
            return None;
        }
        Action::ALL.into_iter().find_map(|a| {
            self.keys(a)
                .iter()
                .enumerate()
                .find(|&(slot, &k)| k == vk && Some((a, slot)) != but)
                .map(|(slot, _)| (a, slot))
        })
    }

    pub fn bind(&mut self, action: Action, slot: usize, vk: u8, how: Resolve, panel: u8) -> Result<Option<(Action, usize)>, Refusal> {
        let slot = slot.min(SLOTS - 1);
        if let Some(why) = reserved(vk, panel) {
            return Err(Refusal::Reserved(why));
        }
        let old = self.keys[action.index()][slot];
        let from = self.holder(vk, Some((action, slot)));
        match from {
            Some((by, other)) if by == action => self.keys[by.index()][other] = 0,
            Some((by, other)) => match how {
                Resolve::Ask => return Err(Refusal::Taken { by, slot: other }),
                Resolve::Replace => self.keys[by.index()][other] = 0,
                Resolve::Swap => self.keys[by.index()][other] = old,
            },
            None => {}
        }
        self.keys[action.index()][slot] = vk;
        Ok(from)
    }

    pub fn clear(&mut self, action: Action, slot: usize) {
        self.keys[action.index()][slot.min(SLOTS - 1)] = 0;
    }

    pub fn reset_action_in(&mut self, action: Action, context: Context) {
        let defaults = Bindings::of_context(context).keys(action);
        self.keys[action.index()] = [0; SLOTS];
        for (slot, vk) in defaults.into_iter().enumerate().filter(|&(_, vk)| vk != 0) {
            if let Some((by, other)) = self.holder(vk, Some((action, slot))) {
                self.keys[by.index()][other] = 0;
            }
            self.keys[action.index()][slot] = vk;
        }
    }

    pub fn reset_in(&mut self, context: Context) {
        *self = Bindings::of_context(context);
    }

    pub fn read_line(&mut self, action: &str, value: &str) -> bool {
        let Some(action) = Action::of_name(action) else {
            return false;
        };
        let mut keys = [0; SLOTS];
        for (n, word) in value.split(',').take(SLOTS).map(str::trim).enumerate() {
            if word.is_empty() {
                continue;
            }
            match parse_key(word) {
                Some(vk) if !keys.contains(&vk) => {
                    keys[n] = vk;
                }
                Some(_) => {}
                None => tracing::warn!(
                    action = action.name(),
                    key = word,
                    "settings: not a key the stand-in pad takes, skipped"
                ),
            }
        }
        self.keys[action.index()] = keys;
        true
    }

    pub fn text(&self) -> String {
        let mut t = String::from(
            "[keys]\n\
             # The keyboard's stand-in pad (the title sees it while no pad is connected):\n\
             # action = \"key, key\" (two keys at most). An action not listed has its default keys.\n",
        );
        t += &self.changed_lines(&Bindings::default());
        t
    }

    pub fn changed_text(&self, context: Context) -> Option<String> {
        let lines = self.changed_lines(&Bindings::of_context(context));
        (!lines.is_empty()).then(|| {
            format!(
                "[{}]\n# The keys in this context. An action not listed has the context's default keys.\n{lines}",
                context.section()
            )
        })
    }

    fn changed_lines(&self, defaults: &Bindings) -> String {
        let mut t = String::new();
        for a in Action::ALL {
            let keys = self.keys(a);
            if keys == defaults.keys(a) {
                continue;
            }
            let names: Vec<String> = keys.iter().map(|&k| if k == 0 { String::new() } else { key_name(k) }).collect();
            t += &format!("{} = \"{}\"\n", a.name(), names.join(", "));
        }
        t
    }
}

pub const MOUSE_BUTTONS: [u8; 5] = [0x01, 0x02, 0x04, 0x05, 0x06];

pub const WHEEL_UP: u8 = 0x0E;
pub const WHEEL_DOWN: u8 = 0x0F;

pub fn is_mouse(vk: u8) -> bool {
    MOUSE_BUTTONS.contains(&vk) || vk == WHEEL_UP || vk == WHEEL_DOWN
}

pub fn reserved(vk: u8, panel: u8) -> Option<Reserved> {
    if (vk == panel && vk != 0) || matches!(vk, 0x78 | 0x79) || (cfg!(feature = "diagnostics") && matches!(vk, 0x76 | 0x77)) {
        return Some(Reserved::Panel);
    }
    if vk == 0x7A {
        return Some(Reserved::Window);
    }
    name(vk).is_none().then_some(Reserved::System)
}

pub fn sided(vk: u8) -> u8 {
    let (left, right) = match vk {
        0x10 => (0xA0, 0xA1),
        0x11 => (0xA2, 0xA3),
        0x12 => (0xA4, 0xA5),
        _ => return vk,
    };
    #[cfg(all(windows, not(test)))]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
        if unsafe { GetKeyState(i32::from(right)) } < 0 && unsafe { GetKeyState(i32::from(left)) } >= 0 {
            return right;
        }
    }
    let _ = right;
    left
}

const NAMES: [(u8, &str); 71] = [
    (0x08, "Backspace"),
    (0x09, "Tab"),
    (0x0C, "Clear"),
    (0x0D, "Enter"),
    (0x13, "Pause"),
    (0x14, "CapsLock"),
    (0x1B, "Esc"),
    (0x20, "Space"),
    (0x21, "PageUp"),
    (0x22, "PageDown"),
    (0x23, "End"),
    (0x24, "Home"),
    (0x25, "Left"),
    (0x26, "Up"),
    (0x27, "Right"),
    (0x28, "Down"),
    (0x2D, "Insert"),
    (0x2E, "Delete"),
    (0x60, "Numpad0"),
    (0x61, "Numpad1"),
    (0x62, "Numpad2"),
    (0x63, "Numpad3"),
    (0x64, "Numpad4"),
    (0x65, "Numpad5"),
    (0x66, "Numpad6"),
    (0x67, "Numpad7"),
    (0x68, "Numpad8"),
    (0x69, "Numpad9"),
    (0x6A, "NumpadMultiply"),
    (0x6B, "NumpadAdd"),
    (0x6D, "NumpadSubtract"),
    (0x6E, "NumpadDecimal"),
    (0x6F, "NumpadDivide"),
    (0x70, "F1"),
    (0x71, "F2"),
    (0x72, "F3"),
    (0x73, "F4"),
    (0x74, "F5"),
    (0x75, "F6"),
    (0x76, "F7"),
    (0x77, "F8"),
    (0x78, "F9"),
    (0x79, "F10"),
    (0x7B, "F12"),
    (0x7C, "F13"),
    (0x7D, "F14"),
    (0x7E, "F15"),
    (0x7F, "F16"),
    (0x80, "F17"),
    (0x81, "F18"),
    (0x82, "F19"),
    (0x83, "F20"),
    (0x84, "F21"),
    (0x85, "F22"),
    (0x86, "F23"),
    (0x87, "F24"),
    (0x90, "NumLock"),
    (0x91, "ScrollLock"),
    (0xA0, "LShift"),
    (0xA1, "RShift"),
    (0xA2, "LCtrl"),
    (0xA3, "RCtrl"),
    (0xA4, "LAlt"),
    (0xA5, "RAlt"),
    (0xBA, "Semicolon"),
    (0xBB, "Equals"),
    (0xBC, "Comma"),
    (0xBD, "Minus"),
    (0xBE, "Period"),
    (0xBF, "Slash"),
    (0xC0, "Backquote"),
];

const MORE_NAMES: [(u8, &str); 13] = [
    (0x01, "Mouse1"),
    (0x02, "Mouse2"),
    (0x04, "Mouse3"),
    (0x05, "Mouse4"),
    (0x06, "Mouse5"),
    (WHEEL_UP, "WheelUp"),
    (WHEEL_DOWN, "WheelDown"),
    (0xDB, "LeftBracket"),
    (0xDC, "Backslash"),
    (0xDD, "RightBracket"),
    (0xDE, "Quote"),
    (0xDF, "Oem8"),
    (0xE2, "Oem102"),
];

const ALIASES: [(&str, u8); 12] = [
    ("Escape", 0x1B),
    ("Return", 0x0D),
    ("Back", 0x08),
    ("Shift", 0xA0),
    ("Ctrl", 0xA2),
    ("Control", 0xA2),
    ("Alt", 0xA4),
    ("RightShift", 0xA1),
    ("RightCtrl", 0xA3),
    ("RightAlt", 0xA5),
    ("AltGr", 0xA5),
    ("Grave", 0xC0),
];

fn name(vk: u8) -> Option<String> {
    match vk {
        b'0'..=b'9' | b'A'..=b'Z' => Some(char::from(vk).to_string()),
        _ => NAMES.iter().chain(&MORE_NAMES).find(|&&(k, _)| k == vk).map(|&(_, n)| n.to_owned()),
    }
}

pub fn key_name(vk: u8) -> String {
    name(vk).unwrap_or_else(|| format!("0x{vk:02X}"))
}

pub fn parse_key(word: &str) -> Option<u8> {
    let word = word.trim();
    let vk = if word.len() == 1 && word.as_bytes()[0].is_ascii_alphanumeric() {
        word.as_bytes()[0].to_ascii_uppercase()
    } else if let Some(hex) = word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
        u8::from_str_radix(hex, 16).ok()?
    } else {
        NAMES
            .iter()
            .chain(&MORE_NAMES)
            .find(|(_, n)| n.eq_ignore_ascii_case(word))
            .map(|&(k, _)| k)
            .or_else(|| ALIASES.iter().find(|(n, _)| n.eq_ignore_ascii_case(word)).map(|&(_, k)| k))?
    };
    (vk != 0x7A && name(vk).is_some()).then_some(vk)
}

pub fn key_label(vk: u8) -> String {
    let words = match vk {
        0x01 => "Left Click",
        0x02 => "Right Click",
        0x04 => "Middle Click",
        0x05 => "Mouse 4",
        0x06 => "Mouse 5",
        WHEEL_UP => "Wheel Up",
        WHEEL_DOWN => "Wheel Down",
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x13 => "Pause",
        0x14 => "Caps Lock",
        0x1B => "Esc",
        0x20 => "Space",
        0x21 => "Page Up",
        0x22 => "Page Down",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0x2D => "Insert",
        0x2E => "Delete",
        0x6A => "Num *",
        0x6B => "Num +",
        0x6D => "Num -",
        0x6E => "Num .",
        0x6F => "Num /",
        0x90 => "Num Lock",
        0x91 => "Scroll Lock",
        0xA0 => "Left Shift",
        0xA1 => "Right Shift",
        0xA2 => "Left Ctrl",
        0xA3 => "Right Ctrl",
        0xA4 => "Left Alt",
        0xA5 => "Right Alt",
        0x60..=0x69 => return format!("Num {}", vk - 0x60),
        0x70..=0x87 => return format!("F{}", vk - 0x6F),
        b'0'..=b'9' | b'A'..=b'Z' => return char::from(vk).to_string(),
        0 => return String::new(),
        _ => return printed(vk).unwrap_or_else(|| key_name(vk)),
    };
    words.to_owned()
}

pub(crate) fn printed(vk: u8) -> Option<String> {
    #[cfg(all(windows, not(test)))]
    {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW};
        let c = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_CHAR) } & 0xFFFF;
        if let Some(c) = char::from_u32(c).filter(|c| !c.is_control() && !c.is_whitespace()) {
            return Some(c.to_uppercase().collect());
        }
    }
    let c = match vk {
        0xBA => ';',
        0xBB => '=',
        0xBC => ',',
        0xBD => '-',
        0xBE => '.',
        0xBF => '/',
        0xC0 => '`',
        0xDB => '[',
        0xDC => '\\',
        0xDD => ']',
        0xDE => '\'',
        _ => return None,
    };
    Some(c.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capture {
    pub action: Action,
    pub slot: usize,
    asked: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Bound {
        key: u8,
        from: Option<(Action, usize)>,
    },
    Taken {
        key: u8,
        by: Action,
        slot: usize,
    },
    Refused {
        key: u8,
        why: Reserved,
    },
    Cancelled,
}

impl Capture {
    pub fn awaiting_swap(&self) -> bool {
        self.asked.is_some()
    }

    pub fn new(action: Action, slot: usize) -> Capture {
        Capture {
            action,
            slot: slot.min(SLOTS - 1),
            asked: None,
        }
    }

    pub fn press(&mut self, vk: u8, bindings: &mut Bindings, panel: u8) -> Outcome {
        if vk == 0x1B {
            return Outcome::Cancelled;
        }
        let key = sided(vk);
        let how = if self.asked == Some(key) { Resolve::Replace } else { Resolve::Ask };
        match bindings.bind(self.action, self.slot, key, how, panel) {
            Ok(from) => Outcome::Bound { key, from },
            Err(Refusal::Reserved(why)) => {
                self.asked = None;
                Outcome::Refused { key, why }
            }
            Err(Refusal::Taken { by, slot }) => {
                self.asked = Some(key);
                Outcome::Taken { key, by, slot }
            }
        }
    }

    pub fn swap(&mut self, bindings: &mut Bindings, panel: u8) -> Outcome {
        let Some(key) = self.asked else {
            return Outcome::Cancelled;
        };
        match bindings.bind(self.action, self.slot, key, Resolve::Swap, panel) {
            Ok(from) => Outcome::Bound { key, from },
            Err(_) => Outcome::Cancelled,
        }
    }
}
