// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Graphics::Direct3D12::{
    ID3D12Device, ID3D12GraphicsCommandList, ID3D12Resource,
};

use super::{dlss, ffx, fsr};
use crate::device::object::This;

mod pass;

pub(crate) fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| enabled_by(std::env::var("KELVAROQ_DARK_ENTRY_FIX").ok().as_deref()))
}

fn enabled_by(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

#[derive(Default)]
pub(super) struct Recovery {
    restart: AtomicBool,
    pass: OnceLock<Option<pass::Pass>>,
    recovered: OnceLock<()>,
    unavailable: OnceLock<()>,
}

impl Recovery {
    pub(super) fn dispatch(
        &self,
        enabled: bool,
        provider: &str,
        desc: *const u8,
        attempt: impl FnOnce(*const u8, bool) -> u32,
        native: impl FnOnce() -> bool,
    ) -> u32 {
        if !enabled {
            return attempt(desc, false);
        }
        let restart =
            self.restart.load(Ordering::Acquire) && self.restart.swap(false, Ordering::AcqRel);
        let result = if restart {
            let mut frame = unsafe { desc.cast::<fsr::DispatchUpscale>().read_unaligned() };
            frame.reset = 1;
            attempt((&raw const frame).cast(), true)
        } else {
            attempt(desc, false)
        };
        if result == ffx::OK {
            return result;
        }

        self.restart.store(true, Ordering::Release);
        if native() {
            self.recovered.get_or_init(|| {
                tracing::warn!(
                    provider,
                    result,
                    "upscaler: using current native colour after reconstruction failed"
                );
            });
            ffx::OK
        } else {
            self.unavailable.get_or_init(|| {
                tracing::warn!(
                    provider,
                    result,
                    "upscaler: native resolve unavailable after reconstruction failed"
                );
            });
            result
        }
    }

    pub(super) fn native(&self, desc: *const u8) -> bool {
        let frame = unsafe { desc.cast::<fsr::DispatchUpscale>().read_unaligned() };
        let title_list = frame.command_list as This;
        let color = frame.resources[0];
        let output = frame.resources[fsr::OUTPUT_SLOT];
        let Some(host) = crate::host::made() else {
            return false;
        };
        if unsafe { host.device.GetDeviceRemovedReason() }.is_err() {
            return false;
        }
        let mut recorded = false;
        crate::submission::list::with_state(title_list, |list, state| {
            crate::presentation::framegen::dlssfg::without_reconstruction(title_list);
            if !compatible(color, output) {
                return;
            }
            let _native = list.list.native_section();
            let (Some(source), Some(target)) = (
                dlss::input_resource(list, color.resource as This),
                dlss::output_resource(list, output.resource as This),
            ) else {
                return;
            };
            let Some(held) = self.resolve(&host.device, &list.list, source, target, &frame) else {
                return;
            };
            list.hold(Box::new(held));
            state.after_foreign(list);
            crate::memory::copy_back::origin::dispatched(
                list.id(),
                color.resource as This,
                output.resource as This,
            );
            recorded = true;
        });
        recorded
    }

    fn resolve(
        &self,
        device: &ID3D12Device,
        list: &ID3D12GraphicsCommandList,
        source: &ID3D12Resource,
        target: &ID3D12Resource,
        frame: &fsr::DispatchUpscale,
    ) -> Option<pass::Held> {
        let pass = self
            .pass
            .get_or_init(|| pass::Pass::new(device).ok())
            .as_ref()?;
        pass.record(device, list, source, target, frame.render, frame.upscale)
    }
}

fn compatible(color: ffx::Resource, output: ffx::Resource) -> bool {
    !color.resource.is_null()
        && !output.resource.is_null()
        && color.resource != output.resource
        && matches!(
            color.state,
            ffx::STATE_COMPUTE_READ | ffx::STATE_PIXEL_COMPUTE_READ
        )
        && output.state == ffx::STATE_UNORDERED_ACCESS
}
