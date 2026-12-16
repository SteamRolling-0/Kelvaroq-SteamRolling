// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use windows::core::Interface;

use super::abi;

struct Context {
    xell: abi::Xell,
    handle: usize,
    version: String,
}

unsafe impl Send for Context {}
unsafe impl Sync for Context {}

static CONTEXT: OnceLock<Result<Context, String>> = OnceLock::new();

pub(crate) fn wanted() -> bool {
    wanted_by(
        crate::presentation::low_latency::xell_armed().is_ok(),
        super::runtime().is_some(),
    )
}

fn wanted_by(armed: bool, generation: bool) -> bool {
    armed && !generation
}

pub(crate) fn open() -> Result<(), String> {
    match CONTEXT.get_or_init(make) {
        Ok(_) => Ok(()),
        Err(why) => Err(why.clone()),
    }
}

pub(super) fn context() -> Option<(&'static abi::Xell, abi::Handle)> {
    let c = CONTEXT.get()?.as_ref().ok()?;
    Some((&c.xell, c.handle as abi::Handle))
}

pub(crate) fn context_made() -> bool {
    context().is_some()
}

pub fn unavailable() -> Option<&'static str> {
    CONTEXT.get()?.as_ref().err().map(String::as_str)
}

fn make() -> Result<Context, String> {
    let made = make_context();
    match &made {
        Ok(c) => {
            tracing::info!(version = %c.version, "Xe Low Latency: on its own, on the Intel card")
        }
        Err(why) => tracing::warn!("Xe Low Latency: not taken: {why}"),
    }
    made
}

fn make_context() -> Result<Context, String> {
    let host = crate::host::host().ok_or("no host D3D12 device")?;
    let folder = crate::presentation::upscale::xess::folder()?;
    let xell = abi::load_xell(&folder).map_err(|e| format!("{}: {e}", abi::LOW_LATENCY))?;
    let mut handle: abi::Handle = std::ptr::null_mut();
    let made = unsafe { (xell.create)(host.device.as_raw(), &mut handle) };
    if !abi::succeeded(made) || handle.is_null() {
        return Err(format!("Xe Low Latency refused the card ({made})"));
    }
    let mut version = abi::Version::default();
    unsafe {
        (xell.version)(&mut version);
        (xell.logging)(handle, abi::LOG_WARNING, super::xell_log);
    }
    Ok(Context {
        xell,
        handle: handle as usize,
        version: abi::version_text(version).unwrap_or_else(|| "?".to_owned()),
    })
}
