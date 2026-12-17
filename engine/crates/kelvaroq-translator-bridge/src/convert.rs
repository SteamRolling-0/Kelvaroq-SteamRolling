// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::{current, next};

pub fn host_shader(shader: next::emit::HostShader) -> current::emit::HostShader {
    let next::emit::HostShader {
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
    current::emit::HostShader {
        stage: hw_stage(stage),
        dxil,
        user_data: user_data.into_iter().map(user_data_word).collect(),
        samplers,
        static_samplers: static_samplers.into_iter().map(static_sampler).collect(),
        root_cbvs,
        root_srvs,
        root_uavs,
        root_indexed_views: root_indexed_views
            .into_iter()
            .map(root_indexed_view)
            .collect(),
        half_views,
        half_accesses,
        lds_meetings,
        constant_reads,
        slot_views,
        direct_cbvs,
    }
}

pub fn hw_stage(stage: next::HwStage) -> current::HwStage {
    match stage {
        next::HwStage::Ls => current::HwStage::Ls,
        next::HwStage::Hs => current::HwStage::Hs,
        next::HwStage::Es => current::HwStage::Es,
        next::HwStage::Gs => current::HwStage::Gs,
        next::HwStage::Vs => current::HwStage::Vs,
        next::HwStage::Ps => current::HwStage::Ps,
        next::HwStage::Ms => current::HwStage::Ms,
        next::HwStage::Cs => current::HwStage::Cs,
    }
}

pub fn user_data_word(word: next::emit::UserData) -> current::emit::UserData {
    let next::emit::UserData {
        index,
        slot,
        root,
        dword,
    } = word;
    current::emit::UserData {
        index,
        slot,
        root: root_type(root),
        dword,
    }
}

pub fn root_type(root: next::RootType) -> current::RootType {
    match root {
        next::RootType::Constants => current::RootType::Constants,
        next::RootType::Descriptor => current::RootType::Descriptor,
        next::RootType::Table => current::RootType::Table,
        next::RootType::ImmediateSampler => current::RootType::ImmediateSampler,
        next::RootType::ResourceHeap => current::RootType::ResourceHeap,
        next::RootType::SamplerHeap => current::RootType::SamplerHeap,
        next::RootType::Other(code) => current::RootType::Other(code),
    }
}

pub fn static_sampler(sampler: next::emit::StaticSampler) -> current::emit::StaticSampler {
    let next::emit::StaticSampler {
        filter,
        address,
        mip_lod_bias,
        max_anisotropy,
        comparison,
        border,
        min_lod,
        max_lod,
    } = sampler;
    current::emit::StaticSampler {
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

pub fn root_indexed_view(
    view: next::resource::RootIndexedView,
) -> current::resource::RootIndexedView {
    let next::resource::RootIndexedView {
        table_slot,
        constant_slot,
        constant_dword,
        byte_offset,
        shift,
    } = view;
    current::resource::RootIndexedView {
        table_slot,
        constant_slot,
        constant_dword,
        byte_offset,
        shift,
    }
}

pub fn shader_error(error: next::ShaderError) -> current::ShaderError {
    match error {
        next::ShaderError::NotDxbc => current::ShaderError::NotDxbc,
        next::ShaderError::Malformed(what) => current::ShaderError::Malformed(what),
        next::ShaderError::Isa { offset, reason } => current::ShaderError::Isa { offset, reason },
        next::ShaderError::Unsupported { offset, what } => {
            current::ShaderError::Unsupported { offset, what }
        }
    }
}

pub fn host_profile(profile: next::emit::HostProfile) -> current::emit::HostProfile {
    let next::emit::HostProfile {
        vendor: maker,
        wave32,
    } = profile;
    current::emit::HostProfile {
        vendor: vendor(maker),
        wave32,
    }
}

pub fn vendor(maker: next::emit::Vendor) -> current::emit::Vendor {
    match maker {
        next::emit::Vendor::Other => current::emit::Vendor::Other,
        next::emit::Vendor::Nvidia => current::emit::Vendor::Nvidia,
        next::emit::Vendor::Amd => current::emit::Vendor::Amd,
        next::emit::Vendor::Intel => current::emit::Vendor::Intel,
    }
}

pub fn next_vendor(maker: current::emit::Vendor) -> next::emit::Vendor {
    match maker {
        current::emit::Vendor::Other => next::emit::Vendor::Other,
        current::emit::Vendor::Nvidia => next::emit::Vendor::Nvidia,
        current::emit::Vendor::Amd => next::emit::Vendor::Amd,
        current::emit::Vendor::Intel => next::emit::Vendor::Intel,
    }
}
