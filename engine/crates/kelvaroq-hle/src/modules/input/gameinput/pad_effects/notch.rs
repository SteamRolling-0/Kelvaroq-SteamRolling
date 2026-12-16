// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};

use kelvaroq_game::hooks::{GuestFunction, ThrottleNotch};

const ID: usize = 0x9C;
const IN_VEHICLE_FLAGS: usize = 0x10;
const IN_VEHICLE: u8 = 0x20;
const VEHICLE: usize = 0x898;
const CLASS: usize = 0xFA;
const CLASS_LEFT_ALONE: u8 = 8;
const FLAG: usize = 0x14D;
const GEARS: [usize; 2] = [0x5D0, 0x5D8];
const REGISTRY: usize = 0x2C0;
const BUSY: usize = 0x2E8;
const GIVE_PROFILE: usize = 0x50;

const NONE_HELD: f32 = -1.0;

struct Placed {
    base: usize,
    notch: ThrottleNotch,
}

static PLACED: OnceLock<Placed> = OnceLock::new();

static HELD: AtomicU32 = AtomicU32::new(0xBF80_0000);
static AT_HAND: AtomicBool = AtomicBool::new(false);
static THROTTLE: AtomicU32 = AtomicU32::new(0);
static LAST: AtomicU32 = AtomicU32::new(u32::MAX);
static GIVEN: AtomicBool = AtomicBool::new(false);

fn off() -> bool {
    std::env::var("KELVAROQ_R2_NOTCH").is_ok_and(|v| v.trim() == "0" || v.trim().eq_ignore_ascii_case("off"))
}

pub(super) fn install(base: usize, notch: &ThrottleNotch) {
    if off() {
        tracing::info!("pad effects: R2 at the wheel off (KELVAROQ_R2_NOTCH=0): the throttle's source stays off, as this build leaves it");
        return;
    }
    match unsafe { place(base, notch) } {
        Ok(()) => tracing::info!(
            call = format_args!("title+{:#x}", notch.call.rva),
            producer = format_args!("title+{:#x}", notch.producer.rva),
            "pad effects: R2 at the wheel: after the title's vehicle trigger producer, the throttle's source is given its \
             profile as the PlayStation build gives it, while a DualSense plays the title's effects"
        ),
        Err(why) => tracing::warn!("pad effects: R2 at the wheel not placed ({why}): R2 has no effect at the wheel"),
    }
}

unsafe fn place(base: usize, notch: &ThrottleNotch) -> Result<(), String> {
    let functions = [
        ("producer", &notch.producer),
        ("ped's vehicle lookup", &notch.ped_vehicle),
        ("vehicle's component 12 lookup", &notch.vehicle_flags),
        ("vehicle's component 17 lookup", &notch.vehicle_gears),
        ("control mode", &notch.control_mode),
        ("profile chooser", &notch.chooser),
        ("gate", &notch.gate),
        ("source lookup", &notch.find),
        ("source getter", &notch.get),
    ];
    for (name, function) in functions {
        if unsafe { std::slice::from_raw_parts((base + function.rva) as *const u8, function.entry.len()) } != function.entry {
            return Err(format!("the {name} at title+{:#x} is not the code expected", function.rva));
        }
    }
    let load = unsafe { std::slice::from_raw_parts((base + notch.name_load) as *const u8, 6) };
    if load[..2] != [0x41, 0xB8] || load[2..] != notch.source.to_le_bytes() {
        return Err(format!("the producer does not ask for the throttle's source at title+{:#x}", notch.name_load));
    }
    if !kelvaroq_loader::callhook::is_call_to(&notch.call.bytes, notch.call.rva, notch.producer.rva) {
        return Err(format!("the call at title+{:#x} is not the producer's", notch.call.rva));
    }
    if PLACED.set(Placed { base, notch: *notch }).is_err() {
        return Err("placed twice".into());
    }
    unsafe { kelvaroq_loader::call_site(base + notch.call.rva, &notch.call.bytes, producer_then_throttle as *const () as usize) }
        .map_err(|e| e.to_string())
}

pub(super) fn at_hand(throttle: Option<f32>) {
    AT_HAND.store(throttle.is_some(), Ordering::Relaxed);
    if let Some(throttle) = throttle {
        THROTTLE.store(throttle.to_bits(), Ordering::Relaxed);
    }
}

fn active() -> bool {
    super::placed() && super::choice().triggers && AT_HAND.load(Ordering::Relaxed)
}

fn takes_profile(class: u8, open: bool, geared: bool, throttle: f32, held: &mut f32) -> bool {
    if !open {
        return false;
    }
    if (9..=11).contains(&class) {
        return true;
    }
    if geared {
        *held = throttle;
        return true;
    }
    if *held - 0.1 < throttle && throttle < *held + 0.1 {
        return true;
    }
    *held = NONE_HELD;
    false
}

type Producer = unsafe extern "system" fn(usize, usize) -> usize;

unsafe extern "system" fn producer_then_throttle(owner: usize, player: usize) -> usize {
    let Some(placed) = PLACED.get() else {
        super::super::hook_stop::unplaced("producer_then_throttle");
    };
    let result = unsafe { std::mem::transmute::<usize, Producer>(placed.base + placed.notch.producer.rva)(owner, player) };
    if active() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            unsafe { throttle(placed, owner, player) }
        }));
    }
    result
}

unsafe fn read<T: Copy>(at: usize) -> T {
    unsafe { (at as *const T).read_unaligned() }
}

fn at(placed: &Placed, function: &GuestFunction) -> usize {
    placed.base + function.rva
}

type Lookup = unsafe extern "system" fn(u32) -> usize;
type ControlMode = unsafe extern "system" fn(usize) -> u32;
type Chooser = unsafe extern "system" fn(usize, *mut u32, *mut u32, u8);
type Gate = unsafe extern "system" fn(u32, u32, u8) -> u8;
type Find = unsafe extern "system" fn(usize, *mut u32, u32);
type Get = unsafe extern "system" fn(usize, *mut [usize; 2], *const u32);
type IsType = unsafe extern "system" fn(usize, u32) -> u8;
type GiveProfile = unsafe extern "system" fn(usize, u32);

unsafe fn throttle(placed: &Placed, owner: usize, player: usize) {
    if owner == 0 || player == 0 {
        return;
    }
    let n = &placed.notch;
    unsafe {
        let player_id: u32 = read(player + ID);
        let component = std::mem::transmute::<usize, Lookup>(at(placed, &n.ped_vehicle))(player_id);
        if component == 0 || read::<u8>(component + IN_VEHICLE_FLAGS) & IN_VEHICLE == 0 {
            return;
        }
        let vehicle: usize = read(component + VEHICLE);
        if vehicle == 0 {
            return;
        }
        let class: u8 = read(vehicle + CLASS);
        if class == CLASS_LEFT_ALONE {
            return;
        }
        let vehicle_id: u32 = read(vehicle + ID);
        let mode = std::mem::transmute::<usize, ControlMode>(at(placed, &n.control_mode))(player);
        let simple = mode & !2 == 0 || mode == 3;
        let (mut key, mut other) = (0u32, 0u32);
        std::mem::transmute::<usize, Chooser>(at(placed, &n.chooser))(vehicle, &mut key, &mut other, u8::from(simple));
        let gate = std::mem::transmute::<usize, Gate>(at(placed, &n.gate))(player_id, vehicle_id, class) != 0;
        let flagged = match std::mem::transmute::<usize, Lookup>(at(placed, &n.vehicle_flags))(vehicle_id) {
            0 => true,
            flags => read::<u8>(flags + FLAG) != 0,
        };
        let geared = match std::mem::transmute::<usize, Lookup>(at(placed, &n.vehicle_gears))(vehicle_id) {
            0 => false,
            gears => GEARS.iter().all(|&word| read::<u16>(gears + word) != 0xFFFF),
        };
        let throttle = f32::from_bits(THROTTLE.load(Ordering::Relaxed));
        let mut held = f32::from_bits(HELD.load(Ordering::Relaxed));
        let take = takes_profile(class, gate && flagged, geared, throttle, &mut held);
        HELD.store(held.to_bits(), Ordering::Relaxed);
        said(class, gate, flagged, geared, take, key);
        if !take {
            return;
        }
        let registry = owner + REGISTRY;
        let mut found = 0u32;
        std::mem::transmute::<usize, Find>(at(placed, &n.find))(registry, &mut found, n.source);
        let [low, high, valid, _] = found.to_le_bytes();
        if valid == 0 || u16::from_le_bytes([low, high]) == 0 {
            return;
        }
        let handle = u32::from_le_bytes([low, high, valid, 0]);
        let mut got = [0usize; 2];
        std::mem::transmute::<usize, Get>(at(placed, &n.get))(registry, &mut got, &handle);
        let [count, source] = got;
        if source == 0 {
            return;
        }
        let count = &*(count as *const AtomicI32);
        let table: usize = read(source);
        let is_type: IsType = std::mem::transmute::<usize, IsType>(read(table));
        if is_type(source, n.source_type) == 0 {
            count.fetch_sub(1, Ordering::SeqCst);
            return;
        }
        let busy = &*((owner + BUSY) as *const AtomicI32);
        busy.fetch_add(1, Ordering::SeqCst);
        count.fetch_sub(1, Ordering::SeqCst);
        let give: GiveProfile = std::mem::transmute::<usize, GiveProfile>(read(table + GIVE_PROFILE));
        give(source, key);
        busy.fetch_sub(1, Ordering::SeqCst);
        if !GIVEN.swap(true, Ordering::Relaxed) {
            tracing::info!(
                class,
                key = format_args!("{key:#010x}"),
                "pad effects: R2 at the wheel: the throttle's source given its profile for the first time"
            );
        }
    }
}

fn said(class: u8, gate: bool, flagged: bool, geared: bool, take: bool, key: u32) {
    if !super::logged() {
        return;
    }
    let state = u32::from(class)
        | u32::from(gate) << 8
        | u32::from(flagged) << 9
        | u32::from(geared) << 10
        | u32::from(take) << 11
        | (key & 0xF_FFFF) << 12;
    if LAST.swap(state, Ordering::Relaxed) != state {
        tracing::info!(
            class,
            gate,
            flagged,
            geared,
            key = format_args!("{key:#010x}"),
            "pad effects: R2 at the wheel: the throttle's source {}",
            if take { "takes its profile" } else { "stays off" }
        );
    }
}
