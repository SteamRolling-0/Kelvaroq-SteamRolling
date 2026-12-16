// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
};

use super::route::{self, Listed, Path as Route};
use super::sdlmap::{self, AXIS_COUNT, Family};
use super::{PADS, PadState, host, lock};

const _: () = {
    let pairs = [
        (sdlmap::MENU, super::MENU),
        (sdlmap::VIEW, super::VIEW),
        (sdlmap::A, super::A),
        (sdlmap::B, super::B),
        (sdlmap::X, super::X),
        (sdlmap::Y, super::Y),
        (sdlmap::UP, super::UP),
        (sdlmap::DOWN, super::DOWN),
        (sdlmap::LEFT, super::LEFT),
        (sdlmap::RIGHT, super::RIGHT),
        (sdlmap::LEFT_SHOULDER, super::LEFT_SHOULDER),
        (sdlmap::RIGHT_SHOULDER, super::RIGHT_SHOULDER),
        (sdlmap::LEFT_STICK, super::LEFT_STICK),
        (sdlmap::RIGHT_STICK, super::RIGHT_STICK),
        (sdlmap::GUIDE, super::GUIDE),
    ];
    let mut i = 0;
    while i < pairs.len() {
        assert!(pairs[i].0 == pairs[i].1);
        i += 1;
    }
};

const TICK: Duration = Duration::from_millis(1);
const STARTUP_TIMEOUT: Duration = Duration::from_secs(10);
const RUMBLE_SPAN_MS: u32 = 2000;
const RUMBLE_REFRESH: Duration = Duration::from_secs(1);
const UNMAPPED_LOOK: Duration = Duration::from_secs(1);
const OLDEST: c_int = 3_002_000;

const SDL_INIT_GAMEPAD: u32 = 0x2000;
const SOUTH: c_int = 0;
const EAST: c_int = 1;
const WEST: c_int = 2;
const NORTH: c_int = 3;

const MAPPINGS: &str = "gamecontrollerdb.txt";

const SDL_HINTS: [(&CStr, &CStr); 5] = [
    (c"SDL_JOYSTICK_HIDAPI_PS4", c"0"),
    (c"SDL_JOYSTICK_HIDAPI_PS5", c"0"),
    (c"SDL_TIMER_RESOLUTION", c"0"),
    (c"SDL_NO_SIGNAL_HANDLERS", c"1"),
    (c"SDL_JOYSTICK_ALLOW_BACKGROUND_EVENTS", c"1"),
];

type Gamepad = *mut c_void;
type Export = unsafe extern "system" fn() -> isize;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data: [u8; 16],
}

macro_rules! api {
    ($($field:ident: $name:literal => $ty:ty,)*) => {
        struct Api {
            $($field: $ty,)*
        }

        impl Api {
            fn bind(find: impl Fn(&CStr) -> Result<Export, String>) -> Result<Api, String> {
                Ok(Api {
                    $($field: {
                        let f = find($name)?;
                        unsafe { std::mem::transmute::<Export, $ty>(f) }
                    },)*
                })
            }
        }
    };
}

api! {
    get_version: c"SDL_GetVersion" => unsafe extern "C" fn() -> c_int,
    set_main_ready: c"SDL_SetMainReady" => unsafe extern "C" fn(),
    set_hint: c"SDL_SetHint" => unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    init: c"SDL_Init" => unsafe extern "C" fn(u32) -> bool,
    quit: c"SDL_Quit" => unsafe extern "C" fn(),
    get_error: c"SDL_GetError" => unsafe extern "C" fn() -> *const c_char,
    free: c"SDL_free" => unsafe extern "C" fn(*mut c_void),
    set_joystick_events_enabled: c"SDL_SetJoystickEventsEnabled" => unsafe extern "C" fn(bool),
    set_gamepad_events_enabled: c"SDL_SetGamepadEventsEnabled" => unsafe extern "C" fn(bool),
    update_gamepads: c"SDL_UpdateGamepads" => unsafe extern "C" fn(),
    get_gamepads: c"SDL_GetGamepads" => unsafe extern "C" fn(*mut c_int) -> *mut u32,
    open_gamepad: c"SDL_OpenGamepad" => unsafe extern "C" fn(u32) -> Gamepad,
    close_gamepad: c"SDL_CloseGamepad" => unsafe extern "C" fn(Gamepad),
    gamepad_connected: c"SDL_GamepadConnected" => unsafe extern "C" fn(Gamepad) -> bool,
    get_gamepad_type: c"SDL_GetGamepadType" => unsafe extern "C" fn(Gamepad) -> c_int,
    get_gamepad_name: c"SDL_GetGamepadName" => unsafe extern "C" fn(Gamepad) -> *const c_char,
    get_gamepad_button: c"SDL_GetGamepadButton" => unsafe extern "C" fn(Gamepad, c_int) -> bool,
    get_gamepad_axis: c"SDL_GetGamepadAxis" => unsafe extern "C" fn(Gamepad, c_int) -> i16,
    rumble_gamepad: c"SDL_RumbleGamepad" => unsafe extern "C" fn(Gamepad, u16, u16, u32) -> bool,
    get_gamepad_button_label: c"SDL_GetGamepadButtonLabel" => unsafe extern "C" fn(Gamepad, c_int) -> c_int,
    get_gamepad_vendor: c"SDL_GetGamepadVendor" => unsafe extern "C" fn(Gamepad) -> u16,
    get_gamepad_product: c"SDL_GetGamepadProduct" => unsafe extern "C" fn(Gamepad) -> u16,
    add_gamepad_mappings_from_file: c"SDL_AddGamepadMappingsFromFile" => unsafe extern "C" fn(*const c_char) -> c_int,
    get_joysticks: c"SDL_GetJoysticks" => unsafe extern "C" fn(*mut c_int) -> *mut u32,
    is_gamepad: c"SDL_IsGamepad" => unsafe extern "C" fn(u32) -> bool,
    get_joystick_name_for_id: c"SDL_GetJoystickNameForID" => unsafe extern "C" fn(u32) -> *const c_char,
    get_joystick_vendor_for_id: c"SDL_GetJoystickVendorForID" => unsafe extern "C" fn(u32) -> u16,
    get_joystick_product_for_id: c"SDL_GetJoystickProductForID" => unsafe extern "C" fn(u32) -> u16,
    get_joystick_guid_for_id: c"SDL_GetJoystickGUIDForID" => unsafe extern "C" fn(u32) -> Guid,
    guid_to_string: c"SDL_GUIDToString" => unsafe extern "C" fn(Guid, *mut c_char, c_int),
    get_gamepad_name_for_id: c"SDL_GetGamepadNameForID" => unsafe extern "C" fn(u32) -> *const c_char,
    get_gamepad_type_for_id: c"SDL_GetGamepadTypeForID" => unsafe extern "C" fn(u32) -> c_int,
    get_gamepad_vendor_for_id: c"SDL_GetGamepadVendorForID" => unsafe extern "C" fn(u32) -> u16,
    get_gamepad_product_for_id: c"SDL_GetGamepadProductForID" => unsafe extern "C" fn(u32) -> u16,
}

impl Api {
    fn load() -> Result<(Api, PathBuf), String> {
        let folder = match std::env::var_os("KELVAROQ_SDL_PATH").filter(|p| !p.is_empty()) {
            Some(folder) => PathBuf::from(folder),
            None => std::env::current_exe()
                .map_err(|e| format!("no SDL3.dll: the executable's folder is not known ({e})"))?
                .parent()
                .map(PathBuf::from)
                .unwrap_or_default(),
        };
        let path = folder.join("SDL3.dll");
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let module = unsafe { LoadLibraryW(wide.as_ptr()) };
        if module.is_null() {
            return Err(format!(
                "SDL3.dll not loaded from {} ({}; KELVAROQ_SDL_PATH names its folder)",
                path.display(),
                std::io::Error::last_os_error()
            ));
        }
        let api = Api::bind(|name| {
            unsafe { GetProcAddress(module, name.as_ptr().cast()) }
                .ok_or_else(|| format!("{} has no {}", path.display(), name.to_string_lossy()))
        })?;
        Ok((api, path))
    }

    fn error(&self) -> String {
        unsafe { text((self.get_error)()) }
    }

    fn list_gamepads(&self) -> Option<Vec<u32>> {
        self.ids(self.get_gamepads)
    }

    fn joysticks(&self) -> Option<Vec<u32>> {
        self.ids(self.get_joysticks)
    }

    fn ids(&self, call: unsafe extern "C" fn(*mut c_int) -> *mut u32) -> Option<Vec<u32>> {
        let mut count = 0;
        let list = unsafe { call(&mut count) };
        if list.is_null() {
            return None;
        }
        let ids = unsafe { std::slice::from_raw_parts(list, count.max(0) as usize) }.to_vec();
        unsafe { (self.free)(list.cast()) };
        Some(ids)
    }

    fn listed(&self, id: u32) -> (Listed, String) {
        unsafe {
            (
                Listed {
                    driver: (self.get_joystick_guid_for_id)(id).data[14],
                    kind: (self.get_gamepad_type_for_id)(id),
                    vendor: (self.get_gamepad_vendor_for_id)(id),
                    product: (self.get_gamepad_product_for_id)(id),
                },
                text((self.get_gamepad_name_for_id)(id)),
            )
        }
    }

    fn guid(&self, id: u32) -> String {
        let mut digits: [c_char; 33] = [0; 33];
        unsafe {
            (self.guid_to_string)((self.get_joystick_guid_for_id)(id), digits.as_mut_ptr(), 33);
            text(digits.as_ptr())
        }
    }

    fn add_mappings(&self, dll: &Path) {
        let file = dll.with_file_name(MAPPINGS);
        if !file.is_file() {
            return;
        }
        let Ok(name) = CString::new(file.to_string_lossy().into_owned()) else {
            return;
        };
        let added = unsafe { (self.add_gamepad_mappings_from_file)(name.as_ptr()) };
        if added < 0 {
            tracing::warn!(
                "host pads: SDL did not read the gamepad mappings of {}: {}",
                file.display(),
                self.error()
            );
        } else {
            tracing::info!("host pads: {added} gamepad mappings added from {}", file.display());
        }
    }
}

fn steam() -> String {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let allowed = sdlmap::hint_true(var("SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD").as_deref());
    let ignored = var("SDL_GAMECONTROLLER_IGNORE_DEVICES");
    let info = var("SteamVirtualGamepadInfo").is_some();
    if allowed {
        format!(
            "the process was started by Steam: its virtual pads are read{}, the pads it took over are left \
             out ({})",
            if info { " as the pads behind them" } else { "" },
            ignored.as_deref().unwrap_or("none listed")
        )
    } else {
        format!(
            "the process was not started by Steam: its virtual pads, if any, are left out and the pads are \
             read directly{}",
            ignored.map_or_else(String::new, |list| format!("; left out too: {list}"))
        )
    }
}

unsafe fn text(s: *const c_char) -> String {
    if s.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(s) }.to_string_lossy().into_owned()
    }
}

#[derive(Clone)]
pub(super) struct Seen {
    pub id: u32,
    pub key: u64,
    pub family: Family,
    pub state: PadState,
    pub down: u32,
    pub changes: u32,
    pub name: Arc<str>,
    pub kind: i32,
    pub vendor: u16,
    pub product: u16,
    pub why: &'static str,
}

struct Shared {
    pads: Mutex<Vec<Seen>>,
    rumble: Mutex<Vec<(u32, (u16, u16))>>,
}

pub(super) struct Sdl {
    shared: Arc<Shared>,
}

impl Sdl {
    pub(super) fn pads(&self) -> Vec<Seen> {
        lock(&self.shared.pads).clone()
    }

    pub(super) fn rumbler(&self) -> impl FnMut(u32, u16, u16) + Send + 'static {
        let shared = self.shared.clone();
        move |id, low, high| {
            let mut asked = lock(&shared.rumble);
            asked.retain(|(pad, _)| *pad != id);
            asked.push((id, (low, high)));
        }
    }
}

pub(super) fn start() -> Result<Sdl, String> {
    let shared = Arc::new(Shared {
        pads: Mutex::new(Vec::new()),
        rumble: Mutex::new(Vec::new()),
    });
    let (ready, started) = std::sync::mpsc::sync_channel(0);
    let theirs = shared.clone();
    std::thread::spawn(move || {
        kelvaroq_tracy::thread_name("gameinput: sdl");
        run(ready, &theirs);
    });
    match started.recv_timeout(STARTUP_TIMEOUT) {
        Ok(Ok(what)) => {
            tracing::info!("host pads: from {what}");
            tracing::info!("host pads: Steam Input: {}", steam());
            Ok(Sdl { shared })
        }
        Ok(Err(why)) => Err(why),
        Err(RecvTimeoutError::Timeout) => Err(format!(
            "SDL's gamepads did not start within {} s",
            STARTUP_TIMEOUT.as_secs()
        )),
        Err(RecvTimeoutError::Disconnected) => Err("SDL's thread ended before SDL started".into()),
    }
}

fn sdl() -> Result<(Api, String, PathBuf), String> {
    let (api, path) = Api::load()?;
    let version = unsafe { (api.get_version)() };
    let semver = format!("{}.{}.{}", version / 1_000_000, version / 1000 % 1000, version % 1000);
    if version < OLDEST {
        return Err(format!(
            "{} is SDL {semver}, older than 3.2.0 (the first stable SDL3)",
            path.display()
        ));
    }
    unsafe {
        (api.set_main_ready)();
        for (name, value) in SDL_HINTS {
            (api.set_hint)(name.as_ptr(), value.as_ptr());
        }
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let started = sdlmap::hint_true(var("SDL_GAMECONTROLLER_ALLOW_STEAM_VIRTUAL_GAMEPAD").as_deref());
        let switch = var("KELVAROQ_SDL_STEAM_PAD");
        if sdlmap::steam_pad_driver(switch.as_deref(), started, var("SDL_JOYSTICK_HIDAPI_STEAM").is_some()) {
            (api.set_hint)(c"SDL_JOYSTICK_HIDAPI_STEAM".as_ptr(), c"1".as_ptr());
            tracing::info!(
                "host pads: SDL's driver of the Steam Controllers asked for (not started by Steam; \
                 KELVAROQ_SDL_STEAM_PAD=0 leaves it off)"
            );
        }
        if !(api.init)(SDL_INIT_GAMEPAD) {
            let why = api.error();
            (api.quit)();
            return Err(format!("SDL's gamepads did not start: {why}"));
        }
        (api.set_joystick_events_enabled)(false);
        (api.set_gamepad_events_enabled)(false);
    }
    api.add_mappings(&path);
    let what = format!("SDL {semver} ({})", path.display());
    Ok((api, what, path))
}

struct Pad {
    gamepad: Gamepad,
    name: String,
    raw: Raw,
    seen: Seen,
    rumble: Option<((u16, u16), Instant)>,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Raw {
    buttons: u32,
    axes: [i16; AXIS_COUNT],
}

impl Raw {
    fn read(api: &Api, gamepad: Gamepad) -> Raw {
        unsafe {
            Raw {
                buttons: sdlmap::buttons(|button| (api.get_gamepad_button)(gamepad, button)),
                axes: std::array::from_fn(|axis| (api.get_gamepad_axis)(gamepad, axis as c_int)),
            }
        }
    }

    fn state(&self) -> PadState {
        let pad = sdlmap::state(self.buttons, self.axes);
        PadState {
            buttons: pad.buttons,
            left_trigger: pad.left_trigger,
            right_trigger: pad.right_trigger,
            left_x: pad.left_x,
            left_y: pad.left_y,
            right_x: pad.right_x,
            right_y: pad.right_y,
        }
    }

    fn down(&self) -> u32 {
        let [left, right] = sdlmap::triggers_down(self.axes);
        u32::from(host::xinput_buttons(self.buttons)) | u32::from(left) << 16 | u32::from(right) << 17
    }
}

struct Thread<'a> {
    api: Api,
    shared: &'a Shared,
    pads: [Option<Pad>; PADS],
    refused: Vec<u32>,
    left: Vec<u32>,
    rumble_refused: bool,
    unmapped_said: Vec<u32>,
    unmapped_looked: Option<Instant>,
    haptics: super::haptics::Player,
}

fn run(ready: SyncSender<Result<String, String>>, shared: &Shared) {
    let (api, what, dll) = match sdl() {
        Ok(started) => started,
        Err(why) => {
            let _ = ready.send(Err(why));
            return;
        }
    };
    let mut thread = Thread {
        api,
        shared,
        pads: [const { None }; PADS],
        refused: Vec::new(),
        left: Vec::new(),
        rumble_refused: false,
        unmapped_said: Vec::new(),
        unmapped_looked: None,
        haptics: super::haptics::Player::new(&dll),
    };
    thread.tick();
    if ready.send(Ok(what)).is_err() {
        thread.stop();
        return;
    }
    loop {
        std::thread::sleep(TICK);
        thread.tick();
    }
}

impl Thread<'_> {
    fn tick(&mut self) {
        pump();
        unsafe { (self.api.update_gamepads)() };
        let plugged = self.sync_open_pads();
        self.unmapped();
        if self.read() || plugged {
            self.publish();
        }
        self.rumble();
        self.haptics.tick();
    }

    fn publish(&self) {
        let mut seen: Vec<Seen> = self.pads.iter().flatten().map(|pad| pad.seen.clone()).collect();
        seen.sort_by_key(|pad| pad.id);
        *lock(&self.shared.pads) = seen;
    }

    fn sync_open_pads(&mut self) -> bool {
        let Some(listed) = self.api.list_gamepads() else {
            return false;
        };
        let mut changed = false;
        for slot in 0..PADS {
            let Some(pad) = &self.pads[slot] else {
                continue;
            };
            if listed.contains(&pad.seen.id) && unsafe { (self.api.gamepad_connected)(pad.gamepad) } {
                continue;
            }
            tracing::info!(slot, "host pads: disconnected: {}", pad.name);
            unsafe { (self.api.close_gamepad)(pad.gamepad) };
            self.pads[slot] = None;
            changed = true;
        }
        self.refused.retain(|id| listed.contains(id));
        self.left.retain(|id| listed.contains(id));
        for id in listed {
            if self.refused.contains(&id)
                || self.left.contains(&id)
                || self.pads.iter().flatten().any(|p| p.seen.id == id)
            {
                continue;
            }
            let (pad, listed_name) = self.api.listed(id);
            let (path, why) = route::route(pad);
            if path != Route::Sdl {
                tracing::debug!(
                    id,
                    "host pads: SDL leaves {listed_name} ({}, vendor {:#06x} product {:#06x}) to {}: {why}",
                    sdlmap::type_name(pad.kind),
                    pad.vendor,
                    pad.product,
                    path.name()
                );
                self.left.push(id);
                continue;
            }
            let Some(slot) = self.pads.iter().position(Option::is_none) else {
                return changed;
            };
            let gamepad = unsafe { (self.api.open_gamepad)(id) };
            if gamepad.is_null() {
                tracing::warn!(
                    id,
                    "host pads: SDL did not open a pad, it is left out: {}",
                    self.api.error()
                );
                self.refused.push(id);
                continue;
            }
            let name = unsafe { text((self.api.get_gamepad_name)(gamepad)) };
            tracing::info!(slot, "host pads: connected: {name}");
            let family = self.describe(slot, gamepad);
            let raw = Raw::read(&self.api, gamepad);
            let key = super::hotplug::key(&[
                b"sdl",
                name.as_bytes(),
                &pad.vendor.to_le_bytes(),
                &pad.product.to_le_bytes(),
            ]);
            let seen = Seen {
                id,
                key,
                family,
                state: raw.state(),
                down: raw.down(),
                changes: 1,
                name: Arc::from(name.as_str()),
                kind: pad.kind,
                vendor: pad.vendor,
                product: pad.product,
                why,
            };
            self.pads[slot] = Some(Pad {
                gamepad,
                name,
                raw,
                seen,
                rumble: None,
            });
            changed = true;
        }
        changed
    }

    fn describe(&self, slot: usize, gamepad: Gamepad) -> Family {
        let (kind, vendor, product, labels) = unsafe {
            (
                (self.api.get_gamepad_type)(gamepad),
                (self.api.get_gamepad_vendor)(gamepad),
                (self.api.get_gamepad_product)(gamepad),
                [SOUTH, EAST, WEST, NORTH].map(|b| (self.api.get_gamepad_button_label)(gamepad, b)),
            )
        };
        let family = sdlmap::family(kind, labels[0], labels[1]);
        tracing::info!(
            slot,
            "host pads: SDL's pad: type {}, vendor {vendor:#06x} product {product:#06x}, \
             face buttons (south east west north) {}; played by place (south is the console's A), \
             named in the menu as on {} pads",
            sdlmap::type_name(kind),
            labels.map(sdlmap::label_name).join(" "),
            family.name()
        );
        family
    }

    fn unmapped(&mut self) {
        if self.unmapped_looked.is_some_and(|t| t.elapsed() < UNMAPPED_LOOK) {
            return;
        }
        self.unmapped_looked = Some(Instant::now());
        let Some(listed) = self.api.joysticks() else {
            return;
        };
        self.unmapped_said.retain(|id| listed.contains(id));
        for id in listed {
            if self.unmapped_said.contains(&id) || unsafe { (self.api.is_gamepad)(id) } {
                continue;
            }
            self.unmapped_said.push(id);
            let (name, vendor, product) = unsafe {
                (
                    text((self.api.get_joystick_name_for_id)(id)),
                    (self.api.get_joystick_vendor_for_id)(id),
                    (self.api.get_joystick_product_for_id)(id),
                )
            };
            tracing::info!(
                "host pads: SDL sees a controller it has no gamepad mapping for, it is left out: {name} \
                 (vendor {vendor:#06x} product {product:#06x}, GUID {}); a mapping line for this GUID \
                 in {MAPPINGS} beside SDL3.dll adds it at the next start",
                self.api.guid(id)
            );
        }
    }

    fn read(&mut self) -> bool {
        let mut changed = false;
        for pad in self.pads.iter_mut().flatten() {
            let raw = Raw::read(&self.api, pad.gamepad);
            if raw != pad.raw {
                pad.raw = raw;
                pad.seen.state = raw.state();
                pad.seen.down = raw.down();
                pad.seen.changes = pad.seen.changes.wrapping_add(1);
                changed = true;
            }
        }
        changed
    }

    fn rumble(&mut self) {
        let asked = std::mem::take(&mut *lock(&self.shared.rumble));
        for (slot, pad) in self.pads.iter_mut().enumerate() {
            let Some(pad) = pad else {
                continue;
            };
            let held = pad
                .rumble
                .filter(|(_, sent)| sent.elapsed() >= RUMBLE_REFRESH)
                .map(|(speeds, _)| speeds);
            let wanted = asked.iter().find(|(id, _)| *id == pad.seen.id).map(|&(_, speeds)| speeds);
            let Some(speeds @ (low, high)) = wanted.or(held) else {
                continue;
            };
            let stop = speeds == (0, 0);
            let sent = unsafe {
                (self.api.rumble_gamepad)(
                    pad.gamepad,
                    low,
                    high,
                    if stop { 0 } else { RUMBLE_SPAN_MS },
                )
            };
            if !sent && !self.rumble_refused {
                self.rumble_refused = true;
                tracing::warn!(
                    slot,
                    "host pads: SDL refused a rumble, the pad stays still: {}",
                    self.api.error()
                );
            }
            pad.rumble = (!stop).then(|| (speeds, Instant::now()));
        }
    }

    fn stop(&mut self) {
        self.haptics.stop();
        for pad in self.pads.iter_mut().filter_map(Option::take) {
            unsafe { (self.api.close_gamepad)(pad.gamepad) };
        }
        unsafe { (self.api.quit)() };
    }
}

fn pump() {
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
