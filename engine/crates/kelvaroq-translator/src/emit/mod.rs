// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod alike;
#[cfg(test)]
mod alike_tests;
#[cfg(test)]
mod bench;
#[cfg(test)]
mod sim_host;
#[cfg(test)]
mod made_tests;
#[cfg(test)]
mod user_kinds_tests;
#[cfg(test)]
mod user_rows_tests;
#[cfg(test)]
mod counted_tests;
#[cfg(test)]
mod wave64_exact_tests;
#[cfg(test)]
mod wave64_tests;
#[cfg(test)]
mod wave_pin_tests;
#[cfg(test)]
mod valu_tests;
#[cfg(test)]
mod compare_tests;
#[cfg(test)]
mod f16_tests;
#[cfg(test)]
mod fp16_exports_tests;
#[cfg(test)]
mod early_outputs_tests;
#[cfg(test)]
mod exec_loops_tests;
mod bitcode;
#[cfg(test)]
mod threads_tests;
pub(crate) mod by_hash;
pub use by_hash::{code_key, rules_for};
pub mod sites;
mod container;
mod counted;
pub mod exact;
pub mod exact_check;
#[cfg(test)]
mod exact_check_tests;
#[cfg(test)]
mod float_mode_tests;
#[cfg(test)]
mod fmac_tests;
#[cfg(test)]
mod group_limit_tests;
#[cfg(test)]
mod bufsize_tests;
#[cfg(test)]
mod join_edges_tests;
#[cfg(test)]
mod loop_exit_tests;
#[cfg(feature = "host")]
pub mod host;
#[cfg(test)]
mod lane_select_tests;
mod lower;
mod made;
mod mesh_prune;
#[cfg(test)]
mod mesh_prune_tests;
mod out_rows;
#[cfg(test)]
mod out_rows_tests;
mod own_bits;
mod profile;
mod program_form;
#[cfg(test)]
mod host_profile_tests;
#[cfg(test)]
mod kill_exits_tests;
mod rect;
#[cfg(test)]
mod point_round_tests;
#[cfg(test)]
mod rq_branch_tests;
mod sampler;
#[cfg(test)]
mod scalar_wave_tests;
#[cfg(test)]
mod wave_skip_tests;
mod shader;
mod signature_part;
#[cfg(test)]
mod shadow_tiled_tests;
#[cfg(test)]
mod simt_tests;
#[cfg(test)]
mod slot_address_tests;
mod threading;
#[cfg(test)]
mod lds_bounds_tests;
#[cfg(test)]
mod lds_lockstep_tests;
#[cfg(test)]
mod tiles_tests;
#[cfg(test)]
mod uav_fence_tests;
#[cfg(test)]
mod uniform_heap_tests;
#[cfg(test)]
mod unused_descriptor_tests;
pub mod validator;
mod wave;
mod wave32_lane;
#[cfg(test)]
mod wave32_lane_tests;
#[cfg(test)]
mod mask_data_tests;
#[cfg(test)]
mod select_mask_tests;
#[cfg(test)]
mod wave_forms_tests;
#[cfg(test)]
mod zero_stride_tests;

use crate::dxbc::{Container, FourCC};
use crate::native::{HwStage, NativeProgram, RootType};
use crate::{ShaderError, io, ir, resource, structure};

use program_form::emit_program_as;
use signature_part::signature;

pub use mesh_prune::{
    MESH_OUTPUT_PRUNE, OutputPrune, inputs_unlinked, mesh_output_limit, mesh_output_prune, mesh_output_size, rows_differ,
    unread_outputs, with_pruned_outputs,
};
pub use sampler::StaticSampler;
pub use lower::{host_uses_wave32, reciprocal_census, set_host_max_wave, with_fp16_exports, with_host_wave};
pub use profile::{HostProfile, Vendor, host_profile, host_vendor, set_host_vendor};
pub use rect::rect_list_gs;
pub use shader::{pinned_wave, with_wave_unpinned};
pub use shader::{
    BYTES_IN_HEAP, CONSTANTS_IN_HEAP, CONSTANTS_REACH, MEMORY_FAULTS, MEMORY_PAGES, ROOT_CBV_SPACE, SAMPLER_SPACE, SLOT_FAULTS, SLOT_MEMORY, SLOT_SHIFTS, SLOT_STRIDES,
    SLOT_STRIDES_COUNT, SLOT_TABLES, SLOT_VIEW_ADDRESSES, slot_addresses, USER_DATA_SPACE, USER_GROUP_BASE, USER_MEMORY_BASE, USER_QUAD_MASK,
    USER_VIEW_ADDRESS, USER_VIEW_BIAS, ZERO_WORD_SPACE, heap_view_slot, set_view_heap_limit, set_view_title_limit, view_heap_limit, view_title_limit,
};
pub use shader::{
    LOOP_REPORT_COUNT, LOOP_REPORT_DWORDS, LOOP_REPORT_ENTRIES, LOOP_REPORT_PLACE, LoopStage, loop_report_read, loop_report_slot,
};

pub const DEFAULT_LOOP_LIMIT: u32 = lower::LOOP_LIMIT;

static HOST_QUERIES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_host_queries(on: bool) {
    HOST_QUERIES.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn host_queries() -> bool {
    HOST_QUERIES.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn differs_without_queries(container: &[u8]) -> bool {
    if host_queries() {
        return false;
    }
    let Ok(c) = Container::parse(container) else { return false };
    if sites::listed(by_hash::hash(&c)) {
        return true;
    }
    let Ok(native) = translated_program(&c) else { return false };
    crate::gfx10::decode(&native.code)
        .is_ok_and(|code| code.iter().any(|i| i.name().is_some_and(|n| n.starts_with("image_bvh"))))
}

pub fn loop_limit() -> u32 {
    static LIMIT: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *LIMIT.get_or_init(|| {
        if cfg!(feature = "diagnostics") {
            parse_loop_limit(std::env::var("KELVAROQ_SHADER_LOOP_LIMIT").ok().as_deref())
        } else {
            lower::LOOP_LIMIT
        }
    })
}

pub fn loop_report() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        cfg!(feature = "diagnostics") && std::env::var_os("KELVAROQ_LOOP_REPORT").is_some_and(|v| v != "0")
            || loop_caps()
    })
}
thread_local! {
    static FIRED: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[allow(dead_code)]
pub(crate) fn fired(tag: &'static str) {
    FIRED.with_borrow_mut(|f| {
        if !f.contains(&tag) {
            f.push(tag);
        }
    });
}

pub fn take_fired() -> Vec<&'static str> {
    FIRED.take()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LocalWaves {
    Off,
    Idiom,
    Approximate,
}

pub(crate) fn local_waves() -> LocalWaves {
    #[cfg(test)]
    if let Some(mode) = TEST_LOCAL.get() {
        return mode;
    }
    static MODE: std::sync::OnceLock<LocalWaves> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("KELVAROQ_WAVE_LOCAL").as_deref().map(str::trim) {
        Ok("idiom") => LocalWaves::Idiom,
        Ok("approx") => LocalWaves::Approximate,
        _ => LocalWaves::Off,
    })
}

fn paired_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_PAIRED.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_WAVE64_PAIRED").is_none_or(|v| v != "0"))
}

pub(super) fn shadow_tiled_pairs() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_SHADOW_TILED_PAIRS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_SHADOW_TILED_FORM").is_ok_and(|v| v.trim() == "pairs"))
}

pub(crate) fn scalar_wave() -> bool {
    scalar_wave_mode() != 0
}

pub(crate) fn scalar_wave_mode() -> u8 {
    #[cfg(test)]
    if let Some(mode) = TEST_SCALAR_WAVE.get() {
        return mode;
    }
    static MODE: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| parse_scalar_wave(std::env::var("KELVAROQ_SCALAR_WAVE").ok().as_deref()))
}

fn parse_scalar_wave(value: Option<&str>) -> u8 {
    match value.map(str::trim) {
        Some("0") => 0,
        Some("2") => 2,
        Some("3") => 3,
        _ => 1,
    }
}

pub(crate) fn scalar_wave_pixel() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_SCALAR_WAVE_PIXEL.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_SCALAR_WAVE_PIXEL").is_some_and(|v| v == "1"))
}

thread_local! {
    static SCALAR_WAVE_FORM: std::cell::RefCell<Option<structure::Structured>> = const { std::cell::RefCell::new(None) };
    static SCALAR_WAVE_EMITTED: std::cell::RefCell<Vec<([u8; 16], bool)>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn scalar_wave_emitted(shader: &HostShader, taken: bool) {
    if let Some(digest) = shader.dxil.get(4..20).and_then(|d| <[u8; 16]>::try_from(d).ok()) {
        SCALAR_WAVE_EMITTED.with_borrow_mut(|e| e.push((digest, taken)));
    }
}

fn scalar_wave_census(r: &Result<HostShader, ShaderError>) {
    let emitted = SCALAR_WAVE_EMITTED.take();
    let Ok(shader) = r else { return };
    let digest = shader.dxil.get(4..20);
    if let Some(&(_, taken)) = emitted.iter().rev().find(|(d, _)| digest == Some(&d[..])) {
        fired(if taken { "ALU-3" } else { "ALU-3-KEPT" });
    }
}

fn group_limit_on() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_GROUP_LIMIT.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_GROUP_LIMIT").is_none_or(|v| v.to_str().map(str::trim) != Some("0")))
}

thread_local! {
    static GROUP_OVER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_GROUP_LIMIT: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn pairs_last_off() -> bool {
    #[cfg(test)]
    if TEST_NO_PAIRS_LAST.get() {
        return true;
    }
    false
}

fn net_on() -> bool {
    #[cfg(test)]
    if TEST_NO_NET.get() {
        return false;
    }
    true
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_NO_NET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(crate) static TEST_NO_PAIRS_LAST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_LOCAL: std::cell::Cell<Option<LocalWaves>> = const { std::cell::Cell::new(None) };
    pub(crate) static TEST_PAIRED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    pub(crate) static TEST_SHADOW_TILED_PAIRS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    pub(crate) static TEST_SCALAR_WAVE: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
    pub(crate) static TEST_SCALAR_WAVE_PIXEL: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    pub(crate) static LAST_SCALAR_WAVE: std::cell::Cell<Option<Result<u32, &'static str>>> = const { std::cell::Cell::new(None) };
}

fn scalar_wave_said(_answer: Result<u32, &'static str>) {
    #[cfg(test)]
    LAST_SCALAR_WAVE.set(Some(_answer));
}

pub fn loop_caps() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_LOOP_CAPS").is_some_and(|v| !v.is_empty() && v != "0"))
}

pub fn shader_opt() -> u32 {
    static PASSES: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *PASSES.get_or_init(|| parse_shader_opt(std::env::var("KELVAROQ_SHADER_OPT").ok().as_deref()))
}

thread_local! {
    static DIRECT_BINDINGS_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Temporarily disables direct constant-buffer bindings for translator parity
/// comparisons. Runtime selection remains controlled by
/// KELVAROQ_DIRECT_BINDINGS (enabled by default).
pub fn without_direct_bindings<R>(f: impl FnOnce() -> R) -> R {
    let was = DIRECT_BINDINGS_OFF.replace(true);
    let result = f();
    DIRECT_BINDINGS_OFF.set(was);
    result
}

pub(crate) fn direct_bindings() -> bool {
    if DIRECT_BINDINGS_OFF.get() || FIXED_ROWS.get() {
        return false;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("KELVAROQ_DIRECT_BINDINGS")
            .is_none_or(|v| v.to_str().map(str::trim) != Some("0"))
    })
}

pub fn shader_flow() -> u32 {
    if FLOW_OFF.get() {
        return 0;
    }
    #[cfg(test)]
    if let Some(on) = TEST_SHADER_FLOW.get() {
        return if on { bitcode::opt::FLOW } else { 0 };
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let on = *ON.get_or_init(|| parse_shader_flow(std::env::var("KELVAROQ_SHADER_FLOW").ok().as_deref()));
    if on { bitcode::opt::FLOW } else { 0 }
}

fn parse_shader_flow(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

thread_local! {
    static FLOW_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_SHADER_FLOW: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn without_flow<T>(f: impl FnOnce() -> T) -> T {
    let was = FLOW_OFF.replace(true);
    let r = f();
    FLOW_OFF.set(was);
    r
}

pub fn mesh_early_outputs() -> bool {
    if EARLY_OFF.get() {
        return false;
    }
    #[cfg(test)]
    if let Some(on) = TEST_MESH_EARLY_OUTPUTS.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| parse_mesh_early_outputs(std::env::var("KELVAROQ_MESH_EARLY_OUTPUTS").ok().as_deref()))
}

fn parse_mesh_early_outputs(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

thread_local! {
    static EARLY_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_MESH_EARLY_OUTPUTS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

pub fn without_mesh_early_outputs<T>(f: impl FnOnce() -> T) -> T {
    let was = EARLY_OFF.replace(true);
    let r = f();
    EARLY_OFF.set(was);
    r
}

pub fn take_mesh_early_tally() -> Option<[u32; 2]> {
    lower::take_early_tally()
}

fn parse_shader_opt(value: Option<&str>) -> u32 {
    let parsed = value
        .map(str::trim)
        .and_then(|v| match v.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => v.parse().ok(),
        });
    parsed.map_or(bitcode::opt::ALL, |n| n & bitcode::opt::ALL)
}

fn parse_loop_limit(value: Option<&str>) -> u32 {
    let parsed = value
        .map(str::trim)
        .and_then(|v| match v.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => v.parse().ok(),
        });
    match parsed {
        Some(n) if n > 0 => n,
        _ => lower::LOOP_LIMIT,
    }
}

pub fn container_digest(container: &[u8]) -> [u8; 16] {
    container::hash(container.get(20..).unwrap_or_default())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostShader {
    pub stage: HwStage,
    pub dxil: Vec<u8>,
    pub user_data: Vec<UserData>,
    pub samplers: Vec<[u32; 4]>,
    pub static_samplers: Vec<StaticSampler>,
    pub root_cbvs: Vec<u8>,
    pub root_srvs: Vec<u8>,
    pub root_uavs: Vec<u8>,
    pub root_indexed_views: Vec<crate::resource::RootIndexedView>,
    pub half_views: Vec<(u8, u32)>,
    pub half_accesses: u32,
    pub lds_meetings: [u32; 2],
    pub constant_reads: Vec<(u8, u32, u32, u32)>,
    pub slot_views: Vec<(u8, u32)>,
    pub direct_cbvs: Vec<(u8, u32, u32)>,
}

pub const EVERY_ENTRY: u32 = u32::MAX;

impl HostShader {
    pub fn user_data_dwords(&self) -> u32 {
        let n = self
            .user_data
            .iter()
            .map(|u| u.index + 1)
            .max()
            .unwrap_or(0);
        n.next_multiple_of(4)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserData {
    pub index: u32,
    pub slot: u8,
    pub root: RootType,
    pub dword: u32,
}

pub fn translate(container: &[u8]) -> Result<HostShader, ShaderError> {
    let _zone = kelvaroq_tracy::zone!("shader: translate");
    let c = Container::parse(container)?;
    let native = translated_program(&c)?;
    let p = crate::spill::build(&native)?;
    if host_queries()
        && let Some(q) = sites::substituted(&c, &native, &p)
    {
        match translate_built(&c, &native, &q) {
            Ok(shader) => return Ok(shader),
            Err(e) => sites::note(by_hash::hash(&c), &format!("translated with its walks: {e}")),
        }
    }
    translate_built(&c, &native, &p)
}

pub fn translate_quad_masked(container: &[u8]) -> Result<HostShader, ShaderError> {
    lower::with_quad_mask(|| translate(container))
}

pub fn quad_mask_ps(first: &[u8]) -> Result<HostShader, ShaderError> {
    let c = Container::parse(first)?;
    let outputs = match c.part(FourCC::OSG1) {
        Some(part) => signature(part.data)?,
        None => Vec::new(),
    };
    let mut position = outputs
        .into_iter()
        .find(|e| e.kind == 3)
        .ok_or(ShaderError::Malformed("a first stage that writes no position"))?;
    position.interp = 4;
    position.usage = 0;
    let mut s = shader::Shader::new(true);
    s.inputs = vec![position];
    let b = s.entry;
    let h = s.user_data_handle();
    s.user_data = 1;
    let mut row = s.m.i32(0);
    if user_data_dynamic_row() {
        let z = s.zero_word_handle();
        let at = s.m.i32(0);
        let r = s.op(b, "cbufferLoadLegacy.i32", bitcode::Attr::ReadOnly, s.t.cbuf_ret, 59, &[z, at]);
        let zero = s.m.extract(b, r, 0);
        row = s.m.bin(b, bitcode::Bin::Add, row, zero);
    }
    let r = s.op(b, "cbufferLoadLegacy.i32", bitcode::Attr::ReadOnly, s.t.cbuf_ret, 59, &[h, row]);
    let mask = s.m.extract(b, r, 0);
    s.kill_by_quad_mask(b, 0, mask);
    s.m.terminate(b, bitcode::Term::Ret);
    Ok(HostShader {
        stage: HwStage::Ps,
        dxil: s.finish(),
        user_data: vec![UserData { index: 0, slot: 0, root: RootType::Other(USER_QUAD_MASK), dword: 0 }],
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: Vec::new(),
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
        direct_cbvs: Vec::new(),
        lds_meetings: [0; 2],
    })
}

fn translated_program(c: &Container) -> Result<NativeProgram, ShaderError> {
    let dxil = c
        .part(FourCC::DXIL)
        .ok_or(ShaderError::Malformed("no DXIL part"))?;
    crate::native_programs(dxil.data)?
        .into_iter()
        .find(|p| {
            matches!(
                p.stage,
                HwStage::Vs | HwStage::Ps | HwStage::Cs | HwStage::Ms
            )
        })
        .ok_or(ShaderError::Unsupported {
            offset: 0,
            what: "a container without a vertex, pixel, compute or mesh program",
        })
}

pub fn differs_by_diagnostics(container: &[u8]) -> bool {
    sites::counted() && Container::parse(container).is_ok_and(|c| sites::has_bodies(by_hash::hash(&c)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KillExits {
    Auto,
    Off,
    On,
    GoOn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KillForm {
    Console,
    Leave,
    GoOn,
}

impl KillExits {
    fn parse(value: Option<&str>) -> KillExits {
        match value.map(str::trim) {
            Some("0") => KillExits::Off,
            Some("1") => KillExits::On,
            Some("go-on") => KillExits::GoOn,
            _ => KillExits::Auto,
        }
    }

    fn form(self, vendor: Vendor) -> KillForm {
        match (self, vendor) {
            (KillExits::Off, _) => KillForm::Console,
            (KillExits::On, _) => KillForm::Leave,
            (KillExits::GoOn, _) | (KillExits::Auto, Vendor::Amd) => KillForm::GoOn,
            (KillExits::Auto, Vendor::Intel) => KillForm::Leave,
            (KillExits::Auto, _) => KillForm::Console,
        }
    }

    fn takes(self, vendor: Vendor) -> bool {
        self.form(vendor) == KillForm::Leave
    }
}

fn kill_exits_mode() -> KillExits {
    #[cfg(test)]
    if let Some(mode) = TEST_KILL_EXITS.get() {
        return mode;
    }
    static MODE: std::sync::OnceLock<KillExits> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| KillExits::parse(std::env::var("KELVAROQ_KILL_EXITS").ok().as_deref()))
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_KILL_EXITS: std::cell::Cell<Option<KillExits>> = const { std::cell::Cell::new(None) };
}

pub fn kill_exits() -> bool {
    kill_exits_mode().takes(host_vendor())
}

pub fn kills_go_on() -> bool {
    kill_exits_mode().form(host_vendor()) == KillForm::GoOn
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DynamicRow {
    Auto,
    Off,
    On,
}

impl DynamicRow {
    fn parse(value: Option<&str>) -> DynamicRow {
        match value.map(str::trim) {
            Some("0") => DynamicRow::Off,
            Some("1") => DynamicRow::On,
            _ => DynamicRow::Auto,
        }
    }

    fn takes(self, vendor: Vendor) -> bool {
        match self {
            DynamicRow::Off => false,
            DynamicRow::On => true,
            DynamicRow::Auto => vendor == Vendor::Nvidia,
        }
    }
}

fn dynamic_row_mode() -> DynamicRow {
    #[cfg(test)]
    if let Some(mode) = TEST_DYNAMIC_ROW.get() {
        return mode;
    }
    static MODE: std::sync::OnceLock<DynamicRow> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| DynamicRow::parse(std::env::var("KELVAROQ_USER_DATA_DYNAMIC_ROW").ok().as_deref()))
}

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_DYNAMIC_ROW: std::cell::Cell<Option<DynamicRow>> = const { std::cell::Cell::new(None) };
}

thread_local! {
    static FIXED_ROWS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn with_fixed_rows<R>(f: impl FnOnce() -> R) -> R {
    let was = FIXED_ROWS.replace(true);
    let r = f();
    FIXED_ROWS.set(was);
    r
}

pub fn fixed_rows_asked() -> bool {
    FIXED_ROWS.get()
}

pub fn user_data_dynamic_row() -> bool {
    !FIXED_ROWS.get() && dynamic_row_mode().takes(host_vendor())
}

fn translate_built(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<HostShader, ShaderError> {
    FELL_BACK.with(|f| f.set(None));
    if native.stage != HwStage::Ps {
        return structure::without_live_quads(|| translate_structured(c, native, p));
    }
    if kill_exits() && !structure::live_quad_sources(p).is_empty() {
        fired("MV-KILL-EXITS");
        return structure::without_live_quads(|| translate_structured(c, native, p));
    }
    if kills_go_on() && !structure::live_quad_sources(p).is_empty() {
        fired("MV-KILLS-GO-ON");
        return match lower::with_kills_going_on(|| translate_structured(c, native, p)) {
            Err(e) => {
                FELL_BACK.with(|f| f.set(Some(e)));
                structure::without_live_quads(|| translate_structured(c, native, p))
            }
            r => r,
        };
    }
    match translate_structured(c, native, p) {
        Err(e) if !structure::live_quad_sources(p).is_empty() => {
            FELL_BACK.with(|f| f.set(Some(e)));
            structure::without_live_quads(|| translate_structured(c, native, p))
        }
        r => r,
    }
}

thread_local! {
    static FELL_BACK: std::cell::Cell<Option<ShaderError>> = const { std::cell::Cell::new(None) };
}

pub fn live_quads_fell_back() -> Option<ShaderError> {
    FELL_BACK.take()
}

pub fn live_quads_lowered() -> [u32; 2] {
    lower::take_live_quads()
}

pub fn live_quad_kills(container: &[u8]) -> usize {
    let Ok(c) = Container::parse(container) else { return 0 };
    let Ok(native) = translated_program(&c) else { return 0 };
    if native.stage != HwStage::Ps {
        return 0;
    }
    let Ok(p) = crate::spill::build(&native) else { return 0 };
    let sources = structure::live_quad_sources(&p);
    let read: std::collections::HashSet<_> = p
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| i.name().starts_with("s_cbranch_scc"))
        .filter_map(|i| i.read(ir::Reg::Scc))
        .collect();
    p.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| i.write(ir::Reg::Scc).is_some_and(|s| read.contains(&s)))
        .filter(|i| i.writes.iter().any(|&(r, v)| matches!(r, ir::Reg::S(_)) && sources.contains(&v)))
        .count()
}

pub fn lane_reads(container: &[u8]) -> [usize; 3] {
    let Ok(c) = Container::parse(container) else { return [0; 3] };
    let Ok(native) = translated_program(&c) else { return [0; 3] };
    let Ok(p) = crate::spill::build(&native) else { return [0; 3] };
    lower::lane_reads(&p, native.stage, native.wave64)
}

fn translate_structured(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<HostShader, ShaderError> {
    let st = structure::structure(p);
    let res = resource::track(p, &native.layout, native.stage, st.as_ref().ok())?;
    let io = io::raise(p, native)?;
    let st = st?;
    emit(c, native, p, &st, &io, &res)
}

pub fn emit(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<HostShader, ShaderError> {
    let _zone = kelvaroq_tracy::zone!("shader: emit");
    SCALAR_WAVE_EMITTED.take();
    let guarded = by_hash::pairs_refused(c);
    let r = ir::with_gone(by_hash::stripped_gone(c), || {
        ir::with_lane_loop_skips(guarded, || match emit_forms(c, native, p, st, io, res) {
            Err(ShaderError::Unsupported { what, .. }) if what == lower::ONLY_DATA => {
                lower::with_measured_descriptors(|| emit_forms(c, native, p, st, io, res))
            }
            r => r,
        })
    });
    scalar_wave_census(&r);
    if let Ok(s) = &r
        && pinned_wave(&s.dxil) == Some(64)
    {
        fired("WAVEPIN-64");
    }
    r
}

fn emit_forms(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<HostShader, ShaderError> {
    if group_limit_on() && native.stage == HwStage::Cs && !lower::group_limit() {
        let notes = FIRED.with_borrow(Vec::clone);
        GROUP_OVER.set(false);
        match lower::with_group_limit(true, || emit_forms(c, native, p, st, io, res)) {
            Err(_) if GROUP_OVER.take() => {
                FIRED.set(notes);
                fired("TGSM-OVER");
            }
            r => return r,
        }
    }
    lower::take_needs();
    lower::take_live_quads();
    lower::forget_rounds();
    lower::take_first_refused();
    lower::take_first_forced();
    let _rules = by_hash::enter(by_hash::rules(c));
    let _hash = by_hash::enter_hash(by_hash::hash(c));
    let _lowering = by_hash::enter_lowering(by_hash::lowering(c));
    let split = native.stage == HwStage::Cs && native.wave64 && host_uses_wave32();
    let rtn = split && returning_atomics(p);
    let kept = |form: &'static str, local: bool| {
        if split {
            note_form(form, lower::hazards(), local, rtn);
        }
    };
    if by_hash::rule(c) == Some(by_hash::Rule::LocalWaves)
        && native.stage == HwStage::Cs
        && native.wave64
        && host_uses_wave32()
        && lower::wave_local(p, st).is_ok()
    {
        let local = lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
        if matches!(&local, Ok((_, wave)) if *wave != Some(64)) {
            kept("TILES-FORM-LOCAL-RULE", true);
            return local.map(|(shader, _)| shader);
        }
    }
    let pairs_refused = by_hash::pairs_refused(c);
    let mut paired_tried = false;
    if scalar_wave()
        && native.stage == HwStage::Cs
        && native.wave64
        && host_uses_wave32()
        && by_hash::rule(c).is_none()
        && paired_on()
        && !pairs_refused
        && !lower::lane_varying(p, st, &res.waterfall).wanted(scalar_wave_mode()).is_empty()
        && lower::lane_regions(st).is_some_and(|r| r.iter().all(|(b, _)| st.wave_any.get(*b).copied().flatten().is_some()))
    {
        paired_tried = true;
        if let Ok((shader, Some(32))) = lane_pairs(c, native, p) {
            kept("TILES-FORM-PAIRS", false);
            scalar_wave_emitted(&shader, true);
            scalar_wave_said(Ok(0));
            return Ok(shader);
        }
        lower::take_needs();
    }
    let original = emit_program(c, native, p, st, io, res);
    let original = match original {
        Err(e)
            if matches!(&e, ShaderError::Unsupported { what, .. } if *what == lower::EXEC_TRAP)
                && !(native.wave64 && host_uses_wave32()) =>
        {
            widen(c, native, p, false).map_err(|_| e)
        }
        r => r,
    };
    let mut first_hazards = lower::hazards();
    let mut first_form = "TILES-FORM-FIRST";
    let stuck = match &original {
        Ok((_, wave)) => *wave == Some(64),
        Err(ShaderError::Unsupported { what, .. }) => {
            lower::needs_every_lane(what) || *what == lower::EXEC_TRAP || *what == lower::GROUP_MEMORY
        }
        Err(_) => false,
    };
    let exact_only = matches!(&original, Err(ShaderError::Unsupported { what, .. }) if *what == lower::MASK_ELSEWHERE);
    if stuck && native.stage == HwStage::Cs && native.wave64 && host_uses_wave32() {
        let done = |r: &Result<(HostShader, Option<u32>), ShaderError>| matches!(r, Ok((_, wave)) if *wave != Some(64));
        if by_hash::rule(c) == Some(by_hash::Rule::LanePairs) && paired_on() {
            paired_tried = true;
            let paired = lane_pairs(c, native, p);
            if done(&paired) {
                kept("TILES-FORM-PAIRS", false);
                return paired.map(|(shader, _)| shader);
            }
        }
        let idiom = |p: &ir::Program, st: &structure::Structured| match lower::wave_local(p, st) {
            Ok(()) => true,
            Err(_) => false,
        };
        let form = |p: Option<ir::Program>| {
            p.and_then(|p| {
                let st = structure::structure(&p).ok()?;
                let marks: Vec<usize> = if ir::gone_on() { ir::left(&p).iter().map(|l| l.block).collect() } else { Vec::new() };
                if !lower::exec_clear_loops(&p, &st, &marks).is_empty() {
                    fired("ALU-1");
                    return None;
                }
                let io = io::raise(&p, native).ok()?;
                let res = resource::track(&p, &native.layout, native.stage, Some(&st)).ok()?;
                Some((p, st, io, res))
            })
        };
        if by_hash::rule(c) == Some(by_hash::Rule::WaveWide) {
            let again = widen(c, native, p, false);
            if done(&again) {
                kept("TILES-FORM-WIDE", false);
                return again.map(|(shader, _)| shader);
            }
        }
        if by_hash::rule(c) == Some(by_hash::Rule::WaveWideMade) {
            let again = lower::with_made(|| widen(c, native, p, false));
            if done(&again) {
                kept("TILES-FORM-WIDE-MADE", false);
                return again.map(|(shader, _)| shader);
            }
        }
        let forms = [form(ir::without_early_outs(p)), form(ir::without_skips(p, false))];
        let names = ["TILES-FORM-NO-EARLY-OUTS", "TILES-FORM-NO-SKIPS"];
        for (f, name) in forms.iter().zip(names) {
            if let Some((p, st, io, res)) = f {
                let again = emit_program(c, native, p, st, io, res);
                if done(&again) {
                    kept(name, false);
                    return again.map(|(shader, _)| shader);
                }
            }
        }
        let local = local_waves();
        let local_forms = || std::iter::once(Some((p, st, io, res))).chain(forms.iter().map(|f| f.as_ref().map(|(p, st, io, res)| (p, st, io, res))));
        let mut idiom_form = None;
        if !exact_only {
            for (p, st, io, res) in local_forms().flatten() {
                if idiom(p, st) {
                    let again = lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
                    if done(&again) {
                        idiom_form = Some((again, lower::hazards(), "TILES-FORM-LOCAL"));
                        break;
                    }
                }
            }
        }
        let mut approximate = idiom_form.is_some();
        let deep = form(ir::without_skips(p, true));
        if let Some((p, st, io, res)) = &deep {
            let again = emit_program(c, native, p, st, io, res);
            if done(&again) {
                if approximate {
                    fired("ALU-2");
                }
                kept("TILES-FORM-DEEP", false);
                return again.map(|(shader, _)| shader);
            }
        }
        if by_hash::rule(c) == Some(by_hash::Rule::ConsoleBranches) {
            let again = lower::with_console_branches(|| widen(c, native, p, true));
            if done(&again) {
                if approximate {
                    fired("ALU-2");
                }
                kept("TILES-FORM-CONSOLE-BRANCHES", false);
                return again.map(|(shader, _)| shader);
            }
        }
        if paired_on() && !paired_tried && !pairs_refused {
            let paired = lane_pairs(c, native, p);
            if done(&paired) {
                fired("ALU-2");
                kept("TILES-FORM-PAIRS", false);
                return paired.map(|(shader, _)| shader);
            }
        }
        if lower::rounds_refused() {
            let bases = [
                Some(p),
                deep.as_ref().map(|f| &f.0),
                forms[1].as_ref().map(|f| &f.0),
                forms[0].as_ref().map(|f| &f.0),
            ];
            for base in bases.into_iter().flatten() {
                let again = widen(c, native, base, false);
                if done(&again) {
                    if approximate {
                        fired("ALU-2");
                    }
                    kept("TILES-FORM-WIDEN", false);
                    return again.map(|(shader, _)| shader);
                }
            }
        }
        if local != LocalWaves::Off
            && let Some((again, hazards, name)) = idiom_form.take()
        {
            if split {
                note_form(name, hazards, true, rtn);
            }
            return again.map(|(shader, _)| shader);
        }
        let mut approx_form = idiom_form;
        if !exact_only && !approximate {
            let tiers = local_forms()
                .flatten()
                .filter(|(p, st, ..)| !idiom(p, st))
                .map(|f| (false, f))
                .chain(forms.iter().flatten().map(|(p, st, io, res)| (true, (p, st, io, res))))
                .chain(std::iter::once((true, (p, st, io, res))));
            for (any, (p, st, io, res)) in tiers {
                let again = if any {
                    lower::with_local_waves_any(|| emit_program(c, native, p, st, io, res))
                } else {
                    lower::with_local_waves(|| emit_program(c, native, p, st, io, res))
                };
                if done(&again) {
                    let name = if any { "TILES-FORM-LOCAL-ANY" } else { "TILES-FORM-LOCAL-APPROX" };
                    if local == LocalWaves::Approximate {
                        kept(name, true);
                        return again.map(|(shader, _)| shader);
                    }
                    approximate = true;
                    approx_form = Some((again, lower::hazards(), name));
                    break;
                }
            }
        }
        if !approximate {
            let bases = [
                deep.as_ref().map(|f| &f.0),
                forms[1].as_ref().map(|f| &f.0),
                forms[0].as_ref().map(|f| &f.0),
                Some(p),
            ];
            if let Some(base) = bases.into_iter().flatten().next() {
                let again = widen(c, native, base, false);
                if done(&again) {
                    kept("TILES-FORM-WIDEN", false);
                    return again.map(|(shader, _)| shader);
                }
            }
        }
        if net_on() {
            if lower::take_first_forced() {
                let before = lower::without_first_lane(|| emit_program(c, native, p, st, io, res));
                if done(&before) {
                    fired("ALU-2-FALLBACK");
                    fired("FIRSTLANE-FALLBACK");
                    kept("TILES-FORM-FIRST", false);
                    return before.map(|(shader, _)| shader);
                }
            }
            if lower::take_first_refused() {
                let before = lower::with_first_lane_own(|| -> Option<(Result<(HostShader, Option<u32>), ShaderError>, &'static str, bool)> {
                    let first = emit_program(c, native, p, st, io, res);
                    if done(&first) {
                        return Some((first, "TILES-FORM-FIRST", false));
                    }
                    for (f, name) in forms.iter().zip(names) {
                        if let Some((p, st, io, res)) = f {
                            let again = emit_program(c, native, p, st, io, res);
                            if done(&again) {
                                return Some((again, name, false));
                            }
                        }
                    }
                    if !exact_only {
                        for (p, st, io, res) in local_forms().flatten().filter(|(p, st, ..)| idiom(p, st)) {
                            let again = lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
                            if done(&again) {
                                return Some((again, "TILES-FORM-LOCAL", true));
                            }
                        }
                    }
                    if let Some((p, st, io, res)) = &deep {
                        let again = emit_program(c, native, p, st, io, res);
                        if done(&again) {
                            return Some((again, "TILES-FORM-DEEP", false));
                        }
                    }
                    if by_hash::rule(c) == Some(by_hash::Rule::ConsoleBranches) {
                        let again = lower::with_console_branches(|| widen(c, native, p, true));
                        if done(&again) {
                            return Some((again, "TILES-FORM-CONSOLE-BRANCHES", false));
                        }
                    }
                    if !exact_only {
                        let tiers = local_forms()
                            .flatten()
                            .filter(|(p, st, ..)| !idiom(p, st))
                            .map(|f| (false, f))
                            .chain(forms.iter().flatten().map(|(p, st, io, res)| (true, (p, st, io, res))))
                            .chain(std::iter::once((true, (p, st, io, res))));
                        for (any, (p, st, io, res)) in tiers {
                            let again = if any {
                                lower::with_local_waves_any(|| emit_program(c, native, p, st, io, res))
                            } else {
                                lower::with_local_waves(|| emit_program(c, native, p, st, io, res))
                            };
                            if done(&again) {
                                return Some((again, if any { "TILES-FORM-LOCAL-ANY" } else { "TILES-FORM-LOCAL-APPROX" }, true));
                            }
                        }
                    }
                    let bases = [deep.as_ref().map(|f| &f.0), forms[1].as_ref().map(|f| &f.0), forms[0].as_ref().map(|f| &f.0), Some(p)];
                    let base = bases.into_iter().flatten().next()?;
                    let again = widen(c, native, base, false);
                    done(&again).then_some((again, "TILES-FORM-WIDEN", false))
                });
                if let Some((again, name, local_form)) = before {
                    fired("ALU-2-FALLBACK");
                    kept(name, local_form);
                    return again.map(|(shader, _)| shader);
                }
            }
            if let Some((again, hazards, name)) = approx_form {
                fired("ALU-2-FALLBACK");
                if split {
                    note_form(name, hazards, true, rtn);
                }
                return again.map(|(shader, _)| shader);
            }
        }
        if approximate {
            fired("ALU-2");
        }
        if pairs_refused && paired_on() && !pairs_last_off() {
            let paired = lane_pairs(c, native, p);
            if done(&paired) {
                fired("TILES-PAIRS-LAST");
                kept("TILES-FORM-PAIRS", false);
                return paired.map(|(shader, _)| shader);
            }
        }
    }
    let original = match original {
        Err(ShaderError::Unsupported { what, .. })
            if native.stage == HwStage::Cs && what == lower::LANE_MASK =>
        {
            let again = widen(c, native, p, false);
            let again = match again {
                Ok(_) => {
                    first_form = "TILES-FORM-LANE-MASK-WIDEN";
                    again
                }
                Err(_) => emit_program(c, native, p, st, io, res),
            };
            first_hazards = lower::hazards();
            again
        }
        other => other,
    };
    if split && let Ok((_, wave)) = &original {
        let form = if *wave == Some(64) { "TILES-FORM-STILL-64" } else { first_form };
        note_form(form, first_hazards, false, rtn);
    }
    let original = original.map(|(shader, _)| shader);
    if !matches!(original, Err(ShaderError::Unsupported { .. })) {
        return original;
    }
    let edges = threading::constant_edges(p, st);
    if edges.is_empty() {
        return original;
    }
    let p = ir::thread_edges(p, &edges)?;
    let st = structure::structure(&p)?;
    let io = io::raise(&p, native)?;
    let res = resource::track(&p, &native.layout, native.stage, Some(&st))?;
    let threaded = emit_program(c, native, &p, &st, &io, &res);
    if let Ok((_, wave)) = &threaded {
        kept(if *wave == Some(64) { "TILES-FORM-STILL-64" } else { "TILES-FORM-THREADED" }, false);
    }
    threaded.map(|(shader, _)| shader)
}

fn note_form(form: &'static str, hazards: u8, local: bool, rtn: bool) {
    fired(form);
    if hazards & lower::LOOP_MEET != 0 {
        fired("TILES-LOOP-MEET");
    }
    if hazards & lower::FIRST_OWN != 0 {
        fired("TILES-FIRST-OWN");
    }
    if rtn {
        fired("TILES-RTN-ATOMIC");
        if local {
            fired("TILES-HALF-RESERVE");
        }
    }
}

fn returning_atomics(p: &ir::Program) -> bool {
    p.blocks.iter().flat_map(|b| &b.insts).any(|i| {
        let name = i.name();
        (name.contains("_atomic_") || name.starts_with("ds_") && name.contains("_rtn"))
            && i.writes.iter().any(|w| matches!(w.0, ir::Reg::V(_)))
    })
}

const WIDE_BARRIER: &str = "a group barrier in a branch taken wave-wide, in a group of several waves";

fn wide_barrier_guard() -> bool {
    #[cfg(test)]
    if let Some(on) = TEST_WIDE_BARRIER_GUARD.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_WIDE_BARRIER_GUARD").is_none_or(|v| v.to_str().map(str::trim) != Some("0")))
}

#[cfg(test)]
thread_local! {
    static TEST_WIDE_BARRIER_GUARD: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

fn wide_barrier_refused(native: &NativeProgram, p: &ir::Program, st: &structure::Structured, wide: &std::collections::HashSet<usize>) -> bool {
    let several = match native.io {
        crate::native::StageIo::Cs(cs) => cs.threads.iter().product::<u32>() > if native.wave64 { 64 } else { 32 },
        _ => false,
    };
    several && wide_barrier_guard() && barrier_in_wide(p, st, wide)
}

fn barrier_in_wide(p: &ir::Program, st: &structure::Structured, wide: &std::collections::HashSet<usize>) -> bool {
    let barrier = |b: usize| p.blocks.get(b).is_some_and(|block| block.insts.iter().any(|i| i.name() == "s_barrier"));
    match lower::with_console_branches(|| lower::branch_regions(st, true)) {
        Some(regions) => regions
            .iter()
            .filter(|(d, _)| wide.contains(d))
            .any(|(_, region)| region.iter().enumerate().any(|(b, &inside)| inside && barrier(b))),
        None => (0..p.blocks.len()).any(barrier),
    }
}

fn widen(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    per_lane_resources: bool,
) -> Result<(HostShader, Option<u32>), ShaderError> {
    const NOT: ShaderError = ShaderError::Unsupported {
        offset: 0,
        what: "wave-wide branches in a thread group of several console waves",
    };
    match native.io {
        crate::native::StageIo::Cs(_) if !(native.wave64 && host_uses_wave32()) => {}
        crate::native::StageIo::Cs(cs) if cs.threads.iter().product::<u32>() == 64 => {}
        _ => return Err(NOT),
    }
    let mut wide = std::collections::HashSet::new();
    let per_lane = if per_lane_resources {
        let st = structure::structure(p)?;
        Some(resource::track(p, &native.layout, native.stage, Some(&st))?)
    } else {
        None
    };
    loop {
        let st = structure::structure_wide(p, &wide)?;
        let loops: Vec<usize> = lower::exec_clear_loops(p, &st, &[]).into_iter().filter(|b| !wide.contains(b)).collect();
        if !loops.is_empty() {
            fired("ALU-1");
            if loops.iter().any(|&b| st.wave_any.get(b).copied().flatten().is_none()) {
                return Err(ShaderError::Unsupported {
                    offset: 0,
                    what: "a loop lanes outside EXEC cannot leave, without a whole-wave decision",
                });
            }
            wide.extend(loops);
            continue;
        }
        if wide_barrier_refused(native, p, &st, &wide) {
            fired("WIDE-BARRIER-REFUSED");
            return Err(ShaderError::Unsupported { offset: 0, what: WIDE_BARRIER });
        }
        let io = io::raise(p, native)?;
        let tracked;
        let res = match &per_lane {
            Some(res) => res,
            None => {
                tracked = resource::track(p, &native.layout, native.stage, Some(&st))?;
                &tracked
            }
        };
        lower::take_needs();
        let r = emit_program(c, native, p, &st, &io, res);
        let needs = lower::take_needs();
        let stuck = matches!(&r, Err(ShaderError::Unsupported { what, .. })
                if lower::needs_every_lane(what) || *what == lower::LANE_MASK && !needs.is_empty())
            || matches!(&r, Ok((_, Some(64)))) && !needs.is_empty();
        if !stuck {
            if lower::made_on() && r.is_ok() {
                let escapes = SCALAR_WAVE_FORM.with_borrow(|form| lower::scalar_escapes(p, form.as_ref().unwrap_or(&st)));
                if escapes.is_none_or(|e| !e.is_empty()) {
                    return Err(ShaderError::Unsupported {
                        offset: 0,
                        what: "a scalar written where some lanes run, read where the others run",
                    });
                }
            }
            return r;
        }
        let more: Vec<usize> = lower::branches_around_of(p, &st, res, &needs)
            .unwrap_or_default()
            .into_iter()
            .filter(|b| !wide.contains(b))
            .collect();
        if more.is_empty() {
            return r;
        }
        wide.extend(more);
    }
}

fn corner_index_mask() -> u32 {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("KELVAROQ_MESH_EDGE_FLAGS").is_some_and(|v| v == "1")) {
        0x1FF
    } else {
        0x3FF
    }
}

fn lane_pairs(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<(HostShader, Option<u32>), ShaderError> {
    let per_lane = structure::structure(p)?;
    let wide: std::collections::HashSet<usize> =
        (0..p.blocks.len()).filter(|&b| per_lane.wave_any.get(b).copied().flatten().is_some()).collect();
    let st = structure::structure_wide(p, &wide)?;
    let io = io::raise(p, native)?;
    let res = resource::track(p, &native.layout, native.stage, Some(&st))?;
    lower::take_needs();
    let r = lower::with_lane_pairs(|| emit_program(c, native, p, &st, &io, &res));
    lower::take_needs();
    r
}

fn emit_program(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<(HostShader, Option<u32>), ShaderError> {
    SCALAR_WAVE_FORM.set(None);
    if !scalar_wave() {
        return emit_program_as(c, native, p, st, io, res);
    }
    match scalars_for_the_wave(native, p, st, res) {
        Ok(None) => return emit_program_as(c, native, p, st, io, res),
        Err(why) => scalar_wave_said(Err(why)),
        Ok(Some((wide, tracked, n))) => {
            let before = lower::take_needs();
            let r = emit_program_as(c, native, p, &wide, io, &tracked);
            let why = match &r {
                Ok((_, Some(64))) if native.wave64 && host_uses_wave32() => Some("the wave-wide form asks for 64 lanes"),
                Ok(_) => None,
                Err(_) => Some("the wave-wide form does not translate"),
            };
            match why {
                None => {
                    let mut needs = before;
                    for b in lower::take_needs() {
                        if !needs.contains(&b) {
                            needs.push(b);
                        }
                    }
                    lower::set_needs(needs);
                    if let Ok((shader, _)) = &r {
                        scalar_wave_emitted(shader, true);
                    }
                    scalar_wave_said(Ok(n));
                    SCALAR_WAVE_FORM.set(Some(wide));
                    return r;
                }
                Some(why) => {
                    lower::set_needs(before);
                    scalar_wave_said(Err(why));
                }
            }
        }
    }
    let r = emit_program_as(c, native, p, st, io, res);
    if let Ok((shader, _)) = &r {
        scalar_wave_emitted(shader, false);
    }
    r
}

fn scalars_for_the_wave(
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    res: &resource::Resources,
) -> Result<Option<(structure::Structured, resource::Resources, u32)>, &'static str> {
    let mode = scalar_wave_mode();
    let mut branches = lower::lane_varying(p, st, &res.waterfall).wanted(mode);
    if branches.is_empty() {
        return Ok(None);
    }
    match (native.stage, &native.io) {
        (HwStage::Cs, crate::native::StageIo::Cs(cs)) => {
            if native.wave64 && host_uses_wave32() && cs.threads.iter().product::<u32>() != 64 {
                return Err("wave-wide branches in a thread group of several console waves");
            }
        }
        (HwStage::Ps, _) if scalar_wave_pixel() => {}
        (HwStage::Ps, _) => return Err("pixel scalars apart (KELVAROQ_SCALAR_WAVE_PIXEL off)"),
        _ => return Err("scalars apart outside compute and pixel"),
    }
    let mut wide: std::collections::HashSet<usize> = st.wide.clone();
    let mut cur = st.clone();
    let mut traced = None;
    for _ in 0..64 {
        let new: Vec<usize> = branches.iter().copied().filter(|b| !wide.contains(b)).collect();
        if new.is_empty() {
            break;
        }
        if new.iter().any(|&b| cur.wave_any.get(b).copied().flatten().is_none()) {
            return Err("a branch whose wave-wide meaning is not known");
        }
        wide.extend(new);
        loop {
            cur = structure::structure_wide(p, &wide).map_err(|_| "no wave-wide structure")?;
            let loops: Vec<usize> = lower::exec_clear_loops(p, &cur, &[]).into_iter().filter(|b| !wide.contains(b)).collect();
            if loops.is_empty() {
                break;
            }
            fired("ALU-1");
            if loops.iter().any(|&b| cur.wave_any.get(b).copied().flatten().is_none()) {
                return Err("a loop lanes outside EXEC cannot leave, without a whole-wave decision");
            }
            wide.extend(loops);
        }
        let t = resource::track(p, &native.layout, native.stage, Some(&cur)).map_err(|_| "resources not traced through the wave-wide structure")?;
        branches = lower::lane_varying(p, &cur, &t.waterfall).wanted(mode);
        traced = Some(t);
    }
    if branches.iter().any(|b| !wide.contains(b)) {
        return Err("scalars still apart after 64 rounds");
    }
    let traced = traced.ok_or("no wave-wide structure")?;
    Ok(Some((cur, traced, (wide.len() - st.wide.len()) as u32)))
}

fn psv_interps(
    d: &[u8],
    inputs: bool,
) -> Option<std::collections::HashMap<(bool, u32, u8, u8), u8>> {
    use crate::dxbc::u32_at;
    let info_sz = u32_at(d, 0).ok()? as usize;
    if info_sz < 36 || 4 + info_sz > d.len() {
        return None;
    }
    let in_el = usize::from(*d.get(4 + 28)?);
    let out_el = usize::from(*d.get(4 + 29)?);
    let mut pos = 4 + info_sz;
    let res_cnt = u32_at(d, pos).ok()? as usize;
    pos += 4;
    if res_cnt > 0 {
        let res_sz = u32_at(d, pos).ok()? as usize;
        pos = pos.checked_add(4)?.checked_add(res_cnt.checked_mul(res_sz)?)?;
    }
    let str_len = u32_at(d, pos).ok()? as usize;
    pos = pos.checked_add(4)?.checked_add(str_len)?;
    let idx_cnt = u32_at(d, pos).ok()? as usize;
    pos = pos.checked_add(4)?.checked_add(idx_cnt.checked_mul(4)?)?;
    if pos >= d.len() {
        return Some(std::collections::HashMap::new());
    }
    let el_sz = u32_at(d, pos).ok()? as usize;
    pos += 4;
    if el_sz < 14 {
        return None;
    }
    let (start, count) = if inputs { (0, in_el) } else { (in_el, out_el) };
    let end = start.checked_add(count)?;
    if pos.checked_add(end.checked_mul(el_sz)?)? > d.len() {
        return None;
    }
    let mut out = std::collections::HashMap::with_capacity(count);
    for k in start..end {
        let e = &d[pos + k * el_sz..pos + (k + 1) * el_sz];
        let alloc = e[10] >> 6 & 1 != 0;
        let key = if alloc {
            (true, u32::from(e[9]), (e[10] >> 4) & 3, 0)
        } else {
            (false, 0, 0, e[11])
        };
        out.insert(key, e[13]);
    }
    Some(out)
}

#[cfg(test)]
mod core_contract_tests;
