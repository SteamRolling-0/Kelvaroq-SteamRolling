// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use super::super::Shader;
use crate::pipeline::translator;

pub(crate) static MESH_PRUNED: [AtomicU64; 3] = [AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)];

type Pairs = HashMap<[(String, bool, Option<u8>); 2], Option<[Arc<Shader>; 2]>>;

static PAIRS: Mutex<Option<Pairs>> = Mutex::new(None);

pub(super) fn pair(ms: &Arc<Shader>, ps: &Arc<Shader>) -> Option<[Arc<Shader>; 2]> {
    if !kelvaroq_shader::emit::mesh_output_prune() || ms.prune.is_some() || ps.prune.is_some() {
        return None;
    }
    ps.translated()?;
    let translator = translator::chosen();
    let before = translator.mesh_output_size(&ms.translated()?.host.dxil)?;
    if before <= translator.mesh_output_limit() {
        return None;
    }
    let mut pairs = PAIRS.lock().unwrap_or_else(|e| e.into_inner());
    let pairs = pairs.get_or_insert_with(HashMap::new);
    let key = [
        (ms.hash.clone(), ms.translated()?.replaced, ms.effects),
        (ps.hash.clone(), ps.translated()?.replaced, ps.effects),
    ];
    if let Some(made) = pairs.get(&key) {
        return made.clone();
    }
    let made = prune(ms, ps, before);
    pairs.insert(key, made.clone());
    made
}

fn prune(ms: &Arc<Shader>, ps: &Arc<Shader>, before: u64) -> Option<[Arc<Shader>; 2]> {
    let translator = translator::chosen();
    let (mt, pt) = (ms.translated()?, ps.translated()?);
    let kept = |why: &str| {
        MESH_PRUNED[2].fetch_add(1, Relaxed);
        tracing::warn!(mesh = %ms.hash, pixel = %ps.hash, bytes = before, "mesh outputs past D3D12's 32 KiB, the pair left as it was: {why}");
        None
    };
    let Some(prune) = translator.unread_outputs(&ms.container, &mt.host.dxil, &pt.host.dxil) else {
        return kept("its pixel program reads every output that may be left out");
    };
    let tag = blake3::hash(format!("{} {}", ps.hash, prune.describe()).as_bytes());
    let derived = |s: &Arc<Shader>| {
        Arc::new(Shader {
            stage: s.stage,
            hash: format!("{}.prune{}", s.hash, &tag.to_hex()[..8]),
            container: s.container.clone(),
            prune: Some(prune.clone()),
            fp16: s.fp16,
            fixed_rows: s.fixed_rows,
            effects: s.effects,
            carries: OnceLock::new(),
            translated: OnceLock::new(),
            original: OnceLock::new(),
            quad: OnceLock::new(),
        })
    };
    let (new_ms, new_ps) = (derived(ms), derived(ps));
    let (Some(nmt), Some(npt)) = (new_ms.translated(), new_ps.translated()) else {
        return kept("a translation without the outputs failed");
    };
    if worse(&mt.host.dxil, &pt.host.dxil, &nmt.host.dxil, &npt.host.dxil) {
        return kept("the pair without the outputs links worse");
    }
    let after = translator.mesh_output_size(&nmt.host.dxil).unwrap_or(u64::MAX);
    if after >= before {
        return kept("the outputs it may leave out are not in the mesh program's");
    }
    let fits = after <= translator.mesh_output_limit();
    MESH_PRUNED[0].fetch_add(1, Relaxed);
    MESH_PRUNED[1].fetch_add(u64::from(fits), Relaxed);
    tracing::info!(
        mesh = %ms.hash,
        pixel = %ps.hash,
        before,
        after,
        fits,
        left_out = %prune.describe(),
        "mesh outputs past D3D12's 32 KiB: translated for this pixel program without the outputs it does not read"
    );
    Some([new_ms, new_ps])
}

fn worse(was_ms: &[u8], was_ps: &[u8], ms: &[u8], ps: &[u8]) -> bool {
    let translator = translator::chosen();
    let unlinked = |m: &[u8], p: &[u8]| translator.inputs_unlinked(m, p).unwrap_or(u32::MAX);
    translator.rows_differ(ms, ps) > translator.rows_differ(was_ms, was_ps) || unlinked(ms, ps) > unlinked(was_ms, was_ps)
}
