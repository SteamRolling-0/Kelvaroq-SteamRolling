// SPDX-License-Identifier: GPL-3.0-or-later

use super::{dlss, ffx, rr};
use crate::host::HostList;
use crate::presentation::framegen::dlssfg;
use crate::raytracing::structures::{Standing, standing};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, OnceLock};
use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

mod pass;
mod sdk;

static SETTING: AtomicBool = AtomicBool::new(false);
static WATCH: AtomicBool = AtomicBool::new(false);
static PROVIDER: OnceLock<(u32, String)> = OnceLock::new();
static FAILED: AtomicBool = AtomicBool::new(false);
static LAST: AtomicU64 = AtomicU64::new(0);

fn supports(vendor: u32, device: u32, win11: bool, sm66: bool) -> bool {
    crate::pipeline::is_rdna4(vendor, device) && win11 && sm66
}

pub fn forced() -> Option<bool> {
    static SWITCH: OnceLock<Option<bool>> = OnceLock::new();
    *SWITCH.get_or_init(|| {
        match rr::parse_switch(std::env::var("KELVAROQ_FSR_RR").ok().as_deref()) {
            Some(rr::Switch::Auto) => None,
            Some(rr::Switch::On) => Some(true),
            _ => Some(false),
        }
    })
}

pub fn asked() -> bool {
    forced().unwrap_or_else(|| SETTING.load(Relaxed))
}

pub fn set_setting(on: bool) {
    SETTING.store(on, Relaxed);
    refresh();
}

pub fn provider() -> Option<(u32, &'static str)> {
    PROVIDER.get().map(|(id, name)| (*id, name.as_str()))
}

pub fn failed() -> bool {
    FAILED.load(Relaxed)
}

pub fn running() -> bool {
    let last = LAST.load(Relaxed);
    watching() && last != 0 && crate::submission::frame::current().saturating_sub(last) <= 1
}

pub(super) fn prepare() {
    let vendor = crate::host::vendor();
    let device = crate::host::device_id();
    if !crate::pipeline::is_rdna4(vendor, device) {
        return;
    }
    let Some(host) = crate::host::host() else {
        return;
    };
    let os = crate::platform::windows();
    if supports(
        vendor,
        device,
        os.windows11() && !os.simulated,
        crate::platform::shader_model_6_6(&host.device),
    ) && let Some(name) = sdk::provider()
    {
        tracing::info!(%name, device, "FSR Ray Regeneration offered");
        let _ = PROVIDER.set((device, name));
        refresh();
    }
}

fn refresh() {
    let on = asked() && provider().is_some() && !failed();
    WATCH.store(on, Relaxed);
    if !on {
        LAST.store(0, Relaxed);
    }
}

pub(super) fn watching() -> bool {
    WATCH.load(Relaxed)
}

fn eligible(request: bool, supported: bool, rt: bool, shared: bool, flags: u32) -> bool {
    request
        && supported
        && rt
        && !shared
        && flags == (dlss::FFX_HDR | dlss::FFX_DEPTH_INVERTED | dlss::FFX_AUTO_EXPOSURE)
}

struct Frame {
    matrices: rr::Matrices,
    position: [f32; 3],
    bounds: [f32; 2],
    jitter: [f32; 2],
    index: u64,
    size: [u32; 2],
}

impl Frame {
    fn follows(&self, before: &Self) -> bool {
        let travel: f32 = (0..3)
            .map(|i| (self.position[i] - before.position[i]).powi(2))
            .sum();
        let facing: f32 = (0..3)
            .map(|i| self.matrices.forward[i] * before.matrices.forward[i])
            .sum();
        before.index.checked_add(1) == Some(self.index)
            && self.size == before.size
            && self.matrices.view_to_clip == before.matrices.view_to_clip
            && travel <= 9.0
            && facing > 0.996
    }
}

pub(super) struct Inputs<'a> {
    pub textures: [&'a ID3D12Resource; 3],
    pub dispatch: rr::Dispatch,
    pub flags: u32,
    pub reset: bool,
    pub jitter: [f32; 2],
}

struct Pipeline {
    size: [u32; 2],
    pass: pass::Pass,
    model: sdk::Model,
}

#[derive(Default)]
pub(super) struct Stage {
    pipeline: Option<Arc<Pipeline>>,
    building: Option<Receiver<Result<Arc<Pipeline>, String>>>,
    previous: Option<Frame>,
    evaluations: u64,
    corrections: u64,
}

impl Stage {
    fn stop(&mut self, reason: String) {
        tracing::warn!(%reason, "FSR Ray Regeneration disabled for this run");
        self.pipeline = None;
        FAILED.store(true, Relaxed);
        refresh();
    }

    pub(super) fn select(slot: &mut Option<Self>, watching: bool) -> Option<&mut Self> {
        if watching {
            return Some(slot.get_or_insert_with(Self::default));
        }
        if slot.is_some() {
            *slot = None;
        }
        None
    }

    pub(super) fn skip(&mut self) {
        self.previous = None;
    }

    fn start(&mut self, size: [u32; 2]) -> Result<(), String> {
        let device = crate::host::host().ok_or("no device")?.device.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("kelvaroq-fsr-denoiser".into())
            .spawn(move || {
                let build = || -> Result<Arc<Pipeline>, String> {
                    rr::prepare_regeneration_guides(size)?;
                    let pass = pass::Pass::new(&device, size).map_err(|e| e.to_string())?;
                    let model = sdk::Model::new(size)?;
                    Ok(Arc::new(Pipeline { size, pass, model }))
                };
                let _ = tx.send(build());
            })
            .map_err(|e| e.to_string())?;
        self.building = Some(rx);
        Ok(())
    }

    fn poll(&mut self, size: [u32; 2]) -> Result<(), String> {
        let Some(rx) = &self.building else {
            return Ok(());
        };
        let result = match rx.try_recv() {
            Err(TryRecvError::Empty) => return Ok(()),
            Err(TryRecvError::Disconnected) => Err("denoiser worker stopped".to_owned()),
            Ok(result) => result,
        };
        self.building = None;
        let ready = result?;
        if ready.size == size {
            self.pipeline = Some(ready);
        }
        Ok(())
    }

    pub(super) fn complete(&mut self, success: bool, applied: bool) {
        if !success {
            self.previous = None;
        }
        let Some(now) = &self.previous else {
            LAST.store(0, Relaxed);
            return;
        };
        LAST.store(if applied { now.index } else { 0 }, Relaxed);
        self.evaluations += 1;
        self.corrections += u64::from(applied);
        if self.evaluations == 1 || self.evaluations.is_multiple_of(120) {
            tracing::info!(
                evaluated = self.evaluations,
                accumulated = self.corrections,
                size = ?now.size,
                "FSR Ray Regeneration: estimated lighting"
            );
        }
    }

    pub(super) fn record(
        &mut self,
        list: &HostList,
        state: &mut crate::submission::draw::State,
        input: Inputs<'_>,
    ) -> Option<ffx::Resource> {
        let before = self.previous.take();
        let d = &input.dispatch;
        if !eligible(
            watching(),
            provider().is_some(),
            matches!(standing(), Standing::On),
            crate::memory::card_budget::share_pool(),
            input.flags,
        ) || !input.jitter.iter().all(|j| j.abs() <= 1.0)
            || d.render[0] > 3840
            || d.render[1] > 2160
            || !d.planes.iter().all(|v| v.is_finite())
        {
            return None;
        }
        let formats =
            dlss::lighting::view_formats(input.textures.map(|t| unsafe { t.GetDesc() }), d.render)?;
        let camera = dlssfg::camera_now()?;
        let matrices = rr::matrices(&camera, d.planes, d.fov, d.depth_inverted)?;
        let now = Frame {
            matrices,
            position: std::array::from_fn(|i| camera.matrix[3][i]),
            bounds: [camera.near.min(camera.far), camera.near.max(camera.far)],
            jitter: input.jitter,
            index: crate::submission::frame::current(),
            size: d.render,
        };
        let previous = before
            .as_ref()
            .filter(|old| !input.reset && now.follows(old));
        let device = &crate::host::host()?.device;
        let size = d.render;
        if let Err(e) = self.poll(size) {
            self.stop(e);
            return None;
        }
        if self.building.is_some() {
            return None;
        }
        if self.pipeline.as_ref().is_none_or(|p| p.size != size) {
            self.pipeline = None;
            let figures = crate::memory::card_budget::figures()?;
            let need = (64 << 20) + u64::from(size[0]) * u64::from(size[1]) * 288;
            if rr::has_room(Some((figures.budget, figures.used)), need)
                && rr::has_regeneration_sources(d)
                && let Err(e) = self.start(size)
            {
                self.stop(e);
            }
            return None;
        }
        let pipeline = self.pipeline.as_ref()?.clone();
        let guides = rr::regeneration_guides(list, state, d, &matrices)?;
        let inputs = pass::Inputs {
            textures: input.textures,
            formats,
            guides: &guides,
        };
        let tables = match pipeline
            .pass
            .tables(device, &inputs, now.index as usize & 1)
        {
            Ok(tables) => tables,
            Err(e) => {
                self.stop(e.to_string());
                return None;
            }
        };
        for table in &tables {
            list.keep(table);
        }
        list.hold(Box::new(pipeline.clone()));
        crate::diag::card_time::own(list, "layer: FSR Ray Regeneration");
        let rc = pipeline
            .pass
            .record(&list.list, &inputs, &tables, &now, previous, |header| {
                pipeline.model.record(header)
            });
        crate::diag::card_time::own(list, "layer: FSR upscaling");
        if rc != ffx::OK {
            self.stop(format!("dispatch refused ({rc})"));
            return None;
        }
        let output = previous
            .is_some()
            .then(|| ffx::resource(&pipeline.pass.output, ffx::STATE_COMPUTE_READ));
        self.previous = Some(now);
        output
    }
}
