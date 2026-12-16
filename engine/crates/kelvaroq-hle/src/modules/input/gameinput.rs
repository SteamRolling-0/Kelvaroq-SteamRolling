// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::collections::VecDeque;
use std::ffi::c_void;
use std::ops::Deref;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use crate::modules::system::xasync::{E_INVALIDARG, E_NOTIMPL};
use crate::modules::system::xgameruntime::{HRESULT, S_OK};
use crate::settings::bindings::Bindings;
use crate::{HleExport, HleModule};

mod dualsense;
mod focus;
mod haptics;
pub mod fresh;
mod gesture;
mod harness;
mod hook_stop;
mod hotplug;
pub(crate) mod kbm_ignore;
pub mod pad_effects;
mod script;

pub use harness::{is_key_line, keys_file_followed};
mod playstation;
pub(crate) mod remap;
mod route;
#[cfg(windows)]
mod sdl;
mod sdlmap;
mod stats;
mod transition;
pub mod driving;
mod key_context;
pub mod native;
pub mod vehicle_camera;
pub mod mouse;
pub mod prompts;

pub(crate) use sdlmap::Family;

use hotplug::{Arrival, Change, Fallback, Feeds, Owner, Seats};

static TITLE_PAD_DEVICE: AtomicUsize = AtomicUsize::new(usize::MAX);
static ADOPTED: AtomicUsize = AtomicUsize::new(usize::MAX);
static TRIGGER_LEVELS: [AtomicU32; PADS] = [const { AtomicU32::new(0) }; PADS];

pub const DEVICE_DISCONNECTED: HRESULT = 0x838A_0001_u32 as i32;
pub const DEVICE_NOT_FOUND: HRESULT = 0x838A_0002_u32 as i32;
pub const READING_NOT_FOUND: HRESULT = 0x838A_0003_u32 as i32;
pub const REFERENCE_TOO_OLD: HRESULT = 0x838A_0004_u32 as i32;
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;

const KEYBOARD_KIND: u32 = 0x10;
const GAMEPAD_KIND: u32 = 0x4_0000;
const STATUS_CONNECTED: u32 = 0x3;
const ASYNC_ENUMERATION: u32 = 1;

const MENU: u32 = 0x1;
const VIEW: u32 = 0x2;
const A: u32 = 0x4;
const B: u32 = 0x8;
const X: u32 = 0x10;
const Y: u32 = 0x20;
const UP: u32 = 0x40;
const DOWN: u32 = 0x80;
const LEFT: u32 = 0x100;
const RIGHT: u32 = 0x200;
const LEFT_SHOULDER: u32 = 0x400;
const RIGHT_SHOULDER: u32 = 0x800;
const LEFT_STICK: u32 = 0x1000;
const RIGHT_STICK: u32 = 0x2000;
const GUIDE: u32 = 0x4000;
const _: () = assert!(gesture::MENU == MENU && gesture::VIEW == VIEW && gesture::GUIDE == GUIDE);

static GUIDE_SURE: AtomicU32 = AtomicU32::new(0);

static XINPUT_GUIDE: AtomicBool = AtomicBool::new(false);

static GUIDE_UNREAD: AtomicU32 = AtomicU32::new(0);

const XINPUT_GAMEPAD_GUIDE: u16 = 0x0400;

fn xinput_guide(w_buttons: u16, read_with_guide: bool) -> u32 {
    if read_with_guide && w_buttons & XINPUT_GAMEPAD_GUIDE != 0 { GUIDE } else { 0 }
}

fn slot_ways(
    way: crate::settings::profile_text::MenuOpen,
    guide_sure: bool,
    guide_unread: bool,
) -> gesture::Ways {
    use crate::settings::profile_text::MenuOpen;
    let (guide, pair) = way.ways(guide_sure);
    let pair = pair || (guide_unread && way == MenuOpen::Guide);
    gesture::Ways { guide, pair }
}

static GESTURES: Mutex<[gesture::Gesture; PADS]> = Mutex::new([const { gesture::Gesture::new() }; PADS]);

const PADS: usize = 4;
const FALLBACK: usize = PADS;
const KEYBOARD: usize = PADS + 1;
const DEVICES: usize = PADS + 2;

const HISTORY: usize = 32;
const POLL: Duration = Duration::from_millis(8);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct PadState {
    buttons: u32,
    left_trigger: f32,
    right_trigger: f32,
    left_x: f32,
    left_y: f32,
    right_x: f32,
    right_y: f32,
}

impl PadState {
    fn pressed(&self) -> bool {
        self.buttons != 0
            || [self.left_trigger, self.right_trigger, self.left_x, self.left_y, self.right_x, self.right_y]
                .iter()
                .any(|v| v.abs() > 0.25)
    }
}

static HOST_PAD_USED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static HOST_PACKETS: [AtomicU64; PADS] = [const { AtomicU64::new(0) }; PADS];
static HOST_PACKET_STEPS: [AtomicU64; PADS] = [const { AtomicU64::new(0) }; PADS];

#[derive(Default)]
struct Packets {
    packet: [Option<u32>; PADS],
    down: [u32; PADS],
}

impl Packets {
    fn read(&mut self, slot: usize, packet: u32, down: u32, pad: &PadState) {
        let steps = self.packet[slot].map_or(0, |before| packet.wrapping_sub(before));
        if self.packet[slot] != Some(packet) {
            self.packet[slot] = Some(packet);
            HOST_PACKETS[slot].fetch_add(1, Ordering::Relaxed);
            HOST_PACKET_STEPS[slot].fetch_add(u64::from(steps), Ordering::Relaxed);
        }
        if down != self.down[slot] {
            tracing::debug!(
                "input edge: host slot {slot} buttons {:#06x} -> {:#06x}, triggers down (left, right) {:?} -> {:?}, \
                 packet number up {steps}",
                self.down[slot] & 0xffff,
                down & 0xffff,
                (self.down[slot] >> 16 & 1, self.down[slot] >> 17 & 1),
                (down >> 16 & 1, down >> 17 & 1),
            );
            self.down[slot] = down;
        }
        if !HOST_PAD_USED.load(Ordering::Relaxed) && pad.pressed() {
            HOST_PAD_USED.store(true, Ordering::Relaxed);
            tracing::debug!(slot, "input: a host pad is in use");
        }
    }

    fn gone(&mut self, slot: usize) {
        self.packet[slot] = None;
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct KeyState {
    scan_code: u32,
    code_point: u32,
    virtual_key: u8,
    dead_key: bool,
}

const _: () = assert!(size_of::<KeyState>() == 12 && size_of::<PadState>() == 28);

trait Source: Send {
    fn pad(&mut self, slot: usize) -> Option<PadState>;
    fn keys(&mut self) -> Vec<KeyState>;
    fn rumbler(&self) -> Rumbler;
}

type Rumbler = Box<dyn FnMut(usize, u16, u16) + Send>;

fn bindings() -> Bindings {
    use crate::settings::profile;
    if *profile::KEYS_FIXED {
        Bindings::default()
    } else {
        profile::current().keys
    }
}

fn fallback(keys: &[KeyState], read_bindings: impl FnOnce() -> Bindings) -> PadState {
    if crate::settings::bindings::contexts_on() {
        return key_context::pad(keys, driving::context_now(), read_bindings());
    }
    fallback_with(
        keys,
        &read_bindings(),
        driving::seat_now(),
        crate::settings::bindings::at,
        driving::l3_keys_at_the_wheel(),
    )
}

fn fallback_with(
    keys: &[KeyState],
    bindings: &crate::settings::bindings::Bindings,
    seat: driving::Seat,
    at: impl Fn(u16) -> u8,
    l3_at_the_wheel: bool,
) -> PadState {
    use crate::settings::bindings::Action::*;
    let wheel = seat == driving::Seat::Driver;
    let held = |vk: u8| keys.iter().any(|k| k.virtual_key == vk);
    let leaning = |vk: u8| {
        wheel && (driving::LEAN_FORWARD.contains(&vk) || driving::LEAN_BACK.contains(&vk))
    };
    let mouse_default = |a| {
        keys.iter().any(|k| {
            crate::settings::bindings::MOUSE_BUTTONS.contains(&k.virtual_key)
                && mouse::default_action(k.virtual_key) == Some(a)
                && bindings.holder(k.virtual_key, None).is_none()
        }) && mouse::enabled()
    };
    let passes = |a: crate::settings::bindings::Action, vk: u8| {
        !leaning(vk) || (l3_at_the_wheel && matches!(a, LeftStickClick))
    };
    let down = |a| {
        crate::settings::profile_text::action_held(bindings, a, |vk| passes(a, vk) && held(vk))
            || mouse_default(a)
    };
    let axis = |a| u8::from(down(a)) as f32;
    let buttons = [
        (A, self::A),
        (B, self::B),
        (X, self::X),
        (Y, self::Y),
        (Menu, MENU),
        (View, VIEW),
        (DpadUp, UP),
        (DpadDown, DOWN),
        (DpadLeft, LEFT),
        (DpadRight, RIGHT),
        (LeftShoulder, LEFT_SHOULDER),
        (RightShoulder, RIGHT_SHOULDER),
        (LeftStickClick, LEFT_STICK),
        (RightStickClick, RIGHT_STICK),
    ]
    .into_iter()
    .filter(|(a, _)| down(*a))
    .fold(0, |all, (_, bit)| all | bit);
    let pad = PadState {
        buttons,
        left_trigger: axis(LeftTrigger),
        right_trigger: axis(RightTrigger),
        left_x: axis(MoveRight) - axis(MoveLeft),
        left_y: axis(MoveUp) - axis(MoveDown),
        right_x: axis(LookRight) - axis(LookLeft),
        right_y: axis(LookUp) - axis(LookDown),
    };
    if wheel {
        let any = |vks: [u8; 2]| f32::from(u8::from(vks.iter().any(|&vk| held(vk))));
        let wheel_keys = Wheel {
            gas: axis(MoveUp),
            brake: axis(MoveDown),
            lean: any(driving::LEAN_FORWARD) - any(driving::LEAN_BACK),
            horn: held(at(driving::HORN_PLACE)),
            lights: held(at(driving::LIGHTS_PLACE)),
        };
        at_the_wheel(pad, wheel_keys)
    } else {
        pad
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Wheel {
    gas: f32,
    brake: f32,
    lean: f32,
    horn: bool,
    lights: bool,
}

fn at_the_wheel(mut pad: PadState, keys: Wheel) -> PadState {
    pad.right_trigger = pad.right_trigger.max(keys.gas);
    pad.left_trigger = pad.left_trigger.max(keys.brake);
    pad.left_y = keys.lean;
    if keys.horn {
        pad.buttons |= LEFT_STICK;
    }
    if keys.lights {
        pad.buttons |= B;
    }
    pad
}

fn with_keys(pad: PadState, keys: &PadState) -> PadState {
    let or = |pad: f32, key: f32| if key != 0.0 { key } else { pad };
    PadState {
        buttons: pad.buttons | keys.buttons,
        left_trigger: or(pad.left_trigger, keys.left_trigger),
        right_trigger: or(pad.right_trigger, keys.right_trigger),
        left_x: or(pad.left_x, keys.left_x),
        left_y: or(pad.left_y, keys.left_y),
        right_x: or(pad.right_x, keys.right_x),
        right_y: or(pad.right_y, keys.right_y),
    }
}

#[cfg(any(test, feature = "diagnostics"))]
const RECORD_KEYS: [u8; 2] = [0x76, 0x77];

#[cfg(feature = "diagnostics")]
fn record_keys(mut keys: Vec<KeyState>) -> Vec<KeyState> {
    static HELD: [std::sync::atomic::AtomicBool; 2] = [const { std::sync::atomic::AtomicBool::new(false) }; 2];
    let taken = [true, kelvaroq_gpu::diag::pass_recorder::on()];
    for (i, key) in RECORD_KEYS.into_iter().enumerate() {
        if !taken[i] {
            continue;
        }
        let held = keys.iter().any(|k| k.virtual_key == key);
        if HELD[i].swap(held, Ordering::Relaxed) != held && held {
            if i == 0 {
                kelvaroq_gpu::diag::capture::key();
            } else {
                kelvaroq_gpu::diag::pass_recorder::key();
            }
        }
    }
    keys.retain(|k| {
        !RECORD_KEYS
            .iter()
            .zip(taken)
            .any(|(&key, taken)| taken && k.virtual_key == key)
    });
    keys
}

const MENU_KEYS: &[(u8, u32)] = &[
    (0x79, crate::settings::TOGGLE),
    (0x26, crate::settings::UP),
    (0x28, crate::settings::DOWN),
    (0x25, crate::settings::LEFT),
    (0x27, crate::settings::RIGHT),
    (0x0D, crate::settings::CONFIRM),
    (0x1B, crate::settings::BACK),
    (0x09, crate::settings::NEXT_PAGE),
    (0x21, crate::settings::PREV_PAGE),
    (0x22, crate::settings::NEXT_PAGE),
    (0x24, crate::settings::FIRST),
    (0x23, crate::settings::LAST),
    (0x2e, crate::settings::CLEAR),
    (0x20, crate::settings::CONFIRM),
    (0x08, crate::settings::BACK),
    (b'Q', crate::settings::PREV_PAGE),
    (b'E', crate::settings::NEXT_PAGE),
];
const MENU_BUTTONS: &[(u32, u32)] = &[
    (UP, crate::settings::UP),
    (DOWN, crate::settings::DOWN),
    (LEFT, crate::settings::LEFT),
    (RIGHT, crate::settings::RIGHT),
    (A, crate::settings::CONFIRM),
    (B, crate::settings::BACK | crate::settings::PAD_BACK),
    (LEFT_SHOULDER, crate::settings::PREV_PAGE),
    (RIGHT_SHOULDER, crate::settings::NEXT_PAGE),
    (X, crate::settings::CLEAR),
    (Y, crate::settings::DEFAULT),
    (MENU, crate::settings::CLOSE),
    (VIEW, crate::settings::FIND),
];

fn menu_actions(
    virtual_keys: &[u8],
    typing: bool,
    profile: &crate::settings::profile::Profile,
) -> u32 {
    use crate::settings as menu;
    let mut held = MENU_KEYS
        .iter()
        .filter(|(vk, _)| !(typing && matches!(vk, b'Q' | b'E' | 0x20 | 0x08)))
        .filter(|(vk, _)| virtual_keys.contains(vk))
        .fold(0, |all, (_, action)| all | action);
    if menu::profile_text::panel_key_held(virtual_keys, profile.cycle_key) {
        held |= menu::PANEL;
    }
    if menu::profile_text::panel_key_held(virtual_keys, profile.hotkey) {
        held |= menu::CYCLE;
    }
    if virtual_keys.contains(&0x09) && virtual_keys.iter().any(|k| matches!(k, 0xa0 | 0xa1)) {
        held = (held & !menu::NEXT_PAGE) | menu::PREV_PAGE;
    }
    held
}

fn menu_input(
    mut pads: [Option<PadState>; PADS],
    mut keys: Vec<KeyState>,
) -> ([Option<PadState>; PADS], Vec<KeyState>) {
    use crate::settings as menu;
    let profile = menu::profile::current();
    let virtual_keys: Vec<_> = keys.iter().map(|k| k.virtual_key).collect();
    let mut held = menu_actions(&virtual_keys, menu::search_typing(), &profile);
    keys.retain(|k| {
        k.virtual_key == 0
            || (k.virtual_key != profile.cycle_key && k.virtual_key != profile.hotkey)
    });
    let anything = (!kbm_ignore::blocked() && !keys.is_empty())
        || pads.iter().flatten().any(|pad| pad.buttons != 0);
    let (fired, kept) = gestures(&mut pads, profile.menu_open, Instant::now());
    if let Some((slot, way)) = fired {
        held |= menu::TOGGLE;
        tracing::info!(slot, "settings menu: {} on the pad in slot {slot}: the menu opens or closes", way.name());
    }
    let map = if *menu::profile::PAD_FIXED { menu::padmap::PadMap::default() } else { profile.pad };
    for (slot, pad) in pads.iter().enumerate() {
        let Some(pad) = pad else {
            continue;
        };
        let buttons = remap::navigation(slot, pad.buttons) & !remap::played_by(&map, kept[slot]);
        held |= MENU_BUTTONS
            .iter()
            .filter(|(bit, _)| buttons & bit != 0)
            .fold(0, |all, (_, action)| all | action);
        for (on, action) in [(pad.left_y > 0.5, menu::UP), (pad.left_y < -0.5, menu::DOWN), (pad.left_x < -0.5, menu::LEFT), (pad.left_x > 0.5, menu::RIGHT)] {
            if on {
                held |= action;
            }
        }
    }
    for pad in pads.iter_mut().flatten() {
        pad.buttons &= !GUIDE;
    }
    let script_only = harness::script_only();
    let pointer = if kelvaroq_gpu::overlay::menu_visible() && !script_only {
        kelvaroq_gpu::overlay::menu_pointer()
    } else {
        None
    };
    let wheel = kelvaroq_gpu::overlay::menu_wheel();
    let wheel = if script_only { 0 } else { wheel };
    if menu::poll(held, anything, &virtual_keys, pointer, wheel, remap::down()) {
        (pads.map(|p| p.map(|_| PadState::default())), Vec::new())
    } else {
        (pads, keys)
    }
}

fn gestures(
    pads: &mut [Option<PadState>; PADS],
    way: crate::settings::profile_text::MenuOpen,
    now: Instant,
) -> (Option<(usize, gesture::Fired)>, [u32; PADS]) {
    let guide_chosen = way == crate::settings::profile_text::MenuOpen::Guide;
    XINPUT_GUIDE.store(guide_chosen, Ordering::Relaxed);
    let sure = GUIDE_SURE.load(Ordering::Relaxed);
    let unread = GUIDE_UNREAD.load(Ordering::Relaxed);
    let mut all = lock(&GESTURES);
    let mut fired = None;
    let mut kept = [0; PADS];
    for (slot, pad) in pads.iter_mut().enumerate() {
        let Some(pad) = pad else {
            all[slot] = gesture::Gesture::new();
            continue;
        };
        let ways = slot_ways(way, sure & (1 << slot) != 0, unread & (1 << slot) != 0);
        let raw = pad.buttons;
        let (buttons, now_fired) = all[slot].step(now, raw, ways);
        kept[slot] = raw & !buttons & !GUIDE;
        pad.buttons = buttons;
        if let Some(f) = now_fired {
            fired = fired.or(Some((slot, f)));
        }
    }
    (fired, kept)
}

fn held_at_menu((pads, keys): ([Option<PadState>; PADS], Vec<KeyState>)) -> ([Option<PadState>; PADS], Vec<KeyState>) {
    if kelvaroq_gpu::pipeline::hold_menu_devices() {
        (pads.map(|p| p.map(|_| PadState::default())), Vec::new())
    } else {
        (pads, keys)
    }
}

#[repr(C)]
struct Table<const N: usize>([*const (); N]);
unsafe impl<const N: usize> Sync for Table<N> {}

#[repr(C)]
pub struct Object {
    vtable: &'static Table<22>,
    hub: *const Hub,
}

#[repr(C)]
pub struct Device {
    vtable: &'static Table<21>,
    hub: *const Hub,
    index: usize,
    info: DeviceInfo,
}

#[repr(C)]
#[derive(Default)]
#[allow(dead_code)]
struct DeviceInfo {
    size: u32,
    vendor: u16,
    product: u16,
    revision: u16,
    interface: u8,
    collection: u8,
    usage: [u16; 2],
    versions: [u16; 8],
    id: [u8; 32],
    root_id: [u8; 32],
    family: i32,
    capabilities: u32,
    supported_input: u32,
    rumble_motors: u32,
    rest: [u64; 26],
}

const _: () = assert!(std::mem::offset_of!(DeviceInfo, id) == 0x20);

fn kind(index: usize) -> u32 {
    if index == KEYBOARD {
        KEYBOARD_KIND
    } else {
        GAMEPAD_KIND
    }
}

impl Device {
    fn new(index: usize) -> Device {
        let id = device_id(index);
        let info = DeviceInfo {
            size: size_of::<DeviceInfo>() as u32,
            id,
            root_id: id,
            supported_input: kind(index),
            rumble_motors: if index <= FALLBACK { 0xF } else { 0 },
            ..Default::default()
        };
        Device {
            vtable: &DEVICE,
            hub: std::ptr::null(),
            index,
            info,
        }
    }

    fn hub(&self) -> &'static Hub {
        unsafe { &*self.hub }
    }
}

#[derive(PartialEq)]
enum Value {
    Pad(PadState),
    Keys(Vec<KeyState>),
}

#[repr(C)]
pub struct Reading {
    vtable: &'static Table<25>,
    refs: AtomicU32,
    device: *const Device,
    sequence: u64,
    timestamp: u64,
    value: Value,
}

impl Reading {
    fn index(&self) -> usize {
        unsafe { (*self.device).index }
    }

    fn kind(&self) -> u32 {
        match self.value {
            Value::Pad(_) => GAMEPAD_KIND,
            Value::Keys(_) => KEYBOARD_KIND,
        }
    }
}

struct Ref(NonNull<Reading>);

impl Ref {
    fn new(reading: Reading) -> Ref {
        Ref(NonNull::from(Box::leak(Box::new(reading))))
    }

    fn share(&self) -> *const Reading {
        reading_add_ref(self.0.as_ptr());
        self.0.as_ptr()
    }
}

impl Deref for Ref {
    type Target = Reading;
    fn deref(&self) -> &Reading {
        unsafe { self.0.as_ref() }
    }
}

impl Drop for Ref {
    fn drop(&mut self) {
        reading_release(self.0.as_ptr());
    }
}

type DeviceCallback = extern "system" fn(u64, *mut c_void, *const Device, u64, u32, u32);

#[derive(Clone, Copy)]
struct Registration {
    token: u64,
    device: usize,
    kind: u32,
    status: u32,
    context: usize,
    callback: DeviceCallback,
}

impl Registration {
    fn matches(&self, devices: &[Device; DEVICES], index: usize) -> bool {
        kind(index) & self.kind != 0
            && (self.device == 0 || self.device == &devices[index] as *const Device as usize)
    }

    fn event(&self, device: usize, timestamp: u64, current: u32, previous: u32) -> Event {
        Event {
            registration: *self,
            device,
            timestamp,
            current,
            previous,
        }
    }
}

struct Event {
    registration: Registration,
    device: usize,
    timestamp: u64,
    current: u32,
    previous: u32,
}

fn device_id(index: usize) -> [u8; 32] {
    let mut id = [0; 32];
    id[..4].copy_from_slice(b"kvrq");
    id[31] = index as u8 + 1;
    id
}

pub(crate) fn device_index(id: &[u8; 32]) -> Option<usize> {
    (0..DEVICES).find(|&index| device_id(index) == *id)
}

#[derive(Default)]
struct Slot {
    connected: bool,
    seated: bool,
    sequence: u64,
    history: VecDeque<Ref>,
}

struct State {
    slots: [Slot; DEVICES],
    focus: Option<focus::Pads>,
    transitions: Option<Box<transition::Monitor>>,
    callbacks: Vec<Registration>,
    pending: Vec<Event>,
    running: Vec<(u64, ThreadId)>,
    seated: Vec<usize>,
    feeds: Feeds,
    any_pad: bool,
}

pub struct Hub {
    object: Object,
    devices: [Device; DEVICES],
    source: Mutex<Box<dyn Source>>,
    rumbler: Mutex<Rumbler>,
    rumble: [AtomicU64; PADS],
    state: Mutex<State>,
    returned: Condvar,
}

fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

unsafe impl Send for Hub {}
unsafe impl Sync for Hub {}

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn now() -> u64 {
    START.elapsed().as_micros() as u64
}

impl Hub {
    fn new(source: Box<dyn Source>) -> &'static Hub {
        let hub = Box::into_raw(Box::new(Hub {
            object: Object {
                vtable: &INPUT,
                hub: std::ptr::null(),
            },
            devices: std::array::from_fn(Device::new),
            rumbler: Mutex::new(source.rumbler()),
            rumble: [const { AtomicU64::new(0) }; PADS],
            source: Mutex::new(source),
            state: Mutex::new(State {
                slots: Default::default(),
                focus: (*focus::ENABLED).then(Default::default),
                transitions: None,
                callbacks: Vec::new(),
                pending: Vec::new(),
                running: Vec::new(),
                seated: Vec::new(),
                feeds: Feeds::default(),
                any_pad: false,
            }),
            returned: Condvar::new(),
        }));
        unsafe {
            (*hub).object.hub = hub;
            for device in &mut (*hub).devices {
                device.hub = hub;
            }
            &*hub
        }
    }

    fn start(source: Box<dyn Source>) -> &'static Hub {
        let hub = Hub::new(source);
        transition::start(hub);
        kelvaroq_gpu::on_every_report(stats::report);
        kelvaroq_gpu::submission::queue::on_present(stats::presented);
        let mut filter = kbm_ignore::Filter::default();
        hub.poll(&mut filter);
        std::thread::spawn(move || {
            kelvaroq_tracy::thread_name("gameinput: poll");
            crate::modules::system::placement::title_thread();
            fresh::POLLING.store(true, Ordering::Relaxed);
            loop {
                let turn = fresh::FRESH.next_turn(POLL);
                hub.poll(&mut filter);
                fresh::FRESH.served(turn);
            }
        });
        std::thread::spawn(move || {
            kelvaroq_tracy::thread_name("gameinput: rumble");
            loop {
                std::thread::sleep(POLL);
                hub.rumble();
            }
        });
        hub
    }

    fn rumble(&self) {
        for (slot, wanted) in self.rumble.iter().enumerate() {
            let wanted = wanted.swap(0, Ordering::Relaxed);
            if wanted & RUMBLE_SET != 0 {
                (lock(&self.rumbler))(slot, (wanted >> 16) as u16, wanted as u16);
            }
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    fn poll(&self, filter: &mut kbm_ignore::Filter) {
        stats::poll_begins();
        let (pads, keys) = {
            let asked = Instant::now();
            let mut source = lock(&self.source);
            let wait = asked.elapsed();
            let pads: [_; PADS] = std::array::from_fn(|slot| source.pad(slot));
            filter.begin_poll(remap::any_pad());
            let typed = Instant::now();
            let keys = source.keys();
            stats::poll_host(wait, typed.elapsed());
            (pads, keys)
        };
        let (pads, keys, clicked) = filter.route(keys, mouse::pad_now(), |keys| {
            #[cfg(feature = "diagnostics")]
            let keys = record_keys(keys);
            held_at_menu(menu_input(pads, keys))
        });
        let (events, seated) = {
            let mut state = self.state();
            let events = state.poll(&self.devices, pads, keys, bindings, || clicked, now());
            (events, std::mem::take(&mut state.seated))
        };
        stats::polled();
        self.deliver(events);
        for index in seated {
            crate::modules::online::xuser::device_seated(device_id(index));
        }
    }

    fn deliver(&self, events: Vec<Event>) {
        let me = std::thread::current().id();
        for e in events {
            let r = e.registration;
            {
                let mut state = self.state();
                if !state.callbacks.iter().any(|c| c.token == r.token) {
                    continue;
                }
                state.running.push((r.token, me));
            }
            (r.callback)(
                r.token,
                r.context as *mut c_void,
                &self.devices[e.device],
                e.timestamp,
                e.current,
                e.previous,
            );
            let mut state = self.state();
            if let Some(i) = state.running.iter().position(|&x| x == (r.token, me)) {
                state.running.swap_remove(i);
            }
            self.returned.notify_all();
        }
    }

    fn index(&self, device: *const Device) -> Option<usize> {
        self.devices.iter().position(|d| std::ptr::eq(d, device))
    }
}

impl State {
    fn poll(
        &mut self,
        devices: &[Device; DEVICES],
        pads: [Option<PadState>; PADS],
        keys: Vec<KeyState>,
        read_bindings: impl FnOnce() -> Bindings,
        read_mouse: impl FnOnce() -> PadState,
        now: u64,
    ) -> Vec<Event> {
        let mut events = std::mem::take(&mut self.pending);
        let any_pad = pads.iter().any(Option::is_some);
        let typed = fallback(&native::layout_keys(&keys), read_bindings);
        let clicked = read_mouse();
        if let Some(focus) = &mut self.focus {
            focus.mouse(&clicked, now);
        }
        prompts::typed(&typed, &clicked);
        let typed = mouse::merge(typed, &clicked);
        let keys_press = typed.pressed();
        let pad_pressed = pads.iter().flatten().any(PadState::pressed);
        let typed = native::take(&typed, &clicked, &keys, pad_pressed).unwrap_or(typed);
        let had_pad = std::mem::replace(&mut self.any_pad, any_pad);
        let was_there = self.slots[FALLBACK].connected;
        let adopted = self.feeds.adopted();
        let present = pads.map(|p| p.is_some());
        let title_on_stand_in = TITLE_PAD_DEVICE.load(Ordering::Relaxed) == FALLBACK;
        let (own, fed) = self.feeds.poll(present, !any_pad && keys_press, title_on_stand_in, was_there);
        if had_pad != any_pad
            && let Some(focus) = &mut self.focus
        {
            focus.chords[FALLBACK].change_source();
        }
        if let Some(slot) = self.feeds.adopted()
            && adopted.is_none()
        {
            ADOPTED.store(slot, Ordering::Relaxed);
            tracing::info!(
                slot,
                "input: the pad in slot {slot} feeds device {FALLBACK}, the keyboard's stand-in device the title \
                 reads, from now on (its own device {slot} stays disconnected): the title keeps its device"
            );
        }
        let with_typed = |pad: Option<PadState>| pad.map(|p| Value::Pad(with_keys(p, &typed)));
        for (slot, pad) in pads.into_iter().enumerate() {
            self.update(devices, slot, with_typed(pad.filter(|_| own[slot])), now, &mut events);
        }
        if had_pad && !any_pad && fed == Fallback::Off {
            tracing::info!(
                "input: no pad left: the title sees none until one comes back; the keyboard's stand-in pad \
                 (device {FALLBACK}) comes at the first key pressed for it"
            );
        }
        if fed == Fallback::Keys && !was_there {
            tracing::info!("input: the keyboard's stand-in pad (device {FALLBACK}) is connected: no pad");
        }
        let fallback = match fed {
            Fallback::Off => None,
            Fallback::Keys => Some(Value::Pad(typed)),
            Fallback::Pad(slot) => with_typed(pads[slot]),
        };
        self.update(devices, FALLBACK, fallback, now, &mut events);
        let mut keys = keys;
        keys.retain(|k| k.virtual_key >= 0x08 && !crate::settings::bindings::is_mouse(k.virtual_key));
        self.update(devices, KEYBOARD, Some(Value::Keys(keys)), now, &mut events);
        events
    }

    fn update(
        &mut self,
        devices: &[Device; DEVICES],
        index: usize,
        mut value: Option<Value>,
        now: u64,
        events: &mut Vec<Event>,
    ) {
        let slot = &mut self.slots[index];
        if let Some(focus) = &mut self.focus {
            match &mut value {
                Some(Value::Pad(pad)) => focus.chords[index].poll(pad, slot.sequence, now),
                None if slot.connected && index <= FALLBACK => {
                    focus.chords[index] = Default::default();
                }
                _ => {}
            }
        }
        let was = slot.connected;
        slot.connected = value.is_some();
        if slot.connected && index <= FALLBACK && !std::mem::replace(&mut slot.seated, true) {
            self.seated.push(index);
        }
        if let Some(Value::Pad(pad)) = &value
            && index == TITLE_PAD_DEVICE.load(Ordering::Relaxed)
        {
            kelvaroq_gpu::presentation::framewarp::input::stick(pad.right_x, pad.right_y);
        }
        let changed = value
            .as_ref()
            .is_some_and(|v| !was || slot.history.back().is_none_or(|r| &r.value != v));
        if let Some(monitor) = &mut self.transitions {
            match &value {
                Some(Value::Pad(pad)) => {
                    monitor.routed(index, slot.sequence + u64::from(changed), pad)
                }
                None if was && index <= FALLBACK => monitor.disconnected(index, slot.sequence),
                _ => {}
            }
        }
        if changed && let Some(value) = value {
            slot.sequence += 1;
            if let Value::Pad(pad) = &value {
                stats::changed(index, slot.sequence, now, pad);
            }
            if slot.history.len() == HISTORY {
                slot.history.pop_front();
            }
            slot.history.push_back(Ref::new(Reading {
                vtable: &READING,
                refs: AtomicU32::new(1),
                device: &devices[index],
                sequence: slot.sequence,
                timestamp: now,
                value,
            }));
        }
        if was != slot.connected {
            tracing::debug!(device = index, connected = !was, "input device: connection changed");
            let (current, previous) = if was {
                (0, STATUS_CONNECTED)
            } else {
                (STATUS_CONNECTED, 0)
            };
            events.extend(
                self.callbacks
                    .iter()
                    .filter(|r| r.matches(devices, index) && r.status & STATUS_CONNECTED != 0)
                    .map(|r| r.event(index, now, current, previous)),
            );
        }
    }
}

fn host() -> Box<dyn Source> {
    let sdl = match sdl::start() {
        Ok(sdl) => {
            tracing::info!(
                "host pads: XInput reads the Xbox pads and Steam Input's virtual pads, our HID reader the \
                 DualShock 4 and DualSense, SDL the rest"
            );
            Some(sdl)
        }
        Err(why) => {
            tracing::info!("host pads: using XInput and native PlayStation HID: {why}");
            None
        }
    };
    Box::new(HostPads::new(sdl))
}

fn path_of(owner: Owner) -> route::Path {
    match owner {
        Owner::XInput => route::Path::XInput,
        Owner::Hid(_) => route::Path::PlayStation,
        Owner::Sdl(_) => route::Path::Sdl,
    }
}

struct HostPads {
    xbox: host::Host,
    sdl: Option<sdl::Sdl>,
    seats: Seats<PADS>,
    slots: [Option<PadState>; PADS],
    owners: std::sync::Arc<Mutex<[Option<Owner>; PADS]>>,
    sdl_packets: Packets,
    families: [Family; PADS],
    xinput_left: [bool; PADS],
    presses: prompts::PadPresses,
}

impl HostPads {
    fn new(sdl: Option<sdl::Sdl>) -> HostPads {
        HostPads {
            xbox: host::Host::default(),
            sdl,
            seats: Seats::new(),
            slots: [None; PADS],
            owners: std::sync::Arc::new(Mutex::new([None; PADS])),
            sdl_packets: Packets::default(),
            families: [Family::Xbox; PADS],
            xinput_left: [false; PADS],
            presses: prompts::PadPresses::default(),
        }
    }

    fn poll(&mut self) {
        let mut xbox: [Option<PadState>; PADS] = std::array::from_fn(|i| self.xbox.pad(i));
        let sdl = self.sdl.as_ref().map(sdl::Sdl::pads).unwrap_or_default();
        let held: Vec<(u16, u16)> = sdl.iter().map(|pad| (pad.vendor, pad.product)).collect();
        let mut xinput_keys = [None; PADS];
        for (slot, pad) in xbox.iter_mut().enumerate() {
            let ids = host::ids(slot).map(|(v, p, _)| (v, p));
            let out = pad.is_some() && route::xinput_left_out(ids, &held);
            if out && !self.xinput_left[slot] {
                tracing::info!(slot, "host pads: XInput's pad {slot} is a pad SDL already reads: left out");
            }
            self.xinput_left[slot] = out;
            if out {
                *pad = None;
            }
            xinput_keys[slot] = ids.map(|(v, p)| hotplug::key(&[b"xinput", &v.to_le_bytes(), &p.to_le_bytes()]));
        }
        let hid_on = match playstation::mode() {
            playstation::Mode::Off => false,
            playstation::Mode::Auto => xbox.iter().all(Option::is_none),
            playstation::Mode::Both => true,
        };
        let hid: Vec<Arrival<PadState>> = if hid_on {
            playstation::pads()
                .into_iter()
                .map(|(id, key, (_, report))| {
                    let mut pad = report.pad;
                    if report.home {
                        pad.buttons |= GUIDE;
                    }
                    Arrival { id, key, pad }
                })
                .collect()
        } else {
            Vec::new()
        };
        let extra: Vec<Arrival<PadState>> =
            sdl.iter().map(|pad| Arrival { id: u64::from(pad.id), key: pad.key, pad: pad.state }).collect();
        let (slots, changes) = self.seats.seat(xbox, xinput_keys, &hid, &extra);
        self.slots = slots;
        prompts::pad_controls(&self.slots);
        let owners = self.seats.owners();
        *lock(&self.owners) = owners;
        let hid = owners.iter().enumerate().filter(|(_, owner)| matches!(owner, Some(Owner::Hid(_))));
        GUIDE_SURE.store(hid.fold(0, |all, (slot, _)| all | 1 << slot), Ordering::Relaxed);
        let unread = if XINPUT_GUIDE.load(Ordering::Relaxed) && !host::guide_readable() {
            let xinput = owners.iter().enumerate();
            let xinput = xinput.filter(|(_, owner)| matches!(owner, Some(Owner::XInput)));
            xinput.fold(0, |all, (slot, _)| all | 1 << slot)
        } else {
            0
        };
        if unread != 0 {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                tracing::info!(
                    "host pads: XInput without XInputGetStateEx: an XInput pad's guide button is \
                     not read, View + Menu held together opens the menu"
                );
            });
        }
        GUIDE_UNREAD.store(unread, Ordering::Relaxed);
        let seated: Vec<u64> = owners
            .iter()
            .filter_map(|owner| match owner {
                Some(Owner::Hid(id)) => Some(*id),
                _ => None,
            })
            .collect();
        playstation::seat(&seated);
        pad_effects::dualsense_at_hand(owners.iter().zip(&self.slots).find_map(|(owner, pad)| match owner {
            Some(Owner::Hid(id)) if playstation::info(*id).is_some_and(|(kind, ..)| kind == dualsense::Sony::DualSense) => {
                Some(pad.map_or(0.0, |pad| pad.right_trigger))
            }
            _ => None,
        }));
        pad_effects::choose(crate::settings::profile::current().dualsense);
        let seen = |slot: usize| match owners[slot] {
            Some(Owner::Sdl(id)) => sdl.iter().find(|pad| u64::from(pad.id) == id),
            _ => None,
        };
        for &change in &changes {
            match change {
                Change::Gone(slot, was) => said_gone(slot, was),
                Change::Came(slot, now) => {
                    said_come(slot, now, seen(slot));
                    self.families[slot] = match now {
                        Owner::Hid(_) => Family::PlayStation,
                        _ => seen(slot).map_or(Family::Xbox, |pad| pad.family),
                    };
                    if self.families[slot] == Family::PlayStation && !HOST_PAD_USED.load(Ordering::Relaxed) {
                        used_last(Family::PlayStation);
                        tracing::info!(slot, "host pads: a PlayStation pad came before any press: its symbols for the prompts in \"auto\"");
                    }
                    self.sdl_packets.gone(slot);
                }
            }
        }
        if !changes.is_empty() {
            prompts::pads_changed(&changes, &self.families, &self.slots);
        }
        for slot in 0..PADS {
            if let Some(pad) = seen(slot) {
                self.sdl_packets.read(slot, pad.changes, pad.down, &pad.state);
            }
        }
    }
}

fn said_come(slot: usize, owner: Owner, seen: Option<&sdl::Seen>) {
    let ids = |ids: Option<(u16, u16)>| {
        ids.map_or_else(|| "vendor ? product ?".to_owned(), |(v, p)| format!("vendor {v:#06x} product {p:#06x}"))
    };
    let path = path_of(owner).name();
    match owner {
        Owner::XInput => {
            let found = host::ids(slot);
            let pair = found.map(|(v, p, _)| (v, p));
            tracing::info!(
                slot,
                "host pads: slot {slot} connected through {path}: XInput pad ({}, {}, user index {slot}): {}",
                found.map_or("kind ?", |(_, _, sub)| route::xinput_kind(sub)),
                ids(pair),
                route::xinput_why(pair)
            );
        }
        Owner::Hid(id) => {
            let (name, product, bluetooth) = playstation::info(id)
                .map_or(("PlayStation pad", 0, false), |(kind, product, bluetooth)| (kind.name(), product, bluetooth));
            tracing::info!(
                slot,
                "host pads: slot {slot} connected through {path}: {name} ({}, {}, connection {id}): {}",
                ids(Some((route::SONY, product))),
                if bluetooth { "Bluetooth" } else { "USB" },
                route::HID_WHY
            );
        }
        Owner::Sdl(id) => {
            let Some(pad) = seen else { return };
            tracing::info!(
                slot,
                "host pads: slot {slot} connected through {path}: {} ({}, {}, SDL id {id}): {}",
                pad.name,
                sdlmap::type_name(pad.kind),
                ids(Some((pad.vendor, pad.product))),
                pad.why
            );
        }
    }
}

fn said_gone(slot: usize, owner: Owner) {
    let path = path_of(owner).name();
    match owner {
        Owner::XInput => tracing::info!(slot, "host pads: slot {slot} disconnected ({path}, user index {slot})"),
        Owner::Hid(id) => tracing::info!(slot, "host pads: slot {slot} disconnected ({path}, connection {id})"),
        Owner::Sdl(id) => tracing::info!(slot, "host pads: slot {slot} disconnected ({path}, SDL id {id})"),
    }
}

impl Source for HostPads {
    fn pad(&mut self, slot: usize) -> Option<PadState> {
        if slot == 0 {
            self.poll();
        }
        let Some(pad) = self.slots[slot] else {
            self.presses.read(slot, None);
            return None;
        };
        if self.presses.read(slot, Some(&pad)) {
            used_last(self.families[slot]);
        }
        if pad.pressed() {
            HOST_PAD_USED.store(true, Ordering::Relaxed);
        }
        Some(pad)
    }
    fn keys(&mut self) -> Vec<KeyState> {
        self.xbox.keys()
    }
    fn rumbler(&self) -> Rumbler {
        let owners = self.owners.clone();
        let mut xbox = self.xbox.rumbler();
        let mut sdl = self.sdl.as_ref().map(sdl::Sdl::rumbler);
        Box::new(move |slot, low, high| {
            let owner = lock(&owners)[slot];
            match (owner, sdl.as_mut()) {
                (Some(Owner::Hid(id)), _) => {
                    let levels = TRIGGER_LEVELS[slot].load(Ordering::Relaxed);
                    let level = |l: u32| (l & 0xFFFF) as f32 / f32::from(u16::MAX);
                    playstation::rumble(id, low, high, level(levels >> 16), level(levels));
                }
                (Some(Owner::Sdl(id)), Some(sdl)) => sdl(id as u32, low, high),
                (Some(Owner::Sdl(_)), None) => {}
                (Some(Owner::XInput) | None, _) => xbox(slot, low, high),
            }
        })
    }
}

static LAST_FAMILY: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(Family::Xbox as u8);

fn used_last(family: Family) {
    LAST_FAMILY.store(family.byte(), Ordering::Relaxed);
    prompts::pad_pressed();
    mouse::pad_played();
}

pub fn release_pads() -> bool {
    transition::report();
    #[cfg(windows)]
    {
        let all = playstation::release_all(Duration::from_millis(250));
        tracing::info!(all, "PlayStation pads: the triggers let go and the motors stopped for the run's end");
        all
    }
    #[cfg(not(windows))]
    true
}

pub fn haptics_switched_off() -> bool {
    haptics::switch() == haptics::Switch::Off
}

pub(crate) fn last_family() -> Family {
    Family::of_byte(LAST_FAMILY.load(Ordering::Relaxed))
}

static HUB: LazyLock<&'static Hub> =
    LazyLock::new(|| Hub::start(harness::wrap(script::wrap(harness::real(remap::wrap(host()))))));

type This = *const Object;
type Out = *mut *const c_void;

pub extern "system" fn GameInputCreate(out: *mut This) -> HRESULT {
    tracing::debug!("GameInputCreate: called");
    if out.is_null() {
        return E_INVALIDARG;
    }
    unsafe { out.write(&HUB.object) };
    S_OK
}

fn hub(this: This) -> &'static Hub {
    unsafe { &*(*this).hub }
}

fn fail(out: Out, hr: HRESULT) -> HRESULT {
    if !out.is_null() {
        unsafe { out.write(std::ptr::null()) };
    }
    hr
}

fn hand(
    out: Out,
    reading: Option<&Ref>,
    monitor: Option<&mut transition::Monitor>,
    focus: Option<&mut focus::Pads>,
) -> HRESULT {
    match reading {
        _ if out.is_null() => E_INVALIDARG,
        Some(reading) => {
            unsafe { out.write(reading.share().cast()) };
            if let Value::Pad(pad) = &reading.value {
                if let Some(focus) = focus {
                    focus.chords[reading.index()].delivered(reading.sequence);
                }
                if let Some(monitor) = monitor {
                    monitor.delivered(reading.index(), reading.sequence, pad);
                }
            }
            S_OK
        }
        None => fail(out, READING_NOT_FOUND),
    }
}

extern "system" fn no_interface(_: *const c_void, _iid: *const c_void, out: Out) -> HRESULT {
    tracing::warn!("input: QueryInterface not implemented");
    fail(out, E_NOINTERFACE)
}
extern "system" fn add_ref(_: *const c_void) -> u32 {
    1
}

extern "system" fn timestamp(_: This) -> u64 {
    stats::timestamp();
    now()
}

extern "system" fn current_reading(
    this: This,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    let hub = hub(this);
    stats::call(stats::Call::Current, hub.index(device));
    if kind & GAMEPAD_KIND != 0
        && let Some(index) = hub.index(device)
    {
        TITLE_PAD_DEVICE.store(index, Ordering::Relaxed);
    }
    let mut guard = hub.state();
    let state = &mut *guard;
    let slots = &state.slots;
    let newest = |i: usize| {
        slots[i]
            .history
            .back()
            .filter(|r| r.kind() & kind != 0)
    };
    let found = if device.is_null() {
        (0..DEVICES)
            .filter(|&i| slots[i].connected)
            .filter_map(newest)
            .max_by_key(|r| {
                let held = match (&state.focus, &r.value) {
                    (Some(focus), Value::Pad(pad)) if kind == GAMEPAD_KIND => {
                        focus.breaks_tie(pad, r.timestamp)
                    }
                    _ => false,
                };
                (r.timestamp, held)
            })
    } else {
        match hub.index(device) {
            None => return fail(out, E_INVALIDARG),
            Some(i) if !slots[i].connected => return fail(out, DEVICE_DISCONNECTED),
            Some(i) => newest(i),
        }
    };
    tracing::trace!(
        kind = format_args!("{kind:#x}"),
        device = ?hub.index(device),
        sequence = found.map(|r| r.sequence),
        "input: current reading"
    );
    counted(state, hub.index(device), found, true);
    hand(
        out,
        found,
        state.transitions.as_deref_mut(),
        state.focus.as_mut(),
    )
}

fn counted(state: &State, device: Option<usize>, found: Option<&Ref>, current: bool) {
    match found {
        Some(r) if matches!(r.value, Value::Pad(_)) => {
            let index = r.index();
            let newest = state.slots[index].sequence;
            stats::pad_reading(index, r.sequence, r.timestamp, newest, current);
        }
        Some(_) => {}
        None => stats::failed(device, false),
    }
}

fn relative(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
    forward: bool,
) -> HRESULT {
    if reference.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let hub = hub(this);
    let reference = unsafe { &*reference };
    let call = if forward {
        stats::Call::Next
    } else {
        stats::Call::Previous
    };
    stats::call(call, hub.index(reference.device));
    let Some(index) = hub.index(reference.device) else {
        return fail(out, E_INVALIDARG);
    };
    if !device.is_null() && !std::ptr::eq(device, reference.device) {
        return fail(out, E_INVALIDARG);
    }
    let mut guard = hub.state();
    let state = &mut *guard;
    let history = &state.slots[index].history;
    if history
        .front()
        .is_none_or(|oldest| reference.sequence < oldest.sequence)
    {
        stats::failed(Some(index), true);
        return fail(out, REFERENCE_TOO_OLD);
    }
    let wanted = |r: &&Ref| r.kind() & kind != 0;
    let found = if forward {
        history
            .iter()
            .filter(|r| r.sequence > reference.sequence)
            .find(wanted)
    } else {
        history
            .iter()
            .rev()
            .filter(|r| r.sequence < reference.sequence)
            .find(wanted)
    };
    counted(state, Some(index), found, false);
    let monitor = if forward {
        state.transitions.as_deref_mut()
    } else {
        None
    };
    let focus = if forward { state.focus.as_mut() } else { None };
    hand(out, found, monitor, focus)
}
extern "system" fn next_reading(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    relative(this, reference, kind, device, out, true)
}
extern "system" fn previous_reading(
    this: This,
    reference: *const Reading,
    kind: u32,
    device: *const Device,
    out: Out,
) -> HRESULT {
    relative(this, reference, kind, device, out, false)
}
extern "system" fn temporal_reading(
    this: This,
    time: u64,
    device: *const Device,
    out: Out,
) -> HRESULT {
    let hub = hub(this);
    stats::call(stats::Call::Temporal, hub.index(device));
    let Some(index) = hub.index(device) else {
        return fail(out, E_INVALIDARG);
    };
    let state = hub.state();
    let history = &state.slots[index].history;
    let found = history.iter().rev().find(|r| r.timestamp <= time);
    counted(&state, Some(index), found, false);
    hand(out, found, None, None)
}

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

fn token(out: *mut u64) -> HRESULT {
    if !out.is_null() {
        unsafe { out.write(NEXT_TOKEN.fetch_add(1, Ordering::Relaxed)) };
    }
    S_OK
}

extern "system" fn register_reading(
    _: This,
    _device: *const c_void,
    _kind: u32,
    _threshold: f32,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    tracing::warn!("input: reading callbacks are never called");
    token(out)
}

extern "system" fn register_device(
    this: This,
    device: *const Device,
    kind: u32,
    status: u32,
    enumeration: u32,
    context: *mut c_void,
    callback: Option<DeviceCallback>,
    out: *mut u64,
) -> HRESULT {
    let Some(callback) = callback else {
        return E_INVALIDARG;
    };
    let hub = hub(this);
    let registration = Registration {
        token: NEXT_TOKEN.fetch_add(1, Ordering::Relaxed),
        device: device as usize,
        kind,
        status,
        context: context as usize,
        callback,
    };
    let mut found = Vec::new();
    {
        let mut state = hub.state();
        if enumeration != 0 && status & STATUS_CONNECTED != 0 {
            let now = now();
            found = (0..DEVICES)
                .filter(|&i| state.slots[i].connected && registration.matches(&hub.devices, i))
                .map(|i| registration.event(i, now, STATUS_CONNECTED, 0))
                .collect();
        }
        tracing::debug!(
            kind = format_args!("{kind:#x}"),
            enumeration,
            devices = found.len(),
            "input: device callback registered"
        );
        state.callbacks.push(registration);
        if enumeration == ASYNC_ENUMERATION {
            state.pending.append(&mut found);
        }
    }
    if !out.is_null() {
        unsafe { out.write(registration.token) };
    }
    hub.deliver(found);
    S_OK
}
extern "system" fn register_other(
    _: This,
    _device: *const c_void,
    _context: *mut c_void,
    _callback: *const c_void,
    out: *mut u64,
) -> HRESULT {
    token(out)
}

fn forget(this: This, token: u64) {
    let mut state = hub(this).state();
    state.callbacks.retain(|r| r.token != token);
    state.pending.retain(|e| e.registration.token != token);
}
extern "system" fn stop_callback(this: This, token: u64) {
    forget(this, token);
}
extern "system" fn unregister_callback(this: This, token: u64, timeout: u64) -> bool {
    forget(this, token);
    let hub = hub(this);
    let me = std::thread::current().id();
    let deadline = Instant::now().checked_add(Duration::from_micros(timeout));
    let mut state = hub.state();
    loop {
        let running = state.running.iter().filter(|r| r.0 == token);
        if running.clone().any(|r| r.1 == me) {
            return false;
        }
        if running.count() == 0 {
            return true;
        }
        state = match deadline {
            None => hub.returned.wait(state).unwrap_or_else(PoisonError::into_inner),
            Some(deadline) => {
                let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                    return false;
                };
                let waited = hub.returned.wait_timeout(state, left);
                waited.unwrap_or_else(PoisonError::into_inner).0
            }
        };
    }
}

extern "system" fn create_dispatcher(_: This, out: Out) -> HRESULT {
    tracing::warn!("input: dispatcher not implemented");
    fail(out, E_NOTIMPL)
}
extern "system" fn create_aggregate(_: This, _kind: u32, out: Out) -> HRESULT {
    tracing::warn!("input: aggregate device not implemented");
    fail(out, E_NOTIMPL)
}
extern "system" fn find_by_id(this: This, id: *const [u8; 32], out: Out) -> HRESULT {
    if id.is_null() || out.is_null() {
        return fail(out, E_INVALIDARG);
    }
    let id = unsafe { &*id };
    match hub(this).devices.iter().find(|d| d.info.id == *id) {
        Some(device) => {
            unsafe { out.write((device as *const Device).cast()) };
            S_OK
        }
        None => fail(out, DEVICE_NOT_FOUND),
    }
}
extern "system" fn find_device(_: This, _value: *const c_void, out: Out) -> HRESULT {
    fail(out, DEVICE_NOT_FOUND)
}
extern "system" fn enable_oem_device(
    _: This,
    _vendor: u16,
    _product: u16,
    _interface: u8,
    _collection: u8,
) -> HRESULT {
    S_OK
}
extern "system" fn set_focus_policy(_: This, _policy: u32) {}

static INPUT: Table<22> = Table([
    no_interface as *const (),
    add_ref as *const (),
    add_ref as *const (),
    timestamp as *const (),
    current_reading as *const (),
    next_reading as *const (),
    previous_reading as *const (),
    temporal_reading as *const (),
    register_reading as *const (),
    register_device as *const (),
    register_other as *const (),
    register_other as *const (),
    stop_callback as *const (),
    unregister_callback as *const (),
    create_dispatcher as *const (),
    create_aggregate as *const (),
    find_by_id as *const (),
    find_device as *const (),
    find_device as *const (),
    find_device as *const (),
    enable_oem_device as *const (),
    set_focus_policy as *const (),
]);

extern "system" fn device_info(this: *const Device) -> *const DeviceInfo {
    unsafe { &(*this).info }
}
extern "system" fn device_status(this: *const Device) -> u32 {
    let device = unsafe { &*this };
    if device.hub().state().slots[device.index].connected {
        STATUS_CONNECTED
    } else {
        0
    }
}
extern "system" fn set_rumble(this: *const Device, params: *const [f32; 4]) {
    let device = unsafe { &*this };
    let slot = match device.index {
        index if index < PADS => index,
        FALLBACK => match ADOPTED.load(Ordering::Relaxed) {
            slot if slot < PADS => slot,
            _ => return,
        },
        _ => return,
    };
    let [low, high, left, right] = if params.is_null() {
        [0.0; 4]
    } else {
        unsafe { *params }
    };
    let speed = |level: f32| (level.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
    TRIGGER_LEVELS[slot].store(u32::from(speed(left)) << 16 | u32::from(speed(right)), Ordering::Relaxed);
    let asked = Instant::now();
    let wanted = RUMBLE_SET | u64::from(speed(low)) << 16 | u64::from(speed(high));
    device.hub().rumble[slot].store(wanted, Ordering::Relaxed);
    stats::rumble(asked.elapsed());
}

const RUMBLE_SET: u64 = 1 << 32;
extern "system" fn unsupported<const SLOT: usize>(_: *const c_void) -> HRESULT {
    tracing::warn!(
        slot = format_args!("{SLOT:#x}"),
        "input device: method not implemented"
    );
    E_NOTIMPL
}

static DEVICE: Table<21> = Table([
    no_interface as *const (),
    add_ref as *const (),
    add_ref as *const (),
    device_info as *const (),
    device_status as *const (),
    unsupported::<0x28> as *const (),
    unsupported::<0x30> as *const (),
    unsupported::<0x38> as *const (),
    unsupported::<0x40> as *const (),
    unsupported::<0x48> as *const (),
    set_rumble as *const (),
    unsupported::<0x58> as *const (),
    unsupported::<0x60> as *const (),
    unsupported::<0x68> as *const (),
    unsupported::<0x70> as *const (),
    unsupported::<0x78> as *const (),
    unsupported::<0x80> as *const (),
    unsupported::<0x88> as *const (),
    unsupported::<0x90> as *const (),
    unsupported::<0x98> as *const (),
    unsupported::<0xa0> as *const (),
]);

fn reading<'a>(this: *const Reading) -> &'a Reading {
    unsafe { &*this }
}
extern "system" fn reading_add_ref(this: *const Reading) -> u32 {
    reading(this).refs.fetch_add(1, Ordering::Relaxed) + 1
}
extern "system" fn reading_release(this: *const Reading) -> u32 {
    let left = reading(this).refs.fetch_sub(1, Ordering::AcqRel) - 1;
    if left == 0 {
        drop(unsafe { Box::from_raw(this.cast_mut()) });
    }
    left
}
extern "system" fn input_kind(this: *const Reading) -> u32 {
    reading(this).kind()
}
extern "system" fn sequence_number(this: *const Reading, kind: u32) -> u64 {
    let reading = reading(this);
    if reading.kind() & kind != 0 {
        reading.sequence
    } else {
        0
    }
}
extern "system" fn reading_timestamp(this: *const Reading) -> u64 {
    reading(this).timestamp
}
extern "system" fn reading_device(this: *const Reading, out: *mut *const Device) {
    if !out.is_null() {
        unsafe { out.write(reading(this).device) };
    }
}
extern "system" fn key_count(this: *const Reading) -> u32 {
    match &reading(this).value {
        Value::Keys(keys) => keys.len() as u32,
        Value::Pad(_) => 0,
    }
}
extern "system" fn key_state(this: *const Reading, count: u32, out: *mut KeyState) -> u32 {
    let Value::Keys(keys) = &reading(this).value else {
        return 0;
    };
    if out.is_null() {
        return 0;
    }
    let n = keys.len().min(count as usize);
    unsafe { std::ptr::copy_nonoverlapping(keys.as_ptr(), out, n) };
    n as u32
}
extern "system" fn gamepad_state(this: *const Reading, out: *mut PadState) -> bool {
    match &reading(this).value {
        Value::Pad(state) if !out.is_null() => {
            unsafe { out.write(*state) };
            true
        }
        _ => false,
    }
}
extern "system" fn nothing(_: *const c_void) -> usize {
    0
}

static READING: Table<25> = Table([
    no_interface as *const (),
    reading_add_ref as *const (),
    reading_release as *const (),
    input_kind as *const (),
    sequence_number as *const (),
    reading_timestamp as *const (),
    reading_device as *const (),
    nothing as *const (),
    nothing as *const (),
    nothing as *const (),
    nothing as *const (),
    nothing as *const (),
    nothing as *const (),
    nothing as *const (),
    key_count as *const (),
    key_state as *const (),
    nothing as *const (),
    nothing as *const (),
    nothing as *const (),
    nothing as *const (),
    nothing as *const (),
    nothing as *const (),
    gamepad_state as *const (),
    nothing as *const (),
    nothing as *const (),
]);

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "gameinput",
        dlls: &["gameinput.dll"],
        exports: vec![HleExport {
            name: "#1",
            address: GameInputCreate as *const () as usize,
        }],
    }
}

mod host {
    use std::time::Instant;

    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW,
    };
    use windows_sys::Win32::UI::Input::XboxController::{
        XINPUT_GAMEPAD, XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_BACK,
        XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT,
        XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_LEFT_SHOULDER, XINPUT_GAMEPAD_LEFT_THUMB,
        XINPUT_GAMEPAD_RIGHT_SHOULDER, XINPUT_GAMEPAD_RIGHT_THUMB, XINPUT_GAMEPAD_START,
        XINPUT_CAPABILITIES, XINPUT_CAPS_WIRELESS, XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y, XINPUT_STATE,
        XINPUT_VIBRATION, XInputGetState, XInputSetState,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    use super::*;

    static CONNECTED: [std::sync::atomic::AtomicBool; PADS] = [const { std::sync::atomic::AtomicBool::new(false) }; PADS];
    static IDS: Mutex<[Option<(u16, u16, u8)>; PADS]> = Mutex::new([None; PADS]);

    #[repr(C)]
    #[derive(Default)]
    struct CapabilitiesEx {
        capabilities: XINPUT_CAPABILITIES,
        vendor: u16,
        product: u16,
        _version: u16,
        _unknown1: u16,
        _unknown2: u32,
    }

    type Export = unsafe extern "system" fn() -> isize;

    fn unnamed_export(ordinal: usize) -> Option<Export> {
        let name: Vec<u16> = "xinput1_4.dll".encode_utf16().chain([0]).collect();
        let module = unsafe { LoadLibraryW(name.as_ptr()) };
        if module.is_null() {
            return None;
        }
        unsafe { GetProcAddress(module, std::ptr::without_provenance(ordinal)) }
    }

    type GetCapabilitiesEx = unsafe extern "system" fn(u32, u32, u32, *mut CapabilitiesEx) -> u32;
    static GET_CAPABILITIES_EX: LazyLock<Option<GetCapabilitiesEx>> = LazyLock::new(|| {
        unnamed_export(108)
            .map(|found| unsafe { std::mem::transmute::<Export, GetCapabilitiesEx>(found) })
    });

    type GetStateEx = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;
    static GET_STATE_EX: LazyLock<Option<GetStateEx>> = LazyLock::new(|| {
        unnamed_export(100).map(|found| unsafe { std::mem::transmute::<Export, GetStateEx>(found) })
    });

    pub(super) fn guide_readable() -> bool {
        GET_STATE_EX.is_some()
    }

    fn capabilities(slot: usize) -> Option<(u16, u16, u8)> {
        let get = (*GET_CAPABILITIES_EX)?;
        let mut caps = CapabilitiesEx::default();
        if unsafe { get(1, slot as u32, 0, &mut caps) } != 0 {
            return None;
        }
        if caps.product == 0 && caps.capabilities.Flags & XINPUT_CAPS_WIRELESS != 0 {
            return Some((0x045E, 0x028E, caps.capabilities.SubType));
        }
        Some((caps.vendor, caps.product, caps.capabilities.SubType))
    }

    pub(super) fn ids(slot: usize) -> Option<(u16, u16, u8)> {
        lock(&IDS)[slot]
    }
    const TRIGGER_DOWN: u8 = 128;

    fn empty_slots() {
        for (slot, connected) in CONNECTED.iter().enumerate() {
            if connected.load(Ordering::Relaxed) {
                continue;
            }
            let mut state = XINPUT_STATE::default();
            let asked = Instant::now();
            let found = unsafe { XInputGetState(slot as u32, &mut state) } == 0;
            stats::get_state(asked.elapsed(), false);
            if found {
                let ids = capabilities(slot);
                lock(&IDS)[slot] = ids;
            }
            connected.store(found, Ordering::Relaxed);
        }
    }

    const BUTTONS: [(u16, u32); 14] = [
        (XINPUT_GAMEPAD_START, MENU),
        (XINPUT_GAMEPAD_BACK, VIEW),
        (XINPUT_GAMEPAD_A, A),
        (XINPUT_GAMEPAD_B, B),
        (XINPUT_GAMEPAD_X, X),
        (XINPUT_GAMEPAD_Y, Y),
        (XINPUT_GAMEPAD_DPAD_UP, UP),
        (XINPUT_GAMEPAD_DPAD_DOWN, DOWN),
        (XINPUT_GAMEPAD_DPAD_LEFT, LEFT),
        (XINPUT_GAMEPAD_DPAD_RIGHT, RIGHT),
        (XINPUT_GAMEPAD_LEFT_SHOULDER, LEFT_SHOULDER),
        (XINPUT_GAMEPAD_RIGHT_SHOULDER, RIGHT_SHOULDER),
        (XINPUT_GAMEPAD_LEFT_THUMB, LEFT_STICK),
        (XINPUT_GAMEPAD_RIGHT_THUMB, RIGHT_STICK),
    ];

    pub(super) fn convert(pad: &XINPUT_GAMEPAD) -> PadState {
        let stick = |v: i16| (f32::from(v) / 32767.0).max(-1.0);
        PadState {
            buttons: BUTTONS
                .iter()
                .filter(|(host, _)| pad.wButtons & host != 0)
                .fold(0, |all, (_, bit)| all | bit),
            left_trigger: f32::from(pad.bLeftTrigger) / 255.0,
            right_trigger: f32::from(pad.bRightTrigger) / 255.0,
            left_x: stick(pad.sThumbLX),
            left_y: stick(pad.sThumbLY),
            right_x: stick(pad.sThumbRX),
            right_y: stick(pad.sThumbRY),
        }
    }

    pub(super) fn xinput_buttons(buttons: u32) -> u16 {
        BUTTONS.iter().filter(|(_, bit)| buttons & bit != 0).fold(0, |all, (host, _)| all | host)
    }

    #[derive(Default)]
    pub(super) struct Host {
        packets: Packets,
    }

    impl Source for Host {
        fn pad(&mut self, slot: usize) -> Option<PadState> {
            static EMPTY: std::sync::Once = std::sync::Once::new();
            EMPTY.call_once(|| {
                empty_slots();
                std::thread::spawn(|| {
                    kelvaroq_tracy::thread_name("gameinput: empty slots");
                    let mut probed = Some(Instant::now());
                    loop {
                        std::thread::sleep(hotplug::PROBE_EVERY);
                        let now = Instant::now();
                        if hotplug::probe_due(probed, now) {
                            probed = Some(now);
                            empty_slots();
                        }
                    }
                });
            });
            if !CONNECTED[slot].load(Ordering::Relaxed) {
                return None;
            }
            let mut state = XINPUT_STATE::default();
            let with_guide =
                if XINPUT_GUIDE.load(Ordering::Relaxed) { *GET_STATE_EX } else { None };
            let asked = Instant::now();
            let failed = match with_guide {
                Some(get) => unsafe { get(slot as u32, &mut state) },
                None => unsafe { XInputGetState(slot as u32, &mut state) },
            } != 0;
            stats::get_state(asked.elapsed(), !failed);
            if failed {
                CONNECTED[slot].store(false, Ordering::Relaxed);
                lock(&IDS)[slot] = None;
                self.packets.gone(slot);
                return None;
            }
            let down = u32::from(state.Gamepad.wButtons)
                | (u32::from(state.Gamepad.bLeftTrigger >= TRIGGER_DOWN) << 16)
                | (u32::from(state.Gamepad.bRightTrigger >= TRIGGER_DOWN) << 17);
            let mut pad = convert(&state.Gamepad);
            pad.buttons |= xinput_guide(state.Gamepad.wButtons, with_guide.is_some());
            self.packets.read(slot, state.dwPacketNumber, down, &pad);
            Some(pad)
        }

        fn keys(&mut self) -> Vec<KeyState> {
            keys()
        }

        fn rumbler(&self) -> Rumbler {
            Box::new(|slot, low, high| {
                let speeds = XINPUT_VIBRATION {
                    wLeftMotorSpeed: low,
                    wRightMotorSpeed: high,
                };
                let asked = Instant::now();
                unsafe { XInputSetState(slot as u32, &speeds) };
                stats::set_state(asked.elapsed());
            })
        }
    }

    pub(super) fn keys() -> Vec<KeyState> {
        let mut down = Vec::new();
        if focused() {
            let held: Vec<u8> = (0x01..=0xFE_u8)
                .filter(|vk| *vk >= 0x08 || crate::settings::bindings::MOUSE_BUTTONS.contains(vk))
                .filter(|vk| !(0x10..=0x12).contains(vk) && !down.contains(vk))
                .filter(|&vk| unsafe { GetAsyncKeyState(i32::from(vk)) } < 0)
                .collect();
            down.extend(held);
        }
        let down = super::mouse::with_mouse(down);
        down.into_iter()
            .map(|vk| KeyState {
                scan_code: unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC_EX) },
                virtual_key: vk,
                ..Default::default()
            })
            .collect()
    }

    fn focused() -> bool {
        let mut process = 0;
        unsafe {
            GetWindowThreadProcessId(GetForegroundWindow(), &mut process);
            process == GetCurrentProcessId()
        }
    }

}
