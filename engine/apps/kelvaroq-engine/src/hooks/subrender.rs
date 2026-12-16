// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use kelvaroq_game::subrender::{Act, By, ElementFill, RecordingThreadPatch, ThreadTable};

mod phases;
mod side_tables;

const BUILT: usize = 5;

struct ThreadLayout {
    table: &'static RecordingThreadPatch,
    base: usize,
    homes: Vec<usize>,
    added: &'static [u8],
}

static THREAD_LAYOUT: OnceLock<ThreadLayout> = OnceLock::new();

fn entry_index(by: By, k: usize, index: u8) -> usize {
    match by {
        By::Slot => index as usize + 1,
        By::Worker => index as usize,
        By::Thread | By::Rank => BUILT + k,
    }
}

fn entry_counts(by: By, highest: u8) -> (usize, usize) {
    match by {
        By::Slot => (BUILT + 1, highest as usize + 2),
        By::Worker => (BUILT, highest as usize + 1),
        By::Thread | By::Rank => (BUILT, 16),
    }
}

fn relocated_size(t: &ThreadTable, highest: u8) -> usize {
    let (built, all) = entry_counts(t.by, highest);
    t.len - built * t.stride + all * t.stride
}

impl ThreadLayout {
    fn for_each_extra_entry(&self, i: usize, mut each: impl FnMut(usize, usize)) {
        let t = &self.table.tables[i];
        let (built, _) = entry_counts(t.by, 0);
        for &row in t.rows {
            let first = self.homes[i] + row;
            for (k, &index) in self.added.iter().enumerate() {
                each(first + entry_index(t.by, k, index) * t.stride, first + (built - 1) * t.stride);
            }
        }
    }
}

extern "C" fn find_slot_cell(entry: usize, slot: usize, kind: usize) -> *const AtomicU64 {
    let at = ((slot - BUILT) * 2 + kind).min(5);
    &side_tables::slot_cells(entry)[at]
}

fn clear_slot_cells(entry: usize, _: usize) {
    for cell in side_tables::made_slot_cells(entry).into_iter().flatten() {
        cell.store(0, Ordering::Relaxed);
    }
}

extern "C" fn copy_depth_view(row: usize, scaled: usize, index: usize) -> usize {
    let view = side_tables::depth_view((row, scaled >> 4, index));
    unsafe {
        let first = *((*(row as *const usize) + index * 8) as *const usize);
        std::ptr::copy_nonoverlapping(first as *const u8, view as *mut u8, 32);
    }
    view
}

unsafe extern "C" {
    fn kelvaroq_shadow_view_r12();
    fn kelvaroq_shadow_view_r15();
    fn kelvaroq_track_load_first();
    fn kelvaroq_track_store_first();
    fn kelvaroq_track_clear_second();
    fn kelvaroq_track_load_second();
    fn kelvaroq_track_store_second();
    fn kelvaroq_track_clear_first();
}

std::arch::global_asm!(
    "
    .globl kelvaroq_track_cell
kelvaroq_track_cell:
    pushfq
    push rbp
    mov rbp, rsp
    push rcx
    push rdx
    push r8
    push r9
    push r10
    push r11
    lea rsp, [rsp - 0x80]
    and rsp, -16
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    movups [rsp + 0x60], xmm4
    movups [rsp + 0x70], xmm5
    mov rcx, [rbp + 40]
    mov rdx, [rbp + 32]
    mov r8, [rbp + 24]
    call {cell}
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    movups xmm4, [rsp + 0x60]
    movups xmm5, [rsp + 0x70]
    lea rsp, [rbp - 48]
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdx
    pop rcx
    pop rbp
    popfq
    ret

    .globl kelvaroq_shadow_view
kelvaroq_shadow_view:
    pushfq
    push rbp
    mov rbp, rsp
    push rcx
    push rdx
    push r8
    push r9
    push r10
    push r11
    lea rsp, [rsp - 0x80]
    and rsp, -16
    movups [rsp + 0x20], xmm0
    movups [rsp + 0x30], xmm1
    movups [rsp + 0x40], xmm2
    movups [rsp + 0x50], xmm3
    movups [rsp + 0x60], xmm4
    movups [rsp + 0x70], xmm5
    mov rcx, [rbp + 40]
    mov rdx, [rbp + 32]
    mov r8, [rbp + 24]
    call {view}
    movups xmm0, [rsp + 0x20]
    movups xmm1, [rsp + 0x30]
    movups xmm2, [rsp + 0x40]
    movups xmm3, [rsp + 0x50]
    movups xmm4, [rsp + 0x60]
    movups xmm5, [rsp + 0x70]
    lea rsp, [rbp - 48]
    pop r11
    pop r10
    pop r9
    pop r8
    pop rdx
    pop rcx
    pop rbp
    popfq
    ret

    .globl kelvaroq_shadow_view_r12
kelvaroq_shadow_view_r12:
    pushfq
    cmp eax, 80
    jae 1f
    mov rax, [rax + rdx]
    mov r12, [rax + rcx*8]
    popfq
    ret
1:  push rdx
    push rax
    push rcx
    call kelvaroq_shadow_view
    lea rsp, [rsp + 24]
    mov r12, rax
    popfq
    ret

    .globl kelvaroq_shadow_view_r15
kelvaroq_shadow_view_r15:
    pushfq
    cmp eax, 80
    jae 1f
    mov rax, [rax + rdx]
    mov r15, [rax + rcx*8]
    popfq
    ret
1:  push rdx
    push rax
    push rcx
    call kelvaroq_shadow_view
    lea rsp, [rsp + 24]
    mov r15, rax
    popfq
    ret

    .globl kelvaroq_track_load_first
kelvaroq_track_load_first:
    cmp edi, 5
    jae 1f
    mov r12, [r13 + rdi*8]
    ret
1:  push rax
    push r13
    push rdi
    push 0
    call kelvaroq_track_cell
    lea rsp, [rsp + 24]
    mov r12, [rax]
    pop rax
    ret

    .globl kelvaroq_track_store_first
kelvaroq_track_store_first:
    cmp edi, 5
    jae 1f
    mov [r13 + rdi*8], r12
    ret
1:  push rax
    push r13
    push rdi
    push 0
    call kelvaroq_track_cell
    lea rsp, [rsp + 24]
    mov [rax], r12
    pop rax
    ret

    .globl kelvaroq_track_clear_second
kelvaroq_track_clear_second:
    pushfq
    cmp edi, 5
    jae 1f
    mov qword ptr [r13 + rdi*8 + 0x28], 0
    popfq
    ret
1:  push rax
    push r13
    push rdi
    push 1
    call kelvaroq_track_cell
    lea rsp, [rsp + 24]
    mov qword ptr [rax], 0
    pop rax
    popfq
    ret

    .globl kelvaroq_track_load_second
kelvaroq_track_load_second:
    cmp r12d, 5
    jae 1f
    mov rbx, [r14 + r12*8 + 0x28]
    ret
1:  push rax
    push r14
    push r12
    push 1
    call kelvaroq_track_cell
    lea rsp, [rsp + 24]
    mov rbx, [rax]
    pop rax
    ret

    .globl kelvaroq_track_store_second
kelvaroq_track_store_second:
    cmp r12d, 5
    jae 1f
    mov [r14 + r12*8 + 0x28], rbx
    ret
1:  push rax
    push r14
    push r12
    push 1
    call kelvaroq_track_cell
    lea rsp, [rsp + 24]
    mov [rax], rbx
    pop rax
    ret

    .globl kelvaroq_track_clear_first
kelvaroq_track_clear_first:
    pushfq
    cmp r12d, 5
    jae 1f
    mov qword ptr [r14 + r12*8], 0
    popfq
    ret
1:  push rax
    push r14
    push r12
    push 0
    call kelvaroq_track_cell
    lea rsp, [rsp + 24]
    mov qword ptr [rax], 0
    pop rax
    popfq
    ret
    ",
    cell = sym find_slot_cell,
    view = sym copy_depth_view,
);

static RENDER_PHASES_ENTRY: AtomicUsize = AtomicUsize::new(0);

extern "system" fn ready_extra_threads(list: usize, b: usize, c: usize, d: usize) -> u64 {
    static READY_ONCE: std::sync::Once = std::sync::Once::new();
    READY_ONCE.call_once(|| {
        let Some(live) = THREAD_LAYOUT.get() else { return };
        let s = live.table;
        for (i, t) in s.tables.iter().enumerate() {
            if t.fill == ElementFill::Copy {
                live.for_each_extra_entry(i, |element, last| unsafe {
                    std::ptr::copy_nonoverlapping(last as *const u8, element as *mut u8, t.stride);
                    for &at in t.fix {
                        let pointer = (element + at) as *mut usize;
                        if let Some(inside) = pointer.read().checked_sub(last).filter(|&inside| inside < t.stride) {
                            pointer.write(element + inside);
                        }
                    }
                });
            }
        }
        let create: extern "system" fn(u32) -> usize = unsafe { std::mem::transmute(live.base + s.semaphore_create) };
        live.for_each_extra_entry(s.wait_semaphores, |element, _| unsafe { (element as *mut usize).write(create(0)) });
        kelvaroq_loader::replay_for(live.added);
    });
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(RENDER_PHASES_ENTRY.load(Ordering::Acquire)) };
    let result = original(list, b, c, d);
    phases::set_held_wakes();
    result
}

fn detour_phases_start(s: &RecordingThreadPatch, base: usize) -> bool {
    let rva = s.run_phases;
    let Some(end) = unsafe { kelvaroq_loader::function_ends(base, &[rva as u32]) }[0] else {
        tracing::warn!("render phases: no function at title+{rva:#x}");
        return false;
    };
    let hook = ready_extra_threads as *const () as usize;
    let (start, end) = (base + rva, base + end as usize);
    match unsafe { kelvaroq_loader::detour_found(start, end, hook, &RENDER_PHASES_ENTRY) } {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!("render phases: title+{rva:#x} not detoured: {e}");
            false
        }
    }
}

static RESET_ENTRY: AtomicUsize = AtomicUsize::new(0);

extern "system" fn reset(a: usize, b: usize, c: usize, d: usize) -> u64 {
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(RESET_ENTRY.load(Ordering::Acquire)) };
    let result = original(a, b, c, d);
    if let Some(live) = THREAD_LAYOUT.get() {
        let i = live.table.reset.1;
        let stride = live.table.tables[i].stride;
        live.for_each_extra_entry(i, |element, _| unsafe { std::ptr::write_bytes(element as *mut u8, 0xFF, stride) });
    }
    result
}

fn fill_extra_entries(first: usize, k: usize) {
    let Some(live) = THREAD_LAYOUT.get() else { return };
    let built = &live.table.built[k];
    let (count, _) = entry_counts(built.by, 0);
    let rel = i32::from_le_bytes([built.call.bytes[1], built.call.bytes[2], built.call.bytes[3], built.call.bytes[4]]);
    let callee = (live.base + built.call.rva + 5).wrapping_add_signed(rel as isize);
    for &row in built.rows {
        let last = first.wrapping_add_signed(row);
        for (k, &index) in live.added.iter().enumerate() {
            let added = match built.into {
                Some(table) => live.homes[table] + entry_index(built.by, k, index) * built.stride,
                None => last + (entry_index(built.by, k, index) - (count - 1)) * built.stride,
            };
            unsafe {
                match built.act {
                    Act::Call => {
                        let call: extern "system" fn(usize) -> usize = std::mem::transmute(callee);
                        call(added);
                    }
                    Act::Copy => std::ptr::copy_nonoverlapping(last as *const u8, added as *mut u8, built.stride),
                }
            }
        }
    }
}

static VIEWPORT_MAKER_ENTRY: AtomicUsize = AtomicUsize::new(0);
static VIEWPORT_REFRESH_ENTRY: AtomicUsize = AtomicUsize::new(0);

fn copy_extra_viewports() {
    let Some(live) = THREAD_LAYOUT.get() else { return };
    let v = &live.table.slot_viewports;
    let table = live.homes[v.table] as *mut usize;
    unsafe {
        let last = table.add(BUILT + 1).read();
        if last == 0 {
            return;
        }
        let allocate: extern "system" fn(usize) -> usize = std::mem::transmute(live.base + v.allocate);
        for &index in live.added {
            for entry in [index as usize + 1, index as usize + 2] {
                let mut viewport = table.add(entry).read();
                if viewport == 0 {
                    viewport = allocate(v.size);
                    if viewport == 0 {
                        continue;
                    }
                }
                std::ptr::copy_nonoverlapping(last as *const u8, viewport as *mut u8, v.size);
                table.add(entry).write(viewport);
            }
        }
    }
}

extern "system" fn fill_viewports_after_make(a: usize, b: usize, c: usize, d: usize) -> u64 {
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(VIEWPORT_MAKER_ENTRY.load(Ordering::Acquire)) };
    let result = original(a, b, c, d);
    copy_extra_viewports();
    result
}

extern "system" fn fill_viewports_after_refresh(a: usize, b: usize, c: usize, d: usize) -> u64 {
    let original: extern "system" fn(usize, usize, usize, usize) -> u64 = unsafe { std::mem::transmute(VIEWPORT_REFRESH_ENTRY.load(Ordering::Acquire)) };
    let result = original(a, b, c, d);
    copy_extra_viewports();
    result
}

fn layout_particle_arrays(s: &RecordingThreadPatch) -> ([(usize, usize, u8); 3], usize) {
    let all = *s.added.iter().max().unwrap_or(&0) as usize + 1;
    let mut at = s.particles.size;
    let arrays = s.particles.arrays.map(|(_, stride, fill)| {
        let array = (at, all * stride, fill);
        at += (all * stride).next_multiple_of(8);
        array
    });
    (arrays, at.next_multiple_of(16))
}

static PARTICLE_MAKER_ENTRY: AtomicUsize = AtomicUsize::new(0);

extern "system" fn fill_particle_arrays(this: usize, b: usize, c: usize, d: usize) -> usize {
    let original: extern "system" fn(usize, usize, usize, usize) -> usize = unsafe { std::mem::transmute(PARTICLE_MAKER_ENTRY.load(Ordering::Acquire)) };
    let result = original(this, b, c, d);
    if let Some(live) = THREAD_LAYOUT.get() {
        for (at, bytes, fill) in layout_particle_arrays(live.table).0 {
            unsafe { std::ptr::write_bytes((this + at) as *mut u8, fill, bytes) };
        }
    }
    result
}

fn measure_async_queue(s: &RecordingThreadPatch) -> usize {
    (s.async_queue.events_at + (*s.added.iter().max().unwrap_or(&0) as usize + 2) * 8).next_multiple_of(16)
}

extern "system" fn construct_async_queue(this: usize, b: usize, c: usize, d: usize) -> usize {
    let Some(live) = THREAD_LAYOUT.get() else { return 0 };
    let q = &live.table.async_queue;
    let rel = i32::from_le_bytes([q.construct.bytes[1], q.construct.bytes[2], q.construct.bytes[3], q.construct.bytes[4]]);
    let target = (live.base + q.construct.rva + 5).wrapping_add_signed(rel as isize);
    unsafe {
        let constructor: extern "system" fn(usize, usize, usize, usize) -> usize = std::mem::transmute(target);
        let result = constructor(this, b, c, d);
        let create: extern "system" fn() -> usize = std::mem::transmute(live.base + q.event_create);
        for slot in BUILT + 1..(measure_async_queue(live.table) - q.events_at) / 8 {
            ((this + q.events_at + slot * 8) as *mut usize).write(create());
        }
        result
    }
}

fn build_index_store_stub(s: &RecordingThreadPatch) -> Vec<u8> {
    let mut stub = s.index_store.old.to_vec();
    stub.extend([0x40, 0x80, 0xFE, BUILT as u8, 0x72, 0x04]);
    stub.extend([0x40, 0x80, 0xC6, s.added[0] - BUILT as u8]);
    stub.extend([0x40, 0x88, 0xB0]);
    stub.extend((s.index_at as u32).to_le_bytes());
    stub.push(0xC3);
    stub
}

fn build_tag_stub(s: &RecordingThreadPatch) -> Vec<u8> {
    let mut stub = s.tag_index.old.to_vec();
    stub.extend([0x41, 0x80, 0xFA, s.added[0], 0x72, 0x04]);
    stub.extend([0x41, 0x83, 0xEA, s.added[0] - BUILT as u8]);
    stub.push(0xC3);
    stub
}

fn for_processors(processors: usize, most: usize) -> usize {
    if most <= BUILT { most } else { (processors / 2).clamp(BUILT + 1, most) }
}

fn by_processors_on(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

fn unset_count(most: usize, by_processors: bool, processors: impl FnOnce() -> usize) -> usize {
    if by_processors { for_processors(processors(), most) } else { most }
}

fn read_thread_count(most: usize) -> Option<usize> {
    let Ok(text) = std::env::var("KELVAROQ_SUBRENDER_WORKERS") else {
        let switch = std::env::var("KELVAROQ_RECORDERS_BY_PROCESSORS").ok();
        let on = by_processors_on(switch.as_deref());
        let mut seen = 0;
        let n = unset_count(most, on, || {
            seen = kelvaroq_hle::platform::processors::usable();
            seen
        });
        if on {
            tracing::info!(
                "recording threads: {n} for {seen} logical processors (half of them, {} to {most}; \
                 KELVAROQ_RECORDERS_BY_PROCESSORS=0: {most})",
                BUILT + 1
            );
        }
        return (n > BUILT).then_some(n);
    };
    match text.trim().parse::<usize>() {
        Ok(n) if n == BUILT => None,
        Ok(n) if (BUILT + 1..=most).contains(&n) => Some(n),
        _ => {
            tracing::warn!("recording threads: KELVAROQ_SUBRENDER_WORKERS={text} is not {BUILT} to {most}; the title keeps its {BUILT}");
            None
        }
    }
}

pub fn recording_threads(blake3_hex: &str, base: usize) {
    let Some(s) = kelvaroq_game::hooks::find_build_hooks(blake3_hex).and_then(|h| h.subrender) else {
        tracing::warn!("hook: none for this build (recording threads); the title keeps its {BUILT}");
        return;
    };
    let most = (BUILT + s.added.len().min(kelvaroq_loader::MAX_ADDED)).min(8);
    let Some(threads) = read_thread_count(most) else {
        phases::install(&s.phases, base, BUILT, || detour_phases_start(s, base));
        return;
    };
    let added = &s.added[..threads - BUILT];
    let Some(tls) = kelvaroq_loader::title_tls_index() else {
        tracing::warn!("recording threads: the title's TLS index is not known; the title keeps its {BUILT}");
        return;
    };
    let _ = kelvaroq_hle::record_lean::on(kelvaroq_hle::record_lean::Piece::Subrender);
    let highest = *s.added.iter().max().unwrap_or(&0);

    let moved: Vec<kelvaroq_loader::Moved> = s
        .tables
        .iter()
        .map(|t| kelvaroq_loader::Moved { rva: t.rva as u32, len: t.len as u32, room: relocated_size(t, highest) as u32, sites: t.sites, extra: t.extra, fields: t.fields })
        .collect();
    let homes = match unsafe { kelvaroq_loader::move_data(base, &moved) } {
        Ok(homes) => homes,
        Err(e) => {
            tracing::warn!("recording threads: the title's arrays not moved: {e}; the title keeps its {BUILT}");
            return;
        }
    };
    let sites: u32 = s.tables.iter().map(|t| t.sites).sum();
    tracing::debug!("hook: recording threads: {} arrays moved, {sites} instructions aimed at them", s.tables.len());
    let live = THREAD_LAYOUT.get_or_init(|| ThreadLayout { table: s, base, homes, added });
    for (i, t) in s.tables.iter().enumerate() {
        if t.fill == ElementFill::Ones {
            live.for_each_extra_entry(i, |element, _| unsafe { std::ptr::write_bytes(element as *mut u8, 0xFF, t.stride) });
        }
    }

    match apply_extra_threads(s, base, tls, threads) {
        Ok(replayed) => {
            tracing::info!(
                "recording threads: {threads} (index bytes {added:?} for the added ones), {replayed} setters reach each; async compute off"
            );
            phases::install(&s.phases, base, threads, || true);
        }
        Err(e) => tracing::warn!("recording threads: {e}; the title keeps its {BUILT}"),
    }
}

fn apply_extra_threads(s: &'static RecordingThreadPatch, base: usize, tls: u32, threads: usize) -> Result<usize, String> {
    let patch = |what: &str, rva: usize, old: &[u8], new: &[u8]| unsafe {
        kelvaroq_loader::patch(base + rva, old, new).map_err(|e| format!("{what} at title+{rva:#x} not patched: {e}"))
    };
    let ends = |starts: &[usize]| -> Result<Vec<(usize, usize)>, String> {
        let rvas: Vec<u32> = starts.iter().map(|&f| f as u32).collect();
        unsafe { kelvaroq_loader::function_ends(base, &rvas) }
            .iter()
            .zip(starts)
            .map(|(end, &start)| end.map(|end| (base + start, base + end as usize)).ok_or(format!("title+{start:#x} is no function of the image")))
            .collect()
    };
    let detour = |what: &str, rva: usize, hook: usize, original: &AtomicUsize| -> Result<(), String> {
        let (start, end) = ends(&[rva])?[0];
        unsafe { kelvaroq_loader::detour_found(start, end, hook, original) }.map_err(|e| format!("{what} at title+{rva:#x} not placed: {e}"))
    };
    let with_last = |site: &kelvaroq_game::subrender::PatchedInstruction, last: &[u8]| -> Vec<u8> {
        let mut new = site.old.to_vec();
        let at = new.len() - last.len();
        new[at..].copy_from_slice(last);
        new
    };

    kelvaroq_loader::replay_bytes(tls, s.flag_at, s.index_at);
    let dirty = THREAD_LAYOUT.get().map_or(0, |live| live.homes[s.dirty_words]);
    kelvaroq_loader::replay_dirty(std::array::from_fn(|row| dirty + s.tables[s.dirty_words].rows[row]));
    let starts: Vec<usize> = s.replay.iter().map(|&(start, _)| start).collect();
    let functions: Vec<(usize, usize, u32)> = ends(&starts)?.iter().zip(s.replay).map(|(&(start, end), &(_, dirty))| (start, end, dirty)).collect();
    let failed = unsafe { kelvaroq_loader::replay_install(&functions) };
    if let Some((at, e)) = failed.first() {
        return Err(format!("{} of {} setters not detoured, the first at {at:#x}: {e}", failed.len(), s.replay.len()));
    }

    let p = &s.particles;
    let (arrays, size) = layout_particle_arrays(s);
    patch("the particle manager's size", p.alloc.rva, p.alloc.old, &with_last(&p.alloc, &(size as u32).to_le_bytes()))?;
    patch("the particle manager's size", p.free.rva, p.free.old, &with_last(&p.free, &(size as u32).to_le_bytes()))?;
    detour("the particle manager's constructor", p.constructor, fill_particle_arrays as *const () as usize, &PARTICLE_MAKER_ENTRY)?;
    for &(rva, array) in p.uses {
        patch("a particle array's offset", rva, &(p.arrays[array].0 as u32).to_le_bytes(), &(arrays[array].0 as u32).to_le_bytes())?;
    }
    let q = &s.async_queue;
    let size = (measure_async_queue(s) as u32).to_le_bytes();
    patch("the async queue's size", q.alloc.rva, q.alloc.old, &with_last(&q.alloc, &size))?;
    patch("the async queue's size", q.free.rva, q.free.old, &with_last(&q.free, &size))?;
    unsafe { kelvaroq_loader::call_site(base + q.construct.rva, &q.construct.bytes, construct_async_queue as *const () as usize) }
        .map_err(|e| format!("the async queue's constructor call not replaced: {e}"))?;
    for (k, b) in s.built.iter().enumerate() {
        unsafe { kelvaroq_loader::call_after(base + b.call.rva, &b.call.bytes, fill_extra_entries, k) }
            .map_err(|e| format!("the call at title+{:#x} not replaced: {e}", b.call.rva))?;
    }
    for (site, size) in s.grown {
        patch("an object's size", site.rva, site.old, &with_last(site, &size.to_le_bytes()))?;
    }
    detour("the slot viewports' maker", s.slot_viewports.create, fill_viewports_after_make as *const () as usize, &VIEWPORT_MAKER_ENTRY)?;
    detour("the slot viewports' refresh", s.slot_viewports.refresh, fill_viewports_after_refresh as *const () as usize, &VIEWPORT_REFRESH_ENTRY)?;
    detour("the reset of an array", s.reset.0, reset as *const () as usize, &RESET_ENTRY)?;

    unsafe { kelvaroq_loader::call_stub(base + s.tag_index.rva, s.tag_index.old, &build_tag_stub(s)) }
        .map_err(|e| format!("the waiter's tag at title+{:#x} not patched: {e}", s.tag_index.rva))?;
    unsafe { kelvaroq_loader::call_stub(base + s.index_store.rva, s.index_store.old, &build_index_store_stub(s)) }
        .map_err(|e| format!("the index byte's store at title+{:#x} not patched: {e}", s.index_store.rva))?;
    for bound in &s.rank_bounds {
        patch("a rank bound", bound.rva, bound.old, &with_last(bound, &[(BUILT + s.added.len() - 1) as u8]))?;
    }
    let routines: [unsafe extern "C" fn(); 6] = [
        kelvaroq_track_load_first,
        kelvaroq_track_store_first,
        kelvaroq_track_clear_second,
        kelvaroq_track_load_second,
        kelvaroq_track_store_second,
        kelvaroq_track_clear_first,
    ];
    for (site, routine) in s.track_slots.iter().zip(routines) {
        let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
        stub.extend((routine as usize as u64).to_le_bytes());
        unsafe { kelvaroq_loader::call_stub(base + site.rva, site.old, &stub) }
            .map_err(|e| format!("a state record's slot at title+{:#x} not patched: {e}", site.rva))?;
    }
    let views: [unsafe extern "C" fn(); 2] = [kelvaroq_shadow_view_r12, kelvaroq_shadow_view_r15];
    for (site, routine) in s.shadow_views.iter().zip(views) {
        let mut stub = vec![0xFF, 0x25, 0, 0, 0, 0];
        stub.extend((routine as usize as u64).to_le_bytes());
        unsafe { kelvaroq_loader::call_stub(base + site.rva, site.old, &stub) }
            .map_err(|e| format!("a shadow map's view at title+{:#x} not patched: {e}", site.rva))?;
    }
    unsafe { kelvaroq_loader::call_after(base + s.track_made.rva, &s.track_made.bytes, clear_slot_cells, 0) }
        .map_err(|e| format!("the state record's clearing at title+{:#x} not replaced: {e}", s.track_made.rva))?;
    patch("the contexts' slot mask", s.context_slots.rva, s.context_slots.old, &with_last(&s.context_slots, &[((1u32 << threads) - 1) as u8]))?;
    detour("frame_run_render_phases", s.run_phases, ready_extra_threads as *const () as usize, &RENDER_PHASES_ENTRY)?;
    patch("async compute's switch", s.async_compute.rva, s.async_compute.old, &with_last(&s.async_compute, &[0]))?;
    patch("the count", s.count.rva, s.count.old, &with_last(&s.count, &(threads as u32).to_le_bytes()))?;
    Ok(s.replay.len())
}
