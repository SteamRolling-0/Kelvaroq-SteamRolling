// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod rules;

use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::{E_FAIL, E_POINTER};
use windows::Win32::Graphics::Direct3D12::*;
use windows::core::{GUID, HRESULT, Interface};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Fault {
    pub(crate) code: u32,
    pub(crate) at: u64,
    pub(crate) access: u64,
    pub(crate) address: u64,
}

unsafe extern "C" {
    fn kelvaroq_guarded_create(
        create: *const c_void,
        this: *mut c_void,
        desc: *const c_void,
        riid: *const GUID,
        out: *mut *mut c_void,
        fault: *mut Fault,
        strict: i32,
    ) -> HRESULT;
    #[cfg(test)]
    fn kelvaroq_amd_compiler_read(
        code: u32,
        count: u32,
        access: usize,
        address: usize,
        at: *const c_void,
        compiler: *const c_void,
    ) -> i32;
}

unsafe extern "system" {
    fn kelvaroq_guard_fault_for_test(
        this: *mut c_void,
        desc: *const c_void,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT;

    #[cfg(test)]
    fn kelvaroq_guard_execute_fault_for_test(
        this: *mut c_void,
        desc: *const c_void,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT;
}

thread_local! {
    static FAULT: Cell<Option<(Fault, bool)>> = const { Cell::new(None) };
    static STOPPED: Cell<bool> = const { Cell::new(false) };
}

static SET_ASIDE: AtomicU64 = AtomicU64::new(0);
static PASSED_OVER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn counts() -> (u64, u64) {
    (SET_ASIDE.load(Relaxed), PASSED_OVER.load(Relaxed))
}

/// # Safety
/// As the call's: `desc` is a whole description pointing at live data.
pub(crate) unsafe fn compute(
    device: &ID3D12Device,
    desc: &D3D12_COMPUTE_PIPELINE_STATE_DESC,
) -> windows::core::Result<ID3D12PipelineState> {
    let entry = Interface::vtable(device).CreateComputePipelineState as *const c_void;
    let pso = unsafe { call(entry, device.as_raw(), std::ptr::from_ref(desc).cast(), true) }?;
    unsafe { crate::host::compute_queue::note_shader(&pso, &desc.CS) };
    Ok(pso)
}

/// # Safety
/// As the call's: `desc` is a whole description pointing at live data.
pub(crate) unsafe fn graphics(
    device: &ID3D12Device,
    desc: &D3D12_GRAPHICS_PIPELINE_STATE_DESC,
) -> windows::core::Result<ID3D12PipelineState> {
    let entry = Interface::vtable(device).CreateGraphicsPipelineState as *const c_void;
    unsafe { call(entry, device.as_raw(), std::ptr::from_ref(desc).cast(), true) }
}

/// # Safety
/// As the call's: `desc` describes a stream of whole subobjects pointing at live data.
pub(crate) unsafe fn stream(
    device: &ID3D12Device2,
    desc: &D3D12_PIPELINE_STATE_STREAM_DESC,
) -> windows::core::Result<ID3D12PipelineState> {
    let entry = Interface::vtable(device).CreatePipelineState as *const c_void;
    unsafe { call(entry, device.as_raw(), std::ptr::from_ref(desc).cast(), false) }
}

unsafe fn call(
    create: *const c_void,
    this: *mut c_void,
    desc: *const c_void,
    graphics_or_compute: bool,
) -> windows::core::Result<ID3D12PipelineState> {
    let injected = inject();
    let strict = graphics_or_compute && !injected && super::amd::guard()
        && compiler_worker(std::thread::current().name());
    let create = if injected { kelvaroq_guard_fault_for_test as *const c_void } else { create };
    let mut fault = Fault::default();
    let mut out = std::ptr::null_mut();
    let result =
        unsafe { kelvaroq_guarded_create(create, this, desc, &ID3D12PipelineState::IID, &mut out, &mut fault, i32::from(strict)) };
    if fault.code != 0 {
        FAULT.set(Some((fault, injected)));
        return Err(windows::core::Error::new(
            E_FAIL,
            format!("the driver's compiler faulted: {}", described(&fault)),
        ));
    }
    result.ok()?;
    if out.is_null() {
        return Err(E_POINTER.into());
    }
    Ok(unsafe { ID3D12PipelineState::from_raw(out) })
}

fn described(f: &Fault) -> String {
    rules::fault_words(f.code, &module_offset(f.at), f.access, f.address)
}

fn module_offset(at: u64) -> String {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW,
        GetModuleHandleExW,
    };
    let mut module = std::ptr::null_mut();
    let found = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            at as usize as *const u16,
            &mut module,
        )
    } != 0;
    if !found {
        return format!("{at:#x}");
    }
    let mut path = [0u16; 512];
    let n = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32) } as usize;
    let path = String::from_utf16_lossy(&path[..n.min(path.len())]);
    let file = path.rsplit(['\\', '/']).next().unwrap_or("?");
    format!("{file}+{:#x}", at.wrapping_sub(module as usize as u64))
}

#[cfg(not(test))]
const LIST_FILE: &str = "pipelines-set-aside.txt";

fn compiler_worker(name: Option<&str>) -> bool {
    name.and_then(|s| s.rsplit_once('-')).is_some_and(|(pool, index)| {
        matches!(pool, "kelvaroq-pipelines" | "precompile" | "precompile-retry")
            && !index.is_empty()
            && index.bytes().all(|c| c.is_ascii_digit())
    })
}

fn compiler_identity(driver: String, strict: bool, translator: &[u8; 32]) -> String {
    if strict {
        format!("{driver}-{}", blake3::Hash::from_bytes(*translator).to_hex())
    } else {
        driver
    }
}

fn list() -> &'static Mutex<rules::List> {
    static LIST: OnceLock<Mutex<rules::List>> = OnceLock::new();
    LIST.get_or_init(|| {
        #[cfg(test)]
        let (driver, path) = ("test".to_owned(), None);
        #[cfg(not(test))]
        let (driver, path) = (
            compiler_identity(
                crate::host::adapter_identity().unwrap_or_else(|| "unknown".to_owned()),
                super::amd::guard(),
                super::translator::chosen().identity(),
            ),
            super::blobs::store().map(|dir| dir.join(LIST_FILE)),
        );
        let list = rules::List::load(path, &driver, fault_test().is_some());
        if !list.is_empty() {
            tracing::warn!(
                pipelines = list.len(),
                file = ?list.path(),
                driver = list.driver(),
                "compiler guard: pipelines the driver's compiler faulted on, set aside by earlier runs on this card \
                 and driver, are passed over (their draws or dispatches are dropped)"
            );
        }
        Mutex::new(list)
    })
}

const IN_FLIGHT_FILE: &str = "pipelines-in-flight.txt";
const SUSPECT_FILE: &str = "pipelines-suspect.txt";

static SUSPECTS: Mutex<Option<std::collections::HashSet<String>>> = Mutex::new(None);
static JOURNAL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ALONE: std::sync::RwLock<()> = std::sync::RwLock::new(());

fn beside_blobs(file: &str) -> Option<std::path::PathBuf> {
    super::blobs::store().map(|dir| dir.join(file))
}

fn write_whole(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("txt.{}.tmp", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

pub(crate) fn settle_last_end() {
    let (Some(flight), Some(suspect)) = (beside_blobs(IN_FLIGHT_FILE), beside_blobs(SUSPECT_FILE)) else { return };
    let read = |p: &std::path::Path| -> Vec<String> {
        std::fs::read_to_string(p)
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|l| l.len() == 32 && l.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(str::to_owned)
            .collect()
    };
    let in_flight = rules::in_flight(&std::fs::read_to_string(&flight).unwrap_or_default());
    let before: std::collections::HashSet<String> = read(&suspect).into_iter().collect();
    let (confirmed, after) = rules::settle(&in_flight, &before);
    for name in &in_flight {
        if !confirmed.contains(name) && !before.contains(name) {
            tracing::warn!(pipeline = %name, "compiler guard: pipeline in flight at the last abnormal end: {name} (suspect: made again alone)");
        }
    }
    if !confirmed.is_empty() {
        let mut list = list().lock().unwrap_or_else(|e| e.into_inner());
        for name in &confirmed {
            let entry = rules::Entry {
                name: name.clone(),
                driver: list.driver().to_owned(),
                kind: "in-flight".to_owned(),
                code: 0,
                time: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()),
                injected: false,
                shaders: String::new(),
            };
            let written = list.add(&entry);
            SET_ASIDE.fetch_add(1, Relaxed);
            tracing::warn!(
                pipeline = %name,
                driver = list.driver(),
                not_written = ?written.err(),
                "compiler guard: pipeline in flight at two abnormal ends: {name} set aside for this driver (its draws or \
                 dispatches are dropped; a new driver makes it again)"
            );
        }
    }
    if after != before {
        let mut text: Vec<&String> = after.iter().collect();
        text.sort();
        let text: String = text.into_iter().map(|n| format!("{n}\n")).collect();
        if let Err(e) = write_whole(&suspect, &text) {
            tracing::warn!(error = %e, "compiler guard: the suspects not written");
        }
    }
    let _ = std::fs::remove_file(&flight);
    *SUSPECTS.lock().unwrap_or_else(|e| e.into_inner()) = Some(after);
}

static JOURNAL_FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);
static JOURNAL_KEPT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ALONE_NAME: Mutex<Option<String>> = Mutex::new(None);

pub(crate) fn journal_start() {
    if JOURNAL.load(Relaxed) {
        return;
    }
    let Some(flight) = beside_blobs(IN_FLIGHT_FILE) else { return };
    match std::fs::File::create(&flight) {
        Ok(file) => {
            *JOURNAL_FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(file);
            JOURNAL_KEPT.store(false, Relaxed);
            JOURNAL.store(true, Relaxed);
        }
        Err(e) => tracing::warn!(error = %e, "compiler guard: no journal of the pipelines in flight"),
    }
}

pub(crate) fn journal_line(name: &str, begin: bool) {
    if !JOURNAL.load(Relaxed) {
        return;
    }
    use std::io::Write;
    if let Some(file) = JOURNAL_FILE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let _ = file.write_all(format!("{}{name}\n", if begin { '+' } else { '-' }).as_bytes());
    }
}

pub(crate) fn journal_freeze(failed: Option<&str>) {
    if !JOURNAL.load(Relaxed) {
        return;
    }
    if let Some(name) = failed {
        journal_line(name, true);
    }
    JOURNAL_KEPT.store(true, Relaxed);
    let alone = ALONE_NAME.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(name) = alone {
        drop_suspect(&name);
        let mut list = list().lock().unwrap_or_else(|e| e.into_inner());
        let entry = rules::Entry {
            name: name.clone(),
            driver: list.driver().to_owned(),
            kind: "removed".to_owned(),
            code: 0,
            time: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()),
            injected: false,
            shaders: String::new(),
        };
        let written = list.add(&entry);
        SET_ASIDE.fetch_add(1, Relaxed);
        tracing::warn!(
            pipeline = %name,
            driver = list.driver(),
            not_written = ?written.err(),
            "compiler guard: the host device was removed again while a suspect was made alone: {name} set aside for \
             this driver"
        );
    }
}

pub(crate) fn journal_stop() {
    if JOURNAL.swap(false, Relaxed) {
        JOURNAL_FILE.lock().unwrap_or_else(|e| e.into_inner()).take();
        if !JOURNAL_KEPT.load(Relaxed)
            && let Some(flight) = beside_blobs(IN_FLIGHT_FILE)
        {
            let _ = std::fs::remove_file(flight);
        }
    }
}

fn drop_suspect(name: &str) {
    let mut suspects = SUSPECTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = suspects.as_mut()
        && s.remove(name)
        && let Some(path) = beside_blobs(SUSPECT_FILE)
    {
        let mut left: Vec<&String> = s.iter().collect();
        left.sort();
        let text: String = left.into_iter().map(|n| format!("{n}\n")).collect();
        let _ = write_whole(&path, &text);
    }
}

fn is_suspect(name: &str) -> bool {
    SUSPECTS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.contains(name))
}

pub(crate) enum Gate {
    Shared(#[allow(dead_code)] std::sync::RwLockReadGuard<'static, ()>),
    Alone(#[allow(dead_code)] std::sync::RwLockWriteGuard<'static, ()>, String),
    None,
}

pub(crate) fn gate(name: &str) -> Gate {
    if !JOURNAL.load(Relaxed) {
        return Gate::None;
    }
    if is_suspect(name) {
        let alone = ALONE.write().unwrap_or_else(|e| e.into_inner());
        *ALONE_NAME.lock().unwrap_or_else(|e| e.into_inner()) = Some(name.to_owned());
        tracing::info!(pipeline = name, "compiler guard: a suspect made again alone, the other creations waiting");
        return Gate::Alone(alone, name.to_owned());
    }
    Gate::Shared(ALONE.read().unwrap_or_else(|e| e.into_inner()))
}

impl Drop for Gate {
    fn drop(&mut self) {
        if let Gate::Alone(_, name) = self {
            let removed = crate::host::host().is_some_and(|h| unsafe { h.device.GetDeviceRemovedReason() }.is_err());
            if rules::clears_suspect(removed) {
                ALONE_NAME.lock().unwrap_or_else(|e| e.into_inner()).take();
                if !super::pressure::deferred() {
                    drop_suspect(name);
                }
            }
        }
    }
}

pub(crate) fn begin() {
    STOPPED.set(false);
    FAULT.set(None);
}

pub(crate) fn listed(name: &str) -> Option<windows::core::Error> {
    let list = list().lock().unwrap_or_else(|e| e.into_inner());
    if !list.holds(name) {
        return None;
    }
    PASSED_OVER.fetch_add(1, Relaxed);
    STOPPED.set(true);
    static SAID: std::sync::Mutex<Option<std::collections::HashSet<String>>> = std::sync::Mutex::new(None);
    if SAID.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(name.to_owned()) {
        tracing::warn!(
            "pipeline set aside for this driver: {name} (set aside by an earlier run on this card and driver ({}); passed over)",
            list.driver()
        );
    }
    Some(windows::core::Error::new(
        E_FAIL,
        format!(
            "set aside: the driver's compiler faulted on this pipeline on this card and driver ({}; {})",
            list.driver(),
            list.path().map_or_else(|| "this run".to_owned(), |p| p.display().to_string())
        ),
    ))
}

pub(crate) fn faulted(name: &str, kind: &str, shaders: &str) -> Option<windows::core::Error> {
    let (fault, injected) = FAULT.take()?;
    STOPPED.set(true);
    SET_ASIDE.fetch_add(1, Relaxed);
    let said = described(&fault);
    {
        let mut list = list().lock().unwrap_or_else(|e| e.into_inner());
        let entry = rules::Entry {
            name: name.to_owned(),
            driver: list.driver().to_owned(),
            kind: kind.to_owned(),
            code: fault.code,
            time: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs()),
            injected,
            shaders: shaders.to_owned(),
        };
        let written = list.add(&entry);
        let cap = card_cap();
        tracing::warn!(
            card = %card_words(),
            driver_version = %card().2.map_or_else(|| "not known".to_owned(), |v| rules::DriverVersion(v).dotted()),
            compiles_in_flight = super::make::making_now() + super::offline::busy_now(),
            workers_cap = cap.map_or(0, |c| c.cap),
            workers_cap_reason = cap.map_or("none", |c| c.reason()),
            "compiler fault: the card, its driver, the compiles in flight and the workers' cap when the driver's \
             compiler faulted"
        );
        tracing::warn!(
            pipeline = name,
            kind,
            shaders,
            fault = %said,
            injected,
            driver = list.driver(),
            list = %list.path().map_or_else(|| "none (no cache folder: this run only)".to_owned(), |p| p.display().to_string()),
            not_written = ?written.err(),
            "compiler guard: the driver's compiler faulted making a pipeline; the run goes on without it (its draws \
             or dispatches are dropped), and no run on this card and driver makes it again"
        );
        tracing::warn!(
            "pipeline set aside for this driver: {name} ({kind}; the driver's compiler faulted: {said}; {})",
            list.driver()
        );
    }
    watch();
    Some(windows::core::Error::new(E_FAIL, format!("the driver's compiler faulted ({said}); set aside")))
}

pub(crate) fn stopped() -> bool {
    STOPPED.get()
}

pub(crate) fn stop() {
    STOPPED.set(true);
}

fn watch() {
    #[cfg(not(test))]
    {
        static STARTED: std::sync::Once = std::sync::Once::new();
        STARTED.call_once(|| {
            let spawned = std::thread::Builder::new().name("kelvaroq-compiler-guard".into()).spawn(|| {
                loop {
                    std::thread::sleep(std::time::Duration::from_secs(5));
                    if let Some((us, what)) = super::blobs::longest_call()
                        && rules::stuck(us / 1000)
                    {
                        crate::host::fail(format_args!(
                            "pipelines: {what} has run for {} s since the driver's compiler faulted (compiler guard): \
                             the driver is taken as stuck where the fault left it; the pipeline that faulted is set \
                             aside, the next run passes over it",
                            us / 1_000_000
                        ));
                    }
                }
            });
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "compiler guard: no watcher for a driver stuck after a fault");
            }
        });
    }
}

pub(crate) fn workers_for_card(wanted: usize) -> usize {
    let cap = card_cap();
    let workers = rules::capped(wanted, cap.map(|c| c.cap));
    if workers < wanted
        && let Some(cap) = cap
    {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| {
            tracing::info!(
                wanted,
                workers,
                card_vendor = CardCap::VENDOR,
                card_arch = cap.arch.name(),
                driver = %cap.driver.map_or_else(|| "not known".to_owned(), |d| d.dotted()),
                reason = cap.reason(),
                "pipeline workers: at most {} on this AMD card ({}), whose compiler faults under many compiles at \
                 once (KELVAROQ_COMPILER_WORKERS_AMD=<n>: n at most, for a test; =0: as many as on other cards)",
                cap.cap,
                cap.arch.name()
            );
        });
    }
    workers
}

pub(crate) use rules::CardCap;
pub(crate) use rules::{AmdArch, amd_arch};

pub(crate) fn card_cap() -> Option<CardCap> {
    static SWITCH: OnceLock<rules::AmdSwitch> = OnceLock::new();
    let switch = *SWITCH.get_or_init(|| rules::amd_switch(std::env::var("KELVAROQ_COMPILER_WORKERS_AMD").ok().as_deref()));
    let (vendor, device, driver) = card();
    rules::card_cap(vendor, device, driver.map(rules::DriverVersion), switch)
}

fn card() -> (u32, u32, Option<u64>) {
    #[cfg(test)]
    if let Some(vendor) = TEST_VENDOR.get() {
        return (vendor, TEST_DEVICE.get(), None);
    }
    static CARD: OnceLock<(u32, u32, Option<u64>)> = OnceLock::new();
    if let Some(card) = CARD.get() {
        return *card;
    }
    let (vendor, device) = crate::host::profile_card();
    let real = (vendor, device, crate::host::driver_version());
    let card = if real.0 != 0 { posed(real, posed_vendor(real.0)) } else { real };
    if card.0 != 0 {
        let _ = CARD.set(card);
    }
    card
}

fn posed_vendor(real_vendor: u32) -> Option<(u32, Option<u32>)> {
    static POSE: OnceLock<Option<(u32, Option<u32>)>> = OnceLock::new();
    *POSE.get_or_init(|| {
        let value = std::env::var("KELVAROQ_HOST_VENDOR").ok();
        let pose = host_vendor_asked(value.as_deref());
        match pose {
            Some((vendor, device)) => tracing::info!(
                posed_vendor = %format!("{vendor:#06x}"),
                posed_device = %format!("{:#06x}", device.unwrap_or(0)),
                real_vendor = %format!("{real_vendor:#06x}"),
                "host vendor: the layer's own rules by maker take this card for another maker's \
                 (KELVAROQ_HOST_VENDOR, a test's switch, off by default): the pipeline workers' cap by card (the AMD \
                 cards' rules::AMD_CAPS and AMD_WORKERS, the menu's workers and the preparation's threads) and the \
                 compiler guard's lines; never what goes to the driver (the translation's forms by maker, the kill \
                 exits, the user data's row, the pipeline caches' family, frame generation's offer keep the real card)"
            ),
            None if value.as_deref().is_some_and(|v| !v.trim().is_empty()) => tracing::warn!(
                value = value.as_deref().unwrap_or(""),
                "host vendor: KELVAROQ_HOST_VENDOR not understood (amd, nvidia, intel, other or a hex PCI id, \
                 then :<device id in hex> if wanted): the real card's rules"
            ),
            None => {}
        }
        pose
    })
}

fn host_vendor_asked(value: Option<&str>) -> Option<(u32, Option<u32>)> {
    let value = value?.trim().to_ascii_lowercase();
    let (maker, device) = match value.split_once(':') {
        Some((maker, device)) => (maker.trim(), Some(device.trim())),
        None => (value.as_str(), None),
    };
    let hex = |s: &str| u32::from_str_radix(s.trim_start_matches("0x"), 16).ok();
    let vendor = match maker {
        "" => return None,
        "amd" => rules::AMD,
        "nvidia" => 0x10DE,
        "intel" => 0x8086,
        "other" => 0xFFFF,
        id => hex(id).filter(|&v| v != 0)?,
    };
    let device = match device {
        Some(d) => Some(hex(d)?),
        None => None,
    };
    Some((vendor, device))
}

fn posed(real: (u32, u32, Option<u64>), pose: Option<(u32, Option<u32>)>) -> (u32, u32, Option<u64>) {
    match pose {
        None => real,
        Some((vendor, device)) => (vendor, device.unwrap_or(if vendor == real.0 { real.1 } else { 0 }), real.2),
    }
}

fn card_words() -> String {
    let (vendor, device, _) = card();
    let maker = match vendor {
        rules::AMD => "AMD",
        0x10DE => "NVIDIA",
        0x8086 => "Intel",
        0 => "none",
        _ => "other",
    };
    let arch = if vendor == rules::AMD { format!(" ({})", rules::amd_arch(device).name()) } else { String::new() };
    format!("{maker} {device:#06x}{arch}")
}

pub(crate) fn is_rdna3(vendor: u32, device: u32) -> bool {
    vendor == rules::AMD && rules::amd_arch(device) == rules::AmdArch::Rdna3
}

pub(crate) fn is_rdna4(vendor: u32, device: u32) -> bool {
    vendor == rules::AMD && rules::amd_arch(device) == rules::AmdArch::Rdna4
}

#[cfg(test)]
pub(crate) use rules::{AMD, AMD_WORKERS};

#[cfg(test)]
thread_local! {
    pub(crate) static TEST_VENDOR: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
    pub(crate) static TEST_DEVICE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn fault_test() -> Option<u64> {
    #[cfg(feature = "diagnostics")]
    {
        static AT: OnceLock<Option<u64>> = OnceLock::new();
        *AT.get_or_init(|| {
            let at = rules::fault_at(std::env::var("KELVAROQ_COMPILER_FAULT_TEST").ok().as_deref());
            if let Some(n) = at {
                tracing::warn!(
                    n,
                    "compiler guard: creation {n} on a pipeline worker faults, under the guard \
                     (KELVAROQ_COMPILER_FAULT_TEST; its line in the list holds only for runs that inject)"
                );
            }
            at
        })
    }
    #[cfg(not(feature = "diagnostics"))]
    {
        None
    }
}

fn inject() -> bool {
    static SEEN: AtomicU64 = AtomicU64::new(0);
    let Some(at) = fault_test() else { return false };
    let worker = std::thread::current()
        .name()
        .and_then(|n| n.strip_prefix("kelvaroq-pipelines-"))
        .is_some_and(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit()));
    worker && SEEN.fetch_add(1, Relaxed) + 1 == at
}
