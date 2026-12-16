// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use windows::Win32::Graphics::Direct3D12::*;

pub(crate) fn capture_quality_bias(words: &mut [u32; 27]) {
    if words[12] == 0 {
        return;
    }
    let original = f32::from_bits(words[12]);
    if let Some(target) = crate::presentation::upscale::dlss::sampler_bias()
        && second_bias()
        && adjust_quality(words, target)
    {
        static FIRST: std::sync::Once = std::sync::Once::new();
        FIRST.call_once(|| {
            tracing::info!(
                original,
                target,
                "samplers: DLSS Quality secondary LOD bias applied"
            );
        });
    }
}

fn adjust_quality(words: &mut [u32; 27], target: f32) -> bool {
    let second = f32::from_bits(words[12]);
    if words[3] != 0 && (second - (target - 1.0)).abs() <= 1e-6 {
        words[12] = target.to_bits();
        return true;
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Fields {
    mag: u32,
    min: u32,
    mip: u32,
    mode: u32,
    address: [u32; 3],
    anisotropy: u32,
    compare: u32,
    min_lod: f32,
    max_lod: f32,
    bias: f32,
    border: [f32; 4],
}

impl Fields {
    fn host(&self) -> D3D12_SAMPLER_DESC {
        let linear = |f: u32| u32::from(f == 1 || f == 3);
        let aniso = self.mag >= 2 || self.min >= 2;
        const LESS: u32 = 2;
        const GREATER_EQUAL: u32 = 7;
        let compares = (LESS..=GREATER_EQUAL).contains(&self.compare);
        let reduction = match self.mode {
            1 => 2,
            2 => 3,
            _ => u32::from(compares),
        };
        let filter = if aniso {
            0x55
        } else {
            linear(self.min) << 4 | linear(self.mag) << 2 | u32::from(self.mip == 2)
        };
        D3D12_SAMPLER_DESC {
            Filter: D3D12_FILTER((reduction << 7 | filter) as i32),
            AddressU: D3D12_TEXTURE_ADDRESS_MODE(self.address[0] as i32),
            AddressV: D3D12_TEXTURE_ADDRESS_MODE(self.address[1] as i32),
            AddressW: D3D12_TEXTURE_ADDRESS_MODE(self.address[2] as i32),
            MipLODBias: self.bias,
            MaxAnisotropy: if aniso {
                self.anisotropy.clamp(1, 16)
            } else {
                1
            },
            ComparisonFunc: D3D12_COMPARISON_FUNC(self.compare.max(1) as i32),
            BorderColor: self.border,
            MinLOD: self.min_lod,
            MaxLOD: if self.mip == 0 {
                self.min_lod
            } else {
                self.max_lod
            },
        }
    }
}

pub(crate) fn console(words: &[u32; 27]) -> D3D12_SAMPLER_DESC {
    {
        static LAST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let second = words[12];
        if second != 0 && LAST.swap(second, std::sync::atomic::Ordering::Relaxed) != second {
            let (first, second) = (f32::from_bits(words[11]), f32::from_bits(second));
            tracing::info!(
                first,
                second,
                "samplers: a console sampler with a secondary LOD bias"
            );
        }
    }
    descriptor(words, second_bias())
}

fn descriptor(words: &[u32; 27], with_second: bool) -> D3D12_SAMPLER_DESC {
    let f = |i: usize| f32::from_bits(words[i]);
    Fields {
        mag: words[1],
        min: words[2],
        mip: words[3],
        mode: words[5],
        address: [words[6], words[7], words[8]],
        min_lod: f(9),
        max_lod: f(10),
        bias: level_bias(f(11), f(12), with_second),
        anisotropy: words[13],
        compare: words[16],
        border: [f(17), f(18), f(19), f(20)],
    }
    .host()
}

fn level_bias(first: f32, second: f32, with_second: bool) -> f32 {
    const SECOND: (f32, f32) = (-2.0, 1.9375);
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    let second = if with_second {
        finite(second).clamp(SECOND.0, SECOND.1)
    } else {
        0.0
    };
    (finite(first) + second).clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX)
}

fn second_bias() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("KELVAROQ_SECOND_LOD_BIAS")
            .ok()
            .is_none_or(|v| v.trim() != "0");
        tracing::info!(
            on,
            "samplers: the console's secondary LOD bias reaches the host's"
        );
        on
    })
}
