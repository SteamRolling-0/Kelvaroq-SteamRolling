// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod abi;
mod options;
mod recovery;

use std::any::Any;
use std::collections::VecDeque;
use std::ffi::{CStr, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::{Acquire, Relaxed, Release}};
use std::sync::{Arc, Mutex, MutexGuard, Once, OnceLock};
use std::time::Instant;

use windows::Win32::Foundation::LUID;
use windows::Win32::Graphics::Direct3D12::{
    D3D12_COMMAND_LIST_TYPE_DIRECT, D3D12_COMMAND_QUEUE_DESC, ID3D12CommandQueue, ID3D12Device, ID3D12Resource,
};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory2, IDXGIFactory4};
use windows::core::{IUnknown, Interface};

use crate::presentation::framegen::dlssfg::{self, Generator};
use crate::presentation::framegen::unlocker::Step as RouteStep;

const INTERPOSER: &str = "sl.interposer.dll";

const VIEWPORT: u32 = 0;

const STRIKES: u32 = 3;

fn give_up_after() -> Option<u64> {
    static AFTER: OnceLock<Option<u64>> = OnceLock::new();
    *AFTER.get_or_init(|| std::env::var("KELVAROQ_STREAMLINE_GIVE_UP_AFTER").ok().and_then(|v| v.trim().parse::<u64>().ok()).filter(|&n| n > 0))
}

fn given_up_for_the_test(handed: u64, after: Option<u64>) -> bool {
    after.is_some_and(|n| handed >= n)
}

pub(super) fn window(buffers: u32) -> usize {
    buffers as usize + 2
}

fn hold<T>(kept: &mut VecDeque<T>, keep: T, window: usize, mut retire: impl FnMut(T)) {
    kept.push_back(keep);
    while kept.len() > window {
        if let Some(old) = kept.pop_front() {
            retire(old);
        }
    }
}

const BUFFERS: u32 = 2;

fn asked() -> bool {
    super::unlocker::route().is_some_and(|r| r.state != super::unlocker::RouteState::Off)
}

struct Sl {
    init: abi::Init,
    is_feature_supported: abi::IsFeatureSupported,
    get_feature_requirements: abi::GetFeatureRequirements,
    get_feature_version: abi::GetFeatureVersion,
    set_tag_for_frame: abi::SetTagForFrame,
    set_constants: abi::SetConstants,
    upgrade_interface: abi::UpgradeInterface,
    get_native_interface: abi::GetNativeInterface,
    get_feature_function: abi::GetFeatureFunction,
    get_new_frame_token: abi::GetNewFrameToken,
    set_d3d_device: abi::SetD3DDevice,
}

struct Features {
    dlssg_set_options: abi::DlssgSetOptions,
    dlssg_get_state: abi::DlssgGetState,
    reflex_set_options: abi::ReflexSetOptions,
    reflex_sleep: abi::ReflexSleep,
    reflex_get_state: abi::ReflexGetState,
    pcl_set_marker: abi::PclSetMarker,
}

struct Proxies {
    #[allow(dead_code)]
    device: ID3D12Device,
    queue: ID3D12CommandQueue,
}

static SL: OnceLock<Sl> = OnceLock::new();
static FEATURES: OnceLock<Features> = OnceLock::new();
static PROXIES: OnceLock<Proxies> = OnceLock::new();

static STARTED: AtomicBool = AtomicBool::new(false);
static HANDED: AtomicBool = AtomicBool::new(false);
static PROXIED: AtomicBool = AtomicBool::new(false);

static ON: AtomicBool = AtomicBool::new(false);

static LET_GO: AtomicBool = AtomicBool::new(false);

static GAVE_UP: AtomicBool = AtomicBool::new(false);

static MISSED: AtomicU64 = AtomicU64::new(0);

static WHY_NOT: Mutex<Option<String>> = Mutex::new(None);

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn live() -> bool {
    HANDED.load(Acquire) && PROXIED.load(Acquire) && !GAVE_UP.load(Acquire)
}

pub(crate) fn handed() -> bool {
    HANDED.load(Acquire) && !LET_GO.load(Acquire)
}

pub(crate) fn on() -> bool {
    live() && ON.load(Relaxed)
}

pub(crate) fn generates() -> bool {
    live() && super::unlocker::route_taken() && matches!(dlssfg::asked_for_streamline(), (Generator::Dlss, n) if n > 0)
}

struct Refused {
    step: RouteStep,
    why: String,
    code: Option<i32>,
}

impl Refused {
    fn at(step: RouteStep, why: impl Into<String>) -> Refused {
        Refused { step, why: why.into(), code: None }
    }
}

fn refusing(result: i32) -> Option<i32> {
    (!recovery::accepted(result)).then_some(result)
}

fn not_taken(refused: Refused) {
    let Refused { step, why, code } = refused;
    tracing::warn!("frame generation through Streamline: not taken at {}: {why}", step.word());
    super::unlocker::route_refused(step, format!("Streamline: {why}"), code);
    *held(&WHY_NOT) = Some(why);
}

pub(crate) fn let_go(reason_id: &'static str, why: String) {
    if !HANDED.load(Acquire) || PROXIED.load(Acquire) {
        super::unlocker::route_failed(reason_id, why, None);
        return;
    }
    LET_GO.store(true, Release);
    tracing::warn!("frame generation through Streamline: let go before the swap chain is made: {why}");
    super::unlocker::route_failed(reason_id, why.clone(), None);
    *held(&WHY_NOT) = Some(why);
}

pub(crate) fn start() {
    if !super::unlocker::route_taken() {
        return;
    }
    static ONCE: Once = Once::new();
    ONCE.call_once(|| match started(crate::host::adapter::device_luid()) {
        Ok(line) => {
            tracing::info!("{line}");
            STARTED.store(true, Release);
        }
        Err(why) => not_taken(why),
    });
}

fn started(luid: Option<LUID>) -> Result<String, Refused> {
    let folder = folder().map_err(|why| Refused::at(RouteStep::NoInterposer, why))?;
    let interposer = folder.join(INTERPOSER);
    if !interposer.is_file() {
        return Err(Refused::at(RouteStep::NoInterposer, format!("no {INTERPOSER} in {}", folder.display())));
    }
    let signed = if verify_asked() {
        format!("signed by {}", signed_by_nvidia(&interposer).map_err(|why| Refused::at(RouteStep::Signature, why))?)
    } else {
        "its signature not checked (KELVAROQ_STREAMLINE_VERIFY=0)".to_owned()
    };
    let sl = load(&interposer).map_err(|why| Refused::at(RouteStep::Load, why))?;
    let paths: &'static [*const u16] = Box::leak(
        plugin_paths(&folder)
            .iter()
            .map(|path| Box::leak(wide(path).into_boxed_slice()).as_ptr())
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    let log_folder = std::env::var_os("KELVAROQ_STREAMLINE_LOG").filter(|v| !v.is_empty()).map(PathBuf::from);
    let log_path = log_folder.as_ref().map(|folder| {
        let _ = std::fs::create_dir_all(folder);
        Box::leak(wide(folder).into_boxed_slice()).as_ptr()
    });
    static LOADED: [u32; 3] = [abi::FEATURE_DLSS_G, abi::FEATURE_REFLEX, abi::FEATURE_PCL];
    let mut preferences = abi::Preferences::new();
    preferences.log_level = if log_path.is_some() { abi::LOG_VERBOSE } else { abi::LOG_DEFAULT };
    preferences.plugin_paths = paths.as_ptr();
    preferences.plugin_path_count = paths.len() as u32;
    preferences.log_path = log_path.unwrap_or(std::ptr::null());
    preferences.log = Some(said as abi::LogCallback);
    preferences.flags = abi::KEEP_NO_LIST_STATE | abi::NO_DEBUG_TEXT | abi::MANUAL_HOOKING | abi::FACTORY_PROXY | abi::TAGS_BY_FRAME;
    preferences.features = LOADED.as_ptr();
    preferences.feature_count = LOADED.len() as u32;
    preferences.engine = abi::ENGINE_CUSTOM;
    preferences.engine_version = c"1.0".as_ptr();
    preferences.project_id = crate::presentation::upscale::dlss::PROJECT_ID.as_ptr();
    preferences.render_api = abi::RENDER_API_D3D12;
    let result = unsafe { (sl.init)(&preferences, abi::SDK_VERSION) };
    if !recovery::accepted(result) {
        return Err(Refused {
            step: RouteStep::SlInit,
            why: format!("slInit refused: {} ({result})", abi::result_name(result)),
            code: Some(result),
        });
    }
    let sl = SL.get_or_init(|| sl);
    let (card, luid) = adapter(luid).ok_or_else(|| Refused::at(RouteStep::Adapter, "no adapter to ask Streamline about"))?;
    let elsewhere = super::unlocker::drives_no_display(&outputs_by_adapter(), luid);
    super::unlocker::set_display_elsewhere(elsewhere);
    let card = if elsewhere {
        format!("{card} (it drives no display: another adapter drives the screen, a hybrid PC)")
    } else {
        card
    };
    let supported = |feature: u32| {
        let adapter = abi::AdapterInfo::new(luid.as_ptr().cast_mut(), luid.len() as u32);
        unsafe { (sl.is_feature_supported)(feature, &adapter) }
    };
    let dlssg = supported(abi::FEATURE_DLSS_G);
    let needs = requirements(sl);
    if !recovery::accepted(dlssg) {
        return Err(Refused {
            step: RouteStep::SupportedDlssg,
            why: format!(
                "DLSS frame generation not supported on {card}: {} ({dlssg}; {needs})",
                abi::result_name(dlssg)
            ),
            code: Some(dlssg),
        });
    }
    for (feature, name, step) in
        [(abi::FEATURE_REFLEX, "Reflex", RouteStep::SupportedReflex), (abi::FEATURE_PCL, "PC Latency", RouteStep::SupportedPcl)]
    {
        let result = supported(feature);
        if !recovery::accepted(result) {
            return Err(Refused {
                step,
                why: format!(
                    "Streamline's {name} not supported on {card}: {} ({result})",
                    abi::result_name(result)
                ),
                code: Some(result),
            });
        }
    }
    Ok(format!(
        "frame generation through Streamline: started from {}, {signed}; DLSS frame generation, Reflex and PC Latency \
         supported on {card} ({needs}); plug-ins from {}",
        interposer.display(),
        plugin_paths(&folder).iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(" and ")
    ))
}

fn folder() -> Result<PathBuf, String> {
    let folder = match std::env::var_os("KELVAROQ_STREAMLINE_DIR").filter(|v| !v.is_empty()) {
        Some(folder) => PathBuf::from(folder),
        None => {
            let program = std::env::current_exe().map_err(|e| format!("the program's own path is not known ({e})"))?;
            program.parent().map_or_else(|| PathBuf::from("streamline"), |p| p.join("streamline"))
        }
    };
    Ok(std::path::absolute(&folder).unwrap_or(folder))
}

fn plugin_paths(folder: &Path) -> Vec<PathBuf> {
    let mut paths = vec![folder.to_path_buf()];
    if let Some(model) = std::env::var_os("KELVAROQ_DLSS_PATH").filter(|v| !v.is_empty()) {
        let model = PathBuf::from(model);
        let model = std::path::absolute(&model).unwrap_or(model);
        let same = match (std::fs::canonicalize(folder), std::fs::canonicalize(&model)) {
            (Ok(a), Ok(b)) => a == b,
            _ => folder.as_os_str().eq_ignore_ascii_case(model.as_os_str()),
        };
        if !same {
            paths.push(model);
        }
    }
    paths
}

fn verify_asked() -> bool {
    !std::env::var("KELVAROQ_STREAMLINE_VERIFY").is_ok_and(|v| v.trim() == "0")
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn signed_by_nvidia(path: &Path) -> Result<String, String> {
    match authenticode_signer(path, None) {
        Err(code) => Err(format!(
            "{} is not validly signed ({code:#010x}; KELVAROQ_STREAMLINE_VERIFY=0 skips the check)",
            path.display()
        )),
        Ok(Some(name)) if name.starts_with("NVIDIA") => Ok(name),
        Ok(Some(name)) => Err(format!("{} is signed by {name}, not NVIDIA (KELVAROQ_STREAMLINE_VERIFY=0 skips the check)", path.display())),
        Ok(None) => Err(format!("{}'s signer could not be read (KELVAROQ_STREAMLINE_VERIFY=0 skips the check)", path.display())),
    }
}

pub(crate) fn authenticode_signer(path: &Path, held: Option<windows_sys::Win32::Foundation::HANDLE>) -> Result<Option<String>, u32> {
    use windows_sys::Win32::Security::WinTrust::{
        WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CACHE_ONLY_URL_RETRIEVAL,
        WTD_CHOICE_FILE, WTD_REVOCATION_CHECK_NONE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
        WinVerifyTrust,
    };
    let file = wide(path);
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: file.as_ptr(),
        hFile: held.unwrap_or(std::ptr::null_mut()),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let code = unsafe { WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast()) };
    let signer = if code == 0 { unsafe { signer_name(data.hWVTStateData) } } else { None };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe { WinVerifyTrust(std::ptr::null_mut(), &mut action, (&raw mut data).cast()) };
    if code != 0 {
        return Err(code as u32);
    }
    Ok(signer)
}

unsafe fn signer_name(state: windows_sys::Win32::Foundation::HANDLE) -> Option<String> {
    use windows_sys::Win32::Security::Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW};
    use windows_sys::Win32::Security::WinTrust::{WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData};
    unsafe {
        let provider = WTHelperProvDataFromStateData(state);
        if provider.is_null() {
            return None;
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0);
        if signer.is_null() {
            return None;
        }
        let certificate = WTHelperGetProvCertFromChain(signer, 0);
        if certificate.is_null() || (*certificate).pCert.is_null() {
            return None;
        }
        let mut name = [0u16; 256];
        let length = CertGetNameStringW(
            (*certificate).pCert,
            CERT_NAME_SIMPLE_DISPLAY_TYPE,
            0,
            std::ptr::null(),
            name.as_mut_ptr(),
            name.len() as u32,
        );
        (length > 1).then(|| String::from_utf16_lossy(&name[..length as usize - 1]))
    }
}

fn load(path: &Path) -> Result<Sl, String> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    type Export = unsafe extern "system" fn() -> isize;
    let file = wide(path);
    let module = unsafe { LoadLibraryExW(file.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) };
    if module.is_null() {
        return Err(format!("{INTERPOSER} did not load ({})", std::io::Error::last_os_error()));
    }
    let export = |name: &CStr| -> Result<Export, String> {
        unsafe { GetProcAddress(module, name.as_ptr().cast()) }.ok_or_else(|| format!("{INTERPOSER} has no {}", name.to_string_lossy()))
    };
    unsafe {
        Ok(Sl {
            init: std::mem::transmute::<Export, abi::Init>(export(c"slInit")?),
            is_feature_supported: std::mem::transmute::<Export, abi::IsFeatureSupported>(export(c"slIsFeatureSupported")?),
            get_feature_requirements: std::mem::transmute::<Export, abi::GetFeatureRequirements>(export(c"slGetFeatureRequirements")?),
            get_feature_version: std::mem::transmute::<Export, abi::GetFeatureVersion>(export(c"slGetFeatureVersion")?),
            set_tag_for_frame: std::mem::transmute::<Export, abi::SetTagForFrame>(export(c"slSetTagForFrame")?),
            set_constants: std::mem::transmute::<Export, abi::SetConstants>(export(c"slSetConstants")?),
            upgrade_interface: std::mem::transmute::<Export, abi::UpgradeInterface>(export(c"slUpgradeInterface")?),
            get_native_interface: std::mem::transmute::<Export, abi::GetNativeInterface>(export(c"slGetNativeInterface")?),
            get_feature_function: std::mem::transmute::<Export, abi::GetFeatureFunction>(export(c"slGetFeatureFunction")?),
            get_new_frame_token: std::mem::transmute::<Export, abi::GetNewFrameToken>(export(c"slGetNewFrameToken")?),
            set_d3d_device: std::mem::transmute::<Export, abi::SetD3DDevice>(export(c"slSetD3DDevice")?),
        })
    }
}

fn adapter(luid: Option<LUID>) -> Option<(String, [u8; 8])> {
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
        let adapter: IDXGIAdapter1 = match luid {
            Some(luid) => factory.EnumAdapterByLuid(luid).ok()?,
            None => factory.EnumAdapters1(0).ok()?,
        };
        let desc = adapter.GetDesc1().ok()?;
        let length = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
        let mut luid = [0u8; 8];
        luid[..4].copy_from_slice(&desc.AdapterLuid.LowPart.to_le_bytes());
        luid[4..].copy_from_slice(&desc.AdapterLuid.HighPart.to_le_bytes());
        Some((String::from_utf16_lossy(&desc.Description[..length]), luid))
    }
}

fn outputs_by_adapter() -> Vec<([u8; 8], u32)> {
    let mut found = Vec::new();
    unsafe {
        let Ok(factory) = CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0)) else { return found };
        for i in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(i) else { break };
            let Ok(desc) = adapter.GetDesc1() else { continue };
            let mut luid = [0u8; 8];
            luid[..4].copy_from_slice(&desc.AdapterLuid.LowPart.to_le_bytes());
            luid[4..].copy_from_slice(&desc.AdapterLuid.HighPart.to_le_bytes());
            let outputs = (0..).take_while(|&j| adapter.EnumOutputs(j).is_ok()).count() as u32;
            found.push((luid, outputs));
        }
    }
    found
}

fn requirements(sl: &Sl) -> String {
    let mut needs = abi::FeatureRequirements::new();
    if unsafe { (sl.get_feature_requirements)(abi::FEATURE_DLSS_G, &mut needs) } != abi::OK {
        return "its requirements not known".to_owned();
    }
    super::unlocker::set_streamline_needs(super::unlocker::Needs {
        driver: versions(needs.driver_required, needs.driver_detected, true),
        windows: versions(needs.os_required, needs.os_detected, false),
    });
    let mut words = vec![
        format!("driver {} or newer, this one {}", needs.driver_required, needs.driver_detected),
        format!("Windows {} or newer, this one {}", needs.os_required, needs.os_detected),
    ];
    if needs.flags & abi::NEEDS_HARDWARE_SCHEDULING != 0 {
        words.push("hardware-accelerated GPU scheduling".to_owned());
    }
    if needs.flags & abi::NEEDS_VSYNC_OFF != 0 {
        words.push("presents without vertical sync".to_owned());
    }
    format!("it needs {}", words.join(", "))
}

fn versions(required: abi::Version, found: abi::Version, driver: bool) -> Option<(String, String)> {
    let words = |v: abi::Version| {
        if driver && v.build == 0 {
            format!("{}.{:02}", v.major, v.minor)
        } else {
            v.to_string()
        }
    };
    (required.major != 0 && found.major != 0).then(|| (words(required), words(found)))
}

unsafe extern "C" fn said(kind: u32, message: *const c_char) {
    if message.is_null() {
        return;
    }
    let text = unsafe { CStr::from_ptr(message) }.to_string_lossy();
    let text = text.trim_end();
    if text.contains("not requested by the host") {
        return;
    }
    if kind == abi::LOG_ERROR && missed_word(text) {
        MISSED.fetch_add(1, Relaxed);
    }
    static SAID: AtomicU64 = AtomicU64::new(0);
    match kind {
        abi::LOG_ERROR | abi::LOG_WARN => {
            let n = SAID.fetch_add(1, Relaxed);
            if n < 100 || n.is_multiple_of(1000) {
                if kind == abi::LOG_ERROR {
                    tracing::error!(target: "kelvaroq_gpu::streamline", "Streamline: {text}");
                } else {
                    tracing::warn!(target: "kelvaroq_gpu::streamline", "Streamline: {text}");
                }
            }
        }
        _ => tracing::debug!(target: "kelvaroq_gpu::streamline", "Streamline: {text}"),
    }
}

fn missed_word(text: &str) -> bool {
    text.contains("Failed to find global tag") || (text.contains("Unable to find") && text.contains("constants for frame"))
}

unsafe extern "C" fn api_error(error: *const i32) {
    let code = if error.is_null() { 0 } else { unsafe { *error } };
    static SAID: AtomicU64 = AtomicU64::new(0);
    if SAID.fetch_add(1, Relaxed) < 8 {
        tracing::error!(
            hresult = format_args!("{:#010x}", code as u32),
            "frame generation through Streamline: a call of D3D12 or DXGI Streamline made failed (said 8 times at most)"
        );
    }
}

pub(crate) fn device_made(device: &ID3D12Device) -> Option<ID3D12CommandQueue> {
    if !STARTED.load(Acquire) {
        return None;
    }
    match hand_over(device) {
        Ok((native, line)) => {
            tracing::info!("{line}");
            HANDED.store(true, Release);
            if let Some(state) = FEATURES.get().and_then(state) {
                heard_most(state.most_generated, "with the host device handed over", false);
            }
            Some(native)
        }
        Err(refused) => {
            not_taken(refused);
            None
        }
    }
}

fn hand_over(device: &ID3D12Device) -> Result<(ID3D12CommandQueue, String), Refused> {
    let sl = SL.get().ok_or_else(|| Refused::at(RouteStep::SetDevice, "Streamline is not loaded"))?;
    let result = unsafe { (sl.set_d3d_device)(device.as_raw()) };
    if !recovery::accepted(result) {
        return Err(Refused {
            step: RouteStep::SetDevice,
            why: format!(
                "slSetD3DDevice refused: {} ({result})",
                abi::result_name(result)
            ),
            code: Some(result),
        });
    }
    let function = |feature: u32, name: &CStr| -> Result<*mut c_void, Refused> {
        let mut found = std::ptr::null_mut();
        let result = unsafe { (sl.get_feature_function)(feature, name.as_ptr(), &mut found) };
        if !recovery::accepted(result) || found.is_null() {
            return Err(Refused {
                step: RouteStep::SetDevice,
                why: format!(
                    "Streamline has no {} ({})",
                    name.to_string_lossy(),
                    abi::result_name(result)
                ),
                code: refusing(result),
            });
        }
        Ok(found)
    };
    let features = unsafe {
        Features {
            dlssg_set_options: std::mem::transmute::<*mut c_void, abi::DlssgSetOptions>(function(abi::FEATURE_DLSS_G, c"slDLSSGSetOptions")?),
            dlssg_get_state: std::mem::transmute::<*mut c_void, abi::DlssgGetState>(function(abi::FEATURE_DLSS_G, c"slDLSSGGetState")?),
            reflex_set_options: std::mem::transmute::<*mut c_void, abi::ReflexSetOptions>(function(abi::FEATURE_REFLEX, c"slReflexSetOptions")?),
            reflex_sleep: std::mem::transmute::<*mut c_void, abi::ReflexSleep>(function(abi::FEATURE_REFLEX, c"slReflexSleep")?),
            reflex_get_state: std::mem::transmute::<*mut c_void, abi::ReflexGetState>(function(abi::FEATURE_REFLEX, c"slReflexGetState")?),
            pcl_set_marker: std::mem::transmute::<*mut c_void, abi::PclSetMarker>(function(abi::FEATURE_PCL, c"slPCLSetMarker")?),
        }
    };
    let (proxies, native) = queue_through_proxy(sl, device)?;
    let _ = FEATURES.set(features);
    let _ = PROXIES.set(proxies);
    let version = |feature: u32| {
        let mut version = abi::FeatureVersion::new();
        if unsafe { (sl.get_feature_version)(feature, &mut version) } == abi::OK {
            format!("{} (NGX {})", version.streamline, version.ngx)
        } else {
            "?".to_owned()
        }
    };
    Ok((
        native,
        format!(
            "frame generation through Streamline: the host device handed over; DLSS frame generation {}, Reflex {}; \
             the direct queue made through the device's proxy, the layer's submissions on the native queue behind it",
            version(abi::FEATURE_DLSS_G),
            version(abi::FEATURE_REFLEX)
        ),
    ))
}

fn queue_through_proxy(
    sl: &Sl,
    device: &ID3D12Device,
) -> Result<(Proxies, ID3D12CommandQueue), Refused> {
    let mut slot = device.as_raw();
    let result = unsafe { (sl.upgrade_interface)(&mut slot) };
    if !recovery::accepted(result) || slot.is_null() || slot == device.as_raw() {
        return Err(Refused {
            step: RouteStep::DeviceProxy,
            why: format!(
                "Streamline gave no proxy of the device ({})",
                abi::result_name(result)
            ),
            code: refusing(result),
        });
    }
    let proxy = unsafe { IUnknown::from_raw(slot) };
    let proxy: ID3D12Device =
        proxy.cast().map_err(|e| Refused::at(RouteStep::DeviceProxy, format!("Streamline's proxy of the device is no device ({e})")))?;
    let queue: ID3D12CommandQueue = unsafe {
        proxy.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })
    }
    .map_err(|e| Refused::at(RouteStep::NativeQueue, format!("the device's proxy made no direct queue ({e})")))?;
    let mut native = std::ptr::null_mut();
    let result = unsafe { (sl.get_native_interface)(queue.as_raw(), &mut native) };
    if !recovery::accepted(result) || native.is_null() {
        return Err(Refused {
            step: RouteStep::NativeQueue,
            why: format!(
                "Streamline gave no native queue behind its proxy ({})",
                abi::result_name(result)
            ),
            code: refusing(result),
        });
    }
    let native = unsafe { ID3D12CommandQueue::from_raw(native) };
    Ok((Proxies { device: proxy, queue }, native))
}

pub(crate) fn buffers() -> Option<u32> {
    if !handed() && !live() {
        return None;
    }
    static COUNT: OnceLock<u32> = OnceLock::new();
    Some(*COUNT.get_or_init(|| {
        std::env::var("KELVAROQ_STREAMLINE_BUFFERS").ok().and_then(|v| v.trim().parse::<u32>().ok()).map_or(BUFFERS, |n| n.clamp(2, 8))
    }))
}

pub(crate) fn swap_chain_factory(factory: &IDXGIFactory2) -> Option<(IDXGIFactory2, ID3D12CommandQueue)> {
    if !handed() {
        return None;
    }
    let (sl, proxies) = (SL.get()?, PROXIES.get()?);
    let mut slot = factory.as_raw();
    let result = unsafe { (sl.upgrade_interface)(&mut slot) };
    if !recovery::accepted(result) || slot.is_null() || slot == factory.as_raw() {
        swap_chain_refused(Refused {
            step: RouteStep::SwapChain,
            why: format!(
                "Streamline gave no proxy of the DXGI factory ({})",
                abi::result_name(result)
            ),
            code: refusing(result),
        });
        return None;
    }
    let proxy = unsafe { IUnknown::from_raw(slot) };
    match proxy.cast::<IDXGIFactory2>() {
        Ok(proxy) => Some((proxy, proxies.queue.clone())),
        Err(e) => {
            swap_chain_made(Err(format!("Streamline's proxy of the factory is no IDXGIFactory2 ({e})")));
            None
        }
    }
}

pub(crate) fn swap_chain_made(made: Result<(), String>) {
    match made {
        Ok(()) => {
            let first = !PROXIED.swap(true, Release);
            if first {
                tracing::info!(
                    buffers = buffers().unwrap_or(0),
                    "frame generation through Streamline: the swap chain is Streamline's proxy, on its proxy of the direct queue"
                );
            }
        }
        Err(why) => swap_chain_refused(Refused::at(RouteStep::SwapChain, why)),
    }
}

fn swap_chain_refused(refused: Refused) {
    PROXIED.store(false, Release);
    ON.store(false, Relaxed);
    not_taken(Refused {
        step: RouteStep::SwapChain,
        why: format!(
            "the swap chain was not made through Streamline: {}",
            refused.why
        ),
        code: refused.code,
    });
}

fn token(sl: &Sl, frame: u64) -> Option<*const abi::FrameToken> {
    let index = (frame as u32).max(1);
    let mut token = std::ptr::null_mut();
    let result = unsafe { (sl.get_new_frame_token)(&mut token, &index) };
    (recovery::accepted(result) && !token.is_null()).then_some(token.cast_const())
}

fn reflex() -> Option<(&'static Sl, &'static Features)> {
    if !HANDED.load(Acquire) || LET_GO.load(Acquire) {
        return None;
    }
    Some((SL.get()?, FEATURES.get()?))
}

pub(crate) fn reflex_ready() -> bool {
    reflex().is_some()
}

pub(crate) fn reflex_mode(mode: u32) -> bool {
    let Some((_, features)) = reflex() else { return false };
    let options = abi::ReflexOptions::new(mode);
    let result = unsafe { (features.reflex_set_options)(&options) };
    if !recovery::accepted(result) {
        tracing::warn!("Reflex: Streamline refused the low latency mode {mode}: {} ({result})", abi::result_name(result));
    }
    recovery::accepted(result)
}

pub(crate) fn reflex_sleep(frame: u64) -> bool {
    let Some((sl, features)) = reflex() else { return false };
    let Some(token) = token(sl, frame) else { return false };
    recovery::accepted(unsafe { (features.reflex_sleep)(token) })
}

pub(crate) fn latency_marker(frame: u64, marker: u32) -> bool {
    const _: () = assert!(
        abi::MARKER_SIMULATION_START == 0
            && abi::MARKER_SIMULATION_END == 1
            && abi::MARKER_SUBMIT_START == 2
            && abi::MARKER_SUBMIT_END == 3
            && abi::MARKER_PRESENT_START == 4
            && abi::MARKER_PRESENT_END == 5
    );
    let Some((sl, features)) = reflex() else { return false };
    let Some(token) = token(sl, frame) else { return false };
    recovery::accepted(unsafe { (features.pcl_set_marker)(marker, token) })
}

fn heard_most(most: u32, when: &str, made: bool) {
    if most <= 1 && !made {
        return;
    }
    if super::unlocker::set_route_said(most) {
        tracing::info!(
            "frame generation through Streamline: {when}, it makes at most {most} generated to each frame on this card \
             ({}x); the route offers up to {}x (its bound {}x, KELVAROQ_DLSS_ROUTE_MFG)",
            most + 1,
            super::unlocker::route_most() + 1,
            super::unlocker::route_ceiling() + 1
        );
    }
}

pub(crate) fn route_offer() -> u32 {
    if !PROXIED.load(Acquire)
        && let Some(features) = FEATURES.get()
    {
        let _in_step = held(&GENERATION);
        if let Some(state) = state(features) {
            heard_most(state.most_generated, "before the first present", false);
        }
    }
    super::unlocker::route_most()
}

struct Generation {
    on: bool,
    generated: u32,
    most: Option<u32>,
    least_size: u32,
    refused: Option<(u32, u32)>,
    refused_at: Option<Instant>,
    tagged: bool,
    strikes: u32,
    kept: VecDeque<Arc<dyn Any + Send + Sync>>,
    status: u32,
    switches: u64,
    frames: u64,
    handed: u64,
    handed_all: u64,
    without_inputs: u64,
    without_camera: u64,
    read: u64,
    shown: u64,
    owed: u32,
    confirmed: super::confirmed::Tally,
}

impl Generation {
    const fn new() -> Generation {
        Generation {
            on: false,
            generated: 0,
            most: None,
            least_size: 0,
            refused: None,
            refused_at: None,
            tagged: false,
            strikes: 0,
            kept: VecDeque::new(),
            status: 0,
            switches: 0,
            frames: 0,
            handed: 0,
            handed_all: 0,
            without_inputs: 0,
            without_camera: 0,
            read: 0,
            shown: 0,
            owed: 0,
            confirmed: super::confirmed::Tally::new(),
        }
    }
}

static GENERATION: Mutex<Generation> = Mutex::new(Generation::new());

fn asked_count() -> u32 {
    if !super::unlocker::route_taken() {
        return 0;
    }
    match dlssfg::asked_for_streamline() {
        (Generator::Dlss, count) => count.min(super::unlocker::route_ceiling()),
        (Generator::Fsr, 0) | (Generator::Xess, _) => 0,
        (Generator::Fsr, _) => {
            static SAID: AtomicBool = AtomicBool::new(false);
            if !SAID.swap(true, Relaxed) {
                tracing::warn!(
                    "frame generation: FSR's frame generation is not run on Streamline's swap chain (DLSS frame \
                     generation on an RTX 20 or 30 is on): the title's frames are presented as they are"
                );
            }
            0
        }
    }
}

fn set_mode(features: &Features, mode: u32, generated: u32, buffers: [u32; 2]) -> i32 {
    let options = options::for_mode(mode, generated, buffers);
    let viewport = abi::Viewport::new(VIEWPORT);
    unsafe { (features.dlssg_set_options)(&viewport, &options) }
}

fn state(features: &Features) -> Option<abi::DlssgState> {
    let mut state = abi::DlssgState::new();
    let viewport = abi::Viewport::new(VIEWPORT);
    let result = unsafe { (features.dlssg_get_state)(&viewport, &mut state, std::ptr::null()) };
    let taken = recovery::accepted(result);
    if taken && result == abi::WARN_OUT_OF_VRAM {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!(
                "frame generation through Streamline: its state comes short of video memory (eWarnOutOfVRAM);                  read all the same, frame generation kept on (KELVAROQ_STREAMLINE_VRAM_WARNING, said once)"
            );
        }
    }
    taken.then_some(state)
}

fn say_switch(g: &mut Generation, line: std::fmt::Arguments) {
    g.switches += 1;
    if g.switches <= 32 {
        tracing::info!("frame generation through Streamline: {line}");
    }
}

fn switch_on(features: &Features, g: &mut Generation, asked: u32, buffers: [u32; 2]) -> bool {
    if g.most.is_none() {
        let state = state(features);
        let most = state.as_ref().map_or(1, |s| s.most_generated.max(1));
        if let Some(s) = &state {
            heard_most(s.most_generated, "as frame generation goes on", false);
        }
        let most = if most <= 1 { super::unlocker::route_ceiling() } else { most };
        g.most = Some(most);
        g.least_size = state.as_ref().map_or(0, |s| s.least_width_or_height);
        tracing::info!(
            "frame generation through Streamline: at most {most} generated to each frame on this card ({}x); the swap \
             chain's buffers at least {} wide and high",
            most + 1,
            g.least_size
        );
    }
    let count = asked.min(g.most.unwrap_or(1)).max(1);
    let target = recovery::count_to_ask(count, g.refused, g.refused_at, Instant::now(), recovery::retry_on());
    if target == 0 {
        return false;
    }
    if g.active_count(target) {
        return true;
    }
    if buffers[0].min(buffers[1]) < g.least_size {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                "frame generation through Streamline: the swap chain's buffers ({}x{}) are smaller than DLSS frame \
                 generation takes ({}): it stays off while they are",
                buffers[0],
                buffers[1],
                g.least_size
            );
        }
        return false;
    }
    let taken = |result: i32| result == abi::OK || result == abi::WARN_OUT_OF_VRAM;
    let mut result = set_mode(features, abi::DLSSG_ON, target, buffers);
    let mut given = target;
    if !taken(result) && target > 1 {
        tracing::warn!(
            "frame generation through Streamline: {target} generated to each frame refused ({}); 1 asked instead",
            abi::result_name(result)
        );
        given = 1;
        result = set_mode(features, abi::DLSSG_ON, 1, buffers);
    }
    if !taken(result) {
        static AGAIN: AtomicU64 = AtomicU64::new(0);
        if !g.refused.is_some_and(|(refused, _)| refused == count) {
            tracing::warn!(
                "frame generation through Streamline: refused ({}); the title's frames are presented as they are, the \
                 count asked again every {} s (KELVAROQ_STREAMLINE_RETRY) or once another is asked for",
                abi::result_name(result),
                recovery::RETRY_AFTER.as_secs()
            );
        } else if AGAIN.fetch_add(1, Relaxed) < 8 {
            tracing::warn!("frame generation through Streamline: asked again, refused again ({})", abi::result_name(result));
        }
        g.refused = Some((count, 0));
        g.refused_at = Some(Instant::now());
        return false;
    }
    if given == count {
        g.refused = None;
        g.refused_at = None;
    } else if given != target {
        g.refused = Some((count, given));
    }
    if result == abi::WARN_OUT_OF_VRAM {
        tracing::warn!("frame generation through Streamline: on, short of video memory (Streamline says so)");
    }
    if !g.on || g.generated != given {
        g.confirmed.clear();
    }
    g.on = true;
    g.generated = given;
    g.status = 0;
    g.owed = 0;
    ON.store(true, Relaxed);
    dlssfg::through_route(given);
    say_switch(g, format_args!("on, {given} generated to each frame ({}x)", given + 1));
    true
}

fn switch_off(features: &Features, g: &mut Generation, buffers: [u32; 2], why: &str) {
    let result = set_mode(features, abi::DLSSG_OFF, g.generated, buffers);
    g.on = false;
    g.tagged = false;
    g.owed = 0;
    g.confirmed.clear();
    super::confirmed::publish(None);
    ON.store(false, Relaxed);
    dlssfg::through_route(0);
    if recovery::accepted(result) {
        say_switch(g, format_args!("off ({why})"));
    } else {
        say_switch(g, format_args!("off ({why}); Streamline answered {}", abi::result_name(result)));
    }
}

fn constants(f: &dlssfg::Handed) -> abi::Constants {
    let flag = |b: bool| if b { abi::TRUE } else { abi::FALSE };
    let mut c = abi::Constants::new();
    c.view_to_clip = f.view_to_clip;
    c.clip_to_view = f.clip_to_view;
    c.clip_to_earlier_clip = f.clip_to_earlier;
    c.earlier_clip_to_clip = f.earlier_to_clip;
    c.jitter = f.jitter;
    c.vectors_scale = f.vectors_scale;
    let [right, up, forward, position] = f.axes;
    c.right = right;
    c.up = up;
    c.forward = forward;
    c.position = position;
    c.near = f.near;
    c.far = f.far;
    c.fov = f.fov;
    c.aspect = f.aspect;
    c.depth_inverted = flag(f.depth_inverted);
    c.camera_motion_included = abi::TRUE;
    c.vectors_3d = abi::FALSE;
    c.reset = flag(f.reset);
    c.vectors_jittered = flag(f.vectors_jittered);
    c
}

pub(crate) struct Shown {
    pub(crate) rect: [u32; 4],
    pub(crate) own: [u32; 2],
    pub(crate) hudless: Option<Arc<super::hudless::Picture>>,
}

fn hudless_fits(rect: [u32; 4], own: [u32; 2]) -> bool {
    rect[2..] == own[..]
}

fn hudless_given(shown: &Shown) -> Option<&ID3D12Resource> {
    shown.hudless.as_ref().filter(|_| hudless_fits(shown.rect, shown.own)).map(|p| &p.texture)
}

fn tags_of(
    depth: [u32; 2],
    vectors: [u32; 2],
    rect: [u32; 4],
    own: [u32; 2],
    hudless: bool,
) -> super::frame_tags::FrameTags<(u32, [u32; 4], bool)> {
    let whole = |size: [u32; 2]| [0, 0, size[0], size[1]];
    let mut tags = super::frame_tags::FrameTags::from([
        (abi::BUFFER_DEPTH, whole(depth), true),
        (abi::BUFFER_MOTION_VECTORS, whole(vectors), true),
        (abi::BUFFER_BACKBUFFER, rect, false),
    ]);
    if hudless && hudless_fits(rect, own) {
        tags.push((abi::BUFFER_HUDLESS, whole(own), true));
    }
    tags
}

fn tag_of(
    &(buffer, [left, top, width, height], given): &(u32, [u32; 4], bool),
    resource: *mut abi::Resource,
) -> abi::ResourceTag {
    let resource = if given { resource } else { std::ptr::null_mut() };
    abi::ResourceTag::new(resource, buffer, abi::Extent { top, left, width, height })
}

fn tag(sl: &Sl, token: *const abi::FrameToken, f: &dlssfg::Handed, shown: &Shown) -> i32 {
    let viewport = abi::Viewport::new(VIEWPORT);
    let hudless = hudless_given(shown);
    let planned = tags_of(f.depth_size, f.vectors_size, shown.rect, shown.own, hudless.is_some());
    let resource_of = |buffer: u32| match buffer {
        abi::BUFFER_DEPTH => abi::Resource::texture(f.depth.as_raw(), f.state),
        abi::BUFFER_MOTION_VECTORS => abi::Resource::texture(f.vectors.as_raw(), f.state),
        abi::BUFFER_HUDLESS => abi::Resource::texture(hudless.map_or(std::ptr::null_mut(), |t| t.as_raw()), super::hudless::REST.0 as u32),
        _ => abi::Resource::texture(std::ptr::null_mut(), 0),
    };
    if tags_in_place() {
        let mut resources: [abi::Resource; super::frame_tags::MOST] =
            std::array::from_fn(|k| resource_of(planned.get(k).map_or(u32::MAX, |t| t.0)));
        let at = resources.as_mut_ptr();
        let tags: [abi::ResourceTag; super::frame_tags::MOST] = std::array::from_fn(|k| {
            let resource = unsafe { at.add(k) };
            planned.get(k).map_or_else(
                || abi::ResourceTag::new(std::ptr::null_mut(), u32::MAX, abi::Extent::default()),
                |t| tag_of(t, resource),
            )
        });
        return unsafe { (sl.set_tag_for_frame)(token, &viewport, tags.as_ptr(), planned.len() as u32, std::ptr::null_mut()) };
    }
    let mut resources: Vec<abi::Resource> = planned.iter().map(|t| resource_of(t.0)).collect();
    let tags: Vec<abi::ResourceTag> = planned.iter().zip(resources.iter_mut()).map(|(t, r)| tag_of(t, std::ptr::from_mut(r))).collect();
    unsafe { (sl.set_tag_for_frame)(token, &viewport, tags.as_ptr(), tags.len() as u32, std::ptr::null_mut()) }
}

fn tags_in_place() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_FRAME_TAGS_IN_PLACE").is_none_or(|v| v != "0");
        tracing::info!(
            target: "kelvaroq_gpu::host",
            on,
            "frame generation: a frame's tags {} (KELVAROQ_FRAME_TAGS_IN_PLACE)",
            if on { "kept in place" } else { "made into vectors at each present" }
        );
        on
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Generate,
    Off,
    GiveUp,
}

fn struck(strikes: &mut u32, missed: bool, refused: bool) -> Step {
    *strikes += u32::from(missed) + u32::from(refused);
    if *strikes >= STRIKES {
        Step::GiveUp
    } else if refused {
        Step::Off
    } else {
        Step::Generate
    }
}

fn give_up(
    features: &Features,
    g: &mut Generation,
    buffers: [u32; 2],
    why: String,
    code: Option<i32>,
) {
    if g.on {
        switch_off(features, g, buffers, "given up for the run");
    }
    g.tagged = false;
    GAVE_UP.store(true, Release);
    tracing::error!(
        "frame generation through Streamline: given up for the run: {why}; DLSS frame generation is off, FSR's takes \
         over where no generator was named"
    );
    super::unlocker::route_failed("streamline_gave_up", format!("Streamline: {why}"), code);
    *held(&WHY_NOT) = Some(why);
}

pub(crate) fn before_present(frame: u64, buffers: [u32; 2], trace: &mut super::trace::Frame, shown: Shown) {
    if !live() {
        return;
    }
    let (Some(sl), Some(features)) = (SL.get(), FEATURES.get()) else { return };
    let _zone = kelvaroq_tracy::zone!("frame generation through Streamline: the frame handed over");
    let mut g = held(&GENERATION);
    g.frames += 1;
    let count = asked_count();
    let missed = MISSED.swap(0, Relaxed) > 0 && g.on && g.tagged;
    let anew = !(g.on && g.tagged);
    let taken = dlssfg::handed(anew);
    trace.proxy("Streamline", &taken);
    if count == 0 {
        trace.note(|d| d.decision = "bypass");
        if g.on {
            switch_off(features, &mut g, buffers, "not asked for");
        }
        g.refused = None;
        g.refused_at = None;
        return;
    }
    if missed && struck(&mut g.strikes, true, false) == Step::GiveUp {
        trace.note(|d| d.decision = "missing_tags");
        give_up(
            features,
            &mut g,
            buffers,
            format!("it found no tag or no constants of a frame handed over, {STRIKES} times"),
            None,
        );
        return;
    }
    let token = if frame == 0 { None } else { token(sl, frame) };
    let Some(token) = token else {
        trace.note(|d| d.decision = "no_token");
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::warn!(
                frame,
                "frame generation through Streamline: a present has no frame number of Reflex's (the low latency mode \
                 refused?): no frame is generated toward it (said once)"
            );
        }
        if g.on {
            switch_off(features, &mut g, buffers, "no frame number of Reflex's");
        }
        return;
    };
    let inputs = match taken {
        Ok(f) if !trace.read_now => Some(f),
        Ok(_) => None,
        Err(dlssfg::NoFrame::Inputs) => {
            g.without_inputs += 1;
            None
        }
        Err(dlssfg::NoFrame::Camera) => {
            g.without_camera += 1;
            None
        }
    };
    let Some(f) = inputs else {
        if g.on {
            switch_off(features, &mut g, buffers, "a present without the frame's inputs: none is generated toward it");
        }
        return;
    };
    if !switch_on(features, &mut g, count, buffers) {
        trace.note(|d| d.decision = "count_refused");
        if g.on {
            switch_off(features, &mut g, buffers, "the count asked for was refused");
        }
        return;
    }
    let constants = constants(&f);
    let viewport = abi::Viewport::new(VIEWPORT);
    let set = unsafe { (sl.set_constants)(&constants, token, &viewport) };
    let tagged = tag(sl, token, &f, &shown);
    trace.note(|d| d.hudless = hudless_given(&shown).is_some());
    let code = recovery::frame_error(set, tagged);
    let refused = code.is_some();
    trace.note(|d| d.decision = if refused { "tags_refused" } else { "handed" });
    if refused {
        static SAID: AtomicU64 = AtomicU64::new(0);
        if SAID.fetch_add(1, Relaxed) < 8 {
            tracing::warn!(
                frame,
                "frame generation through Streamline: the frame's constants {} and tags {}: off for this present (said 8 \
                 times at most)",
                abi::result_name(set),
                abi::result_name(tagged)
            );
        }
    }
    match struck(&mut g.strikes, false, refused) {
        Step::GiveUp => {
            let last = code.map_or_else(String::new, |c| {
                format!("; the last {} ({c})", abi::result_name(c))
            });
            give_up(
                features,
                &mut g,
                buffers,
                format!("it refused a frame's constants or tags ({STRIKES} strikes{last})"),
                code,
            );
            return;
        }
        Step::Off => {
            switch_off(features, &mut g, buffers, "the frame's constants or tags refused");
            return;
        }
        Step::Generate => {}
    }
    g.tagged = true;
    g.handed += 1;
    g.handed_all += 1;
    let keep: Arc<dyn Any + Send + Sync> = Arc::new((f.keep, shown.hudless));
    hold(&mut g.kept, keep, window(self::buffers().unwrap_or(BUFFERS)), crate::host::retire);
    if given_up_for_the_test(g.handed_all, give_up_after()) {
        let why = format!("asked after {} frames handed over (KELVAROQ_STREAMLINE_GIVE_UP_AFTER, a card test)", g.handed_all);
        give_up(features, &mut g, buffers, why, None);
    }
}

pub(crate) fn after_present(shown: bool, trace: &mut super::trace::Frame) {
    if !live() {
        return;
    }
    let Some(features) = FEATURES.get() else { return };
    let mut g = held(&GENERATION);
    if !g.on {
        return;
    }
    let Some(state) = state(features) else { return };
    trace.note(|d| d.provider = Some((i64::from(state.status), state.presented)));
    g.read += 1;
    g.shown += u64::from(state.presented);
    crate::overlay::presents::provider(state.presented);
    if state.most_generated != 0 && g.most != Some(state.most_generated) {
        g.most = Some(state.most_generated);
        heard_most(state.most_generated, "after a present", true);
    }
    if shown {
        let more = shown_more(&mut g.owed, state.presented);
        if more > 0 {
            crate::overlay::presents::generated(more);
        }
        g.confirmed.push(more);
        super::confirmed::publish(Some(&g.confirmed));
    }
    if state.status != g.status {
        g.status = state.status;
        if state.status == 0 {
            tracing::info!("frame generation through Streamline: its status is good again");
        } else {
            tracing::warn!(
                status = format_args!("{:#x}", state.status),
                "frame generation through Streamline: no frame is generated: {}",
                abi::dlssg_status_words(state.status)
            );
        }
    }
}

const OWED_MOST: u32 = 8;

pub(super) fn shown_more(owed: &mut u32, presented: u32) -> u32 {
    let counted = 1 + *owed;
    if presented >= counted {
        *owed = 0;
        presented - counted
    } else {
        *owed = (counted - presented).min(OWED_MOST);
        0
    }
}

pub(crate) fn swap_chain_changing() {
    if !live() {
        return;
    }
    let Some(features) = FEATURES.get() else { return };
    let mut g = held(&GENERATION);
    if g.on {
        switch_off(features, &mut g, [0, 0], "the swap chain's buffers are made again");
    }
    g.tagged = false;
}

pub(crate) fn line() {
    if !asked() {
        return;
    }
    if !live() {
        static SAID: AtomicU64 = AtomicU64::new(0);
        if SAID.fetch_add(1, Relaxed).is_multiple_of(12) {
            let why = held(&WHY_NOT).clone().unwrap_or_else(|| "not started yet".to_owned());
            tracing::info!(target: "kelvaroq_gpu::host", "frame generation through Streamline: not taken ({why})");
        }
        return;
    }
    let mut g = held(&GENERATION);
    let mode = if g.on { format!("on, {} generated to each frame ({}x)", g.generated, g.generated + 1) } else { "off".to_owned() };
    let confirmed = g.confirmed.hundredths().map_or_else(|| "none".to_owned(), |n| format!("{:.2}", f64::from(n) / 100.0));
    let per = if g.read > 0 { g.shown as f64 / g.read as f64 } else { 0.0 };
    let status = if g.status == 0 { "good".to_owned() } else { abi::dlssg_status_words(g.status) };
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "frame generation through Streamline: {mode}; of {} title frames, {} handed over, {} without inputs, {} \
         without a camera; {per:.2} pictures shown per title frame while on ({:.2} generated; {confirmed} confirmed \
         per title frame shown over the last {} shown); Streamline's most {} on this card, the route's {}; status \
         {status}; {} switches on or off and {} strikes since the start",
        g.frames,
        g.handed,
        g.without_inputs,
        g.without_camera,
        (per - 1.0).max(0.0),
        super::confirmed::WINDOW,
        super::unlocker::route_said().map_or_else(|| "not said".to_owned(), |n| n.to_string()),
        super::unlocker::route_most(),
        g.switches,
        g.strikes,
    );
    g.frames = 0;
    g.handed = 0;
    g.without_inputs = 0;
    g.without_camera = 0;
    g.read = 0;
    g.shown = 0;
    drop(g);
    latency_line();
}

fn latency_line() {
    let Some((_, features)) = reflex() else { return };
    let mut state = abi::ReflexState::new();
    if unsafe { (features.reflex_get_state)(&mut *state) } != abi::OK || !state.latency_report_available {
        return;
    }
    let frames: Vec<(u64, u32)> = state
        .reports
        .iter()
        .filter(|r| r.frame != 0 && r.simulation_start != 0 && r.gpu_end > r.simulation_start)
        .map(|r| (r.gpu_end - r.simulation_start, r.gpu_active_us))
        .collect();
    if frames.is_empty() {
        return;
    }
    let n = frames.len() as f64;
    let mean = frames.iter().map(|f| f.0 as f64).sum::<f64>() / n / 1e3;
    let worst = frames.iter().map(|f| f.0).max().unwrap_or(0) as f64 / 1e3;
    let active = frames.iter().map(|f| f64::from(f.1)).sum::<f64>() / n / 1e3;
    tracing::info!(
        target: "kelvaroq_gpu::host",
        "frame generation through Streamline: latency over the driver's last {} frames, simulation start to the card's \
         end {mean:.1} ms (worst {worst:.1}); the card active {active:.1} ms a frame",
        frames.len()
    );
}

#[cfg(test)]
pub(super) fn test_motion(f: &dlssfg::Handed) -> ([[f32; 4]; 4], [[f32; 4]; 4], bool) {
    let c = constants(f);
    (c.clip_to_earlier_clip, c.earlier_clip_to_clip, c.reset == abi::TRUE)
}
