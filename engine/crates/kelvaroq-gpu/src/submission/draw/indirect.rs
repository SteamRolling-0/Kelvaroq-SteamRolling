// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(feature = "diagnostics")]
use std::sync::atomic::{AtomicU64, Ordering};

use kelvaroq_shader::RootType;
use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_SIGNATURE_DESC, D3D12_INDIRECT_ARGUMENT_DESC, D3D12_INDIRECT_ARGUMENT_TYPE,
    ID3D12CommandSignature, ID3D12Resource, ID3D12RootSignature,
};

use crate::device::object::This;
use crate::diag::hair_trace::{Call, Dispatch};
use crate::diag::refresh_asks::{Ask, Who};
use crate::host::HostList;

use super::memo::Asker;
use super::{RECTANGLES, State};

fn window_order_requested(value: Option<&str>) -> bool {
    value == Some("1")
}

#[inline]
pub(super) fn window_barrier<'a>(
    vertex: impl FnOnce() -> Option<&'a str>,
) -> Option<crate::submission::barriers::GlobalBarrier> {
    static ENABLED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let value = std::env::var("KELVAROQ_WINDOW_EMISSIVE_BARRIER").ok();
        let on = window_order_requested(value.as_deref());
        tracing::info!(on, "distant window draws (KELVAROQ_WINDOW_EMISSIVE_BARRIER)");
        on
    });
    window_reads(*ENABLED, vertex)
}

fn window_reads<'a>(
    enabled: bool,
    vertex: impl FnOnce() -> Option<&'a str>,
) -> Option<crate::submission::barriers::GlobalBarrier> {
    use crate::submission::barriers::{
        ACCESS_INDIRECT_ARGUMENT, ACCESS_SHADER_RESOURCE, ACCESS_UNORDERED_ACCESS, GlobalBarrier,
        SYNC_COMPUTE_SHADING, SYNC_EXECUTE_INDIRECT, SYNC_VERTEX_SHADING,
    };

    if !enabled {
        return None;
    }
    let vertex = vertex()?;
    match vertex.strip_suffix(".rows").unwrap_or(vertex) {
        "81749e9de9a48b7b" | "5661fc67ffeefd94" => {}
        _ => return None,
    }
    Some(GlobalBarrier {
        sync: [
            SYNC_COMPUTE_SHADING,
            SYNC_EXECUTE_INDIRECT | SYNC_VERTEX_SHADING,
        ],
        access: [
            ACCESS_UNORDERED_ACCESS,
            ACCESS_INDIRECT_ARGUMENT | ACCESS_SHADER_RESOURCE,
        ],
    })
}

impl State {
    pub(crate) fn execute_indirect(
        &mut self,
        list: &HostList,
        (kind, stride, max): (u32, u32, u32),
        arguments: u64,
        count: Option<u64>,
    ) -> bool {
        const DISPATCH: u32 = 2;
        let mut hair = if kind == DISPATCH {
            Dispatch::begin(list, self.pipeline as This, Call::Indirect, [max, 0, 0])
        } else {
            Dispatch::default()
        };
        if crate::pipeline::is_skipped(self.pipeline as This) {
            #[cfg(feature = "diagnostics")]
            crate::pipeline::note_drop(self.pipeline as This);
            return false;
        }
        if crate::pipeline::is_builder(self.pipeline as This) {
            return false;
        }
        const DRAW: u32 = 0;
        const INDEXED: u32 = 1;
        const MESH: u32 = 10;
        if kind != DISPATCH && self.can_skip_draw() {
            return true;
        }
        #[cfg(feature = "diagnostics")]
        let why = |what: &str| crate::pipeline::note_why(format!("indirect kind {kind}: {what}"));
        #[cfg(not(feature = "diagnostics"))]
        let why = |_: &str| {};
        let Some(ref p) = crate::pipeline::host_pipeline(self.pipeline as This) else {
            hair.no_pipeline();
            #[cfg(feature = "diagnostics")]
            crate::pipeline::note_drop(self.pipeline as This);
            return false;
        };
        let made_rects = !p.rects
            && kind == DRAW
            && self.topology == RECTANGLES
            && !p.inputs.iter().any(|e| !e.per_instance);
        if made_rects {
            once!("rectangles: indirect ones without vertex inputs drawn as their first triangle");
        }
        let matches_kind = match kind {
            DRAW | INDEXED => {
                (self.topology != RECTANGLES || made_rects || p.rects) && !p.compute && !p.mesh
            }
            MESH => !p.compute && p.mesh,
            DISPATCH => p.compute,
            _ => false,
        };
        if !matches_kind {
            why(&format!(
                "pipeline mismatch (compute {}, mesh {}, topology {})",
                p.compute, p.mesh, self.topology
            ));
            return false;
        }
        let len = u64::from(stride) * u64::from(max.max(1));
        let Some(args) = self.memo.find(arguments, len, Asker::Indirect) else {
            why("arguments outside title buffers");
            return false;
        };
        let counter = match count {
            Some(at) => match self.memo.find(at, 4, Asker::Indirect) {
                Some(s) => Some((s, at)),
                None => {
                    why("count outside title buffers");
                    return false;
                }
            },
            None => None,
        };
        let Some(signature) = matches!(kind, DRAW | INDEXED | DISPATCH | MESH)
            .then(|| find_signature(kind, stride))
            .flatten()
        else {
            why("no host signature");
            return false;
        };
        let offset = args.offset(arguments);
        let based = if kind == DISPATCH && max == 1 && count.is_none() {
            locate_group_base(p)
        } else {
            None
        };
        let exempt = based
            .and(p.stages.first())
            .and_then(|stage| crate::submission::indirect::bounded(stage.shader.hash.as_str()));
        let parts = based
            .filter(|_| exempt.is_none())
            .zip(find_signature(DISPATCH, crate::submission::indirect::PART_STRIDE as u32));
        let split = crate::submission::indirect::parts();
        let (bounded, at) = {
            args.refresh(list, arguments, len, Ask::sized(Who::Indirect, len));
            crate::memory::census_paths::bound(&args, arguments, len);
            if let Some((s, at)) = &counter {
                crate::memory::census_paths::bound(s, *at, 4);
                s.refresh(list, *at, 4, Ask::sized(Who::Indirect, 4));
            }
            let ordered = crate::host::arc::before_indirect(
                counter.is_some(),
                kind == DISPATCH,
                p.stages.first().is_some_and(|stage| stage.plan.structures),
            );
            if let Some(barrier) = ordered {
                list.list7.global_barrier(barrier);
            }
            let guarded = if crate::submission::indirect::guard::OFF
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                None
            } else {
                #[allow(clippy::manual_map)]
                let count = match &counter {
                    Some((s, at)) => Some((&s.buffer, s.offset(*at))),
                    None => None,
                };
                crate::submission::indirect::guard::guard(
                    list,
                    (kind, stride, max),
                    (&args.buffer, offset),
                    count,
                    parts.is_some(),
                    ordered.is_some(),
                )
            };
            let unclamped = parts.is_none() && guarded.is_none();
            let bounded = if parts.is_some() {
                crate::submission::indirect::clamp_into_parts(list, (&args.buffer, offset), split)
                    .map(|(scratch, at)| (std::borrow::Cow::Owned(scratch), at))
            } else if let Some((scratch, at)) = guarded {
                Some((std::borrow::Cow::Owned(scratch), at))
            } else {
                Some((std::borrow::Cow::Borrowed(&args.buffer), offset))
            };
            let Some((bounded, at)) = bounded else {
                why("not bounded (no clamp, or arguments not 4-byte aligned)");
                return false;
            };
            #[cfg(feature = "diagnostics")]
            count_group_base_dispatch(exempt, parts.is_some().then_some(p));
            #[cfg(feature = "diagnostics")]
            let checked = exempt.is_some() && unclamped && {
                let tag = p.stages.first().and_then(|s| u32::from_str_radix(s.shader.hash.get(..8)?, 16).ok());
                crate::submission::indirect::record_check(list, (&*bounded, at), tag.unwrap_or(u32::MAX))
            };
            #[cfg(not(feature = "diagnostics"))]
            let checked = false;
            if !unclamped || checked {
                self.host_pipeline = 0;
                self.host_roots[1] = 0;
            }
            (bounded, at)
        };
        let ran = match kind {
            DRAW | INDEXED => self.prepare(list, kind == INDEXED),
            MESH => self.prepare_raster(list, false, true),
            DISPATCH => hair.bind(|| self.bind(list, p, true)),
            _ => false,
        };
        if !ran {
            why("prepare failed");
            return false;
        }
        let order = p
            .stages
            .first()
            .filter(|_| kind == DISPATCH)
            .map(|stage| {
                crate::raytracing::irradiance::prepare(
                    list,
                    &stage.shader.hash,
                    stage.plan.structures,
                )
            })
            .unwrap_or_default();
        if let Some(barrier) = order.before {
            list.list7.global_barrier(barrier);
        }
        #[cfg(feature = "diagnostics")]
        list.note_op(|| {
            self.describe_command(format!("indirect kind {kind} max {max} at {arguments:#x}"), kind == DISPATCH)
        });
        #[cfg(not(feature = "diagnostics"))]
        list.note_program(|| self.summarize_program("indirect"));
        let count = counter.as_ref().map(|(s, at)| (&s.buffer, s.offset(*at)));
        if crate::host::indirect::enabled() {
            list.note_indirect(
                (kind, stride, max),
                (&bounded, at),
                count,
                if parts.is_some() { split } else { 0 },
            );
        }
        #[cfg(feature = "diagnostics")]
        self.dump_draw_bytes(
            list,
            Some(crate::diag::capture::ByteDumpView {
                label: "indirect arguments".to_owned(),
                address: arguments,
                len,
                note: format!("kind {kind}, {max} record(s) of {stride} bytes, as the execution reads them"),
                host: if parts.is_some() {
                    Err("clamped into the scratch buffer in parts: not read".to_owned())
                } else {
                    Ok(((*bounded).clone(), at, format!("copy {} {}", args.id(), args.placement()), len))
                },
            }),
        );
        #[cfg(feature = "diagnostics")]
        let cells = if kind == DISPATCH { None } else { self.cells_before(list) };
        #[cfg(feature = "diagnostics")]
        let recorded = self.record_pass_inputs(list, kind == DISPATCH, || {
            format!("indirect kind {kind} max {max} stride {stride} at {arguments:#x}{}", if parts.is_some() { " in parts" } else { "" })
        });
        let part_of = parts
            .as_ref()
            .map(|&((param, dword), _)| (param, dword, split));
        let signature: &ID3D12CommandSignature = match &parts {
            Some((_, part_signature)) => part_signature,
            None => signature,
        };
        let owned = || -> crate::host::compute_queue::Call {
            let (signature, records) = (signature.clone(), ID3D12Resource::clone(&bounded));
            let count = count.map(|(b, at)| (b.clone(), at));
            Box::new(move |l: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList7| unsafe {
                execute(l, &signature, &records, at, max, count.as_ref().map(|(b, at)| (b, *at)), part_of)
            })
        };
        let mesh = kind == MESH;
        if lent() {
            let direct = |l: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList7| unsafe {
                execute(l, signature, &bounded, at, max, count, part_of)
            };
            if mesh { list.list.call_lent_mesh(direct, owned) } else { list.list.call_lent(direct, owned) }
        } else if mesh {
            list.list.call_mesh(owned());
        } else {
            list.list.call(owned());
        }
        if let Some(barrier) = order.after {
            list.list7.global_barrier(barrier);
        }
        if let Some((param, _, _)) = part_of {
            self.sent.forget(true, param);
        }
        #[cfg(feature = "diagnostics")]
        crate::diag::pass_recorder::record_execution_outputs(list, recorded);
        #[cfg(feature = "diagnostics")]
        self.cells_after(list, cells);
        #[cfg(feature = "diagnostics")]
        self.note_views(list, kind == DISPATCH, Some(if parts.is_some() { None } else { Some((arguments, len)) }));
        #[cfg(feature = "diagnostics")]
        if kind == DISPATCH
            && let Some(stage) = p.stages.first()
        {
            crate::diag::capture::diffuse::dispatched(
                &stage.shader.hash,
                [max, 0, 0],
                "indirect (records at most)",
            );
        }
        if kind == DISPATCH {
            hair.recorded();
            super::count_dispatched();
        } else {
            super::count_drawn();
        }
        true
    }
}

unsafe fn execute(
    l: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList7,
    signature: &ID3D12CommandSignature,
    records: &ID3D12Resource,
    at: u64,
    max: u32,
    count: Option<(&ID3D12Resource, u64)>,
    part_of: Option<(u32, u32, u32)>,
) {
    use crate::submission::indirect::{GROUPS_PER_PART, PART_STRIDE};
    unsafe {
        if let Some((param, dword, parts)) = part_of {
            for part in 0..parts {
                l.SetComputeRoot32BitConstant(param, part * GROUPS_PER_PART, dword);
                l.ExecuteIndirect(signature, 1, records, at + u64::from(part) * PART_STRIDE, None, 0);
            }
            l.SetComputeRoot32BitConstant(param, 0, dword);
        } else {
            let (count, count_at) = count.map_or((None, 0), |(b, at)| (Some(b), at));
            l.ExecuteIndirect(signature, max, records, at, count, count_at);
        }
    }
}

fn lent() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_INDIRECT_LENT").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "indirect executions made at once {} (KELVAROQ_INDIRECT_LENT)",
            if on { "borrow their signature and buffers" } else { "take a reference to each" }
        );
        on
    })
}

#[cfg(feature = "diagnostics")]
static UNSPLIT_DISPATCHES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
#[cfg(feature = "diagnostics")]
static SPLIT_DISPATCHES: std::sync::Mutex<Option<std::collections::HashMap<String, u64>>> = std::sync::Mutex::new(None);

#[cfg(feature = "diagnostics")]
fn count_group_base_dispatch(exempt: Option<crate::submission::indirect::Bound>, split: Option<&crate::pipeline::host::HostPipeline>) {
    if let Some(b) = exempt {
        UNSPLIT_DISPATCHES[b as usize].fetch_add(1, Ordering::Relaxed);
    }
    if let Some(p) = split {
        let hash = p.stages.first().map_or("?", |s| s.shader.hash.as_str());
        let mut by = SPLIT_DISPATCHES.lock().unwrap_or_else(|e| e.into_inner());
        let by = by.get_or_insert_with(Default::default);
        match by.get_mut(hash) {
            Some(n) => *n += 1,
            None => {
                by.insert(hash.to_owned(), 1);
            }
        }
    }
}

#[cfg(feature = "diagnostics")]
pub(super) fn split_report(frames: f64) {
    let [cpu, writer, screen, unread] = [0, 1, 2, 3].map(|i| UNSPLIT_DISPATCHES[i].swap(0, Ordering::Relaxed) as f64 / frames);
    let mut by: Vec<(String, u64)> =
        SPLIT_DISPATCHES.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default().into_iter().collect();
    by.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let split = by.iter().map(|(_, n)| *n).sum::<u64>() as f64 / frames;
    let most: Vec<String> = by.iter().take(16).map(|(h, n)| format!("{h} {:.1}", *n as f64 / frames)).collect();
    tracing::debug!(
        "  indirect dispatches of programs that take their first group's number, per frame: {:.1} executed as the \
         title made them ({cpu:.1} bounded by the CPU's caps, {writer:.1} by their writer's groups, {screen:.1} by \
         the screen's tiles, {unread:.1} with no bound read and nothing read that passes the limit); {split:.1} \
         executed in parts through our clamp pass ({} programs), by program, most first: {}",
        cpu + writer + screen + unread,
        by.len(),
        most.join(", "),
    );
    let asked = &crate::submission::indirect::EXEMPT_ASKED;
    let [over, largest, tag] = [0, 1, 2].map(|i| asked[i].swap(0, Ordering::Relaxed));
    tracing::debug!(
        "  indirect records executed as made that asked more than 65,535 groups in a dimension (must be 0; a \
         program that does belongs in indirect.rs OVER): {:.1} per frame; the most groups in x one asked: \
         {largest}; a program one of them was of: {}",
        over as f64 / frames,
        if over == 0 { "none".to_owned() } else { format!("{tag:08x}") },
    );
}

pub(super) fn locate_group_base(p: &crate::pipeline::host::HostPipeline) -> Option<(u32, u32)> {
    let stage = p.stages.first().filter(|_| p.compute)?;
    let (param, _) = stage.user_data?;
    let base = RootType::Other(kelvaroq_shader::emit::USER_GROUP_BASE);
    let word = stage.translated().host.user_data.iter().find(|u| u.root == base)?;
    Some((param, word.index))
}

fn find_signature(kind: u32, stride: u32) -> Option<&'static ID3D12CommandSignature> {
    type SignatureList = Vec<((u32, u32), &'static ID3D12CommandSignature)>;
    thread_local! {
        static THREAD_SIGNATURES: std::cell::RefCell<SignatureList> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let mine = THREAD_SIGNATURES.with_borrow(|m| m.iter().find(|(k, _)| *k == (kind, stride)).map(|&(_, s)| s));
    if mine.is_some() {
        return mine;
    }
    let signature = make_signature(kind, stride)?;
    THREAD_SIGNATURES.with_borrow_mut(|m| m.push(((kind, stride), signature)));
    Some(signature)
}

fn make_signature(kind: u32, stride: u32) -> Option<&'static ID3D12CommandSignature> {
    static SHARED_SIGNATURES: std::sync::Mutex<Vec<((u32, u32), &'static ID3D12CommandSignature)>> =
        std::sync::Mutex::new(Vec::new());
    let mut made = SHARED_SIGNATURES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(_, s)) = made.iter().find(|(k, _)| *k == (kind, stride)) {
        return Some(s);
    }
    let argument = D3D12_INDIRECT_ARGUMENT_DESC {
        Type: D3D12_INDIRECT_ARGUMENT_TYPE(kind as i32),
        ..Default::default()
    };
    let desc = D3D12_COMMAND_SIGNATURE_DESC {
        ByteStride: stride,
        NumArgumentDescs: 1,
        pArgumentDescs: &argument,
        NodeMask: 0,
    };
    let mut signature: Option<ID3D12CommandSignature> = None;
    let result = unsafe {
        crate::host::host()?.device.CreateCommandSignature(
            &desc,
            None::<&ID3D12RootSignature>,
            &mut signature,
        )
    };
    if let Err(e) = result {
        once!(error = %e, kind, stride, "host command signature: refused");
        return None;
    }
    let signature: &'static ID3D12CommandSignature = Box::leak(Box::new(signature?));
    #[cfg(feature = "diagnostics")]
    crate::passes::signature(signature, kind);
    made.push(((kind, stride), signature));
    Some(signature)
}
