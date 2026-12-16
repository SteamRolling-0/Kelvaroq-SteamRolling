// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;

use kelvaroq_gpu::device::title_device;
use kelvaroq_gpu::device::object::{HRESULT, Iid, Object};

use crate::{HleExport, HleModule};

extern "system" fn create_device(
    adapter: *const c_void,
    parameters: *const u32,
    iid: *const Iid,
    out: *mut *const Object,
) -> HRESULT {
    kelvaroq_gpu::textures::resource::use_allocator(crate::modules::system::xmem::XMemAlloc, crate::modules::system::xmem::XMemFree);
    title_device::create(adapter, parameters, iid, out)
}

pub fn report_failures() {
    use kelvaroq_loader::report;
    kelvaroq_gpu::on_failure(stop_on_gpu_failure);
    kelvaroq_gpu::on_hang(hung);
    kelvaroq_gpu::on_out_of_memory(report::out_of_memory);
    report::add_section("graphics card", kelvaroq_gpu::crash_details);
    report::add_section("stall watch", kelvaroq_gpu::last_stall_report);
    report::add_section("xefg mfg", kelvaroq_gpu::presentation::framegen::xefg_mfg::report_line);
}

pub fn frame_file() {
    if kelvaroq_gpu::diag::frame_file::start() {
        kelvaroq_loader::report::add_section("frame file", kelvaroq_gpu::diag::frame_file::crash_report);
    }
    kelvaroq_gpu::diag::session::start();
}

fn stop_on_gpu_failure(failure: &kelvaroq_gpu::HostFailure) -> ! {
    use kelvaroq_gpu::FailureKind;
    use kelvaroq_loader::report::{Cause, stop};
    kelvaroq_loader::log_crash(&format!("Kelvaroq: host GPU failure: {}", failure.text));
    let mut detail = format!("host GPU failure: {}", failure.text);
    if !failure.context.is_empty() {
        detail.push_str(&format!("\ndevice removal: {}", failure.context));
    }
    match failure.kind {
        FailureKind::Removed => stop(Cause::DeviceRemoved, failure.code, removal_summary(failure.code), &detail),
        FailureKind::OutOfMemory => stop(Cause::OutOfMemory, failure.code, "The graphics card ran out of memory.", &detail),
        FailureKind::Other => stop(Cause::Other, failure.code, "A graphics call failed and the engine could not go on.", &detail),
    }
}

fn removal_summary(reason: u32) -> &'static str {
    match reason {
        0x887A_0006 => "The graphics card stopped responding (device hung) and Windows reset it.",
        0x887A_0007 => "The graphics card was reset (device reset).",
        0x887A_0020 => "The graphics driver hit an internal error and removed the device.",
        0x8007_000E => "The graphics card ran out of memory and the device was removed.",
        _ => "The graphics device was removed (the driver was updated or failed, or the card stopped working).",
    }
}

fn hung(seconds: u64, _stall: &str) -> ! {
    use kelvaroq_loader::report::{Cause, stop};
    let summary = format!("The game stopped responding: nothing moved for {seconds} seconds.");
    stop(Cause::Hang, 0, &summary, "")
}

pub mod crash_test {
    pub use kelvaroq_gpu::{out_of_memory_for_test, remove_device_for_test, stall_submissions_for_test};
}

pub use kelvaroq_gpu::pipeline::{
    manifest, offline, recorded_pipeline_count, save_pipeline_cache, stacks_at_stall, use_pipeline_cache, use_shared_store,
    phase_wait_ready, wait_until_all_made,
};
pub use kelvaroq_gpu::pipeline::prepare;
pub use kelvaroq_gpu::pipeline::shader_cache::use_shader_cache;
pub use kelvaroq_gpu::pipeline::shader_replace;

pub fn feed_watchdog_at(at: usize) {
    kelvaroq_gpu::pipeline::feed_watchdog_at(at);
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "d3d12x",
        dlls: &["d3d12_xs.dll"],
        exports: vec![
            HleExport {
                name: "D3D12ConfigureVirtualMemoryX",
                address: title_device::configure_virtual_memory as *const () as usize,
            },
            HleExport {
                name: "D3D12XboxCreateDevice",
                address: create_device as *const () as usize,
            },
            HleExport {
                name: "D3D12SerializeRootSignature",
                address: kelvaroq_gpu::device::root::serialize as *const () as usize,
            },
            HleExport {
                name: "D3D12SerializeVersionedRootSignature",
                address: kelvaroq_gpu::device::root::serialize_versioned as *const () as usize,
            },
            HleExport {
                name: "D3D12CreateRootSignatureDeserializer",
                address: kelvaroq_gpu::device::root::create_deserializer as *const () as usize,
            },
            HleExport {
                name: "IID_ID3D12Device",
                address: (&raw const title_device::IID) as usize,
            },
        ],
    }
}
