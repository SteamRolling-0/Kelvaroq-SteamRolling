// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
#[cfg(feature = "diagnostics")]
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::{AtomicBool, Ordering};

use kelvaroq_game::hooks::{CpuReadTextures, GuestFunction};
use kelvaroq_hle::memory::copy_back::buffers::{self, Case};

struct At {
    c: CpuReadTextures,
    base: usize,
}

static AT: OnceLock<At> = OnceLock::new();

fn at() -> &'static At {
    AT.get().expect("set before the replacements are placed")
}

unsafe fn get<T: Copy>(at: usize) -> T {
    unsafe { (at as *const T).read_unaligned() }
}

unsafe fn put<T>(at: usize, value: T) {
    unsafe { (at as *mut T).write_unaligned(value) }
}

fn stop(what: &str, why: &str) -> ! {
    tracing::error!("copies back: {what}: {why}; stopping");
    kelvaroq_loader::report::stop(
        kelvaroq_loader::report::Cause::Crash,
        0,
        "The engine could not give the game data it reads back from the graphics card.",
        &format!("copies back: {what}: {why}"),
    )
}

impl At {
    fn f(&self, rva: usize) -> usize {
        self.base + rva
    }
    fn g(&self, rva: usize) -> usize {
        self.base + rva
    }
    unsafe fn run_guest(&self, rva: usize) -> u64 {
        let f: extern "system" fn() -> u64 = unsafe { std::mem::transmute(self.f(rva)) };
        f()
    }
    unsafe fn run_guest_with(&self, rva: usize, a: u64) -> u64 {
        let f: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(self.f(rva)) };
        f(a)
    }
    fn query_format_bits(&self, format: u8) -> u32 {
        unsafe { self.run_guest_with(self.c.calls.bits_per_element, u64::from(format)) as u32 }
    }
    fn fetch_thread_id(&self) -> u64 {
        let g = &self.c.globals;
        unsafe {
            let block = crate::hooks::title_tls_block();
            if get::<u8>(block + g.tls_thread_id_set) != 1 {
                put::<u8>(block + g.tls_thread_id_set, 1);
                let id = self.run_guest(self.c.calls.thread_id);
                put::<u64>(block + g.tls_thread_id, id);
            }
            get::<u64>(block + g.tls_thread_id)
        }
    }
}

fn resolve_readback(resource: usize, case: Case) -> u64 {
    match buffers::texture_buffer(resource, case) {
        Ok(address) => address as u64,
        Err(why) => stop(&format!("no readback buffer for a texture the CPU reads by address ({case:?})"), why),
    }
}

extern "system" fn fill_region_view(view: u64, rtgt: u64, _c: u64) -> u64 {
    let t = at();
    let (view, rtgt) = (view as usize, rtgt as usize);
    let id = t.fetch_thread_id();
    if rtgt == 0 || id == u64::MAX {
        return id;
    }
    unsafe {
        let texture = get::<usize>(rtgt + 8);
        put::<u64>(view, rtgt as u64);
        put::<u32>(view + 0x10, t.query_format_bits(get::<u8>(texture + 0x3F)) >> 3);
        let level = (get::<u8>(rtgt + 0x12) >> 1) & 0xF;
        put::<u32>(view + 0x14, (u32::from(get::<u16>(texture + 0x38)) >> level).max(1));
        put::<u32>(view + 0x18, (u32::from(get::<u16>(texture + 0x3A)) >> level).max(1));
        let address = resolve_readback(get::<usize>(texture + 0x20), Case::RegionMap);
        put::<u64>(view + 8, address);
        address
    }
}

extern "system" fn fill_query_views(query: u64, slots: u64, a: f32, b: f32, c: f32) -> u64 {
    let t = at();
    let (calls, g) = (&t.c.calls, &t.c.globals);
    let (query, slots) = (query as usize, slots as usize);
    unsafe {
        t.run_guest(calls.fill_watersystemheightmap);
        let first = get::<u64>(t.g(g.views[0])) != 0;
        t.run_guest(calls.fill_heightmap_bc7);
        let both = get::<u64>(t.g(g.views[1])) != 0 && first;
        t.run_guest(calls.fill_rgba8_256x128);
        put::<u32>(query + 0xC, 3);
        let mut ok = get::<u64>(t.g(g.views[2])) != 0 && both;
        let mut k = 0usize;
        loop {
            if !ok || get::<u32>(slots + 8 + 16 * k) == 0 {
                return 0;
            }
            let previous = get::<usize>(slots + 0x68 + 8 * k);
            let current = get::<usize>(slots + 0x50 + 8 * k);
            if current == 0 || previous == 0 {
                return 0;
            }
            let at = query + 32 * k;
            let texture = get::<usize>(get::<usize>(current + 0x10) + 8);
            if texture != 0 {
                put::<u64>(at + 0x28, get::<u64>(t.g(g.region_map_layout)));
                put::<u64>(at + 0x20, u64::from(get::<u16>(texture + 0x3A)) << 32 | u64::from(get::<u16>(texture + 0x38)));
                let mut address = get::<u64>(current + 0x18);
                if address == 0 {
                    address = resolve_readback(get::<usize>(texture + 0x20), Case::RegionMap);
                }
                put::<u64>(at + 0x18, address);
            }
            let texture = get::<usize>(get::<usize>(previous + 0x10) + 8);
            let address = if texture == 0 {
                get::<u64>(at + 0x78)
            } else {
                put::<u64>(at + 0x88, get::<u64>(t.g(g.region_map_layout)));
                put::<u64>(at + 0x80, u64::from(get::<u16>(texture + 0x3A)) << 32 | u64::from(get::<u16>(texture + 0x38)));
                let mut address = get::<u64>(previous + 0x18);
                if address == 0 {
                    address = resolve_readback(get::<usize>(texture + 0x20), Case::RegionMap);
                }
                put::<u64>(at + 0x78, address);
                address
            };
            ok = address != 0 && get::<u64>(at + 0x18) != 0;
            k += 1;
            if k >= get::<u32>(query + 0xC) as usize {
                break;
            }
        }
        if ok {
            put::<f32>(query + 4, a);
            put::<f32>(query + 8, b);
            put::<f32>(query, c);
            put::<u64>(query + 0xD0, t.g(g.query_sampler) as u64);
            put::<f32>(query + 0xD8, get::<f32>(t.g(g.query_scale)));
        }
        u64::from(ok)
    }
}

extern "system" fn attach_target_readback(object: u64, format: u64, width: u64, height: u64, cpu: u64) -> u64 {
    let t = at();
    unsafe {
        let f: extern "system" fn(u64, u64, u64, u64, u64, u64, u64) -> u64 =
            std::mem::transmute(t.f(t.c.calls.uav_target_create));
        f(object, format, width, height, 0, cpu & 0xFF, 0);
    }
    let object = object as usize;
    unsafe {
        if get::<u64>(object + 0x10) != 0 {
            return 0;
        }
        if t.fetch_thread_id() == u64::MAX {
            return 0;
        }
        let texture = get::<usize>(get::<usize>(object) + 8);
        put::<u64>(object + 0x10, resolve_readback(get::<usize>(texture + 0x20), Case::WaterTarget));
    }
    0
}

extern "system" fn skip_set_a_clear() -> u64 {
    0
}

extern "system" fn build_query_item(item: u64, layout: u64) -> u64 {
    let t = at();
    let at = item as usize;
    unsafe {
        put::<u32>(at + 0x38, 0);
        put::<u32>(at + 0x30, 2);
        let buffer: extern "system" fn(u64, u64) -> u64 = std::mem::transmute(t.f(t.c.calls.query_item_buffer));
        buffer(item, layout);
        buffer(item + 0x18, layout);
        let create: extern "system" fn(u64, u64, u64, u64, u64) -> u64 =
            std::mem::transmute(t.f(t.c.calls.uav_target_create_square));
        create(item + 0x278, 0x32, 0x40, 0, 0);
        let texture = get::<usize>(get::<usize>(at + 0x278) + 8);
        put::<u64>(at + 0x288, texture as u64);
        resolve_readback(get::<usize>(texture + 0x20), Case::QueryTarget);
        texture as u64
    }
}

extern "system" fn serve_query_readback(_memory: u64, resource: u64) -> u64 {
    let address = resolve_readback(resource as usize, Case::QueryTarget);
    #[cfg(feature = "diagnostics")]
    kelvaroq_hle::memory::copy_back::check::read_buffer(address as usize);
    address
}

extern "system" fn record_item_copy(context: u64, item: u64) -> u64 {
    let t = at();
    let g = &t.c.globals;
    let (context, item) = (context as usize, item as usize);
    unsafe {
        let destination = get::<u64>(item + 0x50);
        if destination == 0 {
            return 0;
        }
        let mut list = get::<usize>(context + g.context_list);
        if list == 0 {
            t.run_guest_with(t.c.calls.cmdlist_begin, (context + g.context_begin) as u64);
            list = get::<usize>(context + g.context_list);
        }
        if buffers::item_copy(list, destination as usize) {
            return 0;
        }
        let size = u64::from(get::<u32>(item + 0x24));
        let source = t.run_guest_with(t.c.calls.gpu_address, get::<u64>(item + 0x30));
        let destination = get::<u64>(item + 0x50);
        let method: extern "system" fn(usize, u64, u64, u64, u32) -> u64 =
            std::mem::transmute(get::<usize>(get::<usize>(list) + 0x1F0));
        method(list, destination, source, size, 0);
    }
    0
}

extern "system" fn release_item_dest(item: u64) -> u64 {
    let t = at();
    let item = item as usize;
    unsafe {
        let destination = get::<u64>(item + 0x50);
        if destination != 0 {
            if !buffers::item_free(destination as usize) {
                t.run_guest_with(t.c.calls.free, destination);
            }
            put::<u64>(item + 0x50, 0);
        }
    }
    0
}

static FIRST_ITEM_LOGGED: AtomicBool = AtomicBool::new(false);

pub(crate) use buffers::item_source;

/// # Safety
/// `item` is a guest readback item still under construction, and `layout` the getter created
/// for it just before.
pub(crate) unsafe fn item_block(item: usize, source: buffers::ItemSource, layout: usize) -> u64 {
    if layout == 0 {
        stop("no block for a readback item of a texture the card writes", "the title made no layout for its description");
    }
    unsafe {
        let methods = get::<usize>(layout);
        let size: extern "system" fn(usize) -> u64 = std::mem::transmute(get::<usize>(methods + 56));
        let offset: extern "system" fn(usize, u32, u32, u32, u32) -> u64 = std::mem::transmute(get::<usize>(methods + 16));
        let pitch = get::<u32>(item + 0x58);
        let layout_size = size(layout) & 0xFFFF_FFFF;
        let row = offset(layout, 0, 1, 0, 0);
        if row != u64::from(pitch) {
            static PITCH_MISMATCH_LOGGED: AtomicBool = AtomicBool::new(false);
            if !PITCH_MISMATCH_LOGGED.swap(true, Ordering::Relaxed) {
                tracing::warn!(
                    "copies back: a readback item's plain layout has rows {row} bytes apart, its pitch is {pitch}; \
                     its reader finds texels where the block does not hold them"
                );
            }
        }
        let level = get::<u32>(item + 0x40);
        let slice = get::<u32>(item + 0x44);
        let rows = u64::from(get::<u32>(item + 0x24));
        let want = layout_size.max(rows) as u32;
        let block = match buffers::item_block(source, level, slice, pitch, want) {
            Ok(block) => block as u64,
            Err(why) => stop("no block for a readback item of a texture the card writes", why),
        };
        put::<u64>(item + 0x50, block);
        put::<u64>(item + 0x18, block);
        put::<u32>(item + 0x24, layout_size as u32);
        if !FIRST_ITEM_LOGGED.swap(true, Ordering::Relaxed) {
            tracing::debug!(
                "copies back: the first readback item of a texture the card writes: {}x{} format {:#x} level {level}, \
                 pitch {pitch}, {layout_size} bytes, in a block of the layer's",
                get::<u16>(item + 8),
                get::<u16>(item + 0xA),
                get::<u8>(item + 0xF),
            );
        }
        layout_size
    }
}

#[cfg(feature = "diagnostics")]
static REGION_READER_ENTRY: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "diagnostics")]
static SET_B_READER_ENTRY: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "diagnostics")]
static SET_A_READER_ENTRY: AtomicUsize = AtomicUsize::new(0);

#[cfg(feature = "diagnostics")]
extern "system" fn check_region_read(query: u64, out: u64, xy: u64, d: u64) -> u64 {
    kelvaroq_hle::memory::copy_back::check::read_views(query as usize);
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(REGION_READER_ENTRY.load(Ordering::Acquire)) };
    original(query, out, xy, d)
}

#[cfg(feature = "diagnostics")]
extern "system" fn check_set_b_read(kind: u64, cells: u64, count: u64, out: u64) -> u64 {
    let t = at();
    let b = &t.c.set_b;
    unsafe {
        let slot = (get::<u32>(t.g(b.slot)) as usize + 1) % 3;
        let (first, stride, records) = b.kinds[(kind as u32).min(2) as usize];
        for r in 0..records {
            let record = t.g(first) + slot * stride + r * b.record;
            let cpus = b.pointers.map(|p| get::<usize>(record + p));
            kelvaroq_hle::memory::copy_back::check::read_water(
                kelvaroq_hle::memory::copy_back::check::WaterSet::B,
                &cpus,
                Some(get::<u32>(record + b.written) == 1),
            );
        }
    }
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(SET_B_READER_ENTRY.load(Ordering::Acquire)) };
    original(kind, cells, count, out)
}

#[cfg(feature = "diagnostics")]
extern "system" fn check_set_a_read(entry: u64, xy: u64, a: u64, b: u64) -> u64 {
    let pointers = at().c.set_a_pointers;
    if entry != 0 {
        let mut cpus = [0usize; 8];
        for (cpu, &p) in cpus.iter_mut().zip(pointers.iter()) {
            *cpu = unsafe { get::<usize>(entry as usize + p) };
        }
        kelvaroq_hle::memory::copy_back::check::read_water(
            kelvaroq_hle::memory::copy_back::check::WaterSet::A,
            &cpus[..pointers.len().min(8)],
            None,
        );
    }
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(SET_A_READER_ENTRY.load(Ordering::Acquire)) };
    original(entry, xy, a, b)
}

pub fn install(blake3_hex: &str, base: usize) -> Result<(), String> {
    let Some(c) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.copy_back) else {
        return Err("no table of the copies back's functions for this build (copies back): the textures the card \
                    writes and the CPU reads by address are served only through their readback buffers"
            .into());
    };
    let replacements: [(&str, &GuestFunction, usize); 7] = [
        ("tex_water_query_item_create", &c.query_item_create, build_query_item as *const () as usize),
        ("tex_rtgt_cpu_view_init_q", &c.view_init, fill_region_view as *const () as usize),
        ("tex_water_query_cpu_views_setup_q", &c.views_setup, fill_query_views as *const () as usize),
        ("tex_water_uav_target_create_cpu_view_q", &c.target_create, attach_target_readback as *const () as usize),
        ("tex_water_targets_a_clear_cpu_q", &c.targets_a_clear, skip_set_a_clear as *const () as usize),
        ("gctx_copy_from_texture_memory_q", &c.copy_from_texture, record_item_copy as *const () as usize),
        ("tex_readback_item_free_copy_dest_q", &c.free_copy_dest, release_item_dest as *const () as usize),
    ];
    let differs = replacements
        .iter()
        .find(|(_, f, _)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry);
    if let Some((name, f, _)) = differs {
        return Err(format!(
            "{name} at title+{:#x} is not the code the table names (copies back): the textures the card writes and \
             the CPU reads by address are served only through their readback buffers",
            f.rva
        ));
    }
    let site = c.query_read;
    if unsafe { std::slice::from_raw_parts((base + site.rva) as *const u8, 5) } != site.bytes {
        return Err(format!(
            "the water query step's call of tex_cpu_address_of_q at title+{:#x} is not the code the table names \
             (copies back)",
            site.rva
        ));
    }
    let _ = AT.set(At { c, base });
    match unsafe { kelvaroq_loader::call_site(base + site.rva, &site.bytes, serve_query_readback as *const () as usize) } {
        Ok(()) => tracing::debug!(
            "hook: the water query step's call of tex_cpu_address_of_q at title+{:#x} calls the layer (copies back)",
            site.rva
        ),
        Err(e) => panic!("the water query step's call at title+{:#x} not changed after it was compared: {e}", site.rva),
    }
    for (name, f, hook) in replacements {
        match unsafe { kelvaroq_loader::replace(base + f.rva, f.entry, hook) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} replaced (copies back)", f.rva),
            Err(e) => panic!(
                "{name} at title+{:#x} not replaced after its entry was compared: {e}; the copies back would be half \
                 replaced",
                f.rva
            ),
        }
    }
    #[cfg(feature = "diagnostics")]
    {
        let detours = [
            ("tex_water_region_map_sample_q", &c.region_sample, check_region_read as *const () as usize, &REGION_READER_ENTRY),
            ("tex_water_set_b_sample_cpu", &c.set_b_sample, check_set_b_read as *const () as usize, &SET_B_READER_ENTRY),
            ("tex_water_query_sample_set_a_q", &c.set_a_sample, check_set_a_read as *const () as usize, &SET_A_READER_ENTRY),
        ];
        for (name, f, hook, original) in detours {
            match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
                Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (copies back checked)", f.rva),
                Err(e) => tracing::debug!("hook: {name} at title+{:#x} not placed: {e} (copies back checked)", f.rva),
            }
        }
    }
    Ok(())
}
