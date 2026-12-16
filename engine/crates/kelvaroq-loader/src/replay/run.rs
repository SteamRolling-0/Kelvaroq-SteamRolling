// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::mem::offset_of;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use super::settings;

#[repr(C)]
pub(super) struct Record {
    pub original: AtomicUsize,
    pub dirty: u32,
    pub replays: AtomicUsize,
}

#[repr(C)]
#[allow(dead_code, reason = "built and read by the assembly only")]
pub(super) struct Args {
    gpr: [u64; 5],
    xmm: [[u64; 2]; 4],
    stack: [u64; 8],
    rax: u64,
    xmm0: [u64; 2],
}

const _: () = {
    assert!(offset_of!(Args, gpr) == 0x00);
    assert!(offset_of!(Args, xmm) == 0x28);
    assert!(offset_of!(Args, stack) == 0x68);
    assert!(offset_of!(Args, rax) == 0xA8);
    assert!(offset_of!(Args, xmm0) == 0xB0);
    assert!(size_of::<Args>() == 0xC0);
    assert!(offset_of!(Record, original) == 0);
};

unsafe extern "C" {
    pub(super) fn kvloader_replay_gate();
    fn kvloader_replay_call(original: usize, args: *mut Args);
}

std::arch::global_asm!(
    r#"
.text
.p2align 4
.globl kvloader_replay_gate
kvloader_replay_gate:
    mov rax, qword ptr gs:[0x58]
    add rax, qword ptr [rip + {place}]
    mov rax, qword ptr [rax]
    test rax, rax
    jz 2f
    add rax, qword ptr [rip + {place} + 8]
    cmp byte ptr [rax], 0
    je kvloader_replay_frame
2:
    jmp qword ptr [r11]

.p2align 4
kvloader_replay_frame:
.seh_proc kvloader_replay_frame
    sub rsp, 0xE8
    .seh_stackalloc 0xE8
    .seh_endprologue
    mov qword ptr [rsp + 0x20], rcx
    mov qword ptr [rsp + 0x28], rdx
    mov qword ptr [rsp + 0x30], r8
    mov qword ptr [rsp + 0x38], r9
    mov qword ptr [rsp + 0x40], r10
    movdqu xmmword ptr [rsp + 0x48], xmm0
    movdqu xmmword ptr [rsp + 0x58], xmm1
    movdqu xmmword ptr [rsp + 0x68], xmm2
    movdqu xmmword ptr [rsp + 0x78], xmm3
    mov rax, qword ptr [rsp + 0x110]
    mov qword ptr [rsp + 0x88], rax
    mov rax, qword ptr [rsp + 0x118]
    mov qword ptr [rsp + 0x90], rax
    mov rax, qword ptr [rsp + 0x120]
    mov qword ptr [rsp + 0x98], rax
    mov rax, qword ptr [rsp + 0x128]
    mov qword ptr [rsp + 0xA0], rax
    mov rax, qword ptr [rsp + 0x130]
    mov qword ptr [rsp + 0xA8], rax
    mov rax, qword ptr [rsp + 0x138]
    mov qword ptr [rsp + 0xB0], rax
    mov rax, qword ptr [rsp + 0x140]
    mov qword ptr [rsp + 0xB8], rax
    mov rax, qword ptr [rsp + 0x148]
    mov qword ptr [rsp + 0xC0], rax
    mov rcx, r11
    lea rdx, [rsp + 0x20]
    call {run}
    mov rax, qword ptr [rsp + 0xC8]
    movdqu xmm0, xmmword ptr [rsp + 0xD0]
    add rsp, 0xE8
    ret
.seh_endproc

.p2align 4
.globl kvloader_replay_call
kvloader_replay_call:
.seh_proc kvloader_replay_call
    push rbx
    .seh_pushreg rbx
    sub rsp, 0x60
    .seh_stackalloc 0x60
    .seh_endprologue
    mov rbx, rdx
    mov rax, rcx
    mov rcx, qword ptr [rbx + 0x68]
    mov qword ptr [rsp + 0x20], rcx
    mov rcx, qword ptr [rbx + 0x70]
    mov qword ptr [rsp + 0x28], rcx
    mov rcx, qword ptr [rbx + 0x78]
    mov qword ptr [rsp + 0x30], rcx
    mov rcx, qword ptr [rbx + 0x80]
    mov qword ptr [rsp + 0x38], rcx
    mov rcx, qword ptr [rbx + 0x88]
    mov qword ptr [rsp + 0x40], rcx
    mov rcx, qword ptr [rbx + 0x90]
    mov qword ptr [rsp + 0x48], rcx
    mov rcx, qword ptr [rbx + 0x98]
    mov qword ptr [rsp + 0x50], rcx
    mov rcx, qword ptr [rbx + 0xA0]
    mov qword ptr [rsp + 0x58], rcx
    mov rcx, qword ptr [rbx]
    mov rdx, qword ptr [rbx + 0x08]
    mov r8, qword ptr [rbx + 0x10]
    mov r9, qword ptr [rbx + 0x18]
    mov r10, qword ptr [rbx + 0x20]
    movdqu xmm0, xmmword ptr [rbx + 0x28]
    movdqu xmm1, xmmword ptr [rbx + 0x38]
    movdqu xmm2, xmmword ptr [rbx + 0x48]
    movdqu xmm3, xmmword ptr [rbx + 0x58]
    call rax
    mov qword ptr [rbx + 0xA8], rax
    movdqu xmmword ptr [rbx + 0xB0], xmm0
    add rsp, 0x60
    pop rbx
    ret
.seh_endproc
"#,
    place = sym settings::PLACE,
    run = sym replay_run,
);

thread_local! {
    static DEPTH: Cell<u32> = const { Cell::new(0) };
}

fn call(original: usize, args: &mut Args) {
    unsafe { kvloader_replay_call(original, args) };
}

unsafe extern "C" fn replay_run(record: *const Record, args: *mut Args) {
    let (record, args) = unsafe { (&*record, &mut *args) };
    let original = record.original.load(Ordering::Acquire);
    let added = settings::added();
    if record.dirty != 0 {
        call(original, args);
        for &index in added.as_slice() {
            for row in settings::dirty_rows() {
                let word = unsafe { &*((row + 4 * (usize::from(index) + 1)) as *const AtomicU32) };
                word.fetch_or(record.dirty, Ordering::AcqRel);
            }
        }
        return;
    }
    let depth = DEPTH.get();
    DEPTH.set(depth + 1);
    if depth == 0
        && !added.as_slice().is_empty()
        && let Some((flag, index)) = settings::bytes_of_this_thread()
    {
        let kept = index.load(Ordering::Relaxed);
        for &slot in added.as_slice() {
            index.store(slot, Ordering::Relaxed);
            flag.store(1, Ordering::Relaxed);
            call(original, args);
        }
        index.store(kept, Ordering::Relaxed);
        flag.store(0, Ordering::Relaxed);
        record.replays.fetch_add(1, Ordering::Relaxed);
    }
    call(original, args);
    DEPTH.set(depth);
}
