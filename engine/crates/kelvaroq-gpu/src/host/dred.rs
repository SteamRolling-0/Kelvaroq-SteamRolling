// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

static SET: OnceLock<Result<&'static str, String>> = OnceLock::new();

pub(super) fn settings() -> Result<(ID3D12DeviceRemovedExtendedDataSettings, &'static str), String> {
    let mut by_class: Option<ID3D12DeviceRemovedExtendedDataSettings> = None;
    let first = unsafe { D3D12GetInterface(&CLSID_D3D12DeviceRemovedExtendedData, &mut by_class) };
    if first.is_ok()
        && let Some(s) = by_class
    {
        return Ok((s, "D3D12GetInterface"));
    }
    let mut by_debug: Option<ID3D12DeviceRemovedExtendedDataSettings> = None;
    let second = unsafe { D3D12GetDebugInterface(&mut by_debug) };
    if second.is_ok()
        && let Some(s) = by_debug
    {
        return Ok((s, "D3D12GetDebugInterface"));
    }
    let code = |r: &windows::core::Result<()>| r.as_ref().err().map_or("no interface".to_owned(), |e| format!("{:#010X} {}", e.code().0, e.message()));
    Err(format!("D3D12GetInterface: {}; D3D12GetDebugInterface: {}", code(&first), code(&second)))
}

pub(super) fn enable(breadcrumbs: bool, page_faults: bool) {
    let outcome = settings().map(|(s, route)| {
        unsafe {
            if breadcrumbs {
                s.SetAutoBreadcrumbsEnablement(D3D12_DRED_ENABLEMENT_FORCED_ON);
            }
            if page_faults {
                s.SetPageFaultEnablement(D3D12_DRED_ENABLEMENT_FORCED_ON);
            }
        }
        route
    });
    let _ = SET.set(outcome);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Answer {
    On,
    Refused(String),
}

pub(super) fn answer(asked: windows::core::Result<()>) -> Answer {
    match asked {
        Ok(()) => Answer::On,
        Err(e) if e.code() == windows::Win32::Graphics::Dxgi::DXGI_ERROR_NOT_CURRENTLY_AVAILABLE => Answer::On,
        Err(e) => Answer::Refused(format!("{:#010X} {}", e.code().0, e.message())),
    }
}

pub(super) fn answers(device: &ID3D12Device, breadcrumbs: bool, page_faults: bool) -> (Option<Answer>, Option<Answer>) {
    let Ok(d) = device.cast::<ID3D12DeviceRemovedExtendedData>() else {
        let none = || Answer::Refused("the device has no ID3D12DeviceRemovedExtendedData".to_owned());
        return (breadcrumbs.then(none), page_faults.then(none));
    };
    unsafe {
        (
            breadcrumbs.then(|| answer(d.GetAutoBreadcrumbsOutput().map(|_| ()))),
            page_faults.then(|| answer(d.GetPageFaultAllocationOutput().map(|_| ()))),
        )
    }
}

pub(super) fn line(set: Option<&Result<&'static str, String>>, breadcrumbs: Option<Answer>, page_faults: Option<Answer>) -> (String, bool) {
    let mut on = Vec::new();
    let mut refused = Vec::new();
    for (what, a) in [("breadcrumbs", breadcrumbs), ("page faults", page_faults)] {
        match a {
            Some(Answer::On) => on.push(what),
            Some(Answer::Refused(code)) => refused.push(format!("{what} {code}")),
            None => {}
        }
    }
    let route = match set {
        Some(Ok(route)) => format!("settings from {route}"),
        Some(Err(both)) => format!("no settings: {both}"),
        None => "no settings asked".to_owned(),
    };
    if refused.is_empty() {
        (format!("DRED: on ({}; {route})", on.join(", ")), false)
    } else {
        let also = if on.is_empty() { String::new() } else { format!("; on: {}", on.join(", ")) };
        (format!("DRED: refused, {} ({route}){also}", refused.join(", ")), true)
    }
}

pub(super) fn say(device: &ID3D12Device, breadcrumbs: bool, page_faults: bool) {
    if !breadcrumbs && !page_faults {
        return;
    }
    let (b, p) = answers(device, breadcrumbs, page_faults);
    let (text, warn) = line(SET.get(), b, p);
    if warn {
        tracing::warn!(target: "kelvaroq_gpu::host", "{text}");
    } else {
        tracing::info!(target: "kelvaroq_gpu::host", "{text}");
    }
}

fn removal_delay(value: Option<&str>) -> Option<u64> {
    let s = value?.trim().parse::<u64>().ok()?;
    (1..=3600).contains(&s).then_some(s)
}

pub(super) fn remove_after(device: &ID3D12Device) {
    let Some(s) = removal_delay(std::env::var("KELVAROQ_D3D12_REMOVE_AFTER_S").ok().as_deref()) else {
        return;
    };
    let Ok(device) = device.cast::<ID3D12Device5>() else {
        tracing::warn!(target: "kelvaroq_gpu::host", "device removal asked (KELVAROQ_D3D12_REMOVE_AFTER_S): no ID3D12Device5, not made");
        return;
    };
    tracing::warn!(target: "kelvaroq_gpu::host", s, "device removal asked: the runtime removes the device in {s} s (KELVAROQ_D3D12_REMOVE_AFTER_S, a test's switch)");
    let spawned = std::thread::Builder::new().name("kelvaroq-remove-device".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(s));
        tracing::warn!(target: "kelvaroq_gpu::host", "device removal asked: the device is removed now (KELVAROQ_D3D12_REMOVE_AFTER_S)");
        unsafe { device.RemoveDevice() };
    });
    if let Err(e) = spawned {
        tracing::warn!(target: "kelvaroq_gpu::host", error = %e, "device removal asked: no thread, not made");
    }
}
