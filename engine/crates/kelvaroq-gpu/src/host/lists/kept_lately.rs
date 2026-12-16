// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::core::{IUnknown, Interface};

use crate::host::deferred::Deferred;

const SLOTS: usize = 64;

pub(crate) struct KeptLately([[AtomicUsize; 3]; SLOTS]);

impl Default for KeptLately {
    fn default() -> Self {
        KeptLately(std::array::from_fn(|_| Default::default()))
    }
}

impl KeptLately {
    fn slot(&self, pso: usize) -> &[AtomicUsize; 3] {
        &self.0[pso.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (usize::BITS - SLOTS.trailing_zeros())]
    }

    fn holds(&self, pso: usize, root: usize, id: usize) -> bool {
        let s = self.slot(pso);
        s[0].load(Ordering::Relaxed) == pso && s[1].load(Ordering::Relaxed) == root && s[2].load(Ordering::Relaxed) == id
    }

    fn note(&self, pso: usize, root: usize, id: usize) {
        let s = self.slot(pso);
        s[0].store(pso, Ordering::Relaxed);
        s[1].store(root, Ordering::Relaxed);
        s[2].store(id, Ordering::Relaxed);
    }
}

pub(crate) fn keep_lately() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_KEEP_LATELY").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "recording: a pipeline change already met in a list {} (KELVAROQ_KEEP_LATELY{})",
            if on { "takes no lock; a new one takes two" } else { "takes three locks" },
            if on { "=0: three locks at every change, as before" } else { "=0" }
        );
        on
    })
}

pub(super) fn keep_pipeline_in<P, R>(
    deferred: &Mutex<Deferred>,
    lately: &KeptLately,
    id: usize,
    pso: &P,
    root: &R,
    name: impl FnOnce(),
) -> bool
where
    P: Interface + Clone,
    R: Interface + Clone,
    IUnknown: From<P> + From<R>,
{
    let (p, r) = (pso.as_raw() as usize, root.as_raw() as usize);
    if lately.holds(p, r, id) {
        return false;
    }
    name();
    {
        let mut d = deferred.lock().unwrap_or_else(|e| e.into_inner());
        if d.kept_ids.insert(p) {
            d.kept.push(IUnknown::from(pso.clone()));
        }
        if d.kept_ids.insert(r) {
            d.kept.push(IUnknown::from(root.clone()));
        }
    }
    lately.note(p, r, id);
    true
}
