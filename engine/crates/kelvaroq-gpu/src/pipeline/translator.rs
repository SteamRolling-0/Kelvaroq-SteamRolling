// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Arc, Mutex, OnceLock};

use kelvaroq_shader as current;
use kelvaroq_translator as next;

use current::ShaderError;
use current::emit::{HostProfile, HostShader, Vendor};

use kelvaroq_translator_bridge::convert;
#[cfg(test)]
use kelvaroq_translator_bridge::native;

pub(super) mod temporal;
pub(super) mod terrain;
pub(super) mod shadow_tiles;

pub(crate) const SWITCH: &str = "KELVAROQ_TRANSLATOR";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Translator {
    Current,
    Next,
}

pub(crate) fn chosen() -> Translator {
    static CHOSEN: OnceLock<Translator> = OnceLock::new();
    *CHOSEN.get_or_init(|| {
        let chosen = Translator::from_switch(switch_value().as_deref());
        if chosen == Translator::Next {
            tracing::info!(
                "KELVAROQ_TRANSLATOR=next: the rewritten translator translates the shaders"
            );
        }
        chosen
    })
}

fn switch_value() -> Option<String> {
    std::env::var(SWITCH).ok()
}

pub(crate) fn set_host_max_wave(lanes: u32) {
    current::emit::set_host_max_wave(lanes);
    next::emit::set_host_max_wave(lanes);
}

pub(crate) fn set_host_vendor(vendor: Vendor) {
    current::emit::set_host_vendor(vendor);
    next::emit::set_host_vendor(convert::next_vendor(vendor));
}

pub(crate) fn set_host_queries(on: bool) {
    current::emit::set_host_queries(on);
    next::emit::set_host_queries(on);
}

pub(crate) fn set_view_heap_limit(null_slot: u32) {
    current::emit::set_view_heap_limit(null_slot);
    next::emit::set_view_heap_limit(null_slot);
}

pub(crate) fn set_view_title_limit(null_slot: u32) {
    current::emit::set_view_title_limit(null_slot);
    next::emit::set_view_title_limit(null_slot);
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Prune {
    Current(Arc<current::emit::OutputPrune>),
    Next(Arc<next::emit::OutputPrune>),
}

impl Prune {
    pub(crate) fn key(&self) -> Vec<u8> {
        match self {
            Prune::Current(p) => p.key(),
            Prune::Next(p) => p.key(),
        }
    }

    pub(crate) fn describe(&self) -> String {
        match self {
            Prune::Current(p) => p.describe(),
            Prune::Next(p) => p.describe(),
        }
    }
}

fn next_identity() -> &'static [u8; 32] {
    static IDENTITY: OnceLock<[u8; 32]> = OnceLock::new();
    IDENTITY.get_or_init(|| {
        let mut hash = blake3::Hasher::new();
        hash.update(b"Kelvaroq rewritten translator with legacy shader fallback");
        hash.update(next::sources());
        hash.update(current::sources());
        hash.update(current::emit::amd_sources());
        hash.update(current::emit::intel_sources());
        *hash.finalize().as_bytes()
    })
}

thread_local! {
    static LAST_TRANSLATION_USED_CURRENT: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

fn has_sparse_color_targets(container: &[u8]) -> bool {
    static CACHE: OnceLock<Mutex<std::collections::HashMap<[u8; 32], bool>>> =
        OnceLock::new();
    let key = *blake3::hash(container).as_bytes();
    let cache = CACHE.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    if let Ok(values) = cache.lock()
        && let Some(&sparse) = values.get(&key)
    {
        return sparse;
    }
    let sparse = current::emit::color_slot_spread(container);
    if let Ok(mut values) = cache.lock() {
        if values.len() >= 4096 {
            values.clear();
        }
        values.insert(key, sparse);
    }
    sparse
}

fn contains_mesh_program(container: &[u8]) -> bool {
    static CACHE: OnceLock<Mutex<std::collections::HashMap<[u8; 32], bool>>> =
        OnceLock::new();
    let key = *blake3::hash(container).as_bytes();
    let cache = CACHE.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    if let Ok(values) = cache.lock()
        && let Some(&mesh) = values.get(&key)
    {
        return mesh;
    }
    let mesh = (|| {
        let parsed = current::Container::parse(container).ok()?;
        let dxil = parsed.part(current::FourCC::DXIL)?;
        let programs = current::native_programs(dxil.data).ok()?;
        Some(programs.iter().any(|program| program.stage == current::HwStage::Ms))
    })()
    .unwrap_or(false);
    if let Ok(mut values) = cache.lock() {
        if values.len() >= 4096 {
            values.clear();
        }
        values.insert(key, mesh);
    }
    mesh
}

impl Translator {
    fn requires_current_profile(self) -> bool {
        if self != Translator::Next {
            return false;
        }
        let local_wave = std::env::var("KELVAROQ_WAVE_LOCAL").ok();
        let lane_slots = std::env::var("KELVAROQ_LANE_SLOTS").ok();
        let lane_slots_mode = matches!(
            local_wave.as_deref().map(str::trim),
            Some("idiom" | "approx")
        ) && lane_slots
            .as_deref()
            .is_none_or(|value| value.trim() != "0");
        let meetings_mode = ["KELVAROQ_TILE_LDS_FORM", "KELVAROQ_SSR_PREPASS_FORM"]
            .iter()
            .any(|name| std::env::var(name).is_ok_and(|value| value.trim() == "meetings"));
        matches!(current::emit::host_vendor(), Vendor::Amd | Vendor::Intel)
            || current::emit::amd_profile().key() != 0
            || current::emit::intel_profile().key() != 0
            || lane_slots_mode
            || meetings_mode
    }

    fn legacy_rules(self, container: &[u8]) -> Option<[u8; 32]> {
        if self != Translator::Next {
            return None;
        }
        let rules = current::emit::rules_for(container);
        (self.requires_current_profile()
            || rules != [0; 32]
            || contains_mesh_program(container)
            || has_sparse_color_targets(container))
        .then_some(rules)
    }

    fn uses_current(self, container: &[u8]) -> bool {
        self.legacy_rules(container).is_some()
    }

    pub(crate) fn from_switch(value: Option<&str>) -> Translator {
        match value {
            Some("next") => Translator::Next,
            _ => Translator::Current,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Translator::Current => "current",
            Translator::Next => "next",
        }
    }

    pub(crate) fn identity(self) -> &'static [u8; 32] {
        match self {
            Translator::Current if current::emit::amd_profile().key() != 0 => current::emit::amd_sources(),
            Translator::Current if current::emit::intel_profile().key() != 0 => {
                current::emit::intel_sources()
            }
            Translator::Current => current::sources(),
            Translator::Next => next_identity(),
        }
    }

    pub(crate) fn switches(self) -> &'static [&'static str] {
        match self {
            Translator::Current => current::SWITCHES,
            Translator::Next => next::SWITCHES,
        }
    }

    pub(crate) fn default_loop_limit(self) -> u32 {
        match self {
            Translator::Current => current::emit::DEFAULT_LOOP_LIMIT,
            Translator::Next => next::emit::DEFAULT_LOOP_LIMIT,
        }
    }

    pub(crate) fn loop_limit(self) -> u32 {
        match self {
            Translator::Current => current::emit::loop_limit(),
            Translator::Next => next::emit::loop_limit(),
        }
    }

    pub(crate) fn shader_opt(self) -> u32 {
        match self {
            Translator::Current => current::emit::shader_opt(),
            Translator::Next => next::emit::shader_opt(),
        }
    }

    pub(crate) fn mesh_early_outputs(self) -> bool {
        match self {
            Translator::Current => current::emit::mesh_early_outputs(),
            Translator::Next => next::emit::mesh_early_outputs(),
        }
    }

    pub(crate) fn execz_wave_skip(self) -> &'static str {
        if terrain::enabled() {
            return "terrain producers";
        }
        match self {
            Translator::Current => match current::wave_skip::mode() {
                current::wave_skip::Mode::Off => "off",
                current::wave_skip::Mode::Auto => "auto",
                current::wave_skip::Mode::On => "1",
            },
            Translator::Next => match next::wave_skip::mode() {
                next::wave_skip::Mode::Off => "off",
                next::wave_skip::Mode::Auto => "auto",
                next::wave_skip::Mode::On => "1",
            },
        }
    }

    pub(crate) fn view_heap_limit(self) -> u32 {
        match self {
            Translator::Current => current::emit::view_heap_limit(),
            Translator::Next => next::emit::view_heap_limit(),
        }
    }

    pub(crate) fn view_title_limit(self) -> u32 {
        match self {
            Translator::Current => current::emit::view_title_limit(),
            Translator::Next => next::emit::view_title_limit(),
        }
    }

    pub(crate) fn heap_view_slot(self) -> u32 {
        match self {
            Translator::Current => current::emit::heap_view_slot(),
            Translator::Next => next::emit::heap_view_slot(),
        }
    }

    pub(crate) fn loop_report(self) -> bool {
        match self {
            Translator::Current => current::emit::loop_report(),
            Translator::Next => next::emit::loop_report(),
        }
    }

    pub(crate) fn loop_caps(self) -> bool {
        match self {
            Translator::Current => current::emit::loop_caps(),
            Translator::Next => next::emit::loop_caps(),
        }
    }

    pub(crate) fn loop_report_slot(self) -> u32 {
        match self {
            Translator::Current => current::emit::loop_report_slot(),
            Translator::Next => next::emit::loop_report_slot(),
        }
    }

    pub(crate) fn loop_report_read(self, dwords: [u32; 4]) -> Option<(u64, u32)> {
        match self {
            Translator::Current => current::emit::loop_report_read(dwords),
            Translator::Next => next::emit::loop_report_read(dwords),
        }
    }

    pub(crate) fn host_profile(self) -> HostProfile {
        match self {
            Translator::Current => current::emit::host_profile(),
            Translator::Next => convert::host_profile(next::emit::host_profile()),
        }
    }

    pub(crate) fn host_vendor(self) -> Vendor {
        match self {
            Translator::Current => current::emit::host_vendor(),
            Translator::Next => convert::vendor(next::emit::host_vendor()),
        }
    }

    pub(crate) fn host_queries(self) -> bool {
        match self {
            Translator::Current => current::emit::host_queries(),
            Translator::Next => next::emit::host_queries(),
        }
    }

    pub(crate) fn kill_exits(self) -> bool {
        match self {
            Translator::Current => current::emit::kill_exits(),
            Translator::Next => next::emit::kill_exits(),
        }
    }

    pub(crate) fn kills_go_on(self) -> bool {
        match self {
            Translator::Current => current::emit::kills_go_on(),
            Translator::Next => next::emit::kills_go_on(),
        }
    }

    pub(crate) fn user_data_dynamic_row(self) -> bool {
        match self {
            Translator::Current => current::emit::user_data_dynamic_row(),
            Translator::Next => next::emit::user_data_dynamic_row(),
        }
    }

    pub(crate) fn counts_sites(self) -> bool {
        match self {
            Translator::Current => current::emit::sites::counted(),
            Translator::Next => next::emit::sites::counted(),
        }
    }

    pub(crate) fn rules_for(self, container: &[u8]) -> [u8; 32] {
        let legacy_rules = self.legacy_rules(container);
        let use_current = legacy_rules.is_some();
        let rules = match self {
            Translator::Current => current::emit::rules_for(container),
            Translator::Next => legacy_rules.unwrap_or_else(|| next::emit::rules_for(container)),
        };
        let rules = if use_current && current::emit::intel_profile().key() != 0 {
            let mut hash = blake3::Hasher::new();
            hash.update(b"Intel DXIL");
            hash.update(current::emit::intel_sources());
            hash.update(&[current::emit::intel_profile().key()]);
            hash.update(&rules);
            *hash.finalize().as_bytes()
        } else {
            rules
        };
        let rules = shadow_tiles::rules(shadow_tiles::selected(self, container), rules);
        let rules = terrain::rules(terrain::selected(container), rules);
        let rules = temporal::rules(temporal::selected(container), rules);
        let cache_translator = if use_current { Translator::Current } else { self };
        super::amd::rules(cache_translator, current::emit::amd_profile(), rules)
    }

    pub(crate) fn differs_by_diagnostics(self, container: &[u8]) -> bool {
        match self {
            Translator::Current => current::emit::differs_by_diagnostics(container),
            Translator::Next if self.uses_current(container) => {
                current::emit::differs_by_diagnostics(container)
            }
            Translator::Next => next::emit::differs_by_diagnostics(container),
        }
    }

    pub(crate) fn differs_without_queries(self, container: &[u8]) -> bool {
        match self {
            Translator::Current => current::emit::differs_without_queries(container),
            Translator::Next if self.uses_current(container) => {
                current::emit::differs_without_queries(container)
            }
            Translator::Next => next::emit::differs_without_queries(container),
        }
    }

    pub(crate) fn translate(self, container: &[u8]) -> Result<HostShader, ShaderError> {
        if let Some(resolve) = temporal::selected(container) {
            if self == Translator::Next {
                LAST_TRANSLATION_USED_CURRENT.set(false);
            }
            return temporal::translate(self, container, resolve);
        }
        if shadow_tiles::selected(self, container)
            && let Some(shader) = shadow_tiles::translate(container)
        {
            if self == Translator::Next {
                LAST_TRANSLATION_USED_CURRENT.set(false);
            }
            return Ok(shader);
        }
        let use_current = self.uses_current(container);
        if self == Translator::Next {
            LAST_TRANSLATION_USED_CURRENT.set(use_current);
        }
        terrain::translate(self, terrain::selected(container), || match self {
            Translator::Current => current::emit::translate(container),
            Translator::Next if use_current => current::emit::translate(container),
            Translator::Next => next::emit::translate(container)
                .map(convert::host_shader)
                .map_err(convert::shader_error),
        })
        .inspect(super::content_cache::retained::translated)
    }

    pub(crate) fn translate_quad_masked(self, container: &[u8]) -> Result<HostShader, ShaderError> {
        let use_current = self.uses_current(container);
        if self == Translator::Next {
            LAST_TRANSLATION_USED_CURRENT.set(use_current);
        }
        terrain::translate(self, terrain::selected(container), || match self {
            Translator::Current => current::emit::translate_quad_masked(container),
            Translator::Next if use_current => current::emit::translate_quad_masked(container),
            Translator::Next => next::emit::translate_quad_masked(container)
                .map(convert::host_shader)
                .map_err(convert::shader_error),
        })
        .inspect(super::content_cache::retained::translated)
    }

    pub(crate) fn quad_mask_ps(self, first: &[u8]) -> Result<HostShader, ShaderError> {
        match self {
            Translator::Current => current::emit::quad_mask_ps(first),
            Translator::Next if self.uses_current(first) => current::emit::quad_mask_ps(first),
            Translator::Next => next::emit::quad_mask_ps(first)
                .map(convert::host_shader)
                .map_err(convert::shader_error),
        }
    }

    pub(crate) fn rect_list_gs(self, vs: &[u8], ps: Option<&[u8]>) -> Result<Vec<u8>, ShaderError> {
        match self {
            Translator::Current => current::emit::rect_list_gs(vs, ps),
            Translator::Next
                if self.uses_current(vs) || ps.is_some_and(|pixel| self.uses_current(pixel)) =>
            {
                current::emit::rect_list_gs(vs, ps)
            }
            Translator::Next => next::emit::rect_list_gs(vs, ps).map_err(convert::shader_error),
        }
    }

    pub(crate) fn with_fixed_rows<R>(self, f: impl FnOnce() -> R) -> R {
        match self {
            Translator::Current => current::emit::with_fixed_rows(f),
            Translator::Next => current::emit::with_fixed_rows(|| next::emit::with_fixed_rows(f)),
        }
    }

    pub(crate) fn fixed_rows_asked(self) -> bool {
        match self {
            Translator::Current => current::emit::fixed_rows_asked(),
            Translator::Next => next::emit::fixed_rows_asked(),
        }
    }

    pub(crate) fn with_fp16_exports<R>(self, mask: u8, f: impl FnOnce() -> R) -> R {
        match self {
            Translator::Current => current::emit::with_fp16_exports(mask, f),
            Translator::Next => current::emit::with_fp16_exports(mask, || {
                next::emit::with_fp16_exports(mask, f)
            }),
        }
    }

    pub(crate) fn with_pruned_outputs<R>(self, prune: &Prune, f: impl FnOnce() -> R) -> R {
        match (self, prune) {
            (_, Prune::Current(p)) => current::emit::with_pruned_outputs(p.clone(), f),
            (_, Prune::Next(p)) => next::emit::with_pruned_outputs(p.clone(), f),
        }
    }

    pub(crate) fn with_wave_unpinned<R>(self, f: impl FnOnce() -> R) -> R {
        match self {
            Translator::Current => current::emit::with_wave_unpinned(f),
            Translator::Next => current::emit::with_wave_unpinned(|| next::emit::with_wave_unpinned(f)),
        }
    }

    pub(crate) fn with_host_wave<R>(self, lanes: u32, f: impl FnOnce() -> R) -> R {
        match self {
            Translator::Current => current::emit::with_host_wave(lanes, f),
            Translator::Next => current::emit::with_host_wave(lanes, || {
                next::emit::with_host_wave(lanes, f)
            }),
        }
    }

    pub(crate) fn live_quads_fell_back(self) -> Option<ShaderError> {
        match self {
            Translator::Current => current::emit::live_quads_fell_back(),
            Translator::Next if LAST_TRANSLATION_USED_CURRENT.get() => {
                current::emit::live_quads_fell_back()
            }
            Translator::Next => next::emit::live_quads_fell_back().map(convert::shader_error),
        }
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn live_quad_kills(self, container: &[u8]) -> usize {
        match self {
            Translator::Current => current::emit::live_quad_kills(container),
            Translator::Next if self.uses_current(container) => current::emit::live_quad_kills(container),
            Translator::Next => next::emit::live_quad_kills(container),
        }
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn lane_reads(self, container: &[u8]) -> [usize; 3] {
        match self {
            Translator::Current => current::emit::lane_reads(container),
            Translator::Next if self.uses_current(container) => current::emit::lane_reads(container),
            Translator::Next => next::emit::lane_reads(container),
        }
    }

    pub(crate) fn pinned_wave(self, dxil: &[u8]) -> Option<u32> {
        match self {
            Translator::Current => current::emit::pinned_wave(dxil),
            Translator::Next => next::emit::pinned_wave(dxil),
        }
    }

    pub(crate) fn mesh_output_size(self, dxil: &[u8]) -> Option<u64> {
        match self {
            Translator::Current => current::emit::mesh_output_size(dxil),
            Translator::Next => next::emit::mesh_output_size(dxil),
        }
    }

    pub(crate) fn mesh_output_limit(self) -> u64 {
        match self {
            Translator::Current => current::emit::mesh_output_limit(),
            Translator::Next => next::emit::mesh_output_limit(),
        }
    }

    pub(crate) fn unread_outputs(
        self,
        mesh: &[u8],
        mesh_dxil: &[u8],
        pixel_dxil: &[u8],
    ) -> Option<Prune> {
        match self {
            Translator::Current => current::emit::unread_outputs(mesh, mesh_dxil, pixel_dxil)
                .map(|p| Prune::Current(Arc::new(p))),
            Translator::Next if self.uses_current(mesh) => {
                current::emit::unread_outputs(mesh, mesh_dxil, pixel_dxil)
                    .map(|p| Prune::Current(Arc::new(p)))
            }
            Translator::Next => next::emit::unread_outputs(mesh, mesh_dxil, pixel_dxil)
                .map(|p| Prune::Next(Arc::new(p))),
        }
    }

    pub(crate) fn rows_differ(self, pre: &[u8], ps: &[u8]) -> u32 {
        match self {
            Translator::Current => current::emit::rows_differ(pre, ps),
            Translator::Next if self.uses_current(pre) || self.uses_current(ps) => {
                current::emit::rows_differ(pre, ps)
            }
            Translator::Next => next::emit::rows_differ(pre, ps),
        }
    }

    pub(crate) fn inputs_unlinked(self, pre: &[u8], ps: &[u8]) -> Option<u32> {
        match self {
            Translator::Current => current::emit::inputs_unlinked(pre, ps),
            Translator::Next if self.uses_current(pre) || self.uses_current(ps) => {
                current::emit::inputs_unlinked(pre, ps)
            }
            Translator::Next => next::emit::inputs_unlinked(pre, ps),
        }
    }
}
