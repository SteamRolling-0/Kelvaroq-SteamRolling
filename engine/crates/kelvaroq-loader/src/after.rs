// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;

use crate::callhook::emit::Asm;
use crate::detour::{DetourError, call_site};

struct Site {
    callee: usize,
    after: fn(usize, usize),
    cookie: usize,
}

struct Pending {
    site: &'static Site,
    ret: usize,
    rcx: usize,
}

thread_local! {
    static PENDING: RefCell<Vec<Pending>> = const { RefCell::new(Vec::new()) };
}

const STUB: usize = 24;

unsafe extern "C" {
    fn kvloader_after_enter();
}

std::arch::global_asm!(
    r#"
.text
.p2align 4
.globl kvloader_after_enter
kvloader_after_enter:
.seh_proc kvloader_after_enter
    sub rsp, 0x88
    .seh_stackalloc 0x88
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
    mov r8, rcx
    mov rdx, qword ptr [rsp + 0x88]
    mov rcx, r11
    call {push}
    mov r11, rax
    lea rax, [rip + kvloader_after_resume]
    mov qword ptr [rsp + 0x88], rax
    mov rcx, qword ptr [rsp + 0x20]
    mov rdx, qword ptr [rsp + 0x28]
    mov r8, qword ptr [rsp + 0x30]
    mov r9, qword ptr [rsp + 0x38]
    mov r10, qword ptr [rsp + 0x40]
    movdqu xmm0, xmmword ptr [rsp + 0x48]
    movdqu xmm1, xmmword ptr [rsp + 0x58]
    movdqu xmm2, xmmword ptr [rsp + 0x68]
    movdqu xmm3, xmmword ptr [rsp + 0x78]
    add rsp, 0x88
    jmp r11
.seh_endproc

.p2align 4
kvloader_after_resume:
    sub rsp, 8
kvloader_after_resume_body:
.seh_proc kvloader_after_resume_body
    sub rsp, 0x48
    .seh_stackalloc 0x48
    .seh_endprologue
    mov qword ptr [rsp + 0x20], rax
    movdqu xmmword ptr [rsp + 0x30], xmm0
    lea rcx, [rsp + 0x48]
    call {leave}
    mov rax, qword ptr [rsp + 0x20]
    movdqu xmm0, xmmword ptr [rsp + 0x30]
    add rsp, 0x48
    ret
.seh_endproc
"#,
    push = sym after_push,
    leave = sym after_leave,
);

unsafe extern "C" fn after_push(site: *const Site, ret: usize, rcx: usize) -> usize {
    let site: &'static Site = unsafe { &*site };
    PENDING.with_borrow_mut(|pending| pending.push(Pending { site, ret, rcx }));
    site.callee
}

unsafe extern "C" fn after_leave(slot: *mut usize) {
    let Some(done) = PENDING.with_borrow_mut(Vec::pop) else {
        std::process::abort();
    };
    unsafe { slot.write(done.ret) };
    (done.site.after)(done.rcx, done.site.cookie);
}

/// # Safety
/// `target` holds those five bytes of mapped code that no thread runs; the callee returns
/// normally.
pub unsafe fn call_after(target: usize, old: &[u8; 5], after: fn(usize, usize), cookie: usize) -> Result<(), DetourError> {
    let rel = i32::from_le_bytes([old[1], old[2], old[3], old[4]]);
    let callee = (target + 5).wrapping_add_signed(rel as isize);
    let site: &'static Site = Box::leak(Box::new(Site { callee, after, cookie }));
    let enter = kvloader_after_enter as unsafe extern "C" fn() as usize;
    let mut code = Asm::default();
    code.enter_with(std::ptr::from_ref(site) as u64, enter as u64);
    let stub = crate::tls::executable_block(STUB, |bytes| {
        bytes.fill(0xCC);
        bytes[..code.code().len()].copy_from_slice(code.code());
    })
    .map_err(|_| DetourError::NoRoom(target))?;
    unsafe { call_site(target, old, stub) }
}
