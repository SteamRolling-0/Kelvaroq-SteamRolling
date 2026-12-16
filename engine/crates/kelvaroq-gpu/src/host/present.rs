// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use super::flights::settle_now;
use super::meter::Meter;
use super::submit::FINISHED;
use crate::overlay::bench::drain::{self, Work};
use crate::diag::dark_entry::{self, Route, Source};
use crate::presentation::keep_alive::By;

#[derive(Default)]
struct PresentsAhead {
    flying: std::collections::VecDeque<(u64, std::time::Instant)>,
    air: latency::Samples,
    call: latency::Samples,
    land: latency::Samples,
    latency: latency::Stats,
}

static PRESENTS_AHEAD: Mutex<Option<PresentsAhead>> = Mutex::new(None);

fn presents_ahead() -> std::sync::MutexGuard<'static, Option<PresentsAhead>> {
    PRESENTS_AHEAD.lock().unwrap_or_else(|e| e.into_inner())
}

fn record_unwaited_present(flown: u64, air: u64, call: std::time::Duration) {
    let mut p = presents_ahead();
    let p = p.get_or_insert_with(PresentsAhead::default);
    p.air.record(air);
    p.call.record(call.as_micros() as u64);
    p.flying.push_back((flown, std::time::Instant::now()));
}

pub(super) fn presents_landed(last: u64) {
    let mut p = presents_ahead();
    let Some(p) = p.as_mut() else { return };
    while let Some(&(flown, since)) = p.flying.front() {
        if flown > last {
            break;
        }
        p.flying.pop_front();
        p.land.record(since.elapsed().as_micros() as u64);
    }
}

pub(super) fn presents_ahead_line() {
    let mut p = presents_ahead();
    let Some(p) = p.as_mut() else { return };
    if p.call.count == 0 && p.latency.is_empty() {
        return;
    }
    let report = |line: std::fmt::Arguments<'_>| {
        if SwapChain::measuring_latency() {
            tracing::info!(target: "kelvaroq_gpu::host", "{line}");
        } else {
            tracing::debug!(target: "kelvaroq_gpu::host", "{line}");
        }
    };
    report(format_args!(
        "presents sent ahead: {} since the last line; earlier presents the card had not finished at each: {:.2} on \
         average, {} at most; the swap chain's Present call {:.2} ms on average, {:.1} ms the longest; from that call \
         to the present's flight landing {:.1} ms on average, {:.1} ms the longest ({} landed){}",
        p.call.count,
        p.air.mean(),
        p.air.max,
        p.call.mean() / 1000.0,
        p.call.max as f64 / 1000.0,
        p.land.mean() / 1000.0,
        p.land.max as f64 / 1000.0,
        p.land.count,
        p.latency,
    ));
    p.air = latency::Samples::default();
    p.call = latency::Samples::default();
    p.land = latency::Samples::default();
    p.latency = latency::Stats::default();
}

pub(crate) fn match_display_format(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    Some(match format.0 {
        27..=32 => DXGI_FORMAT_R8G8B8A8_UNORM,
        87 | 90 | 91 => DXGI_FORMAT_B8G8R8A8_UNORM,
        23..=25 => DXGI_FORMAT_R10G10B10A2_UNORM,
        9..=14 => DXGI_FORMAT_R16G16B16A16_FLOAT,
        _ => return None,
    })
}

const BACK_BUFFER_COUNT: u32 = 2;

const OWN_QUEUE_BUFFERS: u32 = 4;

fn back_buffers() -> u32 {
    let buffers = crate::presentation::framegen::streamline::buffers().unwrap_or(BACK_BUFFER_COUNT);
    if super::present_queue::swap_chain_queue().is_some() { buffers.max(OWN_QUEUE_BUFFERS) } else { buffers }
}

mod exclusive;
mod latency;
mod tearing;

pub(crate) use exclusive::window_event as exclusive_window_event;
pub(crate) use tearing::SwapChain;

pub(super) struct Presenter {
    pacing: latency::Binding,
    swap_chain: SwapChain,
    layout: crate::presentation::display::Layout,
    format: DXGI_FORMAT,
    copy: HostList,
    ahead: Vec<(HostList, u64)>,
    meter: Meter,
    keep: Keep,
    composed: u64,
    stand_ins: super::present_queue::StandIns,
    hdr_tried: bool,
}

#[derive(Default)]
struct Keep {
    picture: Option<KeptPicture>,
    lists: Vec<KeepList>,
    fence: Option<ID3D12Fence>,
    sent: u64,
    retiring: Vec<(u64, crate::overlay::Kept)>,
    refused: Option<([u32; 2], DXGI_FORMAT)>,
}

struct KeptPicture {
    texture: ID3D12Resource,
    size: [u32; 2],
    format: DXGI_FORMAT,
    fresh: bool,
    at: std::time::Instant,
}

struct KeepList {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    sent: u64,
}

const KEEP_LISTS: usize = 4;

pub(super) fn picture_desc(
    [width, height]: [u32; 2],
    format: DXGI_FORMAT,
    flags: D3D12_RESOURCE_FLAGS,
) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: width.into(),
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        Flags: flags,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        ..Default::default()
    }
}

impl Keep {
    fn finished(&self) -> u64 {
        self.fence.as_ref().map_or(0, |f| unsafe { f.GetCompletedValue() })
    }

    fn wait(&mut self) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while self.finished() < self.sent && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
        let finished = self.finished();
        self.retiring.retain(|(value, _)| *value > finished);
    }

    fn picture_for(&mut self, device: &ID3D12Device, size: [u32; 2], format: DXGI_FORMAT) -> bool {
        if self.picture.as_ref().is_some_and(|k| k.size == size && k.format == format) {
            return true;
        }
        if self.refused == Some((size, format)) {
            return false;
        }
        self.let_go("another size or format");
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let desc = picture_desc(size, format, D3D12_RESOURCE_FLAG_NONE);
        let mut made: Option<ID3D12Resource> = None;
        let result = unsafe {
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_SOURCE, None, &mut made)
        };
        match (result, made) {
            (Ok(()), Some(texture)) => {
                let mb = size[0] as f64 * f64::from(size[1]) * f64::from(bytes_per_pixel(format)) / 1048576.0;
                tracing::info!(
                    width = size[0],
                    height = size[1],
                    format = format.0,
                    "keep-alive: a copy of the title's light pictures made, {mb:.0} MB on the card (let go {} s after the last)",
                    crate::presentation::keep_alive::LET_GO.as_secs()
                );
                self.picture = Some(KeptPicture { texture, size, format, fresh: false, at: std::time::Instant::now() });
                true
            }
            (result, _) => {
                tracing::warn!(error = ?result.err(), width = size[0], height = size[1], "keep-alive: no copy of the picture (not tried again at this size)");
                self.refused = Some((size, format));
                false
            }
        }
    }

    fn let_go(&mut self, why: &str) {
        if let Some(old) = self.picture.take() {
            self.wait();
            tracing::info!("keep-alive: the copy of the picture let go ({why})");
            drain::retire(Work::Replacement, old.texture);
        }
    }

    fn presented(&mut self, kept: bool) {
        let now = std::time::Instant::now();
        let stale = match self.picture.as_mut() {
            Some(k) => {
                k.fresh = kept;
                if kept {
                    k.at = now;
                }
                !kept && now.duration_since(k.at) >= crate::presentation::keep_alive::LET_GO
            }
            None => false,
        };
        if stale {
            self.let_go("no light picture for a while");
        }
    }
}

fn bytes_per_pixel(format: DXGI_FORMAT) -> u32 {
    if format == DXGI_FORMAT_R16G16B16A16_FLOAT { 8 } else { 4 }
}

fn snap(device: &ID3D12Device, list: &ID3D12GraphicsCommandList, back: &ID3D12Resource) -> Option<crate::diag::shown_snaps::Snap> {
    if !crate::diag::shown_snaps::due() {
        return None;
    }
    unsafe { list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]) };
    let snap = crate::diag::shown_snaps::record(device, list, back);
    unsafe { list.ResourceBarrier(&[transition(back, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COPY_DEST)]) };
    snap
}

fn said_once(error: &windows::core::Error, what: &str) {
    static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        tracing::warn!(target: "kelvaroq_gpu::host", error = %error, "{what} (said once)");
    }
}

impl Host {
    pub(crate) fn present(
        &self,
        shown: &std::sync::Arc<crate::textures::resource::HostTexture>,
        over: &[std::sync::Arc<crate::textures::resource::HostTexture>],
        frame: u64,
    ) -> Option<bool> {
        let _zone = kelvaroq_tracy::zone!("present: copy and Present");
        dark_entry::at_host(frame);
        super::issue::drain(super::issue::Why::Present);
        let texture = &shown.texture;
        let desc = unsafe { texture.GetDesc() };
        let Some(scene_format) = match_display_format(desc.Format) else {
            tracing::warn!(target: "kelvaroq_gpu::host", format = desc.Format.0, "present: a picture of this format cannot be presented");
            return None;
        };
        let hdr = crate::presentation::hdr::on();
        let format = if hdr { crate::presentation::hdr::FORMAT } else { scene_format };
        let over: Vec<(&std::sync::Arc<crate::textures::resource::HostTexture>, DXGI_FORMAT, u32, u32)> = over
            .iter()
            .filter_map(|plane| {
                let of = unsafe { plane.texture.GetDesc() };
                let Some(viewed) = match_display_format(of.Format) else {
                    static ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                    if !ONCE.swap(true, Ordering::Relaxed) {
                        tracing::warn!(target: "kelvaroq_gpu::host", format = of.Format.0, "present: a plane of this format is not shown (said once)");
                    }
                    return None;
                };
                Some((plane, viewed, of.Width as u32, of.Height))
            })
            .collect();
        let own = (desc.Width as u32, desc.Height);
        let mut trace = crate::presentation::framegen::trace::Frame::begin(frame, [own.0, own.1], format.0, over.len());
        let [width, height] = crate::presentation::planes::picture_size(
            [own.0, own.1],
            over.iter().map(|plane| [plane.2, plane.3]),
            crate::presentation::display::interface_centred(),
        );
        if !over.is_empty() {
            static ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !ONCE.swap(true, Ordering::Relaxed) {
                tracing::debug!(
                    target: "kelvaroq_gpu::host",
                    first = ?own,
                    over = ?over.iter().map(|plane| (plane.2, plane.3)).collect::<Vec<_>>(),
                    picture = ?(width, height),
                    frame,
                    "present: the title presents more than one plane; the later ones are blended over the first"
                );
            }
        }
        let mut presenter = self.presenter.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = presenter.as_mut()
            && p.pacing.replace()
        {
            settle_now(WHY_SYNC);
            p.keep.wait();
            if let Some(queue) = super::present_queue::swap_chain_queue() {
                queue.idle();
            }
            crate::diag::present_intervals::detach();
            crate::diag::present_times::detach();
            drop(presenter.take());
        }
        if presenter.is_none() {
            *presenter = match self.presenter([width, height], format) {
                Ok(p) => Some(p),
                Err(e) => {
                    tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "swap chain: not made");
                    return None;
                }
            };
        }
        let p = presenter.as_mut()?;
        let layout = crate::presentation::display::layout([width, height]);
        let [bw, bh] = layout.buffers;
        if (p.layout.buffers, p.format) != (layout.buffers, format) {
            trace.note(|d| d.resized = true);
            settle_now(WHY_SYNC);
            crate::presentation::framegen::dlssfg::before_resize();
            crate::presentation::framewarp::before_resize();
            crate::presentation::framegen::streamline::swap_chain_changing();
            crate::presentation::framegen::xefg::swap_chain_changing();
            p.keep.wait();
            if let Some(queue) = super::present_queue::swap_chain_queue() {
                queue.idle();
            }
            let resized = super::queue_lock::graphics::call(|| unsafe {
                p.swap_chain.resize(back_buffers(), bw, bh, format)
            });
            match resized {
                Ok(()) => {
                    p.format = format;
                    crate::presentation::display::set_output_space(crate::presentation::display::OutputSpace::of(format, None));
                    p.hdr_tried = false;
                    tracing::info!(
                        target: "kelvaroq_gpu::host",
                        width = bw,
                        height = bh,
                        picture = ?layout.picture,
                        format = format.0,
                        frame,
                        "swap chain: buffers made again for another size or format"
                    );
                    self.log_video_memory("right after the swap chain's buffers were made again");
                }
                Err(e) => {
                    tracing::warn!(target: "kelvaroq_gpu::host", error = %e, width = bw, height = bh, "swap chain: not resized");
                    return None;
                }
            }
        } else if p.layout != layout {
            tracing::info!(target: "kelvaroq_gpu::host", buffers = ?layout.buffers, picture = ?layout.picture, frame, "display: the picture placed anew");
        }
        p.layout = layout;
        if hdr && !p.hdr_tried {
            p.hdr_tried = true;
            crate::presentation::hdr::show_on(&p.swap_chain.raw);
        }
        let keep_now = crate::presentation::keep_alive::wanted() && p.keep.picture_for(&self.device, layout.buffers, format);
        let (scene_space, interface_space) = crate::presentation::hdr::frame();
        let lit = hdr
            && !(scene_space == crate::presentation::hdr::space::G2084_P2020
                && scene_format == crate::presentation::hdr::FORMAT
                && over.is_empty()
                && crate::presentation::hdr::output_pq());
        let whole = !lit && layout.copies([width, height]) && own == (width, height);
        let source = |route| Source {
            size: [own.0, own.1],
            format: desc.Format.0,
            over: over.len(),
            layout,
            output: format.0,
            hdr,
            route,
        };
        let looking = crate::presentation::splash::look::wanted(frame);
        let curtain_looking = crate::overlay::curtain::wanted(frame);
        let read_now = crate::diag::capture::wanted(frame) || crate::diag::capture::is_full_capture_frame(frame) || looking || curtain_looking;
        trace.read_now = read_now;
        let laid: Vec<crate::presentation::framegen::dlssfg::Over> = over.iter().map(|plane| (plane.0, plane.1)).collect();
        let streamline = crate::presentation::framegen::streamline::live();
        let xefg = crate::presentation::framegen::xefg::live();
        if !streamline
            && !xefg
            && !matches!(p.pacing, latency::Binding::Waitable(_))
            && crate::presentation::framegen::dlssfg::present(
                self,
                &p.swap_chain,
                shown,
                &laid,
                [own.0, own.1],
                layout,
                (scene_format, format),
                &mut trace,
            )
        {
            static TRIM: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
                std::env::var("KELVAROQ_FG_TRIM_STAND_INS").as_deref() != Ok("0")
            });
            if *TRIM && let Some(queue) = super::present_queue::swap_chain_queue() {
                p.stand_ins.release_unused(queue);
            }
            p.keep.presented(false);
            crate::presentation::keep_alive::title_presented();
            let timed = self.frame_time_end(frame, true);
            p.meter.frame(timed);
            dark_entry::input(frame, || source(Route::Paced), None);
            return Some(false);
        }
        let own_queue = super::present_queue::swap_chain_queue();
        let stand_in = own_queue.and_then(|queue| p.stand_ins.take(&self.device, queue, layout.buffers, format));
        unsafe {
            let index = p.swap_chain.raw.GetCurrentBackBufferIndex();
            let Ok(back) = p.swap_chain.raw.GetBuffer::<ID3D12Resource>(index) else {
                return None;
            };
            let mut air = 0;
            let slot = if late() && !read_now {
                let finished = FINISHED.load(Ordering::Acquire);
                let mut reusable = None;
                for (i, (_, batch)) in p.ahead.iter().enumerate() {
                    if *batch > finished {
                        air += 1;
                    } else if reusable.is_none() {
                        reusable = Some(i);
                    }
                }
                reusable.or_else(|| {
                    let list = self.new_list().ok()?;
                    list.close();
                    let index = p.ahead.len();
                    p.ahead.push((list, 0));
                    Some(index)
                })
            } else {
                None
            };
            let copy = slot.map_or(&p.copy, |i| &p.ahead[i].0);
            copy.reset();
            crate::diag::gpu_markers::name(copy.markers.list.load(Ordering::Relaxed), "the present's copy");
            let list = &copy.list;
            crate::diag::card_time::open_engine_list_timing(list, false, "layer: the present's copy");
            let warped = crate::presentation::framewarp::record(
                self,
                copy,
                &crate::presentation::framewarp::Shown {
                    texture: shown,
                    size: [own.0, own.1],
                    format: scene_format,
                    one_plane: over.is_empty(),
                    generating: streamline || xefg || crate::presentation::framegen::fsrswap::taken(),
                },
            );
            let composed: &ID3D12Resource = warped.as_ref().unwrap_or(texture);
            let reads = if whole { crate::submission::barriers::ACCESS_COPY_SOURCE } else { crate::submission::barriers::ACCESS_SHADER_RESOURCE };
            let (mut read, mut unread) = crate::submission::barriers::bracket(shown, reads);
            for plane in &over {
                crate::submission::barriers::bracket_into(
                    plane.0,
                    crate::submission::barriers::ACCESS_SHADER_RESOURCE,
                    &mut read,
                    &mut unread,
                );
            }
            crate::submission::barriers::record_textures(list, &read);
            let (target, rest) = match &stand_in {
                Some((_, texture)) => (texture, D3D12_RESOURCE_STATE_COPY_SOURCE),
                None => (&back, D3D12_RESOURCE_STATE_PRESENT),
            };
            let drawn = !whole || !over.is_empty();
            let mut state = rest;
            let to = |state: &mut D3D12_RESOURCE_STATES, next: D3D12_RESOURCE_STATES| {
                list.ResourceBarrier(&[transition(target, *state, next)]);
                *state = next;
            };
            if whole {
                to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
                list.CopyResource(target, composed);
            }
            if drawn {
                to(&mut state, D3D12_RESOURCE_STATE_RENDER_TARGET);
                if lit {
                    use crate::presentation::planes::Lit;
                    crate::presentation::planes::bars(self, list, target, &layout);
                    let scene = Lit { texture: composed, viewed: scene_format, space: scene_space };
                    let interface = over.first().map(|plane| Lit {
                        texture: &plane.0.texture,
                        viewed: plane.1,
                        space: interface_space.unwrap_or(crate::presentation::hdr::space::G22_P709),
                    });
                    crate::presentation::planes::record_hdr(self, list, target, &layout, format, &scene, interface.as_ref());
                } else {
                    if !whole {
                        crate::presentation::planes::bars(self, list, target, &layout);
                        crate::presentation::planes::record(self, list, target, &layout, format, composed, scene_format, false);
                    }
                    for plane in &over {
                        crate::presentation::planes::record(self, list, target, &layout, format, &plane.0.texture, plane.1, true);
                    }
                }
            }
            let capture = crate::diag::capture::wanted(frame)
                .then(|| {
                    if drawn {
                        to(&mut state, D3D12_RESOURCE_STATE_COPY_SOURCE);
                        crate::diag::capture::record_texture_readback(&self.device, list, target)
                    } else {
                        crate::diag::capture::record_texture_readback(&self.device, list, composed)
                    }
                })
                .flatten();
            let look = looking
                .then(|| {
                    if state != D3D12_RESOURCE_STATE_COPY_SOURCE {
                        to(&mut state, D3D12_RESOURCE_STATE_COPY_SOURCE);
                    }
                    crate::presentation::splash::look::record(&self.device, list, target, layout.picture)
                })
                .flatten();
            let curtain_look = curtain_looking
                .then(|| {
                    use crate::submission::barriers::{ACCESS_COPY_SOURCE, bracket, record_textures};
                    let size = [own.0, own.1, own.0, own.1];
                    let on_output = if whole {
                        crate::overlay::curtain::record(&self.device, list, texture, [0, 0, size[2], size[3]], [own.0, own.1])
                    } else {
                        record_textures(list, &unread);
                        let (there, from) = bracket(shown, ACCESS_COPY_SOURCE);
                        record_textures(list, &there);
                        let look = crate::overlay::curtain::record(&self.device, list, texture, [0, 0, size[2], size[3]], [own.0, own.1]);
                        record_textures(list, &from);
                        record_textures(list, &read);
                        look
                    };
                    on_output.or_else(|| {
                        if state != D3D12_RESOURCE_STATE_COPY_SOURCE {
                            to(&mut state, D3D12_RESOURCE_STATE_COPY_SOURCE);
                        }
                        crate::overlay::curtain::record(&self.device, list, target, layout.picture, [width, height])
                    })
                })
                .flatten();
            let mut kept = false;
            if keep_now && let Some(k) = p.keep.picture.as_ref() {
                if state != D3D12_RESOURCE_STATE_COPY_SOURCE {
                    to(&mut state, D3D12_RESOURCE_STATE_COPY_SOURCE);
                }
                list.ResourceBarrier(&[transition(&k.texture, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COPY_DEST)]);
                list.CopyResource(&k.texture, target);
                list.ResourceBarrier(&[transition(&k.texture, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                kept = true;
            }
            let shot = crate::overlay::bench::shots::due(layout.buffers, format)
                .then(|| {
                    if state != D3D12_RESOURCE_STATE_COPY_SOURCE {
                        to(&mut state, D3D12_RESOURCE_STATE_COPY_SOURCE);
                    }
                    crate::overlay::bench::shots::record(&self.device, list, target, layout.picture)
                })
                .flatten();
            if state != D3D12_RESOURCE_STATE_COPY_DEST {
                to(&mut state, D3D12_RESOURCE_STATE_COPY_DEST);
            }
            let overlay = if crate::overlay::shown() { crate::overlay::record(self, list, target, format, bw, bh) } else { None };
            #[cfg(feature = "diagnostics")]
            let probe = if slot.is_some() { None } else { crate::diag::capture::record_black_probe(&self.device, list, texture) };
            #[cfg(feature = "diagnostics")]
            let rows = crate::diag::pass_recorder::rows(list, texture, frame);
            crate::submission::barriers::record_textures(list, &unread);
            let snap = snap(&self.device, list, target);
            list.ResourceBarrier(&[transition(target, D3D12_RESOURCE_STATE_COPY_DEST, rest)]);
            if crate::presentation::framegen::fsrswap::taken() {
                let hudless = (crate::presentation::framegen::hudless::looking() && !lit)
                    .then(|| crate::presentation::framegen::hudless::take(texture, over.is_empty(), [own.0, own.1], format, "FSR (AMD's swap chain)"))
                    .flatten();
                let shown = crate::presentation::framegen::fsrswap::Shown {
                    buffers: layout.buffers,
                    format,
                    rect: layout.picture,
                    own: [own.0, own.1],
                    hudless,
                    read_now,
                };
                crate::presentation::framegen::fsrswap::before_present(list, shown);
            }
            crate::diag::card_time::close_engine_list_timing(list);
            copy.close();
            if let Some(queue) = own_queue {
                if let Some((i, _)) = &stand_in
                    && let Err(e) = p.stand_ins.before_drawing(*i, queue)
                {
                    said_once(&e, "present queue: the graphics queue could not wait for the stand-in's last copy");
                }
                if kept
                    && let Some(fence) = p.keep.fence.as_ref()
                    && let Err(e) = queue.graphics_after(fence, p.keep.sent)
                {
                    said_once(&e, "present queue: the graphics queue could not wait for the keep-alive's last list");
                }
            }
            let (flown, behind) = match slot {
                Some(i) => {
                    let (flown, behind) = self.execute_own(copy);
                    p.ahead[i].1 = flown;
                    (flown, behind)
                }
                None => {
                    self.execute(&[copy]);
                    (0, 0)
                }
            };
            if let Some(queue) = own_queue {
                let (_, graphics) = self.graphics();
                let drawn = if flown != 0 { behind } else { graphics.GetCompletedValue() };
                p.composed = drawn;
                match &stand_in {
                    Some((i, _)) => match p.stand_ins.copy_in(&self.device, queue, *i, &back, (graphics, drawn)) {
                        Ok(_) => super::present_queue::wrote_buffer(true),
                        Err(e) => said_once(&e, "present queue: the stand-in was not copied into the swap chain's buffer"),
                    },
                    None => {
                        super::present_queue::wrote_buffer(false);
                        if let Err(e) = queue.wait_for(graphics, drawn) {
                            said_once(&e, "present queue: the swap chain's own queue could not wait for the composition");
                        }
                    }
                }
            }
            #[cfg(feature = "diagnostics")]
            crate::diag::pass_recorder::mark_rows_submitted(rows, flown);
            if let Some(snap) = snap {
                crate::diag::shown_snaps::sent(self, snap, crate::presentation::keep_alive::By::Title);
            }
            if let Some(shot) = shot {
                crate::overlay::bench::shots::sent(self, shot);
            }
            if let Some(panel) = overlay {
                drain::retire(Work::Panel, panel);
            }
            if let Some((buffer, footprint)) = capture {
                crate::diag::capture::save_readback_png(frame, &buffer, &footprint);
            }
            if let Some(look) = &look {
                crate::presentation::splash::look::read(look);
            }
            if let Some(look) = &curtain_look {
                crate::overlay::curtain::read(look);
            }
            {
                let _zone = kelvaroq_tracy::zone!("swap chain Present");
                let called = std::time::Instant::now();
                exclusive::leave_before_present(&p.swap_chain.raw);
                crate::diag::frame_file::presenting(p.swap_chain.raw.as_raw() as usize, false);
                crate::diag::teleport::observe_camera();
                if streamline {
                    let hudless = (crate::presentation::framegen::hudless::looking() && !lit)
                        .then(|| crate::presentation::framegen::hudless::take(texture, over.is_empty(), [own.0, own.1], format, "DLSS (Streamline)"))
                        .flatten();
                    let picture = crate::presentation::framegen::streamline::Shown { rect: layout.picture, own: [own.0, own.1], hudless };
                    crate::presentation::framegen::streamline::before_present(crate::presentation::reflex::presenting(), [bw, bh], &mut trace, picture);
                }
                if xefg {
                    let hudless = (crate::presentation::framegen::hudless::looking() && !lit)
                        .then(|| crate::presentation::framegen::hudless::take(texture, over.is_empty(), [own.0, own.1], format, "XeSS"))
                        .flatten();
                    let picture = crate::presentation::framegen::xefg::Shown { back: back.as_raw(), buffers: [bw, bh], rect: layout.picture, hudless };
                    crate::presentation::framegen::xefg::before_present(crate::presentation::reflex::presenting(), &mut trace, picture);
                }
                crate::presentation::framegen::fsrswap::submitted();
                let stamp = crate::diag::present_times::stamp();
                let present_start = crate::diag::load_stall::stamp();
                let shown = presented(super::queue_lock::graphics::call(|| p.swap_chain.present()));
                crate::diag::load_stall::presented(present_start, false);
                crate::diag::present_times::presented(
                    &p.swap_chain.raw,
                    crate::diag::present_times::Picture::Title,
                    stamp,
                );
                dark_entry::presented(By::Title, shown);
                super::present_queue::plain_presented();
                if streamline {
                    crate::presentation::framegen::streamline::after_present(shown, &mut trace);
                }
                if xefg {
                    crate::presentation::framegen::xefg::after_present(shown, &mut trace);
                }
                shown_how(&p.swap_chain.raw);
                crate::presentation::keep_alive::shown(crate::presentation::keep_alive::By::Title);
                if flown != 0 {
                    record_unwaited_present(flown, air, called.elapsed());
                }
                if shown && !streamline && !xefg && !crate::presentation::framegen::fsrswap::taken() {
                    latency::presented(&p.swap_chain.raw);
                }
            }
            p.keep.presented(kept);
            crate::presentation::keep_alive::title_presented();
            let timed = self.frame_time_end(frame, false);
            p.meter.frame(timed);
            #[cfg(feature = "diagnostics")]
            let level = probe.as_ref().and_then(crate::diag::capture::probe_level);
            #[cfg(not(feature = "diagnostics"))]
            let level = None;
            dark_entry::input(
                frame,
                || {
                    source(if lit {
                        Route::Hdr
                    } else if whole {
                        Route::Copy
                    } else {
                        Route::Draw
                    })
                },
                level,
            );
            Some(level.is_some_and(crate::diag::capture::probe_dark))
        }
    }

    pub(crate) fn show_kept(&self, sign: f32, clock: f32) -> crate::presentation::keep_alive::Showing {
        use crate::presentation::keep_alive::Showing;
        super::issue::drain(super::issue::Why::Present);
        let mut presenter = match self.presenter.try_lock() {
            Ok(presenter) => presenter,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return Showing::Busy,
        };
        let Some(p) = presenter.as_mut() else { return Showing::Nothing };
        let size = p.layout.buffers;
        let format = p.format;
        let picture = p.keep.picture.as_ref().filter(|k| k.fresh && k.size == size && k.format == format).map(|k| k.texture.clone());
        let curtain = crate::overlay::curtain::opaque();
        if crate::presentation::framegen::streamline::live()
            || crate::presentation::framegen::xefg::live()
            || crate::presentation::framegen::fsrswap::on()
        {
            let proxy_on = crate::presentation::framegen::streamline::on()
                || crate::presentation::framegen::xefg::on()
                || crate::presentation::framegen::fsrswap::on();
            if proxy_on || (picture.is_none() && !curtain) {
                return Showing::Nothing;
            }
        } else if picture.is_none() && !curtain {
            return crate::presentation::framegen::dlssfg::show_again(self);
        }
        if !crate::presentation::framegen::dlssfg::idle() {
            return Showing::Busy;
        }
        let finished = p.keep.finished();
        p.keep.retiring.retain(|(value, _)| *value > finished);
        if p.keep.fence.is_none() {
            match unsafe { self.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) } {
                Ok(fence) => p.keep.fence = Some(fence),
                Err(e) => {
                    tracing::warn!(error = %e, "keep-alive: no fence");
                    return Showing::Failed;
                }
            }
        }
        let index = match p.keep.lists.iter().position(|l| l.sent <= finished) {
            Some(i) => i,
            None if p.keep.lists.len() >= KEEP_LISTS => return Showing::Busy,
            None => {
                let made = unsafe {
                    (|| -> windows::core::Result<KeepList> {
                        let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                        let list: ID3D12GraphicsCommandList = self.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
                        list.Close()?;
                        Ok(KeepList { allocator, list, sent: 0 })
                    })()
                };
                match made {
                    Ok(list) => {
                        p.keep.lists.push(list);
                        p.keep.lists.len() - 1
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "keep-alive: no list");
                        return Showing::Failed;
                    }
                }
            }
        };
        let value = p.keep.sent + 1;
        let [width, height] = size;
        let own_queue = super::present_queue::swap_chain_queue();
        let mut panels: Vec<crate::overlay::Kept> = Vec::new();
        let mut snapped = None;
        let ran = unsafe {
            let own = &p.keep.lists[index];
            (|| -> windows::core::Result<()> {
                let back = p
                    .swap_chain
                    .raw
                    .GetBuffer::<ID3D12Resource>(p.swap_chain.raw.GetCurrentBackBufferIndex())?;
                own.allocator.Reset()?;
                own.list.Reset(&own.allocator, None)?;
                let list = &own.list;
                list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_PRESENT, D3D12_RESOURCE_STATE_COPY_DEST)]);
                if let Some(texture) = &picture {
                    list.CopyResource(&back, texture);
                }
                if crate::overlay::shown()
                    && let Some(kept) = crate::overlay::record(self, list, &back, format, width, height)
                {
                    panels.push(kept);
                }
                if sign > 0.0
                    && !curtain
                    && let Some(kept) = crate::overlay::keep_sign::record(self, list, &back, format, size, sign, clock)
                {
                    panels.push(kept);
                }
                snapped = snap(&self.device, list, &back);
                list.ResourceBarrier(&[transition(&back, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_PRESENT)]);
                list.Close()?;
                let fence = p.keep.fence.as_ref().ok_or_else(windows::core::Error::empty)?;
                match own_queue {
                    Some(queue) => queue.run(&[(self.graphics().1, p.composed)], list, Some((fence, value))).map(drop),
                    None => self.run_own(list, fence, value),
                }
            })()
        };
        if let Err(e) = ran {
            if let Some(snap) = snapped {
                crate::diag::shown_snaps::not_sent(snap);
            }
            tracing::warn!(error = %e, "keep-alive: a list of ours did not run");
            return Showing::Failed;
        }
        if let Some(snap) = snapped {
            crate::diag::shown_snaps::sent(self, snap, crate::presentation::keep_alive::By::KeepAlive);
        }
        p.keep.sent = value;
        p.keep.lists[index].sent = value;
        p.keep.retiring.extend(panels.into_iter().map(|kept| (value, kept)));
        super::present_queue::wrote_buffer(own_queue.is_some());
        crate::presentation::framegen::fsrswap::present_plain();
        let result = super::queue_lock::graphics::call(|| unsafe { p.swap_chain.present() });
        dark_entry::presented(By::KeepAlive, result.0 == 0);
        if result.is_err() {
            static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !SAID.swap(true, Ordering::Relaxed) {
                tracing::warn!(result = format_args!("{:#010x}", result.0 as u32), message = %result.message(), "keep-alive: Present failed");
            }
            return Showing::Failed;
        }
        Showing::Shown
    }

    fn presenter(&self, picture: [u32; 2], format: DXGI_FORMAT) -> windows::core::Result<Presenter> {
        let hwnd = match find_guest_window() {
            Some(hwnd) => hwnd,
            None => window(picture[0], picture[1])?,
        };
        PRESENT_HWND.store(hwnd.0 as usize, Ordering::Release);
        crate::presentation::display::window_changed();
        let layout = crate::presentation::display::layout(picture);
        let [width, height] = layout.buffers;
        self.log_video_memory("right before the swap chain is made");
        unsafe {
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            use crate::presentation::display::tearing as choice;
            let allowed = choice::current();
            let supported = crate::platform::supports_tearing(&factory);
            let timing = tearing::Timing::new(allowed, supported, choice::sync_enabled());
            let desc = timing.descriptor(width, height, format, back_buffers());
            let xefg = crate::presentation::framegen::xefg::swap_chain(
                &factory,
                &self.queues[crate::submission::queue::host_queues::GRAPHICS],
                hwnd,
                &desc,
            );
            let proxied = if xefg.is_some() {
                None
            } else {
                crate::presentation::framegen::streamline::swap_chain_factory(&factory).map(
                    |(proxy, queue)| {
                        let made = proxy
                            .CreateSwapChainForHwnd(&queue, hwnd, &desc, None, None)
                            .and_then(|s| s.cast::<IDXGISwapChain3>());
                        (proxy, made)
                    },
                )
            };
            let mut maker = factory.clone();
            let plain = || {
                let (graphics, _) = self.graphics();
                let holder = if crate::presentation::framegen::fsrswap::asked() {
                    super::present_queue::Holder::FsrSwapChain
                } else {
                    super::present_queue::Holder::Nobody
                };
                let queue = super::present_queue::make(&self.device, graphics, holder).map_or(graphics, |own| &own.queue);
                let wrapped = holder == super::present_queue::Holder::FsrSwapChain;
                latency::Binding::create(timing, wrapped, |policy| {
                    let desc = policy.descriptor(width, height, format, back_buffers());
                    factory.CreateSwapChainForHwnd(queue, hwnd, &desc, None, None)?.cast::<IDXGISwapChain3>()
                })
            };
            let proxy = |raw| (SwapChain { raw, timing }, latency::Binding::Disabled);
            let (SwapChain { raw: swap_chain, timing }, pacing) = match (xefg, proxied) {
                (Some(swap_chain), _) => proxy(swap_chain),
                (None, Some((by, Ok(swap_chain)))) => {
                    crate::presentation::framegen::streamline::swap_chain_made(Ok(()));
                    maker = by;
                    proxy(swap_chain)
                }
                (None, Some((_, Err(e)))) => {
                    crate::presentation::framegen::streamline::swap_chain_made(Err(e.to_string()));
                    plain()?
                }
                (None, None) => plain()?,
            };
            let swap_chain = crate::presentation::framegen::fsrswap::wrap(swap_chain, &self.queues[crate::submission::queue::host_queues::GRAPHICS]);
            exclusive::keep_alt_enter_off(hwnd, &maker, &factory, &swap_chain);
            crate::diag::screen_frames::watch(&swap_chain);
            tracing::info!(target: "kelvaroq_gpu::host", "window: {}", super::adapter::display_line(hwnd, self.device.GetAdapterLuid()));
            let copy = self.new_list()?;
            copy.close();
            crate::diag::present_intervals::watch(&swap_chain);
            pacing.publish();
            tracing::info!(
                target: "kelvaroq_gpu::host",
                width,
                height,
                picture = ?layout.picture,
                format = format.0,
                tearing_requested = allowed,
                tearing_supported = supported,
                tearing = timing.present_flags == DXGI_PRESENT_ALLOW_TEARING,
                chain_flags = timing.chain_flags.0,
                sync_interval = timing.interval,
                present_flags = timing.present_flags.0,
                buffers = back_buffers(),
                own_queue = super::present_queue::swap_chain_queue().is_some(),
                "swap chain: presenting to a window"
            );
            crate::presentation::display::set_output_space(crate::presentation::display::OutputSpace::of(format, None));
            crate::diag::overlays::say_now_and_later();
            self.log_video_memory("right after the swap chain is made");
            Ok(Presenter {
                pacing,
                swap_chain: SwapChain {
                    raw: swap_chain,
                    timing,
                },
                layout,
                format,
                copy,
                ahead: Vec::new(),
                meter: Meter::new(),
                keep: Keep::default(),
                composed: 0,
                stand_ins: super::present_queue::StandIns::default(),
                hdr_tried: false,
            })
        }
    }
}

fn find_guest_window() -> Option<HWND> {
    if let Some(hwnd) = crate::presentation::window::game() { return Some(hwnd); }
    extern "system" fn visit(hwnd: HWND, found: LPARAM) -> windows::core::BOOL {
        let mut process = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut process));
            if process == windows::Win32::System::Threading::GetCurrentProcessId()
                && !crate::presentation::splash::is_window(hwnd)
                && IsWindowVisible(hwnd).as_bool()
            {
                *(found.0 as *mut Option<HWND>) = Some(hwnd);
                return false.into();
            }
        }
        true.into()
    }
    let mut found: Option<HWND> = None;
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut found as isize)) };
    found
}

static PRESENT_HWND: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub(crate) fn shown_window() -> Option<HWND> {
    let hwnd = HWND(PRESENT_HWND.load(Ordering::Acquire) as *mut _);
    (!hwnd.0.is_null()).then_some(hwnd)
}

pub(crate) fn shown_dpi() -> Option<(u32, u32)> {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
    use windows::Win32::UI::WindowsAndMessaging::GetClientRect;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetThreadDpiAwarenessContext(context: isize) -> isize;
    }
    #[link(name = "shcore")]
    unsafe extern "system" {
        fn GetDpiForMonitor(monitor: *mut std::ffi::c_void, kind: u32, x: *mut u32, y: *mut u32) -> i32;
    }
    const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;
    const MDT_EFFECTIVE_DPI: u32 = 0;
    let hwnd = HWND(PRESENT_HWND.load(Ordering::Acquire) as *mut _);
    if hwnd.0.is_null() {
        return None;
    }
    unsafe {
        let was = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (mut x, mut y) = (0u32, 0u32);
        let asked = GetDpiForMonitor(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST).0, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        let mut client = RECT::default();
        let sized = GetClientRect(hwnd, &mut client);
        if was != 0 {
            SetThreadDpiAwarenessContext(was);
        }
        (asked >= 0 && y > 0 && sized.is_ok() && client.bottom > client.top).then(|| (y, (client.bottom - client.top) as u32))
    }
}

pub(crate) fn shown_how(swap_chain: &windows::Win32::Graphics::Dxgi::IDXGISwapChain3) {
    use windows::Win32::Graphics::Dxgi::{DXGI_FRAME_STATISTICS_MEDIA, IDXGISwapChainMedia};
    static PRESENTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static LAST: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
    if !PRESENTS.fetch_add(1, Ordering::Relaxed).is_multiple_of(120) {
        return;
    }
    let Ok(media) = windows::core::Interface::cast::<IDXGISwapChainMedia>(swap_chain) else { return };
    let mut stats = DXGI_FRAME_STATISTICS_MEDIA::default();
    if let Err(e) = unsafe { media.GetFrameStatisticsMedia(&mut stats) } {
        static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::info!(
                target: "kelvaroq_gpu::host",
                code = format_args!("{:#010x}", e.code().0 as u32),
                message = %e.message(),
                "swap chain: the system does not say how it shows the frames (its media statistics refused; said once)"
            );
        }
        return;
    }
    let mode = stats.CompositionMode.0;
    if LAST.swap(mode, Ordering::Relaxed) == mode {
        return;
    }
    let how = match mode {
        0 => "composed by the desktop (DWM)",
        1 => "in an overlay plane (MPO)",
        2 => "by independent flip, straight to the screen",
        _ => "composition failed",
    };
    let buffers = unsafe { swap_chain.GetDesc1() }.map(|d| [d.Width, d.Height]).ok();
    tracing::info!(
        target: "kelvaroq_gpu::host",
        mode,
        buffers = ?buffers,
        window = ?crate::presentation::display::window_size(),
        "swap chain: the system shows the frames {how} (said when it changes)"
    );
}

pub(crate) fn presented(result: windows::core::HRESULT) -> bool {
    if result.is_ok() { crate::presentation::splash::first_present(); }
    let shown = crate::overlay::presents::presented(result);
    if result.0 == 0 {
        return shown;
    }
    static SAID: Mutex<Vec<i32>> = Mutex::new(Vec::new());
    let mut said = SAID.lock().unwrap_or_else(|e| e.into_inner());
    if !said.contains(&result.0) {
        said.push(result.0);
        tracing::warn!(
            target: "kelvaroq_gpu::host",
            result = format_args!("{:#010x}", result.0 as u32),
            message = %result.message(),
            waitable = latency::active(),
            "swap chain: Present did not plainly succeed (said once per result)"
        );
    }
    shown
}

fn window(width: u32, height: u32) -> windows::core::Result<HWND> {
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("kelvaroq-window".into())
        .spawn(move || {
            let made = create_engine_window(width, height);
            let ok = made.is_ok();
            let _ = sender.send(made.map(|h| h.0 as usize));
            if ok {
                run_message_loop();
            }
        })
        .map_err(|_| windows::core::Error::empty())?;
    let hwnd = receiver
        .recv()
        .map_err(|_| windows::core::Error::empty())??;
    Ok(HWND(hwnd as *mut _))
}

extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCDESTROY { crate::presentation::window::destroyed(hwnd.0); }
    if message == WM_CLOSE && crate::presentation::window::close() {
        return LRESULT(0);
    }
    crate::presentation::window::theme_message(hwnd.0, message);
    if crate::presentation::display::alt_enter(hwnd.0, message, wparam.0, lparam.0) {
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

pub fn menu_pointer() -> Option<(f32,f32)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    let hwnd=HWND(PRESENT_HWND.load(Ordering::Acquire) as *mut _);
    let mut point=POINT::default();
    let mut bounds=RECT::default();
    unsafe {
        if hwnd.0.is_null() || GetForegroundWindow()!=hwnd {return None;}
        GetCursorPos(&mut point).ok()?;
        ScreenToClient(hwnd,&mut point).ok().ok()?;
        GetClientRect(hwnd,&mut bounds).ok()?;
    }
    (bounds.right>0 && bounds.bottom>0).then(|| (point.x as f32/bounds.right as f32,point.y as f32/bounds.bottom as f32))
}

fn create_engine_window(width: u32, height: u32) -> windows::core::Result<HWND> {
    const WINDOW_CLASS: PCWSTR = w!("kelvaroq");
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: WINDOW_CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        };
        AdjustWindowRect(&mut rect, WS_OVERLAPPEDWINDOW, false)?;
        let (_, x, y, w, h) = crate::presentation::window::placement(WS_OVERLAPPEDWINDOW.0, 0, width as i32, height as i32)
            .unwrap_or((0, CW_USEDEFAULT, CW_USEDEFAULT, rect.right - rect.left, rect.bottom - rect.top));
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            WINDOW_CLASS,
            w!("Kelvaroq"),
            WS_OVERLAPPEDWINDOW,
            x, y, w, h,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        crate::presentation::window::dress(hwnd.0, true);
        Ok(hwnd)
    }
}

fn run_message_loop() {
    let mut message = MSG::default();
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
