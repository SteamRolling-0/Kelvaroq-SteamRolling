// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) mod copy_back;
pub(crate) mod density;
pub(crate) mod exposure;
pub(crate) mod fence_wait;
mod frame_sizes;
pub(crate) mod heap_events;
pub(crate) mod map_stage;
pub(crate) mod mips;
pub(crate) mod pieces;
pub(crate) mod pool_walk;
pub(crate) mod prompts;
pub(crate) mod reflections;
pub(crate) mod screen;
pub(crate) mod subrender;
pub(crate) mod title_release;
pub(crate) mod view_entry;
pub(crate) mod weather;
pub(crate) mod wide_ui;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub fn constant_uploads(blake3_hex: &str, base: usize) {
    let Some(hooks) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).filter(|h| !h.constant_alignments.is_empty()) else {
        tracing::warn!("hook: none for this build (constant buffer uploads): tables' constant views are copied");
        return;
    };
    let placed = hooks
        .constant_alignments
        .iter()
        .filter(|&&rva| match unsafe {
            kelvaroq_loader::patch(base + rva, &[0x41, 0xB8, 0x10, 0, 0, 0], &[0x41, 0xB8, 0, 1, 0, 0])
        } {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("hook: constant alignment at title+{rva:#x} not patched: {e}");
                false
            }
        })
        .count();
    tracing::debug!(
        "hook: {placed} of {} constant buffer uploads allocate on 256 bytes of the transient pool (bound in place)",
        hooks.constant_alignments.len()
    );
}

const WC_HEAP: u64 = 0xF000_0000;
fn alias_pages() -> u32 {
    static PAGES: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *PAGES.get_or_init(|| {
        let value = std::env::var("KELVAROQ_ALIAS_PAGES").ok();
        let pages = kelvaroq_game::alias_pool::alias_pages_of(value.as_deref());
        tracing::info!(
            pages = format_args!("{pages:#x}"),
            mib = (u64::from(pages) * kelvaroq_game::alias_pool::PAGE) >> 20,
            asked = value.as_deref().unwrap_or("unset"),
            "hook: alias pool page count (KELVAROQ_ALIAS_PAGES, 0xFFFF by default, 0x8000 to 0xFFFF)"
        );
        pages
    })
}

static WC_HEAP_ALLOC: AtomicUsize = AtomicUsize::new(0);
static WC_HEAP_FREE: AtomicUsize = AtomicUsize::new(0);

extern "system" fn wc_heap_alloc(allocator: u64, size: u64, align: u64) -> u64 {
    let original: extern "system" fn(u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(WC_HEAP_ALLOC.load(Ordering::Acquire)) };
    let at = original(allocator, size, align);
    kelvaroq_hle::memory::wc_heap::commit_on_use::allocated(allocator as usize, at as usize, size as usize);
    at
}

extern "system" fn wc_heap_free(allocator: u64, at: u64) -> u64 {
    kelvaroq_hle::memory::wc_heap::commit_on_use::freeing(allocator as usize, at as usize);
    let original: extern "system" fn(u64, u64) -> u64 =
        unsafe { std::mem::transmute(WC_HEAP_FREE.load(Ordering::Acquire)) };
    original(allocator, at)
}

pub fn capacities(blake3_hex: &str, base: usize) {
    let Some(c) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.capacities.as_ref()) else {
        tracing::warn!("hook: none for this build (capacities): the write-combined heap and the alias pool are the console's");
        return;
    };
    kelvaroq_hle::title_wc_heap(base + c.wc_heap_allocator);
    let entries = [
        ("xmem_extheap_alloc_vfn", c.wc_heap_alloc, wc_heap_alloc as *const () as usize, &WC_HEAP_ALLOC),
        ("xmem_extheap_free_vfn", c.wc_heap_free, wc_heap_free as *const () as usize, &WC_HEAP_FREE),
    ];
    let differs = entries
        .iter()
        .find(|(_, f, ..)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry);
    match differs {
        Some((name, f, ..)) => tracing::warn!("hook: {name} at title+{:#x} is not the code the table names", f.rva),
        None => {
            let placed = entries.iter().all(|&(name, f, hook, original)| {
                match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
                    Ok(()) => true,
                    Err(e) => {
                        tracing::warn!("hook: {name} at title+{:#x} not placed: {e}", f.rva);
                        false
                    }
                }
            });
            if placed {
                kelvaroq_hle::memory::wc_heap::commit_on_use::arm(base + c.wc_heap_allocator);
                tracing::debug!("hook: write-combined heap reserved, committed as the title allocates from it");
            }
        }
    }
    let heap = c
        .wc_heap
        .iter()
        .filter(|&&(rva, size)| match unsafe {
            kelvaroq_loader::patch(base + rva, &size.to_le_bytes(), &WC_HEAP.to_le_bytes())
        } {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("hook: write-combined heap size at title+{rva:#x} not patched: {e}");
                false
            }
        })
        .count();
    tracing::debug!(
        "hook: write-combined heap of {WC_HEAP:#x} bytes in {heap} of {} rows of the title's sizes",
        c.wc_heap.len()
    );

    let alias_pages = alias_pages();
    let table = match kelvaroq_loader::near_data(base + c.alias_page_table, alias_pages as usize * 8) {
        Ok(table) => table,
        Err(e) => {
            tracing::warn!("hook: alias pool not enlarged: {e}");
            return;
        }
    };
    let lea = |rva: usize, head: [u8; 3], to: usize| -> Option<[u8; 7]> {
        let disp = i32::try_from(to as i64 - (base + rva + 7) as i64).ok()?;
        let mut code = [0u8; 7];
        code[..3].copy_from_slice(&head);
        code[3..].copy_from_slice(&disp.to_le_bytes());
        Some(code)
    };
    let image = base + c.alias_page_table;
    let mut moved = 0;
    for &(rva, head) in &c.alias_page_table_uses {
        let done = match (lea(rva, head, image), lea(rva, head, table)) {
            (Some(old), Some(new)) => unsafe { kelvaroq_loader::patch(base + rva, &old, &new) }.map_err(|e| e.to_string()),
            _ => Err("the table of ours is out of reach".to_owned()),
        };
        if let Err(e) = done {
            tracing::warn!("hook: alias pool not enlarged: its page table's use at title+{rva:#x}: {e}");
            break;
        }
        moved += 1;
    }
    if moved < c.alias_page_table_uses.len() {
        for &(rva, head) in &c.alias_page_table_uses[..moved] {
            if let (Some(old), Some(new)) = (lea(rva, head, image), lea(rva, head, table)) {
                let _ = unsafe { kelvaroq_loader::patch(base + rva, &new, &old) };
            }
        }
        return;
    }
    let pages = c
        .alias_pages
        .iter()
        .filter(|&&(rva, opcode, count)| {
            let code = |n: u32| {
                let mut code = [opcode; 5];
                code[1..].copy_from_slice(&n.to_le_bytes());
                code
            };
            match unsafe { kelvaroq_loader::patch(base + rva, &code(count), &code(alias_pages)) } {
                Ok(()) => true,
                Err(e) => {
                    tracing::warn!("hook: alias pool page count at title+{rva:#x} not patched: {e}");
                    false
                }
            }
        })
        .count();
    if pages > 0 {
        kelvaroq_hle::alias_pool_pages(alias_pages as usize);
    }
    tracing::info!(
        "hook: alias pool of {alias_pages:#x} pages ({} MiB) in {pages} of {} console models' counts, its page table moved to {table:#x}",
        alias_pages as usize >> 4,
        c.alias_pages.len()
    );
}

static RELEASE: AtomicUsize = AtomicUsize::new(0);
static RELEASE_MAP: AtomicUsize = AtomicUsize::new(0);
static VERTEX_FILLS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];
static WINDOW_GLOBALS: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

fn pager_windows() -> kelvaroq_hle::memory::streamed::chunks::Windows {
    let read = |i: usize| unsafe { (WINDOW_GLOBALS[i].load(Ordering::Relaxed) as *const usize).read_volatile() };
    kelvaroq_hle::memory::streamed::chunks::Windows { cpu: read(0), size: read(1), gpu: read(2) }
}

unsafe fn physical_chunks(map: *const u8) -> Vec<(usize, usize)> {
    unsafe {
        let (virtuals, physicals) = (usize::from(map.read()), usize::from(map.add(1).read()));
        (virtuals..virtuals + physicals)
            .map(|i| {
                let chunk = map.add(16 + 24 * i).cast::<u64>();
                (chunk.add(1).read_unaligned() as usize, chunk.add(2).read_unaligned() as usize)
            })
            .collect()
    }
}

extern "system" fn chunks_placed(map: *const u8) {
    let chunks = unsafe { physical_chunks(map) };
    kelvaroq_hle::memory::streamed::chunks::placed(pager_windows(), &chunks);
}

extern "system" fn chunk_released(address: u64, size: u64, is_physical: u64) -> u64 {
    let original: extern "system" fn(u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(RELEASE.load(Ordering::Acquire)) };
    if is_physical & 0xff != 0 {
        kelvaroq_hle::memory::streamed::chunks::released(
            pager_windows(),
            address as usize,
            size as usize,
            kelvaroq_hle::memory::streamed::chunks::Release::Chunk,
        );
    }
    original(address, size, is_physical)
}

extern "system" fn map_released(manager: usize, map: *const u8) -> u64 {
    let original: extern "system" fn(usize, *const u8) -> u64 =
        unsafe { std::mem::transmute(RELEASE_MAP.load(Ordering::Acquire)) };
    let (whole, chunks) = unsafe { (map.add(2).cast::<u16>().read_unaligned() != 0, physical_chunks(map)) };
    let windows = pager_windows();
    for (address, size) in chunks {
        if address != 0 && (whole || size < 0x801) {
            kelvaroq_hle::memory::streamed::chunks::released(windows, address, size, kelvaroq_hle::memory::streamed::chunks::Release::InMap);
        }
    }
    original(manager, map)
}

fn vertex_copy_filled<const N: usize>(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(VERTEX_FILLS[N].load(Ordering::Acquire)) };
    let result = original(owner, b, c, d);
    let (memory, len) = unsafe {
        let copy = (owner as *const u8).add(32).cast::<usize>().read_unaligned();
        let buffer = if copy == 0 { 0 } else { (copy as *const u8).add(32).cast::<usize>().read_unaligned() };
        if buffer == 0 {
            (0, 0)
        } else {
            let buffer = resource_at(buffer as *const u8);
            (buffer.memory, buffer.len)
        }
    };
    kelvaroq_hle::memory::streamed::chunks::filled(pager_windows(), memory, len);
    result
}

extern "system" fn vertex_copy_filled_0(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    vertex_copy_filled::<0>(owner, b, c, d)
}

extern "system" fn vertex_copy_filled_1(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    vertex_copy_filled::<1>(owner, b, c, d)
}

extern "system" fn vertex_copy_filled_2(owner: u64, b: u64, c: u64, d: u64) -> u64 {
    vertex_copy_filled::<2>(owner, b, c, d)
}

pub fn streamed_final(blake3_hex: &str, base: usize) {
    let Some(chunks) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.streamed) else {
        tracing::warn!("hook: none for this build (streamed chunks): no streamed chunk is final");
        return;
    };
    for (slot, rva) in WINDOW_GLOBALS.iter().zip([chunks.window_a, chunks.window_size, chunks.window_b]) {
        slot.store(base + rva, Ordering::Relaxed);
    }
    let fills = [
        ("gbuf_vertex_copy_fill_q", vertex_copy_filled_0 as *const () as usize),
        ("gbuf_vertex_copy_fill_from_editor_q", vertex_copy_filled_1 as *const () as usize),
        ("gbuf_vertex_copy_fill_b_q", vertex_copy_filled_2 as *const () as usize),
    ];
    for (((name, hook), f), original) in fills.into_iter().zip(&chunks.vertex_copy_fills).zip(&VERTEX_FILLS) {
        match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (streamed chunks)", f.rva),
            Err(e) => tracing::warn!(
                "hook: {name} at title+{:#x} not placed: {e}; vertex copies it fills keep the bytes \
                 they were made with (streamed chunks)",
                f.rva
            ),
        }
    }
    let detours = [
        ("xmem_stream_free_single_chunk_q", &chunks.release, chunk_released as *const () as usize, &RELEASE),
        ("xmem_resource_map_release_q", &chunks.release_map, map_released as *const () as usize, &RELEASE_MAP),
    ];
    for (name, f, hook, original) in detours {
        match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (streamed chunks)", f.rva),
            Err(e) => {
                tracing::warn!(
                    "hook: {name} at title+{:#x} not placed: {e}; no streamed chunk is final \
                     (streamed chunks)",
                    f.rva
                );
                return;
            }
        }
    }
    let f = &chunks.place;
    match unsafe { kelvaroq_loader::replace(base + f.rva, f.entry, chunks_placed as *const () as usize) } {
        Ok(()) => tracing::debug!(
            "hook: xmem_pager_writeback_ranges_if_unaliased_q at title+{:#x} replaced (streamed chunks)",
            f.rva
        ),
        Err(e) => {
            tracing::warn!(
                "hook: xmem_pager_writeback_ranges_if_unaliased_q at title+{:#x} not replaced: {e}; no \
                 streamed chunk is final (streamed chunks)",
                f.rva
            );
            return;
        }
    }
}

static PAGER_GLOBALS: std::sync::OnceLock<PagerGlobals> = std::sync::OnceLock::new();

struct PagerGlobals {
    window_a: usize,
    window_size: usize,
    window_b: usize,
    prereserved: usize,
    prereserved_size: usize,
    readback: kelvaroq_game::hooks::ReadbackDestCalls,
    base: usize,
}

fn pager_globals() -> &'static PagerGlobals {
    PAGER_GLOBALS.get().expect("set before the replacements are placed")
}

extern "system" fn pager_init(window_size: u64, _pool_size: u64) -> u64 {
    let g = pager_globals();
    let read = |at: usize| unsafe { (at as *const u64).read_volatile() };
    if read(g.window_a) != 0 {
        return 0;
    }
    let (pre, pre_size) = (read(g.prereserved), read(g.prereserved_size));
    let size = if pre != 0 && pre_size != 0 { pre_size } else { window_size } as usize;
    const MEM_RESERVE: u32 = 0x2000;
    const PAGE_READWRITE: u32 = 4;
    let arena =
        kelvaroq_hle::modules::system::xmem::XMemVirtualAlloc(std::ptr::null_mut(), size, MEM_RESERVE, 0x21, PAGE_READWRITE);
    if arena.is_null() {
        kelvaroq_hle::memory::pager::not_reserved(size);
        return 0;
    }
    kelvaroq_hle::memory::pager::open(arena as usize, size);
    let pieces =
        kelvaroq_hle::modules::system::xmem::XMemVirtualAlloc(std::ptr::null_mut(), size, MEM_RESERVE, 0x21, PAGE_READWRITE);
    if pieces.is_null() {
        kelvaroq_hle::memory::streamed::card_pieces::not_reserved(size);
    } else {
        kelvaroq_hle::memory::streamed::card_pieces::open(pieces as usize, size);
    }
    unsafe {
        (g.window_size as *mut u64).write_volatile(size as u64);
        (g.window_b as *mut u64).write_volatile(arena as u64);
        (g.window_a as *mut u64).write_volatile(arena as u64);
    }
    1
}

extern "system" fn pager_alloc_map(_cmds: usize, map: *mut u8) -> u64 {
    u64::from(unsafe { kelvaroq_hle::memory::pager::alloc_map(map) })
}

extern "system" fn pager_free_map(_cmds: usize, map: *mut u8) {
    unsafe { kelvaroq_hle::memory::pager::free_map(map) }
}

extern "system" fn pager_span_encode(_address: u64, _size: u64) -> u64 {
    0
}

extern "system" fn readback_dest(item: *mut u8) -> u64 {
    let g = pager_globals();
    let calls = &g.readback;
    let at = |rva: usize| g.base + rva;
    let (substitute, blocks, bits, getter, set_getter, copy_wanted, new16, plain_size) = unsafe {
        (
            std::mem::transmute::<usize, extern "system" fn(u32) -> u32>(at(calls.substitute)),
            std::mem::transmute::<usize, extern "system" fn(u32, u32, u32) -> u32>(at(calls.blocks)),
            std::mem::transmute::<usize, extern "system" fn(u32) -> u32>(at(calls.bits)),
            std::mem::transmute::<usize, extern "system" fn(*mut u8) -> usize>(at(calls.getter)),
            std::mem::transmute::<usize, extern "system" fn(*mut u8, usize)>(at(calls.set_getter)),
            std::mem::transmute::<usize, extern "system" fn(usize, u8) -> u64>(at(calls.copy_wanted)),
            std::mem::transmute::<usize, extern "system" fn(u64) -> u64>(at(calls.new16)),
            std::mem::transmute::<usize, extern "system" fn(*mut u8) -> u32>(at(calls.plain_size)),
        )
    };
    unsafe {
        let mut format = u32::from(item.add(0xF).read());
        if (format <= 0x37 && (0x0080_0100_0010_0000u64 >> format) & 1 != 0) || format == 0x76 {
            format = substitute(format);
            item.add(0xF).write(format as u8);
        }
        let texture = item.add(0x30).cast::<*mut u8>().read_unaligned();
        let bc = (format.wrapping_sub(0x46) as u8) < 0xF
            || (format.wrapping_sub(0x5E) as u8) < 6
            || (format.wrapping_sub(0x79) as u8) < 4;
        let shift = u32::from(bc) * 2;
        let width = blocks(u32::from(item.add(8).cast::<u16>().read_unaligned()), format, 0);
        let height = blocks(u32::from(item.add(0xA).cast::<u16>().read_unaligned()), format, 0);
        let row = (bits(format).wrapping_mul(width) >> ((shift ^ 3) & 31)).wrapping_add(0xFF) & 0xFFFF_FF00;
        let pitch = if row >= 0x101 { row } else { 0x100 };
        item.add(0x58).cast::<u32>().write_unaligned(pitch);
        let depth =
            if item.add(0xE).read() == 3 { u32::from(item.add(0xC).cast::<u16>().read_unaligned()) } else { 1 };
        item.add(0x24).cast::<u32>().write_unaligned(depth.wrapping_mul(height).wrapping_mul(pitch >> shift));
        item.add(0x50).cast::<u64>().write_unaligned(0);
        let resource = texture.add(0x20).cast::<usize>().read_unaligned();
        if let Some(source) = crate::hooks::copy_back::item_source(resource) {
            let mut block = [0u64; 4];
            let b = block.as_mut_ptr().cast::<u8>();
            std::ptr::copy_nonoverlapping(item.add(8).cast_const(), b, 14);
            b.add(8).write(0);
            b.add(0xC).write(b.add(0xC).read() & !0x10);
            b.add(0xE).write(texture.add(0x10).read() & 3);
            b.add(0x18).cast::<u32>().write_unaligned(u32::from(texture.add(0xE).cast::<u16>().read_unaligned()));
            b.add(0x1C).write(item.add(0x48).read());
            let layout = getter(b);
            set_getter(item, layout);
            return crate::hooks::copy_back::item_block(item as usize, source, layout);
        }
        let mut block = [0u64; 4];
        let b = block.as_mut_ptr().cast::<u8>();
        b.cast::<u64>().write_unaligned(texture.add(0x38).cast::<u64>().read_unaligned());
        b.add(6).cast::<u64>().write_unaligned(texture.add(0x3E).cast::<u64>().read_unaligned());
        b.add(0xE).write(texture.add(0x10).read() & 3);
        b.add(0x10).cast::<u64>().write_unaligned(item.add(0x40).cast::<u64>().read_unaligned());
        b.add(0x18).cast::<u32>().write_unaligned(u32::from(texture.add(0xE).cast::<u16>().read_unaligned()));
        b.add(0x1C).write(item.add(0x48).read());
        set_getter(item, getter(b));
        let mut memory = texture.add(0x18).cast::<u64>().read_unaligned();
        if memory == 0 {
            let resource = texture.add(0x20).cast::<*mut usize>().read_unaligned();
            let vtable = resource.read() as *const usize;
            let gpu_address: extern "system" fn(*mut usize) -> u64 = std::mem::transmute(vtable.add(11).read());
            memory = gpu_address(resource);
        }
        let bytes = u32::from(texture.add(0xC).cast::<u16>().read_unaligned() & 0xFFF)
            .wrapping_mul(texture.add(8).cast::<u32>().read_unaligned());
        if copy_wanted(texture.add(0x30).cast::<usize>().read_unaligned(), texture.add(0x44).read()) != 0 {
            memory = new16(u64::from(bytes));
            item.add(0x50).cast::<u64>().write_unaligned(memory);
        }
        item.add(0x18).cast::<u64>().write_unaligned(memory);
        let size = if bytes != 0 { bytes } else { plain_size(item.add(8)) };
        item.add(0x24).cast::<u32>().write_unaligned(size);
        u64::from(size)
    }
}

pub fn stream_pager(blake3_hex: &str, base: usize, budget: Option<u64>) -> Result<(), String> {
    let Some(p) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.stream_pager) else {
        return Err("no table of the streaming pager's entry points for this build (stream pager): the layer serves \
                    streamed memory only through its allocator in the pager's place"
            .into());
    };
    let replacements = [
        ("xmem_pager_init", p.init, pager_init as *const () as usize),
        ("xmem_pager_alloc_resource_map", p.alloc_map, pager_alloc_map as *const () as usize),
        ("xmem_pager_free_resource_map", p.free_map, pager_free_map as *const () as usize),
        ("xmem_pager_span_encode", p.span_encode, pager_span_encode as *const () as usize),
        ("xmem_readback_item_alloc_dest_q", p.readback_dest, readback_dest as *const () as usize),
    ];
    let differs = replacements
        .iter()
        .find(|(_, f, _)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry);
    if let Some((name, f, _)) = differs {
        return Err(format!(
            "{name} at title+{:#x} is not the code the table names (stream pager): the layer serves streamed memory \
             only through its allocator in the pager's place",
            f.rva
        ));
    }
    let _ = PAGER_GLOBALS.set(PagerGlobals {
        window_a: base + p.window_a,
        window_size: base + p.window_size,
        window_b: base + p.window_b,
        prereserved: base + p.prereserved,
        prereserved_size: base + p.prereserved_size,
        readback: p.readback_calls,
        base,
    });
    kelvaroq_hle::memory::pager::install(
        kelvaroq_hle::memory::pager::Title {
            lock: base + p.lock,
            lock_fn: base + p.lock_fn,
            unlock_fn: base + p.unlock_fn,
            used: base + p.used,
            budget: base + p.budget,
            starved: base + p.starved,
            peak: base + p.peak,
            categories: base + p.categories,
            pause: kelvaroq_hle::memory::pager::StreamingPause::new(
                kelvaroq_game::hooks::find_build_hooks(blake3_hex)
                    .and_then(|h| h.mouse)
                    .map_or(0, |mouse| base + mouse.look.system_pause),
            ),
        },
        kelvaroq_hle::modules::storage::dstorage::destination_in_flight,
        budget,
    );
    for (name, f, hook) in replacements {
        match unsafe { kelvaroq_loader::replace(base + f.rva, f.entry, hook) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} replaced (stream pager)", f.rva),
            Err(e) => panic!("{name} at title+{:#x} not replaced after its entry was compared: {e}; the pager would be \
                              half replaced", f.rva),
        }
    }
    Ok(())
}

static PHASE_INVOKE: AtomicUsize = AtomicUsize::new(0);
static PHASE_ID: AtomicUsize = AtomicUsize::new(0);
static PHASE_NAMES: std::sync::OnceLock<Vec<(&'static str, &'static str)>> = std::sync::OnceLock::new();

extern "system" fn phase_invoke(phase: usize) -> u64 {
    let original: extern "system" fn(usize) -> u64 = unsafe { std::mem::transmute(PHASE_INVOKE.load(Ordering::Acquire)) };
    let id = unsafe { ((phase + PHASE_ID.load(Ordering::Relaxed)) as *const u32).read_unaligned() };
    let names = PHASE_NAMES.get().and_then(|names| names.get(id as usize)).copied();
    let _zone = kelvaroq_tracy::Zone::named(names.map_or("title records a phase", |n| n.1));
    let before = kelvaroq_hle::diag::card_time::name_guest_phase(names.map(|n| n.0));
    let result = original(phase);
    kelvaroq_hle::diag::card_time::name_guest_phase(before);
    result
}

pub fn render_phases(blake3_hex: &str, base: usize) {
    if !kelvaroq_tracy::ON && !kelvaroq_hle::diag::card_time::profile_on() && !kelvaroq_hle::diag::gpu_markers::on() {
        return;
    }
    const WITHOUT: &str = "the zones of the card's time are not grouped by the title's phases";
    let Some(phases) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.render_phases) else {
        tracing::warn!("hook: none for this build (render phases): {WITHOUT}");
        return;
    };
    PHASE_ID.store(phases.id, Ordering::Relaxed);
    let _ = PHASE_NAMES.set(
        (0..256u32)
            .map(|id| -> (&'static str, &'static str) {
                let text = match phases.names.iter().find(|(n, _)| *n == id) {
                    Some((_, name)) => format!("phase {id}: {name}"),
                    None => format!("phase {id}"),
                };
                let recorded = format!("title records {text}");
                (Box::leak(text.into_boxed_str()), Box::leak(recorded.into_boxed_str()))
            })
            .collect(),
    );
    let f = phases.invoke;
    match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, phase_invoke as *const () as usize, &PHASE_INVOKE) } {
        Ok(()) => tracing::debug!("hook: frame_render_phase_invoke at title+{:#x} (render phases)", f.rva),
        Err(e) => tracing::warn!("hook: frame_render_phase_invoke at title+{:#x} not placed: {e}; {WITHOUT} (render phases)", f.rva),
    }
}

static PHASES_CREATE: AtomicUsize = AtomicUsize::new(0);

extern "system" fn phases_created() -> u64 {
    let original: extern "system" fn() -> u64 = unsafe { std::mem::transmute(PHASES_CREATE.load(Ordering::Acquire)) };
    let result = original();
    kelvaroq_hle::modules::graphics::d3d12x::wait_until_all_made();
    result
}

pub fn render_phases_create(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "a first run's world starts while its pipelines are still being made";
    let Some(f) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.render_phases_create) else {
        tracing::warn!("hook: none for this build (frame_render_phases_create): {WITHOUT}");
        return;
    };
    match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, phases_created as *const () as usize, &PHASES_CREATE) } {
        Ok(()) => {
            kelvaroq_hle::modules::graphics::d3d12x::phase_wait_ready();
            tracing::debug!("hook: frame_render_phases_create at title+{:#x} (held until every pipeline is made)", f.rva);
        }
        Err(e) => tracing::warn!("hook: frame_render_phases_create at title+{:#x} not placed: {e}; {WITHOUT}", f.rva),
    }
}

static INGAME_TICK: AtomicUsize = AtomicUsize::new(0);

extern "system" fn ingame_ticking(state: usize) -> usize {
    let original: extern "system" fn(usize) -> usize = unsafe { std::mem::transmute(INGAME_TICK.load(Ordering::Acquire)) };
    kelvaroq_hle::frame_lead::at_tick();
    kelvaroq_hle::antilag::before_input();
    kelvaroq_hle::reflex::tick_begin();
    kelvaroq_hle::modules::input::gameinput::fresh::before_tick();
    kelvaroq_hle::modules::input::gameinput::native::at_tick();
    let result = original(state);
    kelvaroq_hle::reflex::tick_end();
    result
}

static POST_FRAME_TOKEN: AtomicUsize = AtomicUsize::new(0);

extern "system" fn frame_token_posting(token: u64) -> u64 {
    let original: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(POST_FRAME_TOKEN.load(Ordering::Acquire)) };
    kelvaroq_hle::reflex::frame_posted(token);
    kelvaroq_hle::dlss::render_frame_begins();
    original(token)
}

pub fn reflex(blake3_hex: &str, base: usize) {
    let hooks = kelvaroq_game::hooks::find_build_hooks(blake3_hex);
    const NO_TICK: &str = "Reflex's markers have no simulation and its sleep is not called";
    const NO_POST: &str = "no present carries its tick's frame number, and a change of upscaler waits for the next start";
    let places = [
        ("frame_game_state_ingame_tick_q", hooks.and_then(|h| h.ingame_tick), ingame_ticking as *const () as usize, &INGAME_TICK, NO_TICK),
        ("frame_post_frame_token", hooks.and_then(|h| h.post_frame_token), frame_token_posting as *const () as usize, &POST_FRAME_TOKEN, NO_POST),
    ];
    for (name, function, replacement, original, without) in places {
        let Some(f) = function else {
            tracing::warn!("hook: none for this build ({name}): {without}");
            continue;
        };
        match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, replacement, original) } {
            Ok(()) => {
                tracing::debug!("hook: {name} at title+{:#x} (Reflex)", f.rva);
                if std::ptr::eq(original, &POST_FRAME_TOKEN) {
                    kelvaroq_hle::dlss::render_thread_hooked();
                }
            }
            Err(e) => tracing::warn!("hook: {name} at title+{:#x} not placed: {e}; {without}", f.rva),
        }
    }
}

static GLOBAL_TABLE_BINDS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];
static GLOBAL_TABLE_WRITTEN: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

fn global_table_bound<const N: usize>(context: u64, block: u64) -> u64 {
    let original: extern "system" fn(u64, u64) -> u64 =
        unsafe { std::mem::transmute(GLOBAL_TABLE_BINDS[N].load(Ordering::Acquire)) };
    let index = block as u32 as usize;
    let written = index < GLOBAL_TABLE_WRITTEN[1].load(Ordering::Relaxed)
        && unsafe {
            ((GLOBAL_TABLE_WRITTEN[0].load(Ordering::Relaxed) + index) as *const u8).read_volatile()
        } & 1
            != 0;
    if written {
        return original(context, block);
    }
    kelvaroq_hle::table_binds::wait_for_rings();
    kelvaroq_hle::table_binds::first_bind(index, || original(context, block))
}

extern "system" fn global_table_bound_gfx(context: u64, block: u64) -> u64 {
    global_table_bound::<0>(context, block)
}

extern "system" fn global_table_bound_compute(context: u64, block: u64) -> u64 {
    global_table_bound::<1>(context, block)
}

static RINGS_CREATE: AtomicUsize = AtomicUsize::new(0);

fn rings_late() -> std::time::Duration {
    static LATE: std::sync::OnceLock<std::time::Duration> = std::sync::OnceLock::new();
    *LATE.get_or_init(|| {
        let ms = std::env::var("KELVAROQ_DESCRIPTOR_RINGS_LATE_MS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(0)
            .min(60_000);
        if ms > 0 {
            tracing::warn!(ms, "hook: the title's descriptor rings are put off (KELVAROQ_DESCRIPTOR_RINGS_LATE_MS)");
        }
        std::time::Duration::from_millis(ms)
    })
}

extern "system" fn rings_created(settings: u64, a: u64, b: u64) -> u64 {
    let original: extern "system" fn(u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(RINGS_CREATE.load(Ordering::Acquire)) };
    let late = rings_late();
    if !late.is_zero() {
        std::thread::sleep(late);
    }
    let result = original(settings, a, b);
    kelvaroq_hle::table_binds::rings_made();
    result
}

pub fn global_tables(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "threads that record may rewrite a shared table of views while another reads it";
    let Some(tables) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.global_tables) else {
        tracing::warn!("hook: none for this build (global tables): {WITHOUT}");
        return;
    };
    GLOBAL_TABLE_WRITTEN[0].store(base + tables.written, Ordering::Relaxed);
    GLOBAL_TABLE_WRITTEN[1].store(tables.blocks, Ordering::Relaxed);
    let binds = [
        ("desc_global_table_bind_gfx_q", global_table_bound_gfx as *const () as usize),
        ("desc_global_table_bind_compute_q", global_table_bound_compute as *const () as usize),
    ];
    for (((name, hook), f), original) in binds.into_iter().zip(&tables.binds).zip(&GLOBAL_TABLE_BINDS) {
        match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (global tables)", f.rva),
            Err(e) => tracing::warn!("hook: {name} at title+{:#x} not placed: {e}; {WITHOUT} (global tables)", f.rva),
        }
    }
    let Some(rings) = tables.rings else {
        return;
    };
    let hook = rings_created as *const () as usize;
    match unsafe { kelvaroq_loader::detour(base + rings.rva, rings.entry, rings.rip_relative, hook, &RINGS_CREATE) } {
        Ok(()) => {
            kelvaroq_hle::table_binds::rings_hooked();
            kelvaroq_hle::table_binds::rings_wait();
            tracing::debug!("hook: desc_rings_create at title+{:#x} (global tables)", rings.rva);
        }
        Err(e) => tracing::warn!(
            "hook: desc_rings_create at title+{:#x} not placed: {e}; a frame's first bind may come before the \
             descriptor rings exist (global tables)",
            rings.rva
        ),
    }
}

static TABLE_FILLS: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

fn table_filled<const N: usize>(block: u64, layout: u64, table: u64) -> u64 {
    let original: extern "system" fn(u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(TABLE_FILLS[N].load(Ordering::Acquire)) };
    let result = original(block, layout, table);
    kelvaroq_hle::tablefill::filled(table, layout);
    result
}

extern "system" fn table_filled_gfx(block: u64, layout: u64, table: u64) -> u64 {
    table_filled::<0>(block, layout, table)
}

extern "system" fn table_filled_compute(block: u64, layout: u64, table: u64) -> u64 {
    table_filled::<1>(block, layout, table)
}

pub fn descriptor_tables(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "every draw or dispatch that reads a transient descriptor table is dropped";
    let Some(tables) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.descriptor_tables) else {
        tracing::error!("hook: none for this build (descriptor table fills): {WITHOUT}");
        return;
    };
    kelvaroq_hle::tablefill::persistent_tables(
        base + tables.objects,
        tables.count,
        base + tables.made,
        tables.layout_at,
        tables.table_at,
    );
    let fills = [
        ("descriptor_table_fill", table_filled_gfx as *const () as usize),
        ("cctx_descriptor_table_fill_impl", table_filled_compute as *const () as usize),
    ];
    for (((name, hook), f), original) in fills.into_iter().zip(&tables.fills).zip(&TABLE_FILLS) {
        match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (descriptor tables)", f.rva),
            Err(e) => tracing::error!("hook: {name} at title+{:#x} not placed: {e}; {WITHOUT}", f.rva),
        }
    }
}

#[cfg(feature = "diagnostics")]
static RING_LOCK: AtomicUsize = AtomicUsize::new(0);
static TEX_UNLOCK: AtomicUsize = AtomicUsize::new(0);
static RELEASE_PARTS: AtomicUsize = AtomicUsize::new(0);
static RING_FILL: AtomicUsize = AtomicUsize::new(0);
static BUFFER_RELEASE: AtomicUsize = AtomicUsize::new(0);
static TAKEN_RINGS: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];
static OBJECT_RINGS: [AtomicUsize; 1] = [const { AtomicUsize::new(0) }; 1];
#[cfg(feature = "diagnostics")]
static WATCHED_RINGS: [(AtomicUsize, AtomicUsize); 2] = [const { (AtomicUsize::new(0), AtomicUsize::new(0)) }; 2];

/// # Safety
/// `resource` is a resource object the title passed to one of its
/// functions, alive for the call.
pub(crate) unsafe fn resource_at(resource: *const u8) -> kelvaroq_hle::memory::wc_heap::final_ranges::Resource {
    unsafe {
        let count = resource.add(8).cast::<u32>().read_unaligned() as usize;
        let stride = (resource.add(0xC).cast::<u16>().read_unaligned() & 0xFFF) as usize;
        kelvaroq_hle::memory::wc_heap::final_ranges::Resource {
            mem_flags: resource.add(0x10).cast::<u16>().read_unaligned(),
            bind: resource.add(0xE).cast::<u16>().read_unaligned(),
            memory: resource.add(0x18).cast::<u64>().read_unaligned() as usize,
            len: count * stride,
        }
    }
}

/// # Safety
/// `lock` is a lock the title passed to one of its functions, alive for
/// the call; its resource, if not null, is alive too.
pub(crate) unsafe fn lock_at(lock: *const u8) -> kelvaroq_hle::memory::wc_heap::final_ranges::Lock {
    unsafe {
        let resource = lock.add(0x30).cast::<u64>().read_unaligned() as *const u8;
        kelvaroq_hle::memory::wc_heap::final_ranges::Lock {
            ptr: lock.cast::<u64>().read_unaligned() as usize,
            size: lock.add(0x18).cast::<u32>().read_unaligned() as usize,
            mode: lock.add(0x3C).read(),
            resource: (!resource.is_null()).then(|| resource_at(resource)),
        }
    }
}

#[cfg(feature = "diagnostics")]
extern "system" fn ring_locked(ring: usize, lock: *mut u8) -> u64 {
    let original: extern "system" fn(usize, *mut u8) -> u64 =
        unsafe { std::mem::transmute(RING_LOCK.load(Ordering::Acquire)) };
    let result = original(ring, lock);
    if result & 0xff != 0 {
        watched_ring_locked(ring, lock);
    }
    result
}

#[cfg(feature = "diagnostics")]
fn watched_ring_locked(ring: usize, lock: *const u8) {
    for (global, name) in &WATCHED_RINGS {
        let global = global.load(Ordering::Relaxed);
        if global == 0 || unsafe { (global as *const usize).read_volatile() } != ring {
            continue;
        }
        unsafe {
            let ring_at = ring as *const u8;
            let count: u8 = if ring_at.add(0x18).cast::<u32>().read_unaligned() & 2 != 0 { 3 } else { 2 };
            let resource = lock.add(0x30).cast::<usize>().read_unaligned();
            let mut members = [0usize; 3];
            let mut member = None;
            for i in 0..count as usize {
                let buffer = ring_at.add(8 * i).cast::<usize>().read_unaligned();
                if buffer != 0 {
                    members[i] = (buffer as *const u8).add(0x18).cast::<usize>().read_unaligned();
                }
                if buffer == resource {
                    member = Some(i as u8);
                }
            }
            let counter = ring_at.add(0x20).cast::<u64>().read_unaligned();
            kelvaroq_hle::memory::wc_heap::final_ranges::watched_ring_locked(name.load(Ordering::Relaxed), ring, member, members, count, counter);
        }
        return;
    }
}

extern "system" fn tex_unlocking(lock: *mut u8) -> u64 {
    let original: extern "system" fn(*mut u8) -> u64 =
        unsafe { std::mem::transmute(TEX_UNLOCK.load(Ordering::Acquire)) };
    let l = unsafe { lock_at(lock) };
    kelvaroq_hle::memory::wc_heap::final_ranges::unlocking(l);
    kelvaroq_hle::textures::events::unlocking(Some(l.mode));
    let result = original(lock);
    kelvaroq_hle::textures::events::unlocking(None);
    result
}

extern "system" fn buffer_released(buffer: *const u8) -> u64 {
    let original: extern "system" fn(*const u8) -> u64 =
        unsafe { std::mem::transmute(BUFFER_RELEASE.load(Ordering::Acquire)) };
    let resource = unsafe { resource_at(buffer) };
    kelvaroq_hle::memory::streamed::card_pieces::ended(buffer as usize, resource.memory);
    kelvaroq_hle::memory::wc_heap::final_ranges::buffer_releasing(resource);
    original(buffer)
}

extern "system" fn ring_filled(ring: *mut u8, flags: u32, factory: *const u8) -> u64 {
    let original: extern "system" fn(*mut u8, u32, *const u8) -> u64 =
        unsafe { std::mem::transmute(RING_FILL.load(Ordering::Acquire)) };
    kelvaroq_hle::memory::wc_heap::final_ranges::ring_filling(true);
    let result = original(ring, flags, factory);
    kelvaroq_hle::memory::wc_heap::final_ranges::ring_filling(false);
    result
}

extern "system" fn taken_rings_made<const N: usize>(a: u64, b: u64, c: u64, d: u64) -> u64 {
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(TAKEN_RINGS[N].load(Ordering::Acquire)) };
    kelvaroq_hle::memory::wc_heap::final_ranges::taken_rings_making(true);
    let result = original(a, b, c, d);
    kelvaroq_hle::memory::wc_heap::final_ranges::taken_rings_making(false);
    result
}

extern "system" fn object_rings_made<const N: usize>(a: u64, b: u64, c: u64, d: u64) -> u64 {
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(OBJECT_RINGS[N].load(Ordering::Acquire)) };
    kelvaroq_hle::memory::wc_heap::final_ranges::object_rings_making(true);
    let result = original(a, b, c, d);
    kelvaroq_hle::memory::wc_heap::final_ranges::object_rings_making(false);
    result
}

extern "system" fn buffer_parts_released(parts: *const u8) -> u64 {
    let original: extern "system" fn(*const u8) -> u64 =
        unsafe { std::mem::transmute(RELEASE_PARTS.load(Ordering::Acquire)) };
    let (memory, cpu_kind) =
        unsafe { (parts.add(0x18).cast::<u64>().read_unaligned() as usize, parts.add(0x10).read()) };
    kelvaroq_hle::memory::wc_heap::final_ranges::released(memory, cpu_kind);
    original(parts)
}

pub fn wcheap_final(blake3_hex: &str, base: usize) {
    let Some(writes) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.wcheap) else {
        tracing::warn!("hook: none for this build (write-combined heap): nothing in the write-combined heap is final");
        return;
    };
    let detours = [
        ("gbuf_release_parts", &writes.release, buffer_parts_released as *const () as usize, &RELEASE_PARTS),
        ("tex_unlock", &writes.unlock, tex_unlocking as *const () as usize, &TEX_UNLOCK),
        ("gbuf_ring_fill", &writes.ring_fill, ring_filled as *const () as usize, &RING_FILL),
    ];
    for (i, (name, f, hook, original)) in detours.into_iter().enumerate() {
        match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (write-combined heap)", f.rva),
            Err(e) => {
                tracing::warn!(
                    "hook: {name} at title+{:#x} not placed: {e}; the hooks after it are not placed \
                     (write-combined heap)",
                    f.rva
                );
                if i == 2 {
                    crate::hooks::pieces::wcheap_hooked(false);
                }
                return;
            }
        }
    }
    crate::hooks::pieces::wcheap_hooked(true);
    let hooks = [
        taken_rings_made::<0> as *const () as usize,
        taken_rings_made::<1> as *const () as usize,
        taken_rings_made::<2> as *const () as usize,
        taken_rings_made::<3> as *const () as usize,
    ];
    for ((f, hook), original) in writes.taken_rings.iter().zip(hooks).zip(&TAKEN_RINGS) {
        match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: a creation of taken rings at title+{:#x} (write-combined heap)", f.rva),
            Err(e) => tracing::warn!(
                "hook: a creation of taken rings at title+{:#x} not placed: {e}; its rings' members are \
                 mirrored (write-combined heap)",
                f.rva
            ),
        }
    }
    let hooks = [object_rings_made::<0> as *const () as usize];
    for ((f, hook), original) in writes.object_rings.iter().zip(hooks).zip(&OBJECT_RINGS) {
        match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: a creation of object rings at title+{:#x} (write-combined heap)", f.rva),
            Err(e) => tracing::warn!(
                "hook: a creation of object rings at title+{:#x} not placed: {e}; its rings' members are \
                 mirrored (write-combined heap)",
                f.rva
            ),
        }
    }
    #[cfg(feature = "diagnostics")]
    {
        let watched = &writes.watched_rings;
        for ((global, name), &rva) in WATCHED_RINGS.iter().zip(watched.rings) {
            global.store(base + rva, Ordering::Relaxed);
            name.store(rva, Ordering::Relaxed);
        }
        kelvaroq_hle::memory::wc_heap::final_ranges::watch_rings(kelvaroq_hle::memory::wc_heap::final_ranges::RingWatch {
            tls_index: kelvaroq_loader::title_tls_index(),
            flags_at: watched.thread_flags,
            flags_mask: watched.thread_mask,
            live_counter: base + watched.live_counter,
            snapshot_counter: base + watched.snapshot_counter,
        });
        let f = &writes.ring_lock;
        let hook = ring_locked as *const () as usize;
        match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, &RING_LOCK) } {
            Ok(()) => tracing::debug!("hook: gbuf_ring_lock_write at title+{:#x} (write-combined heap, diagnostics)", f.rva),
            Err(e) => tracing::debug!(
                "hook: gbuf_ring_lock_write at title+{:#x} not placed: {e}; the watched rings' line is empty \
                 (write-combined heap, diagnostics)",
                f.rva
            ),
        }
    }
    let f = &writes.buffer_release;
    let hook = buffer_released as *const () as usize;
    match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, &BUFFER_RELEASE) } {
        Ok(()) => {
            kelvaroq_hle::memory::wc_heap::final_ranges::borrowed_releases_seen();
            tracing::debug!("hook: gbuf_release at title+{:#x} (write-combined heap; a piece's end)", f.rva);
        }
        Err(e) => tracing::warn!(
            "hook: gbuf_release at title+{:#x} not placed: {e}; no buffer on borrowed memory is registered \
             (write-combined heap), and no piece ends with its buffer object",
            f.rva
        ),
    }
}

static PICK_MODE: AtomicUsize = AtomicUsize::new(0);
static UPSCALER_CAPS: AtomicUsize = AtomicUsize::new(0);
static TAAU_FALLBACK: AtomicBool = AtomicBool::new(false);

extern "system" fn upscaler_mode_picked() -> u32 {
    let original: extern "system" fn() -> u32 = unsafe { std::mem::transmute(PICK_MODE.load(Ordering::Acquire)) };
    let picked = original();
    if TAAU_FALLBACK.load(Ordering::Relaxed) {
        if picked != 7 {
            return picked;
        }
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::info!(
                "upscaler: Series S fallback: the title's pick of its FidelityFX upscaler (7) answered with its own \
                 temporal upscaler (6)"
            );
        }
        return 6;
    }
    let caps = unsafe { (UPSCALER_CAPS.load(Ordering::Relaxed) as *const u8).read_volatile() };
    let answered = kelvaroq_hle::dlss::answer_mode(picked, caps);
    kelvaroq_hle::dlss::mode_picked(picked, answered);
    answered
}

pub fn upscaler_fallback(base: usize, mode: &kelvaroq_game::hooks::UpscalerChoice) -> bool {
    UPSCALER_CAPS.store(base + mode.caps, Ordering::Relaxed);
    TAAU_FALLBACK.store(true, Ordering::Relaxed);
    let f = &mode.pick;
    let entry = upscaler_mode_picked as *const () as usize;
    match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, entry, &PICK_MODE) } {
        Ok(()) => {
            tracing::debug!("hook: frame_upscaler_pick_mode at title+{:#x} (Series S fallback: the title's own temporal upscaler)", f.rva);
            true
        }
        Err(e) => {
            TAAU_FALLBACK.store(false, Ordering::Relaxed);
            tracing::warn!("upscaler: frame_upscaler_pick_mode at title+{:#x} not placed: {e}; the Series S fallback is not taken", f.rva);
            false
        }
    }
}

static VIEWPORTS: std::sync::OnceLock<(kelvaroq_game::hooks::FrameViewports, usize, u32)> = std::sync::OnceLock::new();

pub(crate) fn title_tls_block() -> usize {
    let array: usize;
    unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags)) };
    let index = kelvaroq_loader::title_tls_index().unwrap_or(0) as usize;
    unsafe { ((array + index * 8) as *const usize).read() }
}

fn camera() -> Option<kelvaroq_hle::dlssfg::Camera> {
    let (v, base, tls_index) = VIEWPORTS.get()?;
    let array: usize;
    unsafe { std::arch::asm!("mov {}, gs:[0x58]", out(reg) array, options(nostack, readonly, preserves_flags)) };
    if array == 0 {
        return None;
    }
    unsafe {
        let block = ((array + 8 * *tls_index as usize) as *const usize).read();
        if block == 0 {
            return None;
        }
        let flags = ((block + v.thread_flags) as *const u32).read_unaligned();
        let index = ((base + v.index[usize::from(flags & v.thread_mask != 0)]) as *const i32).read_volatile();
        if !(0..16).contains(&index) {
            return None;
        }
        let record = base + v.table + index as usize * v.record;
        let matrix = ((record + v.camera) as *const [[f32; 4]; 4]).read_volatile();
        let [near, far, fov_degrees, aspect] = ((record + v.perspective) as *const [f32; 4]).read_volatile();
        Some(kelvaroq_hle::dlssfg::Camera { matrix, near, far, fov_degrees, aspect })
    }
}

pub fn camera_source(blake3_hex: &str, base: usize) -> bool {
    let Some(viewports) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.viewports) else {
        return false;
    };
    let Some(tls_index) = kelvaroq_loader::title_tls_index() else {
        return false;
    };
    let _ = VIEWPORTS.set((viewports, base, tls_index));
    kelvaroq_hle::dlssfg::set_camera_source(camera);
    true
}

static SEEN_VIEWPORTS: std::sync::OnceLock<(kelvaroq_game::hooks::FrameViewports, usize)> = std::sync::OnceLock::new();

pub fn teleport_source(blake3_hex: &str, base: usize) -> bool {
    let Some(viewports) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.viewports) else {
        return false;
    };
    let _ = SEEN_VIEWPORTS.set((viewports, base));
    kelvaroq_hle::diag::teleport::set_position_source(camera_seen);
    true
}

fn camera_seen() -> Option<kelvaroq_hle::diag::teleport::CameraSample> {
    let (v, base) = SEEN_VIEWPORTS.get()?;
    unsafe {
        let index = ((base + v.index[1]) as *const i32).read_volatile();
        if !(0..16).contains(&index) {
            return None;
        }
        let record = base + v.table + index as usize * v.record;
        let matrix = ((record + v.camera) as *const [[f32; 4]; 4]).read_volatile();
        let [_, _, fov_degrees, _] = ((record + v.perspective) as *const [f32; 4]).read_volatile();
        let [x, y, z, _] = matrix[3];
        Some(kelvaroq_hle::diag::teleport::CameraSample { position: [x, y, z], fov_degrees })
    }
}

static FSR_RENDER_SIZE: AtomicUsize = AtomicUsize::new(0);

static RESET_SIZES: AtomicUsize = AtomicUsize::new(0);

extern "system" fn reset_sizes() {
    kelvaroq_hle::settings::quality_reset();
    kelvaroq_hle::dlss::resetting();
    let original: extern "system" fn() = unsafe { std::mem::transmute(RESET_SIZES.load(Ordering::Acquire)) };
    original()
}

pub fn renderer_reset(base: usize, mode: &kelvaroq_game::hooks::UpscalerChoice, live: bool) {
    let f = &mode.reset_sizes;
    let entry = reset_sizes as *const () as usize;
    match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, entry, &RESET_SIZES) } {
        Ok(()) => {
            if live {
                kelvaroq_hle::dlss::reset_hooked(base + mode.reset_request);
            }
            frame_sizes::install(base, &mode.frame_sizes, live);
            tracing::debug!(live, "hook: frame_reset_cb_output_render_size at title+{:#x}", f.rva);
        }
        Err(e) => tracing::warn!(
            "upscaler: frame_reset_cb_output_render_size at title+{:#x} not placed: {e}", f.rva
        ),
    }
}

extern "system" fn fsr_render_size(fsr: usize, width: *mut i32, height: *mut i32, out_width: i32, out_height: i32) -> i32 {
    type Original = extern "system" fn(usize, *mut i32, *mut i32, i32, i32) -> i32;
    let original: Original = unsafe { std::mem::transmute(FSR_RENDER_SIZE.load(Ordering::Acquire)) };
    original(fsr, width, height, out_width, out_height);
    let (w, h) = kelvaroq_hle::dlss::render_size(out_width, out_height);
    unsafe {
        width.write(w);
        height.write(h);
    }
    h
}

pub fn upscaler_mode(base: usize, mode: &kelvaroq_game::hooks::UpscalerChoice) -> bool {
    UPSCALER_CAPS.store(base + mode.caps, Ordering::Relaxed);
    let f = &mode.render_size;
    let entry = fsr_render_size as *const () as usize;
    match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, entry, &FSR_RENDER_SIZE) } {
        Ok(()) => tracing::debug!(
            "hook: frame_upscaler_fsr_render_size at title+{:#x} (KELVAROQ_UPSCALER): the settings' part of the output size",
            f.rva
        ),
        Err(e) => {
            println!("dlss           not used: frame_upscaler_fsr_render_size at title+{:#x} not placed: {e}", f.rva);
            kelvaroq_hle::dlss::not_used("a hook of the title's upscaler was not placed");
            return false;
        }
    }
    let f = &mode.pick;
    let entry = upscaler_mode_picked as *const () as usize;
    match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, entry, &PICK_MODE) } {
        Ok(()) => {
            tracing::debug!(
                "hook: frame_upscaler_pick_mode at title+{:#x} (KELVAROQ_UPSCALER): the FidelityFX path, answered by DLSS or FSR",
                f.rva
            );
            renderer_reset(base, mode, true);
            true
        }
        Err(e) => {
            println!("dlss           not used: frame_upscaler_pick_mode at title+{:#x} not placed: {e}", f.rva);
            kelvaroq_hle::dlss::not_used("a hook of the title's upscaler was not placed");
            false
        }
    }
}

static BVH_ALLOC: AtomicUsize = AtomicUsize::new(0);
static BVH_FREE: AtomicUsize = AtomicUsize::new(0);

extern "system" fn bvh_alloc(size: u64) -> u64 {
    kelvaroq_hle::bvh::structure_block(size, |size| {
        let original: extern "system" fn(u64) -> u64 =
            unsafe { std::mem::transmute(BVH_ALLOC.load(Ordering::Acquire)) };
        original(size)
    })
}

extern "system" fn bvh_freed(memory: u64) -> u64 {
    if !kelvaroq_hle::bvh::structure_freed(memory) {
        return 0;
    }
    let original: extern "system" fn(u64) -> u64 = unsafe { std::mem::transmute(BVH_FREE.load(Ordering::Acquire)) };
    original(memory)
}

pub fn bvh_memory(blake3_hex: &str, base: usize) -> bool {
    let hooks = kelvaroq_game::hooks::find_build_hooks(blake3_hex);
    let (Some(alloc), Some(free), Some(arena)) =
        (hooks.and_then(|h| h.bvh_alloc), hooks.and_then(|h| h.bvh_free), hooks.and_then(|h| h.bvh_arena))
    else {
        tracing::warn!("hook: none for this build (xmem_alloc_wc_256_or_break, xmem_free_bvh, g_mem_bvh_arena_q)");
        return false;
    };
    let differs = [("xmem_alloc_wc_256_or_break", alloc), ("xmem_free_bvh", free)]
        .into_iter()
        .find(|(_, f)| unsafe { std::slice::from_raw_parts((base + f.rva) as *const u8, f.entry.len()) } != f.entry);
    if let Some((name, f)) = differs {
        tracing::warn!("hook: {name} at title+{:#x} is not the code the table names", f.rva);
        return false;
    }
    kelvaroq_hle::bvh::arena_at(base + arena, hooks.and_then(|h| h.bvh_alloc_fail).map(|rva| base + rva));
    let placed = [
        ("xmem_alloc_wc_256_or_break", alloc, bvh_alloc as *const () as usize, &BVH_ALLOC),
        ("xmem_free_bvh", free, bvh_freed as *const () as usize, &BVH_FREE),
    ];
    for (name, f, hook, original) in placed {
        match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (host ray tracing)", f.rva),
            Err(e) => {
                tracing::warn!("hook: {name} at title+{:#x} not placed: {e}", f.rva);
                return false;
            }
        }
    }
    true
}

static VIEW_POOL_FREE: AtomicUsize = AtomicUsize::new(0);

extern "system" fn view_pool_freed(slot: u64) -> u64 {
    kelvaroq_hle::view_slot_freeing(slot);
    kelvaroq_hle::slotfree::defer(slot);
    kelvaroq_hle::view_slot_freed(slot);
    0
}

pub fn view_pool_free(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "a freed view slot is found by the sweep of the buffer views picked by index";
    let Some(f) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.view_pool_free) else {
        tracing::warn!("hook: none for this build (desc_view_pool_free): {WITHOUT}");
        return;
    };
    match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, view_pool_freed as *const () as usize, &VIEW_POOL_FREE) } {
        Ok(()) => {
            kelvaroq_hle::slotfree::placed(VIEW_POOL_FREE.load(Ordering::Acquire));
            tracing::debug!("hook: desc_view_pool_free at title+{:#x} (freed view slots, held back from the pool)", f.rva);
        }
        Err(e) => tracing::warn!("hook: desc_view_pool_free at title+{:#x} not placed: {e}; {WITHOUT}", f.rva),
    }
}

extern "system" fn stream_band(d2: f32, thresholds: *const f32, n: u32, scale: f32) -> u32 {
    let x = d2 * scale;
    let i = if n == 0 {
        0
    } else {
        let thresholds = unsafe { std::slice::from_raw_parts(thresholds, n as usize) };
        thresholds.iter().position(|&t| t > x).unwrap_or(n as usize)
    };
    let band = 3u32.saturating_sub(i as u32);
    band.saturating_sub(kelvaroq_hle::memory::card_budget::texture_drop_at(band))
}

pub fn stream_band_choice(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "the texture detail option does nothing";
    let Some(f) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.stream_band) else {
        tracing::warn!("hook: none for this build (tex_stream_band_from_thresholds): {WITHOUT}");
        return;
    };
    match unsafe { kelvaroq_loader::replace(base + f.rva, f.entry, stream_band as *const () as usize) } {
        Ok(()) => {
            kelvaroq_hle::memory::card_budget::texture_drop_placed();
            tracing::debug!("hook: tex_stream_band_from_thresholds at title+{:#x} replaced (texture detail)", f.rva);
        }
        Err(e) => tracing::warn!("hook: tex_stream_band_from_thresholds at title+{:#x} not replaced: {e}; {WITHOUT}", f.rva),
    }
}

static SETTINGS_APPLY: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "diagnostics")]
static SETTINGS_UPDATE: AtomicUsize = AtomicUsize::new(0);
static SETTINGS_ASK: AtomicUsize = AtomicUsize::new(0);

extern "system" fn settings_applied(manager: usize, settings: usize, flag: u32) -> u64 {
    unsafe { kelvaroq_hle::settings::applying(settings as *mut u8) };
    let original: extern "system" fn(usize, usize, u32) -> u64 =
        unsafe { std::mem::transmute(SETTINGS_APPLY.load(Ordering::Acquire)) };
    original(manager, settings, flag)
}

#[cfg(feature = "diagnostics")]
extern "system" fn settings_updated(manager: usize) -> u64 {
    unsafe { kelvaroq_hle::settings::updating(manager) };
    let original: extern "system" fn(usize) -> u64 = unsafe { std::mem::transmute(SETTINGS_UPDATE.load(Ordering::Acquire)) };
    original(manager)
}

extern "system" fn settings_asked(manager: usize) -> u64 {
    unsafe { kelvaroq_hle::settings::asking(manager) };
    let original: extern "system" fn(usize) -> u64 = unsafe { std::mem::transmute(SETTINGS_ASK.load(Ordering::Acquire)) };
    original(manager)
}

static RAIN_PREPARE: AtomicUsize = AtomicUsize::new(0);

extern "system" fn rain_collision_prepared(phase: usize) -> u64 {
    let original: extern "system" fn(usize) -> u64 = unsafe { std::mem::transmute(RAIN_PREPARE.load(Ordering::Acquire)) };
    let result = original(phase);
    unsafe { kelvaroq_hle::rainrange::prepared(phase) };
    result
}

extern "system" fn rain_height_range_read() -> usize {
    kelvaroq_hle::rainrange::read()
}

pub fn rain_height_range(blake3_hex: &str, base: usize) {
    const WITHOUT: &str = "the height map's build reads the range as the tick leaves it (heights off for a frame when it changes)";
    let Some(r) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.rain_height_range.as_ref()) else {
        tracing::warn!("hook: none for this build (rain height range): {WITHOUT}");
        return;
    };
    for site in &r.reads {
        if unsafe { std::slice::from_raw_parts((base + site.rva) as *const u8, 5) } != site.bytes {
            tracing::warn!("hook: the height map build's call at title+{:#x} is not the code the table names: {WITHOUT}", site.rva);
            return;
        }
    }
    kelvaroq_hle::rainrange::hooked(r);
    let f = &r.prepare;
    match unsafe {
        kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, rain_collision_prepared as *const () as usize, &RAIN_PREPARE)
    } {
        Ok(()) => tracing::debug!("hook: pass_rain_collision_render_prepare_q at title+{:#x} (the height range copied with the view)", f.rva),
        Err(e) => {
            tracing::warn!("hook: pass_rain_collision_render_prepare_q at title+{:#x} not placed: {e}; {WITHOUT}", f.rva);
            return;
        }
    }
    for site in &r.reads {
        match unsafe { kelvaroq_loader::call_site(base + site.rva, &site.bytes, rain_height_range_read as *const () as usize) } {
            Ok(()) => tracing::debug!("hook: the height map build's call at title+{:#x} reads the copied height range", site.rva),
            Err(e) => panic!(
                "the height map build's call at title+{:#x} not changed after it was compared: {e}; its two reads would \
                 be of different ranges",
                site.rva
            ),
        }
    }
}

pub fn settings(blake3_hex: &str, base: usize) {
    let Some(m) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.settings.as_ref()) else {
        tracing::warn!("hook: none for this build (frame_settings_mgr_apply): the title's settings are not changed");
        return;
    };
    let f = &m.apply;
    match unsafe {
        kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, settings_applied as *const () as usize, &SETTINGS_APPLY)
    } {
        Ok(()) => tracing::debug!("hook: frame_settings_mgr_apply at title+{:#x} (settings)", f.rva),
        Err(e) => {
            tracing::warn!("settings: frame_settings_mgr_apply at title+{:#x} not placed: {e}; the title's settings are not changed", f.rva);
            return;
        }
    }
    let f = &m.needs_update;
    let live = match unsafe {
        kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, settings_asked as *const () as usize, &SETTINGS_ASK)
    } {
        Ok(()) => {
            tracing::debug!("hook: frame_settings_mgr_needs_update at title+{:#x} (settings changed while the title runs)", f.rva);
            true
        }
        Err(e) => {
            tracing::warn!("settings: frame_settings_mgr_needs_update at title+{:#x} not placed: {e}; every change waits for the next start", f.rva);
            false
        }
    };
    #[cfg(feature = "diagnostics")]
    {
        let f = &m.update;
        match unsafe {
            kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, settings_updated as *const () as usize, &SETTINGS_UPDATE)
        } {
            Ok(()) => tracing::debug!("hook: frame_settings_mgr_update at title+{:#x} (counted)", f.rva),
            Err(e) => tracing::debug!("settings: frame_settings_mgr_update at title+{:#x} not placed: {e}; its calls are not counted", f.rva),
        }
    }
    kelvaroq_hle::settings::hooked(m, live);
    kelvaroq_hle::settings::world_lod_at(base + m.world_lod_scale);
}

#[cfg(feature = "diagnostics")]
static MIP_COUNTS: [AtomicUsize; 7] = [const { AtomicUsize::new(0) }; 7];

#[cfg(feature = "diagnostics")]
unsafe fn mip_original<F: Copy>(i: usize) -> F {
    let at = MIP_COUNTS[i].load(Ordering::Acquire);
    unsafe { std::mem::transmute_copy(&at) }
}

#[cfg(feature = "diagnostics")]
extern "system" fn mip_add_entry(job: u64, texinfo: u64, target: u64, prio: u64) -> u64 {
    use kelvaroq_hle::textures::events::mips;
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 = unsafe { mip_original(0) };
    let queued = mips::queued(texinfo as usize);
    let outcome = original(job, texinfo, target, prio);
    mips::asked(texinfo as usize, target as u8, queued, outcome as u32);
    outcome
}

#[cfg(feature = "diagnostics")]
extern "system" fn mip_eligible(class: u64, slot: u64, job: u64, target: u64, force: u64) -> u64 {
    let original: extern "system" fn(u64, u64, u64, u64, u64) -> u64 = unsafe { mip_original(1) };
    let result = original(class, slot, job, target, force);
    kelvaroq_hle::textures::events::mips::eligible(
        class as u32,
        slot as u16,
        job as usize,
        target as u8,
        force as u8 != 0,
        result as u8 != 0,
    );
    result
}

#[cfg(feature = "diagnostics")]
extern "system" fn mip_lower_caps(saved: u64, shortfall: u64, lo: u64, hi: u64) -> u64 {
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 = unsafe { mip_original(2) };
    let read = || {
        if saved == 0 {
            return 0;
        }
        unsafe { (saved as *const i64).read_unaligned() }
    };
    let before = read();
    let result = original(saved, shortfall, lo, hi);
    kelvaroq_hle::textures::events::mips::lowered(shortfall as i64, read().wrapping_sub(before));
    result
}

#[cfg(feature = "diagnostics")]
extern "system" fn mip_expire(map: u64) -> u64 {
    let original: extern "system" fn(u64) -> u64 = unsafe { mip_original(3) };
    kelvaroq_hle::textures::events::mips::expiring(true);
    let result = original(map);
    kelvaroq_hle::textures::events::mips::expiring(false);
    result
}

#[cfg(feature = "diagnostics")]
extern "system" fn mip_release(handle: u64) -> u64 {
    let original: extern "system" fn(u64) -> u64 = unsafe { mip_original(4) };
    if handle != 0 && unsafe { (handle as *const u32).read_unaligned() } & 0x1FFF_FFFF != 0 {
        kelvaroq_hle::textures::events::mips::released();
    }
    original(handle)
}

#[cfg(feature = "diagnostics")]
extern "system" fn mip_record_init(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64) -> u64 {
    let original: extern "system" fn(u64, u64, u64, u64, u64, u64, u64) -> u64 = unsafe { mip_original(5) };
    kelvaroq_hle::textures::events::mips::record_made();
    original(a, b, c, d, e, f, g)
}

#[cfg(feature = "diagnostics")]
extern "system" fn mip_set_band(owner: u64, band: u64) -> u64 {
    let original: extern "system" fn(u64, u64) -> u64 = unsafe { mip_original(6) };
    let old = if owner != 0 { (unsafe { (owner as *const u8).add(13).read() } >> 4) & 7 } else { 4 };
    kelvaroq_hle::textures::events::mips::band_set(old, band as u8);
    original(owner, band)
}

#[cfg(feature = "diagnostics")]
pub fn mip_counts(blake3_hex: &str, base: usize) {
    let Some(m) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.mip_counts) else {
        tracing::debug!("hook: none for this build (mip counts): mip slots are not followed");
        return;
    };
    kelvaroq_hle::textures::events::mips::hooked(kelvaroq_hle::textures::events::mips::Globals {
        slots: base + m.slots,
        classes: base + m.classes,
        limits: base + m.limits,
        starved: base + m.starved,
        pressure: base + m.pressure,
        reserve: base + m.reserve,
        used: base + m.used,
        budget: base + m.budget,
        step: base + m.step,
        view: base + m.view,
        scales: base + m.scales,
        mip_bias: base + m.mip_bias,
        motion: base + m.motion,
    });
    let detours: [(&str, &kelvaroq_game::hooks::GuestFunction, usize); 7] = [
        ("tex_mip_job_add_entry_q", &m.add_entry, mip_add_entry as *const () as usize),
        ("tex_mip_request_eligible_q", &m.eligible, mip_eligible as *const () as usize),
        ("tex_stream_budget_lower_caps", &m.lower_caps, mip_lower_caps as *const () as usize),
        ("tex_stream_records_expire_q", &m.expire, mip_expire as *const () as usize),
        ("tex_stream_handle_release", &m.release, mip_release as *const () as usize),
        ("tex_stream_record_init_q", &m.record_init, mip_record_init as *const () as usize),
        ("tex_stream_owner_set_band", &m.set_band, mip_set_band as *const () as usize),
    ];
    for (i, (name, f, hook)) in detours.into_iter().enumerate() {
        match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, &MIP_COUNTS[i]) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (mip counts)", f.rva),
            Err(e) => tracing::debug!("hook: {name} at title+{:#x} not placed: {e} (mip counts)", f.rva),
        }
    }
}

static WRITEBACK: AtomicUsize = AtomicUsize::new(0);
static VIDEO_FIELDS: [AtomicUsize; 9] = [const { AtomicUsize::new(0) }; 9];

extern "system" fn planes_written_back(player: u64, b: u64, c: u64, d: u64) -> u64 {
    use kelvaroq_hle::textures::events::VideoSkip;
    let original: extern "system" fn(u64, u64, u64, u64) -> u64 =
        unsafe { std::mem::transmute(WRITEBACK.load(Ordering::Acquire)) };
    let result = original(player, b, c, d);
    let field = |i: usize| VIDEO_FIELDS[i].load(Ordering::Relaxed);
    let [no_textures_at, state_at, playing, set_at, sets_at, set_stride, plane_stride, sets, planes] =
        std::array::from_fn(field);
    let p = player as *const u8;
    if p.is_null() {
        return result;
    }
    let (no_textures, state) = unsafe { (p.add(no_textures_at).read(), p.add(state_at).read()) };
    if no_textures != 0 {
        kelvaroq_hle::textures::events::video_skipped(VideoSkip::NoTextures);
        return result;
    }
    if usize::from(state) != playing {
        kelvaroq_hle::textures::events::video_skipped(VideoSkip::NotPlaying);
        return result;
    }
    let set = unsafe { p.add(set_at).cast::<u32>().read_unaligned() };
    if set as usize >= sets {
        kelvaroq_hle::textures::events::video_skipped(VideoSkip::SetIndex);
        return result;
    }
    let mut present = Vec::with_capacity(planes);
    for plane in 0..planes {
        let (buffer, allocate) = unsafe {
            let at = p.add(sets_at + set_stride * set as usize + plane_stride * plane);
            (at.cast::<u64>().read_unaligned(), at.add(8).cast::<u32>().read_unaligned())
        };
        if allocate != 0 && buffer != 0 {
            present.push((plane as u32, buffer as usize));
        }
    }
    kelvaroq_hle::textures::events::video_written(pager_windows(), player as usize, set, &present);
    result
}

pub fn video_planes(blake3_hex: &str, base: usize) {
    let Some(v) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.video_planes) else {
        tracing::warn!("hook: none for this build (video planes): video planes get no statement of their write-back (texture events)");
        return;
    };
    if WINDOW_GLOBALS[0].load(Ordering::Relaxed) == 0 {
        tracing::warn!(
            "hook: tex_bink_writeback_frame_planes not placed: the pager's windows are not known; video \
             planes get no statement of their write-back (texture events)"
        );
        return;
    }
    let fields = [
        v.no_textures_at,
        v.state_at,
        usize::from(v.playing),
        v.set_at,
        v.sets_at,
        v.set_stride,
        v.plane_stride,
        v.sets as usize,
        v.planes as usize,
    ];
    for (slot, value) in VIDEO_FIELDS.iter().zip(fields) {
        slot.store(value, Ordering::Relaxed);
    }
    let f = &v.writeback;
    match unsafe {
        kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, planes_written_back as *const () as usize, &WRITEBACK)
    } {
        Ok(()) => tracing::debug!("hook: tex_bink_writeback_frame_planes at title+{:#x} (texture events)", f.rva),
        Err(e) => tracing::warn!(
            "hook: tex_bink_writeback_frame_planes at title+{:#x} not placed: {e}; video planes get no \
             statement of their write-back (texture events)",
            f.rva
        ),
    }
}

#[cfg(feature = "diagnostics")]
static LINE_PLAY: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "diagnostics")]
static PREPARE_SOUND: AtomicUsize = AtomicUsize::new(0);
#[cfg(feature = "diagnostics")]
static PREPARE_WITH_DSP: AtomicUsize = AtomicUsize::new(0);

#[cfg(feature = "diagnostics")]
fn title_str(at: usize) -> String {
    if at == 0 {
        return "-".into();
    }
    let bytes = (0..96).map(|i| unsafe { ((at + i) as *const u8).read() }).take_while(|&b| b != 0);
    String::from_utf8_lossy(&bytes.collect::<Vec<_>>()).into_owned()
}

#[cfg(feature = "diagnostics")]
extern "system" fn speech_line_play(line: usize, params: usize) -> u64 {
    let original: extern "system" fn(usize, usize) -> u64 = unsafe { std::mem::transmute(LINE_PLAY.load(Ordering::Acquire)) };
    let ((context, other, kind), route, player) = unsafe {
        let desc = ((line + 48) as *const usize).read();
        let names = if desc == 0 {
            ("-".to_string(), "-".to_string(), u32::MAX)
        } else {
            (
                title_str((desc as *const usize).read()),
                title_str(((desc + 8) as *const usize).read()),
                ((desc + 16) as *const u32).read(),
            )
        };
        (names, ((params + 96) as *const u32).read(), ((params + 404) as *const u8).read())
    };
    let result = original(line, params);
    let (sound, owner) = unsafe {
        let sound = ((line + 24) as *const usize).read();
        let live = sound != 0 && ((sound + 532) as *const u32).read() != 6;
        (sound, if live { ((sound + 456) as *const usize).read() } else { 0 })
    };
    tracing::debug!(
        %context,
        %other,
        volume_type = kind,
        route = format_args!("{route:#010x}"),
        player,
        played = result as u8,
        sound = format_args!("{sound:#x}"),
        owner = format_args!("{owner:#x}"),
        "speech line"
    );
    result
}

#[cfg(feature = "diagnostics")]
fn speech_prepared(which: &'static str, owner: usize, slot: usize, result: u32) {
    static LAST: std::sync::Mutex<Option<std::collections::HashMap<(&'static str, usize), u32>>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let before = last.get_or_insert_with(Default::default).insert((which, owner), result);
    if before != Some(result) {
        tracing::debug!(
            owner = format_args!("{owner:#x}"),
            slot = format_args!("{slot:#x}"),
            before = ?before,
            result,
            "speech {which}: result changed (0 ready, 1 pending, 2 failed)"
        );
    }
}

#[cfg(feature = "diagnostics")]
extern "system" fn speech_prepare_sound(owner: usize, slot: usize, a3: usize) -> u64 {
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { std::mem::transmute(PREPARE_SOUND.load(Ordering::Acquire)) };
    let result = original(owner, slot, a3);
    speech_prepared("prepare", owner, slot, result as u32);
    result
}

#[cfg(feature = "diagnostics")]
extern "system" fn speech_prepare_with_dsp(owner: usize, slot: usize, a3: usize) -> u64 {
    let original: extern "system" fn(usize, usize, usize) -> u64 = unsafe { std::mem::transmute(PREPARE_WITH_DSP.load(Ordering::Acquire)) };
    let result = original(owner, slot, a3);
    speech_prepared("prepare with DSP presets", owner, slot, result as u32);
    result
}

#[cfg(feature = "diagnostics")]
pub fn speech(blake3_hex: &str, base: usize) {
    let Some(s) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.speech) else {
        tracing::warn!("hook: none for this build (speech): no speech lines are logged");
        return;
    };
    let hooks: [(&str, kelvaroq_game::hooks::GuestFunction, usize, &AtomicUsize); 3] = [
        ("aud_speech_line_play_q", s.line_play, speech_line_play as *const () as usize, &LINE_PLAY),
        ("aud_speech_prepare_sound_q", s.prepare_sound, speech_prepare_sound as *const () as usize, &PREPARE_SOUND),
        ("aud_speech_prepare_with_dsp_q", s.prepare_with_dsp, speech_prepare_with_dsp as *const () as usize, &PREPARE_WITH_DSP),
    ];
    for (name, f, hook, original) in hooks {
        match unsafe { kelvaroq_loader::detour(base + f.rva, f.entry, f.rip_relative, hook, original) } {
            Ok(()) => tracing::debug!("hook: {name} at title+{:#x} (speech lines)", f.rva),
            Err(e) => tracing::warn!("hook: {name} at title+{:#x} not placed: {e} (speech lines)", f.rva),
        }
    }
}
