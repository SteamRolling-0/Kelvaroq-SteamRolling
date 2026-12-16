// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

pub(crate) mod compat;
pub mod processors;

pub(crate) fn sha256(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut out = [0u8; 32];
    let len = u32::try_from(bytes.len()).ok()?;
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            std::ptr::null(),
            0,
            bytes.as_ptr(),
            len,
            out.as_mut_ptr(),
            32,
        )
    };
    (status == 0).then(|| out.iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Clone, Debug)]
pub struct Unsupported {
    pub summary: String,
    pub detail: String,
}

const INVALID_REDIST: i32 = 0x887E_0003_u32 as i32;

static REQUIREMENTS: OnceLock<Result<(), Unsupported>> = OnceLock::new();

pub fn verdict() -> Option<&'static Result<(), Unsupported>> {
    REQUIREMENTS.get()
}

pub fn device_made() -> bool {
    crate::host::made().is_some()
}

pub fn requirements() -> Result<(), Unsupported> {
    REQUIREMENTS
        .get_or_init(|| {
            let found = windows_build().and_then(|()| graphics());
            match &found {
                Ok(()) => {
                    tracing::info!(
                        "platform: this PC has what the engine requires (a D3D12 device with enhanced barriers, shader \
                         model 6.6 and resource binding tier 3; {})",
                        agility().said()
                    );
                    crate::host::log_capabilities();
                }
                Err(why) => tracing::error!(detail = %why.detail, "platform: unsupported: {}", why.summary),
            }
            found
        })
        .clone()
}

fn windows_build() -> Result<(), Unsupported> {
    let w = windows();
    if w.supported() {
        return Ok(());
    }
    Err(Unsupported {
        summary: too_old(w),
        detail: format!(
            "this PC: {} (edition {}); the engine needs build {MINIMUM} or newer{}",
            w.label(),
            if w.edition.is_empty() { "unknown" } else { &w.edition },
            if w.simulated { " (the build simulated: KELVAROQ_TEST_WINDOWS_BUILD)" } else { "" }
        ),
    })
}

fn too_old(w: &Windows) -> String {
    let (first, what) = match w.build {
        b @ (19041 | 19042) => (format!("{b}.{MINIMUM_REVISION}"), "update"),
        _ => (MINIMUM.to_owned(), "build"),
    };
    format!(
        "{} build {}.{} is below {first}, the first {what} the engine runs on: install the latest Windows updates.",
        w.name(),
        w.build,
        w.revision
    )
}

fn graphics() -> Result<(), Unsupported> {
    let Some(host) = crate::host::host() else {
        let (code, text) = crate::host::host_error().cloned().unwrap_or_else(|| (0, "not made".to_owned()));
        let agility = agility();
        let detail = format!("host device: none ({text}; HRESULT {:#010x}); {}", code as u32, agility.said());
        let summary = if code == INVALID_REDIST || !agility.loaded {
            "The engine's Direct3D 12 runtime (its D3D12 folder) could not be used: it needs the D3D12 folder \
             beside the engine and the latest Windows updates."
        } else if text.contains("enhanced barriers") {
            "The graphics driver does not offer D3D12 enhanced barriers, which the engine requires: update the \
             graphics driver (an older graphics card may not have them)."
        } else {
            "No Direct3D 12 device (feature level 12_0) could be made on this graphics card: update the graphics \
             driver (an older graphics card may not have one)."
        };
        return Err(Unsupported { summary: summary.to_owned(), detail });
    };
    let device = &host.device;
    if !shader_model_6_6(device) {
        return Err(Unsupported {
            summary: "The graphics driver does not offer shader model 6.6, which the engine requires: update the \
                      graphics driver."
                .to_owned(),
            detail: format!("D3D12_FEATURE_SHADER_MODEL below 6.6; {}", agility().said()),
        });
    }
    if !binding_tier_3(device) {
        return Err(Unsupported {
            summary: "The graphics card does not offer D3D12 resource binding tier 3, which the engine requires."
                .to_owned(),
            detail: "D3D12_OPTIONS.ResourceBindingTier below tier 3".to_owned(),
        });
    }
    Ok(())
}

pub(crate) fn shader_model_6_6(device: &ID3D12Device) -> bool {
    let mut model = D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: D3D_SHADER_MODEL_6_6 };
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_SHADER_MODEL, (&raw mut model).cast(), size_of_val(&model) as u32)
    };
    asked.is_ok() && model.HighestShaderModel.0 >= D3D_SHADER_MODEL_6_6.0
}

pub(crate) fn binding_tier_3(device: &ID3D12Device) -> bool {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS, (&raw mut options).cast(), size_of_val(&options) as u32)
    };
    asked.is_ok() && options.ResourceBindingTier.0 >= D3D12_RESOURCE_BINDING_TIER_3.0
}

#[derive(Clone, Debug)]
pub struct Agility {
    pub requested: Option<u32>,
    pub path: Option<String>,
    pub loaded: bool,
}

impl Agility {
    fn said(&self) -> String {
        let asked = self.requested.map_or_else(|| "none asked for".to_owned(), |v| format!("version {v} asked for"));
        match (&self.path, self.loaded) {
            (Some(path), true) => format!("the Agility SDK's runtime ({asked}) from the engine's D3D12 folder ({path})"),
            (Some(path), false) => format!("the Agility SDK's runtime ({asked}) not used: D3D12 loaded {path}"),
            (None, _) => format!("the Agility SDK's runtime ({asked}) not loaded"),
        }
    }
}

pub fn agility() -> Agility {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW, GetProcAddress};
    let requested = unsafe {
        let exe = GetModuleHandleW(std::ptr::null());
        if exe.is_null() {
            None
        } else {
            GetProcAddress(exe, c"D3D12SDKVersion".as_ptr().cast()).map(|at| (at as usize as *const u32).read())
        }
    };
    let path = unsafe {
        let module = GetModuleHandleW(windows_sys::core::w!("D3D12Core.dll"));
        if module.is_null() {
            None
        } else {
            let mut buffer = vec![0u16; 1024];
            let n = GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) as usize;
            (n > 0 && n < buffer.len()).then(|| String::from_utf16_lossy(&buffer[..n]))
        }
    };
    let ours = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|dir| dir.join("D3D12")));
    let loaded = match (&path, &ours) {
        (Some(path), Some(ours)) => {
            let path = path.replace("\\.\\", "\\");
            Path::new(&path)
                .parent()
                .is_some_and(|dir| dir.to_string_lossy().eq_ignore_ascii_case(&ours.to_string_lossy()))
        }
        _ => false,
    };
    Agility { requested, path, loaded }
}

pub const MINIMUM: &str = "19041.789";
pub const MINIMUM_BUILD: u32 = 19041;
pub const MINIMUM_REVISION: u32 = 789;

pub fn build_supported(build: u32, revision: u32) -> bool {
    match build {
        b if b < MINIMUM_BUILD => false,
        19041 | 19042 => revision >= MINIMUM_REVISION,
        _ => true,
    }
}

pub fn n_edition(edition: &str) -> bool {
    edition.ends_with('N')
}

#[derive(Clone, Debug, Default)]
pub struct Windows {
    pub major: u32,
    pub minor: u32,
    pub build: u32,
    pub revision: u32,
    pub release: String,
    pub edition: String,
    pub server: bool,
    pub known: bool,
    pub simulated: bool,
}

impl Windows {
    pub fn supported(&self) -> bool {
        !self.known || build_supported(self.build, self.revision)
    }

    pub fn windows11(&self) -> bool {
        self.known && self.major == 10 && self.build >= 22_000 && !self.server
    }

    pub fn n_edition(&self) -> bool {
        n_edition(&self.edition)
    }

    pub fn name(&self) -> String {
        match (self.major, self.build, self.server) {
            (10, _, true) => "Windows Server".to_owned(),
            (10, b, _) if b >= 22_000 => "Windows 11".to_owned(),
            (10, _, _) => "Windows 10".to_owned(),
            (major, _, _) => format!("Windows {major}.{}", self.minor),
        }
    }

    pub fn label(&self) -> String {
        if !self.known {
            return String::new();
        }
        let name = self.name();
        let release = if self.release.is_empty() { String::new() } else { format!(" {}", self.release) };
        let revision = if self.revision == 0 { String::new() } else { format!(".{}", self.revision) };
        format!("{name}{release} \u{B7} {}{revision}", self.build)
    }
}

pub fn windows() -> &'static Windows {
    static FOUND: OnceLock<Windows> = OnceLock::new();
    FOUND.get_or_init(|| {
        let mut w = read_windows();
        if let Some((build, revision)) = simulated_build() {
            tracing::warn!(
                build,
                revision,
                truly = %w.label(),
                "platform: KELVAROQ_TEST_WINDOWS_BUILD: this Windows build simulated (harness)"
            );
            (w.build, w.revision, w.release, w.simulated) = (build, revision, String::new(), true);
        }
        tracing::info!(
            supported = w.supported(),
            edition = %w.edition,
            "platform: {} (the engine needs build {MINIMUM} or newer)",
            w.label()
        );
        w
    })
}

fn simulated_build() -> Option<(u32, u32)> {
    let text = std::env::var("KELVAROQ_TEST_WINDOWS_BUILD").ok()?;
    let text = text.trim();
    let (build, revision) = text.split_once('.').unwrap_or((text, "0"));
    Some((build.parse().ok()?, revision.parse().ok()?))
}

fn read_windows() -> Windows {
    #[repr(C)]
    struct Version {
        _size: u32,
        major: u32,
        minor: u32,
        build: u32,
        _platform: u32,
        _service_pack: [u16; 128],
        _service_pack_major: u16,
        _service_pack_minor: u16,
        _suites: u16,
        product: u8,
        _reserved: u8,
    }
    type Get = unsafe extern "system" fn(*mut Version) -> i32;
    let mut v = Version {
        _size: size_of::<Version>() as u32,
        major: 0,
        minor: 0,
        build: 0,
        _platform: 0,
        _service_pack: [0; 128],
        _service_pack_major: 0,
        _service_pack_minor: 0,
        _suites: 0,
        product: 0,
        _reserved: 0,
    };
    let known = unsafe { proc_address("ntdll.dll", c"RtlGetVersion").map(|f| std::mem::transmute::<*const c_void, Get>(f)) }
        .is_some_and(|get| unsafe { get(&mut v) } >= 0);
    if !known {
        return Windows::default();
    }
    let current = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    let text = |name: &str| match registry(current, name, true) {
        Some(RegValue::Text(t)) => t.trim().to_owned(),
        _ => String::new(),
    };
    let release = Some(text("DisplayVersion")).filter(|t| !t.is_empty()).unwrap_or_else(|| text("ReleaseId"));
    let revision = match registry(current, "UBR", false) {
        Some(RegValue::Number(n)) => n,
        _ => 0,
    };
    Windows {
        major: v.major,
        minor: v.minor,
        build: v.build,
        revision,
        release,
        edition: text("EditionID"),
        server: v.product > 1,
        known,
        simulated: false,
    }
}

pub const SINCE: [(&str, u32); 1] = [("gpu_upload_heap", 26080)];

pub fn missing() -> Vec<(&'static str, u32)> {
    let w = windows();
    SINCE.iter().copied().filter(|&(_, since)| w.known && w.build < since).collect()
}

static MISSING_IMPORTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn note_missing_import(dll: &str, symbol: &str) {
    let entry = format!("{dll}!{symbol}");
    let mut list = MISSING_IMPORTS.lock().unwrap_or_else(|e| e.into_inner());
    if !list.contains(&entry) {
        list.push(entry);
    }
}

pub fn missing_imports() -> Vec<String> {
    MISSING_IMPORTS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn media_foundation() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| unsafe { proc_address("mfplat.dll", c"MFStartup") }.is_some())
}

pub fn checks() -> Vec<(&'static str, bool)> {
    static FOUND: OnceLock<Vec<(&'static str, bool)>> = OnceLock::new();
    if let Some(found) = FOUND.get() {
        return found.clone();
    }
    let found = gather_checks();
    if device_made() {
        let _ = FOUND.set(found.clone());
    }
    found
}

fn gather_checks() -> Vec<(&'static str, bool)> {
    let device = crate::host::made().map(|host| &host.device);
    let on = |check: fn(&ID3D12Device) -> bool| device.is_some_and(check);
    vec![
        ("placeholder_memory", placeholder_memory()),
        ("d3d12_device", device.is_some()),
        ("enhanced_barriers", device.is_some()),
        ("shader_model_6_6", on(shader_model_6_6)),
        ("resource_binding_tier_3", on(binding_tier_3)),
        ("gpu_upload_heap", on(gpu_upload_heap)),
        ("heap_from_address", on(|d| d.cast::<ID3D12Device13>().is_ok())),
        ("byte_offset_views", on(crate::textures::views::byte_offset::available)),
        ("raytracing_1_1", on(raytracing_1_1)),
        ("mesh_shaders", on(mesh_shaders)),
        ("tiled_resources", on(tiled_resources)),
        ("tearing", tearing()),
        ("hags", hags().is_some_and(|h| h.enabled)),
        ("media_foundation", media_foundation()),
    ]
}

fn placeholder_memory() -> bool {
    [c"VirtualAlloc2", c"MapViewOfFile3", c"UnmapViewOfFile2"]
        .iter()
        .all(|name| unsafe { proc_address("kernelbase.dll", name) }.is_some())
}

fn gpu_upload_heap(device: &ID3D12Device) -> bool {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS16::default();
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS16, (&raw mut options).cast(), size_of_val(&options) as u32)
    };
    asked.is_ok() && options.GPUUploadHeapSupported.as_bool()
}

fn raytracing_1_1(device: &ID3D12Device) -> bool {
    crate::raytracing::absent::device_tier(device) >= D3D12_RAYTRACING_TIER_1_1.0
}

fn mesh_shaders(device: &ID3D12Device) -> bool {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS7::default();
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS7, (&raw mut options).cast(), size_of_val(&options) as u32)
    };
    asked.is_ok() && options.MeshShaderTier != D3D12_MESH_SHADER_TIER_NOT_SUPPORTED && shader_model_6_6(device)
}

fn tiled_resources(device: &ID3D12Device) -> bool {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS, (&raw mut options).cast(), size_of_val(&options) as u32)
    };
    asked.is_ok() && options.TiledResourcesTier.0 >= D3D12_TILED_RESOURCES_TIER_1.0
}

fn tearing() -> bool {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIFactory2,
    };
    unsafe { CreateDXGIFactory2::<IDXGIFactory2>(DXGI_CREATE_FACTORY_FLAGS(0)) }
        .is_ok_and(|factory| supports_tearing(&factory))
}

pub(crate) fn supports_tearing(factory: &windows::Win32::Graphics::Dxgi::IDXGIFactory2) -> bool {
    use windows::Win32::Graphics::Dxgi::{DXGI_FEATURE_PRESENT_ALLOW_TEARING, IDXGIFactory5};
    let mut allowed = windows::core::BOOL(0);
    let asked = unsafe {
        factory.cast::<IDXGIFactory5>().and_then(|factory| {
            factory.CheckFeatureSupport(
                DXGI_FEATURE_PRESENT_ALLOW_TEARING,
                (&raw mut allowed).cast(),
                size_of_val(&allowed) as u32,
            )
        })
    };
    asked.is_ok() && allowed.as_bool()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hags {
    pub supported: bool,
    pub enabled: bool,
}

pub fn hags() -> Option<Hags> {
    static FOUND: OnceLock<Option<Hags>> = OnceLock::new();
    if let Some(found) = FOUND.get() {
        return *found;
    }
    let host = crate::host::made()?;
    *FOUND.get_or_init(|| {
        let luid = unsafe { host.device.GetAdapterLuid() };
        let found = query_hags(luid.LowPart, luid.HighPart);
        match found {
            Some(h) => tracing::info!(
                supported = h.supported,
                enabled = h.enabled,
                "platform: hardware-accelerated GPU scheduling (HAGS) on the card"
            ),
            None => tracing::warn!("platform: hardware-accelerated GPU scheduling (HAGS) not known: the card's adapter could not be opened"),
        }
        found
    })
}

fn query_hags(low: u32, high: i32) -> Option<Hags> {
    #[repr(C)]
    struct OpenFromLuid {
        low: u32,
        high: i32,
        adapter: u32,
    }
    #[repr(C)]
    struct QueryInfo {
        adapter: u32,
        kind: i32,
        data: *mut c_void,
        size: u32,
    }
    type Open = unsafe extern "system" fn(*mut OpenFromLuid) -> i32;
    type Query = unsafe extern "system" fn(*const QueryInfo) -> i32;
    type Close = unsafe extern "system" fn(*const u32) -> i32;
    const WDDM_2_7_CAPS: i32 = 70;
    let (open, query, close) = unsafe {
        (
            std::mem::transmute::<*const c_void, Open>(proc_address("gdi32.dll", c"D3DKMTOpenAdapterFromLuid")?),
            std::mem::transmute::<*const c_void, Query>(proc_address("gdi32.dll", c"D3DKMTQueryAdapterInfo")?),
            std::mem::transmute::<*const c_void, Close>(proc_address("gdi32.dll", c"D3DKMTCloseAdapter")?),
        )
    };
    let mut opened = OpenFromLuid { low, high, adapter: 0 };
    if unsafe { open(&mut opened) } < 0 {
        return None;
    }
    let mut caps = 0u32;
    let info = QueryInfo { adapter: opened.adapter, kind: WDDM_2_7_CAPS, data: (&raw mut caps).cast(), size: size_of::<u32>() as u32 };
    let asked = unsafe { query(&info) };
    unsafe { close(&opened.adapter) };
    Some(if asked < 0 {
        Hags { supported: false, enabled: false }
    } else {
        Hags { supported: caps & 1 != 0, enabled: caps & 2 != 0 }
    })
}

/// # Safety
///
/// The caller gives the function its true type.
pub(crate) unsafe fn proc_address(library: &str, name: &std::ffi::CStr) -> Option<*const c_void> {
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    let wide: Vec<u16> = library.encode_utf16().chain([0]).collect();
    unsafe {
        let mut module = GetModuleHandleW(wide.as_ptr());
        if module.is_null() {
            module = LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        }
        if module.is_null() {
            return None;
        }
        GetProcAddress(module, name.as_ptr().cast()).map(|f| f as *const c_void)
    }
}

enum RegValue {
    Number(u32),
    Text(String),
}

fn registry(key: &str, value: &str, text: bool) -> Option<RegValue> {
    type Get = unsafe extern "system" fn(isize, *const u16, *const u16, u32, *mut u32, *mut c_void, *mut u32) -> i32;
    let get =
        unsafe { proc_address("advapi32.dll", c"RegGetValueW").map(|f| std::mem::transmute::<*const c_void, Get>(f))? };
    const HKEY_LOCAL_MACHINE: isize = 0x8000_0002u32 as i32 as isize;
    let (key, value): (Vec<u16>, Vec<u16>) =
        (key.encode_utf16().chain([0]).collect(), value.encode_utf16().chain([0]).collect());
    if text {
        let mut buffer = [0u16; 128];
        let mut size = size_of_val(&buffer) as u32;
        let status = unsafe {
            get(HKEY_LOCAL_MACHINE, key.as_ptr(), value.as_ptr(), 0x2, std::ptr::null_mut(), buffer.as_mut_ptr().cast(), &mut size)
        };
        let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        (status == 0).then(|| RegValue::Text(String::from_utf16_lossy(&buffer[..len])))
    } else {
        let mut number = 0u32;
        let mut size = 4u32;
        let status = unsafe {
            get(HKEY_LOCAL_MACHINE, key.as_ptr(), value.as_ptr(), 0x10, std::ptr::null_mut(), (&raw mut number).cast(), &mut size)
        };
        (status == 0).then_some(RegValue::Number(number))
    }
}
