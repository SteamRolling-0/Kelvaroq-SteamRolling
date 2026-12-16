// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) mod adapter;
pub(crate) mod arc;
pub(crate) mod batch_lifetime;
mod behind_flights;
mod budget;
mod buffers;
mod capabilities;
mod card_copies;
mod clock;
pub(crate) mod compute_queue;
mod copy_plan;
mod copy_queue;
pub(crate) mod create_times;
mod deferred;
mod depth_twins;
mod dred;
mod dred_fallback;
mod fence_state;
pub(crate) mod indirect;
mod issue;
pub(crate) use issue::ahead;
#[cfg(test)]
pub(crate) use fence_state::tests::install_warp_for_test;
mod flights;
mod frame_time;
pub(crate) mod gpu_upload;
mod kill_exits;
mod landing;
mod lists;
mod list_census;
pub(crate) mod mesh_lifetime;
pub(crate) mod mesh_park;
pub(crate) mod mesh_trail;
mod meter;
mod objects;
mod present;
mod present_queue;
pub(crate) mod queue_lock;
mod queue_order;
pub(crate) mod queue_trail;
pub(crate) mod read_back_ring;
mod removal;
pub(crate) mod background_threads;
mod removal_watch;
mod scatter;
mod scratch;
mod sends;
pub(crate) use sends::texture_send_lean;
mod shaders;
mod states;
pub(crate) mod structure_access;
mod submit;
mod submit_check;
mod target_views;
mod title_memory;
mod user_rows;
pub(crate) mod vendor_profile;
mod video_memory;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR, w};

use crate::diag::refresh_asks::{Ask, Who};
use crate::memory::host_pools::Pool;

pub use present::menu_pointer;
pub(crate) use behind_flights::{CARD_CONSTANTS, CONSTANTS_IN_PLACE};
pub(crate) use capabilities::log as log_capabilities;
pub(crate) use clock::{long_ago, moment, note_used, now_ms, now_us, tick};
pub(crate) use copy_queue::{CopyClass, CopyLent, CopyUp, copy_pieces, execute_timed, presenting};
pub(crate) use deferred::StepFrom;
pub(crate) use flights::{
    flights_write, flights_write_only, late, late_met, late_signal, settle_for_fence,
};
pub(crate) use lists::touched::minute_line as list_resets_line;
pub(crate) use lists::{ALIVE, FastMap, FastSet, HostList, REUSE_CAP_BYTES, Repeat, Reuse, range_names};
pub(crate) use objects::{name, names_on, note_buffer, note_texture, references, retire, retired_waiting};
#[cfg(test)]
pub(crate) use objects::may_go;
#[cfg(test)]
pub(crate) use objects::test_submissions;
pub(crate) use present::{
    SwapChain, exclusive_window_event, match_display_format as display_format, presented,
    shown_dpi, shown_how, shown_window,
};
pub(crate) use present_queue::{PresentQueue, swap_chain_queue, wrote_buffer};
pub(crate) use removal::{
    diagnostics_after_trouble, dred_by_card, log_removal_context, lost_before, submitting_now,
    thread_id, trail,
};
pub(crate) use shaders::{
    compile, root_param_constants, root_param_descriptor, root_signature_from_params,
};
pub(crate) use states::{legal_for, texture_state, transition, use_class};
pub(crate) use submit::{finished, send_early_said, started, submissions};
pub(crate) use submit_check::early_slot;
pub(crate) use title_memory::{copy_mapped, read_into, read_title, write_mapped};
#[cfg(test)]
pub(crate) use title_memory::tests::{PAGE as TEST_PAGE, Pages as TestPages};
pub(crate) use video_memory::{available_physical_ram, private_resident, ram_idle_ms};
pub(crate) use buffers::upload_heap;
pub(crate) use buffers::{FILL_ON_CPU, FILL_WAITED, fill_line, fill_way};
#[cfg(feature = "diagnostics")]
pub(crate) use buffers::MADE;
#[cfg(feature = "diagnostics")]
pub(crate) use lists::{LISTS, STAMPS};
#[cfg(feature = "diagnostics")]
pub(crate) use objects::{heap_kind, let_go_at_null, shown_after_let_go, watch_shown};
#[cfg(feature = "diagnostics")]
pub(crate) use submit::timing_run;

use flights::WHY_SYNC;
use present::Presenter;
use removal::{dred_on, page_faults_on};

pub(crate) struct Host {
    pub(crate) device: ID3D12Device,
    queues: [ID3D12CommandQueue; 2],
    compute_queue: Option<compute_queue::ComputeQueue>,
    fences: [ID3D12Fence; 2],
    submitted: Mutex<[u64; 2]>,
    signalled: [std::sync::atomic::AtomicU64; 2],
    waited: Mutex<[u64; 2]>,
    ordered: [std::sync::atomic::AtomicU64; 2],
    sends_made: std::sync::atomic::AtomicBool,
    sends_at: std::sync::atomic::AtomicU64,
    copy_queue: ID3D12CommandQueue,
    batch_copies: copy_queue::batch::Policy,
    copy_fence: ID3D12Fence,
    copy_sent: std::sync::atomic::AtomicU64,
    copy_waited: Mutex<[u64; 2]>,
    tiles_fence: ID3D12Fence,
    tiles_sent: std::sync::atomic::AtomicU64,
    tiles_waited: std::sync::atomic::AtomicU64,
    event: HANDLE,
    rtv_size: u32,
    messages: Option<ID3D12InfoQueue>,
    presenter: Mutex<Option<Presenter>>,
    adapter: Option<IDXGIAdapter3>,
    pub(crate) static_samplers: Option<ID3D12RootSignature>,
}

unsafe impl Send for Host {}
unsafe impl Sync for Host {}

static ON_FAILURE: OnceLock<fn(&HostFailure) -> !> = OnceLock::new();

pub fn on_failure(report: fn(&HostFailure) -> !) {
    let _ = ON_FAILURE.set(report);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FailureKind {
    Removed,
    OutOfMemory,
    Other,
}

pub struct HostFailure<'a> {
    pub kind: FailureKind,
    pub code: u32,
    pub text: &'a str,
    pub context: &'a str,
}

const OUT_OF_MEMORY: u32 = 0x8007_000E;

fn named_hresult(text: &str) -> Option<u32> {
    text.match_indices("(0x").filter_map(|(at, _)| {
        let hex = text.get(at + 3..at + 11)?;
        (text.as_bytes().get(at + 11) == Some(&b')')).then(|| u32::from_str_radix(hex, 16).ok()).flatten()
    }).last()
}

static CARD: OnceLock<String> = OnceLock::new();

pub fn crash_details() -> String {
    let mut details = CARD
        .get()
        .cloned()
        .unwrap_or_else(|| "no host device made yet".to_owned());
    crate::presentation::framegen::dlssfg::append_present_history(&mut details);
    details
}

pub fn remove_device_for_test() -> bool {
    let Some(host) = HOST.get().and_then(Option::as_ref) else { return false };
    match host.device.cast::<ID3D12Device5>() {
        Ok(device) => {
            unsafe { device.RemoveDevice() };
            true
        }
        Err(_) => false,
    }
}

pub fn stall_submissions_for_test() -> ! {
    if let Some(host) = HOST.get().and_then(Option::as_ref) {
        std::mem::forget(host.submitted.lock().unwrap_or_else(|e| e.into_inner()));
    }
    loop {
        std::thread::park();
    }
}

static ON_REPORT: Mutex<Vec<fn()>> = Mutex::new(Vec::new());

pub fn on_report(report: fn()) {
    ON_REPORT.lock().unwrap_or_else(|e| e.into_inner()).push(report);
}

static ON_EVERY_REPORT: OnceLock<fn()> = OnceLock::new();

pub fn on_every_report(report: fn()) {
    let _ = ON_EVERY_REPORT.set(report);
}

static ON_FRAME_THREAD: OnceLock<fn()> = OnceLock::new();

pub fn on_frame_thread(start: fn()) {
    let _ = ON_FRAME_THREAD.set(start);
}

pub(crate) fn frame_thread() {
    meter::note_frame_thread();
    if let Some(start) = ON_FRAME_THREAD.get() {
        start();
    }
    raise_frame_thread();
}

fn raise_frame_thread() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
    static ON: OnceLock<bool> = OnceLock::new();
    let on = *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_FRAME_THREADS_RAISED").is_some_and(|v| v == "1");
        if on {
            tracing::info!("thread priorities: the layer's frame threads run above normal (KELVAROQ_FRAME_THREADS_RAISED)");
        }
        on
    });
    if on {
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
    }
}

fn close_give_up_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_CLOSE_OOM_GIVE_UP").map_or(true, |v| v.trim() != "0"))
}

static CLOSES_GIVEN_UP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn closes_given_up() -> u64 {
    CLOSES_GIVEN_UP.load(std::sync::atomic::Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseOutcome {
    GiveUp,
    End,
}

pub(crate) fn close_outcome(code: windows::core::HRESULT, removed: bool, on: bool) -> CloseOutcome {
    if on && !removed && code == windows::Win32::Foundation::E_OUTOFMEMORY {
        CloseOutcome::GiveUp
    } else {
        CloseOutcome::End
    }
}

pub(crate) fn close_refused(e: &windows::core::Error, what: &str) -> bool {
    let removed = host().is_some_and(|h| unsafe { h.device.GetDeviceRemovedReason() }.is_err());
    if close_outcome(e.code(), removed, close_give_up_on()) != CloseOutcome::GiveUp {
        return false;
    }
    #[cfg(not(test))]
    crate::memory::commit::wake();
    let n = CLOSES_GIVEN_UP.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    if n.is_power_of_two() {
        tracing::warn!(
            given_up = n,
            "{what} did not close for want of memory ({e}): given up, an empty list sent in its place, the layer \
             giving memory back; the run goes on (KELVAROQ_CLOSE_OOM_GIVE_UP=0: the end of the run)"
        );
    }
    true
}

pub(crate) fn fail(what: std::fmt::Arguments) -> ! {
    let mut text = what.to_string();
    let mut removed = None;
    let mut context = String::new();
    if let Some(host) = host() {
        if let Err(e) = unsafe { host.device.GetDeviceRemovedReason() } {
            fence_state::reporting(&host.device);
            let (code, message) =
                fence_state::first_reason().unwrap_or_else(|| (e.code().0 as u32, e.message()));
            removed = Some(code);
            let pass = crate::diag::gpu_markers::lost_pass();
            let reason = removal::reason_with_pass(message.trim(), pass.as_deref());
            text = removal::removed_text(code, &reason, &text);
            if !text.contains("GPU markers:")
                && let Some(markers) = crate::diag::gpu_markers::report()
            {
                text.push_str("; ");
                text.push_str(&markers);
            }
            log_removal_context();
            context = removal::removal_context();
        }
        match host.log_messages() {
            Some(first) => text.push_str(&format!("; debug layer: {first}")),
            None if host.messages.is_none() => text.push_str(
                "; no debug layer messages (KELVAROQ_D3D12_DEBUG=1, where the D3D12 has the layer)",
            ),
            None => {}
        }
    }
    let mut after = removal::after_removal();
    if removed.is_some()
        && after.is_empty()
        && dred_on()
        && let Some(host) = made()
        && let Some(progress) = dred_fallback::read(&host.device)
    {
        context.push('\n');
        context.push_str(&progress);
        after.push(progress);
    }
    if removed.is_some() || !after.is_empty() {
        text = removal::bounded_line(&text, after.len());
    }
    tracing::error!("{text}");
    for line in &after {
        tracing::error!(target: "kelvaroq_gpu::host", "{line}");
    }
    if removed.is_some() {
        #[cfg(feature = "aftermath")]
        crate::diag::aftermath::wait_for_crash_dump();
    }
    let named = named_hresult(&text);
    let kind = match removed {
        Some(_) => FailureKind::Removed,
        None if named == Some(OUT_OF_MEMORY) || text.starts_with("no memory") => FailureKind::OutOfMemory,
        None => FailureKind::Other,
    };
    let failure = HostFailure {
        kind,
        code: removed.or(named).unwrap_or(if kind == FailureKind::OutOfMemory { OUT_OF_MEMORY } else { 0 }),
        text: &text,
        context: &context,
    };
    match ON_FAILURE.get() {
        Some(report) => report(&failure),
        None => std::process::abort(),
    }
}

static HOST: OnceLock<Option<Host>> = OnceLock::new();

#[cfg(feature = "menu-captures")]
pub(crate) fn install_menu_warp() {
    assert_eq!(std::env::var("KELVAROQ_D3D12_WARP").as_deref(), Ok("1"));
    assert!(HOST.get().is_none());
    let adapter = unsafe {
        let factory: IDXGIFactory4 =
            CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).expect("DXGI");
        factory.EnumWarpAdapter::<IDXGIAdapter1>().expect("WARP")
    };
    let warp = create(|| Some(adapter)).expect("WARP device");
    assert!(HOST.set(Some(warp)).is_ok());
}

static HOST_ERROR: OnceLock<(i32, String)> = OnceLock::new();

pub(crate) fn host() -> Option<&'static Host> {
    let host = HOST
        .get_or_init(|| match create(adapter::choose) {
            Ok(host) => {
                crate::overlay::panel::system::log_settings();
                Some(host)
            }
            Err(e) => {
                tracing::error!(error = %e, "host device: no D3D12 device; command lists will not run");
                let _ = HOST_ERROR.set((e.code().0, e.message()));
                None
            }
        })
        .as_ref();
    if host.is_some() {
        removal_watch::start();
        background_threads::start();
    }
    host
}

pub(crate) fn without_device() -> bool {
    HOST.set(None).is_ok()
}

pub(crate) fn made() -> Option<&'static Host> {
    HOST.get().and_then(Option::as_ref)
}

pub(crate) fn host_error() -> Option<&'static (i32, String)> {
    HOST_ERROR.get()
}

pub(crate) fn vendor() -> u32 {
    let Some(adapter) = host().and_then(|h| h.adapter.as_ref()) else { return 0 };
    unsafe { adapter.GetDesc1() }.map_or(0, |desc| desc.VendorId)
}

pub(crate) fn made_vendor() -> Option<u32> {
    let Some(adapter) = made()?.adapter.as_ref() else {
        return Some(0);
    };
    Some(unsafe { adapter.GetDesc1() }.map_or(0, |desc| desc.VendorId))
}

pub(crate) fn dedicated_memory() -> u64 {
    let Some(adapter) = made().and_then(|h| h.adapter.as_ref()) else { return 0 };
    unsafe { adapter.GetDesc1() }.map_or(0, |desc| desc.DedicatedVideoMemory as u64)
}

pub(crate) fn device_id() -> u32 {
    let Some(adapter) = host().and_then(|h| h.adapter.as_ref()) else { return 0 };
    unsafe { adapter.GetDesc1() }.map_or(0, |desc| desc.DeviceId)
}

pub(crate) fn profile_card() -> (u32, u32) {
    vendor_profile::posed(vendor(), device_id())
}

pub(crate) fn made_profile_vendor() -> Option<u32> {
    made_vendor().map(|vendor| vendor_profile::posed(vendor, 0).0)
}

pub(crate) fn driver_version() -> Option<u64> {
    let adapter = host()?.adapter.as_ref()?;
    unsafe { adapter.CheckInterfaceSupport(&IDXGIDevice::IID) }.ok().map(|v| v as u64)
}

pub(crate) fn adapter_identity() -> Option<String> {
    let host = host()?;
    unsafe {
        if let Some(adapter) = &host.adapter
            && let (Ok(desc), Ok(driver)) = (adapter.GetDesc1(), adapter.CheckInterfaceSupport(&IDXGIDevice::IID)) {
            return Some(format!("{:x}-{:x}-{:x}-{:x}-{driver:x}", desc.VendorId, desc.DeviceId, desc.SubSysId, desc.Revision));
        }
        let luid = host.device.GetAdapterLuid();
        Some(format!("{:x}-{:x}", luid.HighPart, luid.LowPart))
    }
}

pub fn exit_with_gpu_idle(exit: fn() -> !) -> ! {
    if let Some(Some(host)) = HOST.get() {
        crate::presentation::window::shutdown_trace(&format!(
            "GPU drain begins (borderless: {}, Reflex: {:?})",
            crate::presentation::display::fullscreen(),
            crate::presentation::reflex::in_effect()
        ));
        let mut presenter = host.presenter.lock().unwrap_or_else(|e| e.into_inner());
        let mut submitted = host.submitted.lock().unwrap_or_else(|e| e.into_inner());
        issue::drain(issue::Why::Exit);
        host.settle(&mut submitted, WHY_SYNC);
        let drained = (0..host.queues.len()).all(|q| {
            host.signal(&mut submitted, q).and_then(|value| unsafe {
                host.fences[q].SetEventOnCompletion(value, HANDLE::default())
            }).is_ok()
        }) && unsafe {
            host.copy_fence.SetEventOnCompletion(host.copy_sent.load(Ordering::Acquire), HANDLE::default()).is_ok()
        } && copy_queue::scatter_drain()
            && present_queue::drained();
        crate::presentation::window::shutdown_trace(&format!("GPU queues drained: {drained}"));
        if drained {
            crate::presentation::window::shutdown_trace("stopping Streamline frame generation");
            crate::presentation::framegen::streamline::swap_chain_changing();
            crate::presentation::window::shutdown_trace("stopping XeSS frame generation");
            crate::presentation::framegen::xefg::swap_chain_changing();
            crate::presentation::window::shutdown_trace("releasing the presenter and swap chain");
            drop(presenter.take());
            crate::presentation::antilag::shutdown();
            crate::presentation::window::shutdown_trace("presenter and swap chain released");
        }
        tracing::info!(drained, "shutdown: GPU queues settled");
        crate::diag::frame_file::flush();
        if drained {
            crate::diag::unclean_end::clean_exit();
        }
        exit()
    }
    crate::diag::frame_file::flush();
    crate::diag::unclean_end::clean_exit();
    exit()
}

fn create(choose: impl FnOnce() -> Option<IDXGIAdapter1>) -> windows::core::Result<Host> {
    crate::submission::draw::heap_watch_index();
    let join_uploads = crate::memory::heaps::join_uploads();
    tracing::info!(join_uploads, "upload heap growth");
    crate::diag::pix::load_pix_capturers();
    #[cfg(feature = "aftermath")]
    crate::diag::aftermath::enable();
    unsafe {
        let debug = std::env::var_os("KELVAROQ_D3D12_DEBUG").is_some();
        if debug {
            let mut layer: Option<ID3D12Debug> = None;
            match D3D12GetDebugInterface(&mut layer) {
                Ok(()) => layer.iter().for_each(|l| l.EnableDebugLayer()),
                Err(e) => tracing::warn!(error = %e, "D3D12 debug layer: not available (KELVAROQ_D3D12_DEBUG)"),
            }
            if let Some(gbv) = std::env::var_os("KELVAROQ_D3D12_GBV")
                && let Some(l) = &layer
            {
                if let Ok(d1) = l.cast::<ID3D12Debug1>() {
                    d1.SetEnableGPUBasedValidation(true);
                }
                if gbv != "states"
                    && let Ok(d2) = l.cast::<ID3D12Debug2>()
                {
                    d2.SetGPUBasedValidationFlags(
                        D3D12_GPU_BASED_VALIDATION_FLAGS_DISABLE_STATE_TRACKING,
                    );
                }
                tracing::debug!("D3D12 debug layer: GPU-based validation on (KELVAROQ_D3D12_GBV)");
            }
        }
        crate::diag::unclean_end::before();
        let mut device: Option<ID3D12Device> = None;
        let chosen = choose();
        vendor_profile::settle(
            chosen
                .as_ref()
                .and_then(|a| a.GetDesc1().ok())
                .map_or_else(adapter::device_vendor, |d| d.VendorId),
        );
        if dred_on() || page_faults_on() {
            dred::enable(dred_on(), page_faults_on());
        }
        crate::presentation::framegen::streamline::start();
        crate::diag::start_memory::watch(
            crate::diag::start_memory::Made::Own,
            || "the D3D12 device".to_owned(),
            || match &chosen {
                Some(a) => D3D12CreateDevice(a, D3D_FEATURE_LEVEL_12_0, &mut device),
                None => D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device),
            },
        )?;
        let device = device.ok_or_else(windows::core::Error::empty)?;
        dred::say(&device, dred_on(), page_faults_on());
        dred::remove_after(&device);
        let static_samplers = crate::pipeline::sampler_order::make_first(&device);
        #[cfg(feature = "aftermath")]
        crate::diag::aftermath::enable_device_features(&device);
        enhanced_barriers(&device)?;
        let mut o1 = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
        if device
            .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS1, (&raw mut o1).cast(), size_of_val(&o1) as u32)
            .is_ok()
        {
            tracing::info!(min = o1.WaveLaneCountMin, max = o1.WaveLaneCountMax, "host device: wave lanes");
            crate::pipeline::translator::set_host_max_wave(o1.WaveLaneCountMax);
        }
        let messages = debug
            .then(|| device.cast::<ID3D12InfoQueue>().ok())
            .flatten();
        let queue: ID3D12CommandQueue = match crate::presentation::framegen::streamline::device_made(&device) {
            Some(queue) => queue,
            None => device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                ..Default::default()
            })?,
        };
        let mut compute: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: crate::submission::queue::host_queues::COMPUTE_TYPE,
            ..Default::default()
        })?;
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let compute_fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let copy_queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_COPY,
            ..Default::default()
        })?;
        let copy_fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let tiles_fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?;
        let event = CreateEventW(None, false, false, None)?;
        let rtv_size = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV);
        let adapter = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
            .and_then(|factory| factory.EnumAdapterByLuid::<IDXGIAdapter3>(device.GetAdapterLuid()))
            .ok();
        let ui_image_diag = crate::diag::ui_image::enabled();
        tracing::info!(ui_image_diag, "host device: D3D12 device made");
        let description = adapter.as_ref().and_then(|a| a.GetDesc1().ok());
        adapter::confirm(description.as_ref());
        crate::memory::sparse::configure_compat(&device, description.map_or(0, |d| d.VendorId));
        let description = description.map(vendor_profile::posed_description);
        let vendor = description.map_or(kelvaroq_shader::emit::Vendor::Other, |d| {
            kelvaroq_shader::emit::Vendor::from_pci(d.VendorId)
        });
        crate::pipeline::translator::set_host_vendor(vendor);
        if let Some(desc) = description {
            crate::pipeline::amd::configure(desc.VendorId, desc.DeviceId);
            crate::pipeline::intel::configure(desc.VendorId);
        }
        let translator = crate::pipeline::translator::chosen();
        tracing::info!(
            ?vendor,
            kill_exits = translator.kill_exits(),
            kills_go_on = translator.kills_go_on(),
            "host device: translation profile (kill_exits: killed pixels leave at the kill; kills_go_on: every pixel goes on past the kill, the killed ones discarded at the export; KELVAROQ_KILL_EXITS)"
        );
        tracing::info!(
            "host device: {} (KELVAROQ_KILL_EXITS: auto by adapter; 0 off, 1 on, go-on)",
            kill_exits::line(
                std::env::var("KELVAROQ_KILL_EXITS").ok().as_deref(),
                translator.kill_exits(),
                translator.kills_go_on(),
                translator.host_vendor()
            )
        );
        let parks = mesh_park::settle(std::env::var("KELVAROQ_MESH_PARK").ok().as_deref(), translator.host_vendor());
        tracing::info!("host device: {parks} (KELVAROQ_MESH_PARK: auto on Intel cards, off on others; 0 off, 1 on)");
        tracing::info!(
            "host device: {} (KELVAROQ_USER_DATA_DYNAMIC_ROW: auto on NVIDIA cards, off on others; 0 off, 1 on)",
            user_rows::line(
                std::env::var("KELVAROQ_USER_DATA_DYNAMIC_ROW").ok().as_deref(),
                translator.user_data_dynamic_row(),
                translator.host_vendor()
            )
        );
        if let Some(desc) = adapter.as_ref().and_then(|a| a.GetDesc1().ok()) {
            let (maker, chip) = vendor_profile::posed(desc.VendorId, desc.DeviceId);
            arc::configure(maker, chip, lost_before());
            submit_check::start(maker, chip);
            batch_lifetime::start(maker, chip);
            let len = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..len]);
            let driver = adapter.as_ref().and_then(|a| a.CheckInterfaceSupport(&IDXGIDevice::IID).ok()).map_or_else(
                || "unknown".to_owned(),
                |v| crate::overlay::panel::system::driver_version(v as u64, desc.VendorId),
            );
            tracing::info!("host device: card {name}, driver {driver}");
            let _ = CARD.set(format!("{name}, driver {driver}"));
        }
        let compute_queue = if compute_queue::enabled() {
            match compute_queue::ComputeQueue::new(&device) {
                Ok(mut queue) => {
                    if compute_queue::asynchronous() {
                        queue.own_timeline(&mut compute);
                        tracing::info!("guest compute timeline on COMPUTE, DIRECT fallback");
                    }
                    Some(queue)
                }
                Err(e) => {
                    tracing::warn!(error = %e, "native compute queue unavailable");
                    None
                }
            }
        } else {
            None
        };
        Ok(Host {
            compute_queue,
            batch_copies: copy_queue::batch::Policy::query(&device),
            device,
            queues: [queue, compute],
            fences: [fence, compute_fence],
            submitted: Mutex::new([0; 2]),
            signalled: [const { std::sync::atomic::AtomicU64::new(0) }; 2],
            waited: Mutex::new([0; 2]),
            ordered: [const { std::sync::atomic::AtomicU64::new(0) }; 2],
            sends_made: std::sync::atomic::AtomicBool::new(false),
            sends_at: std::sync::atomic::AtomicU64::new(0),
            copy_queue,
            copy_fence,
            copy_sent: std::sync::atomic::AtomicU64::new(0),
            copy_waited: Mutex::new([0; 2]),
            tiles_fence,
            tiles_sent: std::sync::atomic::AtomicU64::new(0),
            tiles_waited: std::sync::atomic::AtomicU64::new(0),
            event,
            rtv_size,
            messages,
            presenter: Mutex::new(None),
            adapter,
            static_samplers,
        })
    }
}

fn enhanced_barriers(device: &ID3D12Device) -> windows::core::Result<()> {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS12::default();
    let ok = unsafe {
        device
            .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS12, (&raw mut options).cast(), size_of_val(&options) as u32)
            .is_ok()
    };
    if !ok || !options.EnhancedBarriersSupported.as_bool() {
        return Err(windows::core::Error::new(
            DXGI_ERROR_UNSUPPORTED,
            "the host device has no D3D12 enhanced barriers (D3D12_OPTIONS12.EnhancedBarriersSupported), which \
             the layer requires",
        ));
    }
    device.cast::<ID3D12Device10>().map_err(|e| {
        windows::core::Error::new(
            e.code(),
            "the host device is no ID3D12Device10 (D3D12 enhanced barriers: a texture made in a layout), which the \
             layer requires",
        )
    })?;
    crate::submission::allocators::closed_list(crate::submission::allocators::DIRECT, device)?
        .cast::<ID3D12GraphicsCommandList7>()
        .map(drop)
        .map_err(|e| {
            windows::core::Error::new(
                e.code(),
                "the host device's command lists are no ID3D12GraphicsCommandList7 (D3D12 enhanced barriers), \
                 which the layer requires",
            )
        })
}

impl Host {
    pub(crate) fn mesh_shaders(&self) -> bool {
        static MESH: OnceLock<bool> = OnceLock::new();
        *MESH.get_or_init(|| {
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
            let mut model = D3D12_FEATURE_DATA_SHADER_MODEL {
                HighestShaderModel: D3D_SHADER_MODEL_6_6,
            };
            let ok = unsafe {
                self.device
                    .CheckFeatureSupport(
                        D3D12_FEATURE_D3D12_OPTIONS7,
                        (&raw mut options).cast(),
                        size_of_val(&options) as u32,
                    )
                    .is_ok()
                    && self
                        .device
                        .CheckFeatureSupport(
                            D3D12_FEATURE_SHADER_MODEL,
                            (&raw mut model).cast(),
                            size_of_val(&model) as u32,
                        )
                        .is_ok()
            };
            let mesh = ok
                && options.MeshShaderTier != D3D12_MESH_SHADER_TIER_NOT_SUPPORTED
                && model.HighestShaderModel.0 >= D3D_SHADER_MODEL_6_6.0;
            tracing::info!(supported = mesh, "host device: mesh shaders");
            mesh
        })
    }

    pub(crate) fn format_casting(&self) -> (Option<&'static ID3D12Device10>, bool, bool) {
        static CASTING: OnceLock<(Option<ID3D12Device10>, bool, bool)> = OnceLock::new();
        let (device, relaxed, device10) = CASTING.get_or_init(|| {
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS12::default();
            let ok = unsafe {
                self.device
                    .CheckFeatureSupport(
                        D3D12_FEATURE_D3D12_OPTIONS12,
                        (&raw mut options).cast(),
                        size_of_val(&options) as u32,
                    )
                    .is_ok()
            };
            let relaxed = ok && options.RelaxedFormatCastingSupported.as_bool();
            let device = self.device.cast::<ID3D12Device10>().ok();
            let device10 = device.is_some();
            (device.filter(|_| relaxed), relaxed, device10)
        });
        (device.as_ref(), *relaxed, *device10)
    }

    pub(crate) fn device10(&self) -> Option<&'static ID3D12Device10> {
        static DEVICE: OnceLock<Option<ID3D12Device10>> = OnceLock::new();
        DEVICE.get_or_init(|| self.device.cast().ok()).as_ref()
    }

    pub(crate) fn depth_bounds(&self) -> bool {
        static BOUNDS: OnceLock<bool> = OnceLock::new();
        *BOUNDS.get_or_init(|| {
            let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS2::default();
            let ok = unsafe {
                self.device
                    .CheckFeatureSupport(
                        D3D12_FEATURE_D3D12_OPTIONS2,
                        (&raw mut options).cast(),
                        size_of_val(&options) as u32,
                    )
                    .is_ok()
            };
            let supported = ok && options.DepthBoundsTestSupported.as_bool();
            tracing::info!(supported, "host device: depth bounds test");
            supported
        })
    }

    pub(crate) fn log_messages(&self) -> Option<String> {
        let Some(queue) = &self.messages else {
            return None;
        };
        let mut first_error = None;
        unsafe {
            for i in 0..queue.GetNumStoredMessages() {
                let mut size = 0;
                if queue.GetMessage(i, None, &mut size).is_err() || size == 0 {
                    continue;
                }
                let mut buffer = vec![0u64; size.div_ceil(8)];
                let message = buffer.as_mut_ptr().cast::<D3D12_MESSAGE>();
                if queue.GetMessage(i, Some(message), &mut size).is_ok() {
                    let m = &*message;
                    let text = std::slice::from_raw_parts(m.pDescription, m.DescriptionByteLength);
                    let text = String::from_utf8_lossy(text);
                    let text = text.trim_end_matches('\0');
                    tracing::warn!(id = m.ID.0, severity = m.Severity.0, "D3D12 debug layer: {text}");
                    if m.Severity.0 <= D3D12_MESSAGE_SEVERITY_ERROR.0 && first_error.is_none() {
                        first_error = Some(text.to_owned());
                    }
                }
            }
            queue.ClearStoredMessages();
        }
        first_error
    }
}
