// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::{convert, current, next};

#[macro_export]
macro_rules! program_conversion {
    ($module:ident: $from:ident => $to:ident) => {
        #[doc = concat!("Console programs of the ", stringify!($from), " translator for the ", stringify!($to), " one.")]
        pub mod $module {
            use super::{$from, $to};

            pub fn program(program: &$from::NativeProgram) -> $to::NativeProgram {
                let $from::NativeProgram { stage, wave64, vgprs, layout, used, io, code } = program;
                $to::NativeProgram {
                    stage: hw_stage(*stage),
                    wave64: *wave64,
                    vgprs: *vgprs,
                    layout: layout.iter().map(root_param).collect(),
                    used: used.iter().map(used_resource).collect(),
                    io: stage_io(io),
                    code: code.clone(),
                }
            }

            pub fn hw_stage(stage: $from::HwStage) -> $to::HwStage {
                match stage {
                    $from::HwStage::Ls => $to::HwStage::Ls,
                    $from::HwStage::Hs => $to::HwStage::Hs,
                    $from::HwStage::Es => $to::HwStage::Es,
                    $from::HwStage::Gs => $to::HwStage::Gs,
                    $from::HwStage::Vs => $to::HwStage::Vs,
                    $from::HwStage::Ps => $to::HwStage::Ps,
                    $from::HwStage::Ms => $to::HwStage::Ms,
                    $from::HwStage::Cs => $to::HwStage::Cs,
                }
            }

            pub fn root_type(root: $from::RootType) -> $to::RootType {
                match root {
                    $from::RootType::Constants => $to::RootType::Constants,
                    $from::RootType::Descriptor => $to::RootType::Descriptor,
                    $from::RootType::Table => $to::RootType::Table,
                    $from::RootType::ImmediateSampler => $to::RootType::ImmediateSampler,
                    $from::RootType::ResourceHeap => $to::RootType::ResourceHeap,
                    $from::RootType::SamplerHeap => $to::RootType::SamplerHeap,
                    $from::RootType::Other(code) => $to::RootType::Other(code),
                }
            }

            pub fn root_param(param: &$from::RootParam) -> $to::RootParam {
                let $from::RootParam { root, table_offset_dwords, sgprs, base_register, user_data, slot } = *param;
                $to::RootParam { root: root_type(root), table_offset_dwords, sgprs, base_register, user_data, slot }
            }

            pub fn resource_type(kind: $from::ResourceType) -> $to::ResourceType {
                match kind {
                    $from::ResourceType::Srv => $to::ResourceType::Srv,
                    $from::ResourceType::Sampler => $to::ResourceType::Sampler,
                    $from::ResourceType::Cbv => $to::ResourceType::Cbv,
                    $from::ResourceType::Uav => $to::ResourceType::Uav,
                    $from::ResourceType::Other(code) => $to::ResourceType::Other(code),
                }
            }

            pub fn used_resource(used: &$from::UsedResource) -> $to::UsedResource {
                let $from::UsedResource { kind, root, table_offset_dwords, lower_bound, stride, dwords, user_data, slot } = *used;
                $to::UsedResource {
                    kind: resource_type(kind),
                    root: root_type(root),
                    table_offset_dwords,
                    lower_bound,
                    stride,
                    dwords,
                    user_data,
                    slot,
                }
            }

            pub fn stage_io(io: &$from::native::StageIo) -> $to::native::StageIo {
                match io {
                    $from::native::StageIo::None => $to::native::StageIo::None,
                    $from::native::StageIo::Vs { inputs, outputs } => $to::native::StageIo::Vs {
                        inputs: inputs.iter().map(vs_input).collect(),
                        outputs: outputs.iter().map(vs_output).collect(),
                    },
                    $from::native::StageIo::Ps { inputs, input_addr, db_shader_control, patches } => $to::native::StageIo::Ps {
                        inputs: inputs.iter().map(ps_input).collect(),
                        input_addr: *input_addr,
                        db_shader_control: *db_shader_control,
                        patches: patches.iter().map(export_patch).collect(),
                    },
                    $from::native::StageIo::Cs(compute) => {
                        let $from::native::ComputeIo { rsrc2, threads } = *compute;
                        $to::native::StageIo::Cs($to::native::ComputeIo { rsrc2, threads })
                    }
                    $from::native::StageIo::Ms(mesh) => $to::native::StageIo::Ms(mesh_io(mesh)),
                }
            }

            pub fn usage(usage: $from::native::Usage) -> $to::native::Usage {
                match usage {
                    $from::native::Usage::Generic => $to::native::Usage::Generic,
                    $from::native::Usage::ClipDistance => $to::native::Usage::ClipDistance,
                    $from::native::Usage::Other(code) => $to::native::Usage::Other(code),
                }
            }

            fn vs_input(input: &$from::native::VsInput) -> $to::native::VsInput {
                let $from::native::VsInput { usage: kind, row, mask, vgpr } = *input;
                $to::native::VsInput { usage: usage(kind), row, mask, vgpr }
            }

            fn vs_output(output: &$from::native::VsOutput) -> $to::native::VsOutput {
                let $from::native::VsOutput { usage: kind, row, param, fp16, pack2 } = *output;
                $to::native::VsOutput { usage: usage(kind), row, param, fp16, pack2 }
            }

            fn ps_input(input: &$from::native::PsInput) -> $to::native::PsInput {
                let $from::native::PsInput { usage: kind, row, mask, attr, flat, fp16, pack2, row2 } = *input;
                $to::native::PsInput { usage: usage(kind), row, mask, attr, flat, fp16, pack2, row2 }
            }

            fn export_patch(patch: &$from::native::ExportPatch) -> $to::native::ExportPatch {
                let $from::native::ExportPatch { mrt, offset, code } = patch;
                $to::native::ExportPatch { mrt: *mrt, offset: *offset, code: code.clone() }
            }

            fn mesh_io(mesh: &$from::native::MeshIo) -> $to::native::MeshIo {
                let $from::native::MeshIo { outputs, clip_cntl, threads, max_vertices, max_primitives, topology, lds_bytes } =
                    mesh;
                $to::native::MeshIo {
                    outputs: outputs.iter().map(vs_output).collect(),
                    clip_cntl: *clip_cntl,
                    threads: *threads,
                    max_vertices: *max_vertices,
                    max_primitives: *max_primitives,
                    topology: *topology,
                    lds_bytes: *lds_bytes,
                }
            }
        }
    };
}

program_conversion!(to_next: current => next);
#[cfg(feature = "compare")]
program_conversion!(to_current: next => current);

#[cfg(feature = "compare")]
pub fn empty_container() -> Vec<u8> {
    let mut bytes = b"DXBC".to_vec();
    bytes.extend_from_slice(&[0; 16]);
    for word in [1u32, 32, 0] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes
}

#[cfg(feature = "compare")]
pub fn compute(code: Vec<u8>, wave64: bool, vgprs: u16) -> current::NativeProgram {
    current::NativeProgram {
        stage: current::HwStage::Cs,
        wave64,
        vgprs,
        layout: Vec::new(),
        used: Vec::new(),
        io: current::native::StageIo::Cs(current::native::ComputeIo {
            rsrc2: 0,
            threads: [64, 1, 1],
        }),
        code,
    }
}

pub fn current_translation(
    container: &[u8],
    native: &current::NativeProgram,
) -> Result<current::emit::HostShader, current::ShaderError> {
    use current::{io, resource, spill, structure};
    let c = current::Container::parse(container)?;
    let p = spill::build(native)?;
    let translate = || {
        let st = structure::structure(&p);
        let res = resource::track(&p, &native.layout, native.stage, st.as_ref().ok())?;
        let io = io::raise(&p, native)?;
        current::emit::emit(&c, native, &p, &st?, &io, &res)
    };
    if native.stage == current::HwStage::Ps {
        translate()
    } else {
        structure::without_live_quads(translate)
    }
}

pub fn next_translation(
    container: &[u8],
    native: &current::NativeProgram,
) -> Result<current::emit::HostShader, current::ShaderError> {
    next_stages(container, &to_next::program(native))
        .map(convert::host_shader)
        .map_err(convert::shader_error)
}

fn next_stages(
    container: &[u8],
    native: &next::NativeProgram,
) -> Result<next::emit::HostShader, next::ShaderError> {
    use next::{io, resource, spill, structure};
    let c = next::Container::parse(container)?;
    let p = spill::build(native)?;
    let translate = || {
        let st = structure::structure(&p);
        let res = resource::track(&p, &native.layout, native.stage, st.as_ref().ok())?;
        let io = io::raise(&p, native)?;
        next::emit::emit(&c, native, &p, &st?, &io, &res)
    };
    if native.stage == next::HwStage::Ps {
        translate()
    } else {
        structure::without_live_quads(translate)
    }
}

#[cfg(feature = "compare")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fared {
    Translated,
    Refused,
    Panicked { same_words: bool },
}

#[cfg(feature = "compare")]
pub fn both(
    container: &[u8],
    native: &current::NativeProgram,
    lanes: Option<u32>,
) -> Result<Fared, String> {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let message = |payload: Box<dyn std::any::Any + Send>| {
        payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_default()
    };
    let current = catch_unwind(AssertUnwindSafe(|| match lanes {
        Some(lanes) => current::emit::with_host_wave(lanes, || {
            current::emit::with_lists_only(|| current_translation(container, native))
        }),
        None => current::emit::with_lists_only(|| current_translation(container, native)),
    }))
    .map_err(message);
    let next = catch_unwind(AssertUnwindSafe(|| match lanes {
        Some(lanes) => next::emit::with_host_wave(lanes, || {
            next::emit::without_direct_bindings(|| next_translation(container, native))
        }),
        None => next::emit::without_direct_bindings(|| next_translation(container, native)),
    }))
    .map_err(message);
    match (current, next) {
        (Ok(Ok(a)), Ok(Ok(b))) if a == b => Ok(Fared::Translated),
        (Ok(Err(a)), Ok(Err(b))) if a == b => Ok(Fared::Refused),
        (Err(a), Err(b)) => Ok(Fared::Panicked { same_words: a == b }),
        (Ok(Ok(a)), Ok(Ok(b))) if a.dxil != b.dxil => Err(format!(
            "DXIL of {} and {} bytes, first difference at byte {:?}",
            a.dxil.len(),
            b.dxil.len(),
            a.dxil.iter().zip(&b.dxil).position(|(x, y)| x != y)
        )),
        (Ok(Ok(a)), Ok(Ok(b))) => Err(format!(
            "the same DXIL, bound otherwise: {a:?} against {b:?}"
        )),
        (a, b) => Err(format!(
            "{:?} against {:?}",
            a.map(|r| r.map(|s| s.dxil.len())),
            b.map(|r| r.map(|s| s.dxil.len()))
        )),
    }
}

#[cfg(feature = "compare")]
#[derive(Default)]
pub struct Tally {
    translated: usize,
    refused: usize,
    panicked: usize,
    panics_worded_apart: Vec<String>,
    differ: Vec<String>,
    differing: usize,
}

#[cfg(feature = "compare")]
impl Tally {
    const NAMED: usize = 8;

    pub fn add(&mut self, name: impl FnOnce() -> String, fared: Result<Fared, String>) {
        match fared {
            Ok(Fared::Translated) => self.translated += 1,
            Ok(Fared::Refused) => self.refused += 1,
            Ok(Fared::Panicked { same_words }) => {
                self.panicked += 1;
                if !same_words && self.panics_worded_apart.len() < Self::NAMED {
                    self.panics_worded_apart.push(name());
                }
            }
            Err(why) => {
                self.differing += 1;
                if self.differ.len() < Self::NAMED {
                    self.differ.push(format!("{}: {why}", name()));
                }
            }
        }
    }

    pub fn check(&self, corpus: &str, at_least: usize) {
        let total = self.translated + self.refused + self.panicked + self.differing;
        assert!(
            self.differing == 0,
            "{corpus}: {} of {total} programs differ between the two translators:\n{}",
            self.differing,
            self.differ.join("\n")
        );
        assert!(
            self.translated >= at_least,
            "{corpus}: {} translations, {at_least} expected at least",
            self.translated
        );
        println!(
            "{corpus}: {total} programs through the facade, the same in both translators \
             ({} translated, {} refused, {} panicked; panics worded apart: {:?})",
            self.translated, self.refused, self.panicked, self.panics_worded_apart
        );
    }
}

#[cfg(feature = "compare")]
pub fn next_host_shader(shader: current::emit::HostShader) -> next::emit::HostShader {
    let current::emit::HostShader {
        stage,
        dxil,
        user_data,
        samplers,
        static_samplers,
        root_cbvs,
        root_srvs,
        root_uavs,
        root_indexed_views,
        half_views,
        half_accesses,
        lds_meetings,
        constant_reads,
        slot_views,
        direct_cbvs,
    } = shader;
    next::emit::HostShader {
        stage: to_next::hw_stage(stage),
        dxil,
        user_data: user_data.into_iter().map(next_user_data_word).collect(),
        samplers,
        static_samplers: static_samplers
            .into_iter()
            .map(next_static_sampler)
            .collect(),
        root_cbvs,
        root_srvs,
        root_uavs,
        root_indexed_views: root_indexed_views
            .into_iter()
            .map(next_root_indexed_view)
            .collect(),
        half_views,
        half_accesses,
        lds_meetings,
        constant_reads,
        slot_views,
        direct_cbvs,
    }
}

#[cfg(feature = "compare")]
pub fn next_user_data_word(word: current::emit::UserData) -> next::emit::UserData {
    let current::emit::UserData {
        index,
        slot,
        root,
        dword,
    } = word;
    next::emit::UserData {
        index,
        slot,
        root: to_next::root_type(root),
        dword,
    }
}

#[cfg(feature = "compare")]
pub fn next_static_sampler(sampler: current::emit::StaticSampler) -> next::emit::StaticSampler {
    let current::emit::StaticSampler {
        filter,
        address,
        mip_lod_bias,
        max_anisotropy,
        comparison,
        border,
        min_lod,
        max_lod,
    } = sampler;
    next::emit::StaticSampler {
        filter,
        address,
        mip_lod_bias,
        max_anisotropy,
        comparison,
        border,
        min_lod,
        max_lod,
    }
}

#[cfg(feature = "compare")]
pub fn next_root_indexed_view(
    view: current::resource::RootIndexedView,
) -> next::resource::RootIndexedView {
    let current::resource::RootIndexedView {
        table_slot,
        constant_slot,
        constant_dword,
        byte_offset,
        shift,
    } = view;
    next::resource::RootIndexedView {
        table_slot,
        constant_slot,
        constant_dword,
        byte_offset,
        shift,
    }
}

#[cfg(feature = "compare")]
pub fn next_shader_error(error: current::ShaderError) -> next::ShaderError {
    match error {
        current::ShaderError::NotDxbc => next::ShaderError::NotDxbc,
        current::ShaderError::Malformed(what) => next::ShaderError::Malformed(what),
        current::ShaderError::Isa { offset, reason } => next::ShaderError::Isa { offset, reason },
        current::ShaderError::Unsupported { offset, what } => {
            next::ShaderError::Unsupported { offset, what }
        }
    }
}

#[cfg(feature = "compare")]
pub fn next_host_profile(profile: current::emit::HostProfile) -> next::emit::HostProfile {
    let current::emit::HostProfile { vendor, wave32 } = profile;
    next::emit::HostProfile {
        vendor: convert::next_vendor(vendor),
        wave32,
    }
}
