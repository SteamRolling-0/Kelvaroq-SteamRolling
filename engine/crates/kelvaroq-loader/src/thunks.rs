// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::bail;
use windows_sys::Win32::System::Diagnostics::Debug::{DebugBreak, IsDebuggerPresent};

use crate::callhook::emit::{Asm, RAX, RCX};
use crate::report::{Cause, stop};
use crate::tls::BlockError;

const STUB_LEN: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UnimplementedPolicy {
    #[default]
    Trap,
    ReturnZero,
}

struct Unbound {
    dll: String,
    symbol: String,
    policy: UnimplementedPolicy,
    calls: AtomicU64,
}

pub(crate) fn make_stubs(missing: &[crate::MissingImport], policy: UnimplementedPolicy) -> anyhow::Result<Vec<usize>> {
    let records: Vec<usize> = missing
        .iter()
        .map(|m| {
            let unbound = Unbound { dll: m.dll.clone(), symbol: m.symbol.clone(), policy, calls: AtomicU64::new(0) };
            Box::into_raw(Box::new(unbound)) as usize
        })
        .collect();
    let capacity = records.len().max(1) * STUB_LEN;
    let mut full = false;
    let block = crate::tls::executable_block(capacity, |block| {
        for (slot, &record) in records.iter().enumerate() {
            let Some(place) = block.get_mut(slot * STUB_LEN..(slot + 1) * STUB_LEN) else {
                full = true;
                return;
            };
            let mut stub = Asm::default();
            stub.mov_imm64(RCX, record as u64).mov_imm64(RAX, on_call as *const () as u64).jmp_reg(RAX);
            place.fill(0xCC);
            place[..stub.code().len()].copy_from_slice(stub.code());
        }
    });
    let block = match block {
        Ok(block) => block,
        Err(BlockError::Commit(e)) => bail!("VirtualAlloc for import stubs failed: {e}"),
        Err(BlockError::Protect(e)) => bail!("VirtualProtect for import stubs failed: {e}"),
    };
    if full {
        bail!("import stub block is full");
    }
    Ok((0..records.len()).map(|slot| block + slot * STUB_LEN).collect())
}

unsafe extern "system" fn on_call(unbound: *const Unbound) -> u64 {
    let unbound = unsafe { &*unbound };
    let earlier = unbound.calls.fetch_add(1, Ordering::Relaxed);
    let (dll, symbol) = (unbound.dll.as_str(), unbound.symbol.as_str());
    if unbound.policy == UnimplementedPolicy::ReturnZero {
        if earlier == 0 {
            tracing::warn!(dll, symbol, "unimplemented import: called, returning 0");
        }
        return 0;
    }
    tracing::error!(dll, symbol, "unimplemented import: called");
    crate::log_crash(&format!("kelvaroq: unimplemented import {dll}!{symbol} called"));
    unsafe {
        if IsDebuggerPresent() != 0 {
            DebugBreak();
        }
    }
    stop(
        Cause::Crash,
        0,
        "The game called a system function the engine does not provide.",
        &format!("unimplemented import: {dll}!{symbol}"),
    )
}
