// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::ID3DBlob;
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::s;

use crate::host::{HostList, host};

pub(crate) mod guard;

const CLAMP_HLSL: &str = r#"
cbuffer Record : register(b0) {
    uint kind;
    uint stride;
    uint records;
    uint args_offset;
    // Bit 0: a count buffer bounds the records. Bit 2: one dispatch,
    // written as SPLIT records of at most 65,535 groups in x each. Bit 3:
    // the check below. Bit 4: records bounded for the indirect guard,
    // which charge nothing to the budget.
    uint has_count;
    // (In the check: the program's tag.)
    uint count_offset;
};
StructuredBuffer<uint> src_args : register(t0);
StructuredBuffer<uint> count_buf : register(t1);
RWStructuredBuffer<uint> dst_args : register(u0);
// The list's work so far (vertex instances, threads): past the budget,
// records run empty.
RWStructuredBuffer<uint> budget : register(u1);
static const uint BUDGET = 1u << 27;
// Groups of one dispatch; more run empty.
static const uint GROUPS = 1u << 20;
static const uint SPLIT = 4;
// Each group charges the budget once: the costs of its records go here,
// one thread charges their sum, saturating as each record would in lane
// order, and every thread then reads whether its own record fitted. A
// compare and swap per record, 64 threads racing for one word, cost a
// round for each record, and in memory the CPU maps (where the
// budget was) every atomic crosses the bus on a card of its own.
groupshared uint costs[64];
groupshared uint fits[64];
groupshared uint largest_asked;
groupshared uint all_asked;
[numthreads(64, 1, 1)]
void main(uint3 id : SV_DispatchThreadID, uint gi : SV_GroupIndex) {
    uint eff_count = records;
    // Bit 3: the check of one dispatch record executed as made (one group,
    // diagnostics): budget word 7 counts a record that asks more than
    // 65,535 groups in a dimension, word 8 takes the largest x, word 9 the
    // tag of a program whose record did. No record is active then: nothing
    // else is charged or written.
    if ((has_count & 8u) != 0) {
        if (id.x == 0) {
            uint at = args_offset / 4u;
            uint3 given = uint3(src_args[at], src_args[at + 1u], src_args[at + 2u]);
            uint was;
            if (max(given.x, max(given.y, given.z)) > 65535u) {
                InterlockedAdd(budget[7], 1u, was);
                InterlockedMax(budget[9], count_offset, was);
            }
            InterlockedMax(budget[8], given.x, was);
        }
        eff_count = 0;
    }
    bool split = (has_count & 4u) != 0;
    if ((has_count & 1u) != 0) {
        eff_count = min(eff_count, count_buf[count_offset / 4u]);
    }
    // Threads past the records take part in the group's charge (cost 0)
    // and store nothing.
    bool active = id.x < eff_count;
    uint stride_words = stride / 4u;
    uint src_at = (args_offset / 4u) + id.x * stride_words;
    uint dst_at = id.x * stride_words;
    uint rkind = kind;
    uint cost = 0;
    uint asked = 0;
    uint2 draw_counts = uint2(0, 0);
    uint3 groups = uint3(0, 0, 0);
    if (gi == 0) {
        largest_asked = 0;
        all_asked = 0;
    }
    if (active && rkind <= 1) {
        // Draws: vertex or index count, then instances.
        uint2 want = uint2(src_args[src_at], src_args[src_at + 1u]);
        uint count = min(want.x, 1u << 24);
        uint instances = min(want.y, (1u << 26) / max(count, 1u));
        cost = count * instances;
        draw_counts = uint2(count, instances);
    } else if (active && rkind == 2) {
        uint3 given = uint3(src_args[src_at], src_args[src_at + 1u], src_args[src_at + 2u]);
        uint3 g = min(given, uint3(65535u, 65535u, 65535u));
        // In parts: one dimension, and not the garbage of an argument
        // nothing wrote.
        if (split && g.y <= 1u && g.z <= 1u && given.x <= SPLIT * 65535u) {
            g.x = given.x;
        }
        // x * y fits 32 bits; the whole count may not.
        if (g.z != 0 && g.x * g.y > GROUPS / g.z) {
            g = uint3(0, 0, 0);
        }
        cost = g.x * g.y * g.z * 64u;
        groups = g;
    } else if (active) {
        // Mesh dispatches: the console's are one-dimensional.
        uint3 g = uint3(src_args[src_at], src_args[src_at + 1u], src_args[src_at + 2u]);
        asked = g.x;
        g = uint3(min(g.x, 65535u), min(g.y, 1u), min(g.z, 1u));
        cost = g.x * g.y * g.z * 128u;
        groups = g;
    }
    // The budget is sized for the records run in parts: guarded records
    // are bounded alone.
    costs[gi] = (has_count & 16u) != 0 ? 0u : cost;
    GroupMemoryBarrierWithGroupSync();
    if (active && rkind > 2) {
        // Diagnostics, in the budget buffer's next words (below): the
        // largest group count a mesh record asked for, and the groups
        // asked in all.
        uint was;
        InterlockedMax(largest_asked, asked, was);
        InterlockedAdd(all_asked, min(asked, 1u << 24), was);
    }
    // The group's own records: none for a group past a count buffer's
    // count (an execution may ask for thousands and count a few), which
    // touches the budget not at all, as its threads did not before.
    uint first = id.x - gi;
    uint n = eff_count > first ? min(64u, eff_count - first) : 0u;
    if (gi == 0 && n > 0) {
        // What the records charge, from `before` on, in lane order: a
        // record that does not fit whole runs empty and takes the rest.
        // Only the group's own records are walked.
        uint before;
        InterlockedOr(budget[0], 0, before);
        while (before < BUDGET) {
            uint next = before;
            for (uint j = 0; j < n; j++) {
                uint c = costs[j];
                if (c > 0 && next < BUDGET) {
                    next = (BUDGET - next <= c) ? BUDGET : (next + c);
                }
            }
            if (next == before) break;
            uint prev;
            InterlockedCompareExchange(budget[0], before, next, prev);
            if (prev == before) break;
            before = prev;
        }
        uint at = before;
        for (uint k = 0; k < n; k++) {
            uint c = costs[k];
            uint fit = 1;
            if (c > 0) {
                fit = (at < BUDGET && BUDGET - at >= c) ? 1u : 0u;
                at = (at >= BUDGET || BUDGET - at <= c) ? BUDGET : (at + c);
            }
            fits[k] = fit;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (gi == 0 && n > 0) {
        uint was;
        InterlockedMax(budget[1], largest_asked, was);
        InterlockedAdd(budget[2], all_asked, was);
    }
    if (!active) {
        return;
    }
    bool over = fits[gi] == 0;
    {
        // Diagnostics, budget words 5 and 6: the records whose counts
        // leave here other than the title wrote them (5), all (6).
        bool changed;
        if (rkind <= 1) {
            uint2 out2 = over ? uint2(0, 0) : draw_counts;
            changed = out2.x != src_args[src_at] || out2.y != src_args[src_at + 1u];
        } else {
            uint3 out3 = over ? uint3(0, 0, 0) : groups;
            changed = out3.x != src_args[src_at] || out3.y != src_args[src_at + 1u] || out3.z != src_args[src_at + 2u];
        }
        uint noted;
        InterlockedAdd(budget[6], 1u, noted);
        if (changed) {
            InterlockedAdd(budget[5], 1u, noted);
        }
    }
    if (rkind <= 1) {
        if (over) {
            draw_counts = uint2(0, 0);
        }
        dst_args[dst_at] = draw_counts.x;
        dst_args[dst_at + 1u] = draw_counts.y;
        for (uint off = 2u; off < stride_words; off += 1u) {
            dst_args[dst_at + off] = src_args[src_at + off];
        }
    } else {
        if (over) {
            groups = uint3(0, 0, 0);
        }
        if (split) {
            for (uint part = 0; part < SPLIT; part++) {
                uint before = part * 65535u;
                uint x = groups.x > before ? min(groups.x - before, 65535u) : 0u;
                dst_args[dst_at + part * 3u] = x;
                dst_args[dst_at + part * 3u + 1u] = groups.y;
                dst_args[dst_at + part * 3u + 2u] = groups.z;
            }
            return;
        }
        dst_args[dst_at] = groups.x;
        dst_args[dst_at + 1u] = groups.y;
        dst_args[dst_at + 2u] = groups.z;
        for (uint off = 3u; off < stride_words; off += 1u) {
            dst_args[dst_at + off] = src_args[src_at + off];
        }
    }
}
"#;

struct ClampPipeline {
    root: ID3D12RootSignature,
    pso: ID3D12PipelineState,
}

unsafe impl Send for ClampPipeline {}
unsafe impl Sync for ClampPipeline {}

fn clamp() -> Option<&'static ClampPipeline> {
    clamp_for(SPLIT)
}

fn clamp_for(parts: u32) -> Option<&'static ClampPipeline> {
    static CLAMP_PIPELINES: [std::sync::OnceLock<Option<ClampPipeline>>; PART_COUNTS.len()] =
        [const { std::sync::OnceLock::new() }; PART_COUNTS.len()];
    let slot = &CLAMP_PIPELINES[PART_COUNTS.iter().position(|&p| p == parts)?];
    slot.get_or_init(|| match build_clamp(parts) {
        Ok(c) => Some(c),
        Err(e) => {
            tracing::warn!(error = %e, parts, "no argument clamp: indirect execution dropped");
            None
        }
    })
    .as_ref()
}

fn build_clamp(parts: u32) -> windows::core::Result<ClampPipeline> {
    let device = &host().ok_or_else(windows::core::Error::empty)?.device;
    build_clamp_on(device, parts)
}

fn build_clamp_on(device: &ID3D12Device, parts: u32) -> windows::core::Result<ClampPipeline> {
    compile_clamp(device, &clamp_source(parts))
}

fn clamp_source(parts: u32) -> std::borrow::Cow<'static, str> {
    if parts == SPLIT {
        return std::borrow::Cow::Borrowed(CLAMP_HLSL);
    }
    std::borrow::Cow::Owned(CLAMP_HLSL.replacen(
        CLAMP_SPLIT_LINE,
        &format!("static const uint SPLIT = {parts};"),
        1,
    ))
}

const CLAMP_SPLIT_LINE: &str = "static const uint SPLIT = 4;";

fn compile_clamp(device: &ID3D12Device, source: &str) -> windows::core::Result<ClampPipeline> {
    let mut code: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    let compiled = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            s!("clamp"),
            None,
            None,
            s!("main"),
            s!("cs_5_1"),
            0,
            0,
            &mut code,
            Some(&mut errors),
        )
    };
    if let Err(e) = compiled {
        if let Some(errors) = errors {
            let text = unsafe {
                std::slice::from_raw_parts(
                    errors.GetBufferPointer().cast::<u8>(),
                    errors.GetBufferSize(),
                )
            };
            tracing::warn!("argument clamp: its shader did not compile: {}", String::from_utf8_lossy(text));
        }
        return Err(e);
    }
    let code = code.ok_or_else(windows::core::Error::empty)?;
    let root = clamp_root_signature(device)?;
    unsafe {
        let bytes =
            std::slice::from_raw_parts(code.GetBufferPointer().cast::<u8>(), code.GetBufferSize());
        let pso = crate::diag::start_memory::watch(crate::diag::start_memory::Made::Own, || "the indirect draws' clamp pipeline".to_owned(), || device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
            pRootSignature: std::mem::transmute_copy(&root),
            CS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: bytes.as_ptr().cast(),
                BytecodeLength: bytes.len(),
            },
            ..Default::default()
        }))?;
        Ok(ClampPipeline { root, pso })
    }
}

fn clamp_root_signature(device: &ID3D12Device) -> windows::core::Result<ID3D12RootSignature> {
    crate::host::root_signature_from_params(
        device,
        &[
            crate::host::root_param_constants(0, 6),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 0),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_SRV, 1),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 0),
            crate::host::root_param_descriptor(D3D12_ROOT_PARAMETER_TYPE_UAV, 1),
        ],
    )
}

pub(crate) fn stride_floor(kind: u32) -> Option<u32> {
    match kind {
        0 => Some(16),
        1 => Some(20),
        2 | 10 => Some(12),
        _ => None,
    }
}

pub(crate) fn check_record_layout(
    (kind, stride, records): (u32, u32, u32),
    src_offset: u64,
    count_offset: Option<u64>,
) -> Option<u64> {
    let min = stride_floor(kind)?;
    if stride < min || !stride.is_multiple_of(4) || !src_offset.is_multiple_of(4) {
        return None;
    }
    if count_offset.is_some_and(|off| !off.is_multiple_of(4)) {
        return None;
    }
    let bytes = u64::from(stride).checked_mul(u64::from(records))?;
    (bytes <= u64::from(u32::MAX)).then_some(bytes)
}

pub(crate) const SPLIT: u32 = 4;
pub(crate) const GROUPS_PER_PART: u32 = 65_535;
pub(crate) const PART_STRIDE: u64 = 12;
pub(crate) const MOST_TILES: u32 = tiles_in(SPLIT);
pub(crate) const SPLIT_SIX: u32 = 6;
pub(crate) const SPLIT_WIDE: u32 = 8;
pub(crate) const MOST_TILES_WIDE: u32 = tiles_in(SPLIT_WIDE);
const PART_COUNTS: [u32; 3] = [SPLIT, SPLIT_SIX, SPLIT_WIDE];

pub(crate) const fn tiles_in(parts: u32) -> u32 {
    parts * GROUPS_PER_PART / 8
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Parts {
    Auto,
    Fixed(u32),
}

impl Parts {
    pub(crate) const fn counts(self) -> (u32, u32) {
        match self {
            Self::Auto => (SPLIT, SPLIT_WIDE),
            Self::Fixed(parts) => (parts, parts),
        }
    }

    pub(crate) const fn most_tiles(self) -> u32 {
        match self {
            Self::Auto => MOST_TILES_WIDE,
            Self::Fixed(parts) => tiles_in(parts),
        }
    }
}

pub(crate) fn parts_from(split8: Option<&str>, asked: Option<&str>) -> Parts {
    if split8.map(str::trim) == Some("0") {
        return Parts::Fixed(SPLIT);
    }
    match asked.map(str::trim) {
        Some("4" | "0") => Parts::Fixed(SPLIT),
        Some("6") => Parts::Fixed(SPLIT_SIX),
        Some("8") => Parts::Fixed(SPLIT_WIDE),
        _ => Parts::Auto,
    }
}

pub(crate) fn parts_mode() -> Parts {
    static MODE: std::sync::OnceLock<Parts> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| {
        let var = |name| std::env::var(name).ok();
        let mode = parts_from(
            var("KELVAROQ_SPLIT8").as_deref(),
            var("KELVAROQ_INDIRECT_PARTS").as_deref(),
        );
        let (within, past) = mode.counts();
        tracing::info!(
            "indirect: a dispatch past 65,535 groups runs in {within} parts, {past} past an output of \
             {MOST_TILES} tiles; the render size is held at {} tiles (KELVAROQ_INDIRECT_PARTS, \
             KELVAROQ_SPLIT8)",
            mode.most_tiles(),
        );
        mode
    })
}

pub(crate) fn most_tiles() -> u32 {
    parts_mode().most_tiles()
}

fn output_tiles([w, h]: [u32; 2]) -> u64 {
    u64::from(w.div_ceil(16)) * u64::from(h.div_ceil(16))
}

fn wide_output(mode: Parts, size: [u32; 2]) -> bool {
    let (within, past) = mode.counts();
    past > within && output_tiles(size) > u64::from(MOST_TILES)
}

static WIDE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn note_output(size: [u32; 2]) {
    if wide_output(parts_mode(), size) && !WIDE.swap(true, std::sync::atomic::Ordering::Relaxed) {
        tracing::info!(
            "indirect: the output {}x{} holds more than {MOST_TILES} tiles: dispatches run in {SPLIT_WIDE} parts \
             (KELVAROQ_INDIRECT_PARTS, KELVAROQ_SPLIT8)",
            size[0],
            size[1]
        );
    }
}

pub(crate) fn parts() -> u32 {
    let (within, past) = parts_mode().counts();
    if WIDE.load(std::sync::atomic::Ordering::Relaxed) {
        past
    } else {
        within
    }
}

pub(crate) fn clamp_into_parts(
    list: &HostList,
    src: (&ID3D12Resource, u64),
    parts: u32,
) -> Option<(ID3D12Resource, u64)> {
    let spec = (2, 12, 1);
    check_record_layout(spec, src.1, None)?;
    let (c, budget) = (clamp_for(parts)?, list.budget()?);
    let bytes = u64::from(parts) * PART_STRIDE;
    let (dst, at) = list.indirect_slot(bytes)?;
    clamp_with_barrier(list, c, (&dst, at), budget, src, None, spec, FLAG_IN_PARTS).then_some((dst, at))
}

const FLAG_IN_PARTS: u32 = 4;
const FLAG_GUARDED: u32 = 16;
#[cfg(feature = "diagnostics")]
const FLAG_RANGE_CHECK: u32 = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Bound {
    Cpu = 0,
    Writer = 1,
    Screen = 2,
    Unread = 3,
}

const OVER: &[&str] = &[
    "0ea6fac38d096770",
    "1f1fbd86759b3da2",
    "2dc364df5d3278b8",
    "34992f2b65a789a5",
    "559d9f0184e15fe3",
    "71883e40620a567a",
    "940c2635dc1312f4",
    "b96880482a17f632",
    "c4183d3cbee28e8e",
    "cad2edef5ecea3ba",
    "e4a9f58e3acfcf7b",
];

const BOUNDED: &[(&str, Bound)] = &[
    ("0184869d6e47e5fa", Bound::Writer),
    ("037ba4fa5aecbf89", Bound::Writer),
    ("06796b9a23b4a7b1", Bound::Writer),
    ("0a4eca09cad151c0", Bound::Writer),
    ("0d6e8ac93ccea91b", Bound::Writer),
    ("13f18b271bfdaca6", Bound::Writer),
    ("1ac5f63486c4698b", Bound::Writer),
    ("20ab5ea44cad8dca", Bound::Writer),
    ("26cf79a814c4a7c8", Bound::Writer),
    ("2854b7f2e22168ed", Bound::Screen),
    ("2862e80ae0bfbd1f", Bound::Writer),
    ("2d1a812e23c2b70f", Bound::Writer),
    ("2dc1a06791036e46", Bound::Writer),
    ("374e035a642e7955", Bound::Screen),
    ("38c735dff962d023", Bound::Writer),
    ("3b471c122be79b3e", Bound::Cpu),
    ("481d8caa494c661c", Bound::Writer),
    ("4a88a9732b2f30c4", Bound::Writer),
    ("4c97c2ac777ebc3c", Bound::Writer),
    ("4c9cd93d98b9347f", Bound::Writer),
    ("4fed4bf6248dbea2", Bound::Writer),
    ("542917a7b1af4dcd", Bound::Writer),
    ("5b919f378a79b1a1", Bound::Writer),
    ("5d31643ffcd84085", Bound::Writer),
    ("5d6ccbb896943e8f", Bound::Screen),
    ("5e197ce95da2d6ad", Bound::Writer),
    ("63381c3250b287fa", Bound::Screen),
    ("6697dff15287e544", Bound::Writer),
    ("6f47c21364591991", Bound::Screen),
    ("7398df71d31fc190", Bound::Writer),
    ("756fa3f4e4b4e935", Bound::Writer),
    ("764ca63daec9c616", Bound::Cpu),
    ("776d835da5ffa646", Bound::Writer),
    ("782e8e19cfa21ce1", Bound::Writer),
    ("7a071f906f98311b", Bound::Writer),
    ("7c1419b5888b6d38", Bound::Writer),
    ("7cd148448c6f5f5e", Bound::Screen),
    ("84eafa50504bc9ef", Bound::Writer),
    ("85f8e9aba7fde2a6", Bound::Writer),
    ("87df99711607dd60", Bound::Writer),
    ("8a7b68076089f7a8", Bound::Writer),
    ("8bbcbda6008eaa37", Bound::Writer),
    ("8d0899ce5fcf72a7", Bound::Writer),
    ("90f66a7ce8cd6085", Bound::Writer),
    ("9146291b38ea9ce1", Bound::Cpu),
    ("915ed81ea580a276", Bound::Writer),
    ("919bafe017d59512", Bound::Writer),
    ("95233550c259a69e", Bound::Writer),
    ("962a7cfc5520cf4f", Bound::Writer),
    ("982f3cccd5c04294", Bound::Writer),
    ("9c15f00bc28065f6", Bound::Writer),
    ("9c6637ef8c1f1d96", Bound::Writer),
    ("a76402b7158613cf", Bound::Writer),
    ("a9983f75e1e974a1", Bound::Writer),
    ("aa1b3f9d32f16240", Bound::Screen),
    ("ab8bd5a9904baf76", Bound::Writer),
    ("b3077d23eaff71b8", Bound::Writer),
    ("b461734931c923ed", Bound::Writer),
    ("b4939788e50c1ed7", Bound::Writer),
    ("b90ad53ea8b086b0", Bound::Writer),
    ("bba90b2f0ff2eada", Bound::Writer),
    ("bc6ca78d5425c179", Bound::Writer),
    ("c33149466b5352ed", Bound::Writer),
    ("c5c4a7e31b5aa399", Bound::Writer),
    ("c7feccae4e01e454", Bound::Writer),
    ("ce30cb330ef34306", Bound::Writer),
    ("d1934235b4c1a802", Bound::Writer),
    ("d6328cc01ebc6026", Bound::Screen),
    ("d650520811a54b13", Bound::Screen),
    ("d9978c76c746d809", Bound::Writer),
    ("dafaedf3b3cf3c09", Bound::Writer),
    ("db18772fff8e2c62", Bound::Writer),
    ("dd1a1a8167ae636e", Bound::Writer),
    ("df3aef23e6df0b24", Bound::Writer),
    ("e1efefa86dc88889", Bound::Writer),
    ("e5008781a83e9e6d", Bound::Writer),
    ("e510f34f4e2abadb", Bound::Writer),
    ("e71c92f2a86c8760", Bound::Writer),
    ("e8dae012dd07a9ba", Bound::Cpu),
    ("ede59e0c382bd4d9", Bound::Writer),
    ("fb251bdc3c450bd3", Bound::Writer),
    ("fc5e66f8f873d3bb", Bound::Cpu),
    ("ff6fdf23ce0b9048", Bound::Screen),
];

pub(crate) fn bounded(hash: &str) -> Option<Bound> {
    if OVER.binary_search(&hash).is_ok() {
        return None;
    }
    Some(BOUNDED.binary_search_by(|(h, _)| (*h).cmp(hash)).map_or(Bound::Unread, |i| BOUNDED[i].1))
}

#[cfg(feature = "diagnostics")]
pub(crate) fn record_check(list: &HostList, (src, src_offset): (&ID3D12Resource, u64), tag: u32) -> bool {
    let Some(bytes) = check_record_layout((2, 12, 1), src_offset, None) else { return false };
    let (Some(c), Some(budget)) = (clamp(), list.budget()) else { return false };
    let base = unsafe { src.GetGPUVirtualAddress() };
    let (src_gpu, args_offset) = match src_offset.checked_add(bytes).filter(|&end| end <= u64::from(u32::MAX)) {
        Some(_) => (base, src_offset as u32),
        None => (base + src_offset, 0),
    };
    if !src_gpu.is_multiple_of(4) || !budget.is_multiple_of(4) {
        return false;
    }
    list.note_op(|| "check (ours, the group counts of a record executed as made by its count's bound)".to_owned());
    let constants = [2u32, 12, 1, args_offset, FLAG_RANGE_CHECK, tag];
    unsafe {
        let l = &list.list;
        l.SetComputeRootSignature(&c.root);
        l.SetPipelineState(&c.pso);
        l.SetComputeRootUnorderedAccessView(4, budget);
        l.SetComputeRoot32BitConstants(0, 6, constants.as_ptr().cast(), 0);
        l.SetComputeRootShaderResourceView(1, src_gpu);
        l.SetComputeRootShaderResourceView(2, src_gpu);
        l.SetComputeRootUnorderedAccessView(3, budget);
        l.Dispatch(1, 1, 1);
    }
    true
}

#[cfg(feature = "diagnostics")]
pub(crate) static EXEMPT_ASKED: [std::sync::atomic::AtomicU64; 3] =
    [const { std::sync::atomic::AtomicU64::new(0) }; 3];

#[allow(clippy::too_many_arguments)]
fn clamp_with_barrier(
    list: &HostList,
    c: &ClampPipeline,
    (dst, at): (&ID3D12Resource, u64),
    budget: u64,
    src: (&ID3D12Resource, u64),
    count: Option<(&ID3D12Resource, u64)>,
    spec: (u32, u32, u32),
    how: u32,
) -> bool {
    let recorded = encode_clamp(c, list, (dst, at), budget, src, count, spec, how);
    if recorded {
        crate::submission::barriers::wait(list, crate::submission::barriers::Wait::ClampAfter);
    }
    recorded
}

#[allow(clippy::too_many_arguments)]
fn encode_clamp(
    c: &ClampPipeline,
    l: &HostList,
    (dst, dst_at): (&ID3D12Resource, u64),
    budget: u64,
    (src, src_offset): (&ID3D12Resource, u64),
    count: Option<(&ID3D12Resource, u64)>,
    (kind, stride, records): (u32, u32, u32),
    how: u32,
) -> bool {
    let Some(bytes) = check_record_layout(
        (kind, stride, records),
        src_offset,
        count.map(|(_, off)| off),
    ) else {
        return false;
    };
    let (src_base, dst_gpu) = unsafe { (src.GetGPUVirtualAddress(), dst.GetGPUVirtualAddress() + dst_at) };
    if !src_base.is_multiple_of(4) || !dst_gpu.is_multiple_of(4) || !budget.is_multiple_of(4) {
        return false;
    }
    let (src_gpu, args_offset) = match src_offset
        .checked_add(bytes)
        .filter(|&end| end <= u64::from(u32::MAX))
    {
        Some(_) => (src_base, src_offset as u32),
        None => {
            let Some(rebased) = src_base.checked_add(src_offset) else {
                return false;
            };
            (rebased, 0)
        }
    };
    let (count_gpu, has_count, count_offset) = match count {
        Some((buf, off)) => {
            let base = unsafe { buf.GetGPUVirtualAddress() };
            if !base.is_multiple_of(4) {
                return false;
            }
            match off.checked_add(4).filter(|&end| end <= u64::from(u32::MAX)) {
                Some(_) => (base, 1u32, off as u32),
                None => {
                    let Some(rebased) = base.checked_add(off) else {
                        return false;
                    };
                    (rebased, 1u32, 0u32)
                }
            }
        }
        None => (src_gpu, 0u32, 0u32),
    };
    let constants = [kind, stride, records, args_offset, has_count | how, count_offset];
    encode_clamp_dispatches(c, l, budget, &[(src_gpu, count_gpu, dst_gpu, constants, records)]);
    true
}

type ClampDispatch = (u64, u64, u64, [u32; 6], u32);

fn encode_clamp_dispatches(c: &ClampPipeline, list: &HostList, budget: u64, passes: &[ClampDispatch]) {
    #[cfg(feature = "diagnostics")]
    crate::diag::copy_counts::add(crate::diag::copy_counts::C::IndirectBounded, 1);
    let passes: Vec<ClampDispatch> = passes.iter().copied().filter(|pass| pass.4 != 0).collect();
    if passes.is_empty() {
        return;
    }
    let (root, pso) = (c.root.clone(), c.pso.clone());
    list.list.call(move |l| unsafe {
        l.SetComputeRootSignature(&root);
        l.SetPipelineState(&pso);
        l.SetComputeRootUnorderedAccessView(4, budget);
        for &(src_gpu, count_gpu, dst_gpu, constants, records) in &passes {
            l.SetComputeRoot32BitConstants(0, 6, constants.as_ptr().cast(), 0);
            l.SetComputeRootShaderResourceView(1, src_gpu);
            l.SetComputeRootShaderResourceView(2, count_gpu);
            l.SetComputeRootUnorderedAccessView(3, dst_gpu);
            l.Dispatch(records.div_ceil(64), 1, 1);
        }
    });
}
