// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;

use super::super::Shader;

pub(crate) const ROOT_DWORDS: u32 = 64;

pub(crate) fn param() -> D3D12_ROOT_PARAMETER1 {
    D3D12_ROOT_PARAMETER1 {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        Anonymous: D3D12_ROOT_PARAMETER1_0 {
            Constants: D3D12_ROOT_CONSTANTS {
                ShaderRegister: 0,
                RegisterSpace: kelvaroq_shader::emit::ZERO_WORD_SPACE,
                Num32BitValues: 1,
            },
        },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    }
}

pub(crate) fn dwords(params: &[D3D12_ROOT_PARAMETER1]) -> u32 {
    params
        .iter()
        .map(|p| match p.ParameterType {
            D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS => unsafe { p.Anonymous.Constants.Num32BitValues },
            D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE => 1,
            _ => 2,
        })
        .sum()
}

pub(crate) fn wanted(compute: bool, stages: &[&Shader]) -> bool {
    !compute && crate::pipeline::translator::chosen().user_data_dynamic_row() && !stages.iter().any(|s| s.fixed_rows)
}

static FULL: AtomicU64 = AtomicU64::new(0);

pub(in crate::pipeline) fn variant(s: &Arc<Shader>) -> Arc<Shader> {
    type Variants = HashMap<(String, Option<u8>), Arc<Shader>>;
    static VARIANTS: Mutex<Option<Variants>> = Mutex::new(None);
    let mut variants = VARIANTS.lock().unwrap_or_else(|e| e.into_inner());
    variants
        .get_or_insert_with(HashMap::new)
        .entry((s.hash.clone(), s.effects))
        .or_insert_with(|| {
            Arc::new(Shader {
                stage: s.stage,
                hash: format!("{}.rows", s.hash),
                container: s.container.clone(),
                prune: s.prune.clone(),
                fp16: s.fp16,
                fixed_rows: true,
                effects: s.effects,
                carries: OnceLock::new(),
                translated: OnceLock::new(),
                original: OnceLock::new(),
                quad: OnceLock::new(),
            })
        })
        .clone()
}

pub(super) fn full(shaders: &[Arc<Shader>], dwords: u32) {
    let n = FULL.fetch_add(1, Relaxed) + 1;
    tracing::warn!(
        ?shaders,
        dwords,
        full = n,
        "host pipeline: its root signature takes {dwords} dwords with the zero word and the tables' constant views \
         bound directly, past {ROOT_DWORDS}: made with its user data read at constant rows and its tables' constants \
         read through the lists (KELVAROQ_USER_DATA_DYNAMIC_ROW, KELVAROQ_DIRECT_BINDINGS)"
    );
}
