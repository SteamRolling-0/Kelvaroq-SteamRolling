// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

use super::dlssfg::{self, Generator};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Multiplier {
    X2,
    X3,
    X4,
    X5,
    X6,
    X8,
    Dynamic,
}

impl Multiplier {
    pub const ALL: [Multiplier; 7] = [
        Multiplier::X2,
        Multiplier::X3,
        Multiplier::X4,
        Multiplier::X5,
        Multiplier::X6,
        Multiplier::X8,
        Multiplier::Dynamic,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Multiplier::X2 => "2x",
            Multiplier::X3 => "3x",
            Multiplier::X4 => "4x",
            Multiplier::X5 => "5x",
            Multiplier::X6 => "6x",
            Multiplier::X8 => "8x",
            Multiplier::Dynamic => "dynamic",
        }
    }

    pub fn of_word(word: &str) -> Option<Multiplier> {
        Multiplier::ALL.into_iter().find(|m| m.word().eq_ignore_ascii_case(word.trim()))
    }

    pub fn generated(self) -> u32 {
        match self {
            Multiplier::X2 => 1,
            Multiplier::X3 => 2,
            Multiplier::X4 => 3,
            Multiplier::X5 => 4,
            Multiplier::X6 => 5,
            Multiplier::X8 => 7,
            Multiplier::Dynamic => dlssfg::DYNAMIC,
        }
    }

    pub fn of_generated(n: u32) -> Option<Multiplier> {
        Multiplier::ALL.into_iter().find(|m| m.generated() == n)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Missing(String),
    Beyond { most: u32 },
    DynamicNeedsMore,
    DynamicNotUnlocked,
}

impl Refusal {
    pub fn text(&self, generator: Generator) -> String {
        match self {
            Refusal::Missing(why) => why.clone(),
            Refusal::Beyond { most } => format!("{} offers at most {}x on this card", generator.name(), most + 1),
            Refusal::DynamicNeedsMore => format!("dynamic needs 3x or more, and {} offers 2x on this card", generator.name()),
            Refusal::DynamicNotUnlocked => "dynamic is not offered through MFG Unlocker".to_owned(),
        }
    }
}

pub fn accepts(generator: Generator, m: Multiplier) -> Result<(), Refusal> {
    let most = dlssfg::offered_by(generator).map_err(Refusal::Missing)?;
    match m {
        Multiplier::Dynamic if most < 2 => Err(Refusal::DynamicNeedsMore),
        Multiplier::Dynamic
            if generator == Generator::Dlss
                && (super::unlocker::lifts(dlssfg::ngx_most().max(1)) || super::streamline::handed()) =>
        {
            Err(Refusal::DynamicNotUnlocked)
        }
        Multiplier::Dynamic => Ok(()),
        m if m.generated() > most => Err(Refusal::Beyond { most }),
        _ => Ok(()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Rtx50,
    Rtx40,
    Rtx30,
    Rtx20,
    OtherNvidia,
    Amd,
    Intel,
    Unknown,
}

impl Tier {
    pub fn word(self) -> &'static str {
        match self {
            Tier::Rtx50 => "rtx50",
            Tier::Rtx40 => "rtx40",
            Tier::Rtx30 => "rtx30",
            Tier::Rtx20 => "rtx20",
            Tier::OtherNvidia => "nvidia",
            Tier::Amd => "amd",
            Tier::Intel => "intel",
            Tier::Unknown => "unknown",
        }
    }

    fn below_rtx50(self) -> bool {
        matches!(self, Tier::Rtx40 | Tier::Rtx30 | Tier::Rtx20)
    }
}

fn adapter() -> Option<(u32, u64)> {
    static FOUND: OnceLock<Option<(u32, u64)>> = OnceLock::new();
    *FOUND.get_or_init(|| {
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4};
        let host = crate::host::host()?;
        let desc = unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
            let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(host.device.GetAdapterLuid()).ok()?;
            adapter.GetDesc1().ok()?
        };
        Some((desc.VendorId, desc.DedicatedVideoMemory as u64 >> 20))
    })
}

pub fn video_memory_mb() -> Option<u64> {
    adapter().map(|(_, mb)| mb)
}

pub fn tier() -> Tier {
    static FOUND: OnceLock<Tier> = OnceLock::new();
    *FOUND.get_or_init(|| {
        let luid = crate::host::host().map(|host| {
            unsafe { host.device.GetAdapterLuid() }
        });
        let tier = family_of(adapter().map(|(vendor, _)| vendor), luid);
        if matches!(adapter(), Some((0x10DE, _))) {
            tracing::info!(tier = tier.word(), "frame generation: the card's family");
        }
        tier
    })
}

pub fn tier_before_device() -> Tier {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIFactory4};
    let Some(luid) = crate::host::adapter::device_luid() else { return Tier::Unknown };
    let vendor = unsafe {
        CreateDXGIFactory2::<IDXGIFactory4>(DXGI_CREATE_FACTORY_FLAGS(0))
            .and_then(|factory| factory.EnumAdapterByLuid::<IDXGIAdapter1>(luid))
            .and_then(|adapter| adapter.GetDesc1())
            .ok()
            .map(|desc| desc.VendorId)
    };
    family_of(vendor, Some(luid))
}

fn family_of(vendor: Option<u32>, luid: Option<windows::Win32::Foundation::LUID>) -> Tier {
    match vendor {
        Some(0x10DE) => match luid.ok_or_else(|| "no adapter".to_owned()).and_then(nvidia_architecture) {
            Ok(a) => tier_of_architecture(a),
            Err(why) => {
                tracing::warn!("frame generation: the card's architecture is not known ({why})");
                Tier::OtherNvidia
            }
        },
        Some(0x1002) => Tier::Amd,
        Some(0x8086) => Tier::Intel,
        _ => Tier::Unknown,
    }
}

fn tier_of_architecture(architecture: u32) -> Tier {
    match architecture {
        a if a >= 0x1A0 => Tier::Rtx50,
        0x190 => Tier::Rtx40,
        0x170 => Tier::Rtx30,
        0x160 => Tier::Rtx20,
        _ => Tier::OtherNvidia,
    }
}

const NVAPI_INITIALIZE: u32 = 0x0150_E828;
const NVAPI_ENUM_PHYSICAL_GPUS: u32 = 0xE5AC_921F;
const NVAPI_GPU_GET_ARCH_INFO: u32 = 0xD826_5D24;
const NVAPI_LOGICAL_FROM_PHYSICAL: u32 = 0xADD6_04D1;
const NVAPI_GET_LOGICAL_GPU_INFO: u32 = 0x842B_066E;

#[repr(C)]
struct ArchInfo {
    version: u32,
    architecture: u32,
    implementation: u32,
    revision: u32,
}

#[repr(C)]
struct LogicalGpu {
    version: u32,
    adapter_luid: *mut windows::Win32::Foundation::LUID,
    physical_count: u32,
    physical: [*mut std::ffi::c_void; 64],
    reserved: [u32; 8],
}

const _: () = assert!(size_of::<ArchInfo>() == 16 && size_of::<LogicalGpu>() == 568);

fn nvidia_architecture(luid: windows::Win32::Foundation::LUID) -> Result<u32, String> {
    use std::ffi::c_void;
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    let name: Vec<u16> = "nvapi64.dll\0".encode_utf16().collect();
    let module = unsafe { LoadLibraryW(name.as_ptr()) };
    if module.is_null() {
        return Err("no nvapi64.dll".into());
    }
    let query = unsafe { GetProcAddress(module, c"nvapi_QueryInterface".as_ptr().cast()) }.ok_or("no nvapi_QueryInterface")?;
    let query: unsafe extern "C" fn(u32) -> *mut c_void = unsafe { std::mem::transmute(query) };
    let find = |id: u32| {
        let f = unsafe { query(id) };
        if f.is_null() { Err(format!("NVAPI has no function {id:#x}")) } else { Ok(f) }
    };
    type Initialize = unsafe extern "C" fn() -> i32;
    type Enumerate = unsafe extern "C" fn(*mut *mut c_void, *mut u32) -> i32;
    type GetArch = unsafe extern "C" fn(*mut c_void, *mut ArchInfo) -> i32;
    type Logical = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> i32;
    type LogicalInfo = unsafe extern "C" fn(*mut c_void, *mut LogicalGpu) -> i32;
    let (initialize, enumerate, get_arch) = unsafe {
        (
            std::mem::transmute::<*mut c_void, Initialize>(find(NVAPI_INITIALIZE)?),
            std::mem::transmute::<*mut c_void, Enumerate>(find(NVAPI_ENUM_PHYSICAL_GPUS)?),
            std::mem::transmute::<*mut c_void, GetArch>(find(NVAPI_GPU_GET_ARCH_INFO)?),
        )
    };
    let status = unsafe { initialize() };
    if status != 0 {
        return Err(format!("NvAPI_Initialize: status {status}"));
    }
    let mut physical = [std::ptr::null_mut(); 64];
    let mut count = 0u32;
    let status = unsafe { enumerate(physical.as_mut_ptr(), &mut count) };
    if status != 0 || count == 0 || count as usize > physical.len() {
        return Err(format!("NvAPI_EnumPhysicalGPUs: status {status}, {count} cards"));
    }
    let cards = &physical[..count as usize];
    let ours = (|| -> Option<*mut c_void> {
        let (logical_of, info_of) = unsafe {
            (
                std::mem::transmute::<*mut c_void, Logical>(find(NVAPI_LOGICAL_FROM_PHYSICAL).ok()?),
                std::mem::transmute::<*mut c_void, LogicalInfo>(find(NVAPI_GET_LOGICAL_GPU_INFO).ok()?),
            )
        };
        cards.iter().copied().find(|&card| {
            let mut logical = std::ptr::null_mut();
            let mut found = windows::Win32::Foundation::LUID::default();
            let mut data = LogicalGpu {
                version: size_of::<LogicalGpu>() as u32 | 1 << 16,
                adapter_luid: &mut found,
                physical_count: 0,
                physical: [std::ptr::null_mut(); 64],
                reserved: [0; 8],
            };
            let named = unsafe { logical_of(card, &mut logical) == 0 && !logical.is_null() && info_of(logical, &mut data) == 0 };
            named && found.LowPart == luid.LowPart && found.HighPart == luid.HighPart
        })
    })();
    let card = match (ours, cards) {
        (Some(card), _) => card,
        (None, [only]) => *only,
        (None, _) => return Err(format!("{count} NVIDIA cards and none named with the device's adapter")),
    };
    let mut info = ArchInfo { version: size_of::<ArchInfo>() as u32 | 2 << 16, architecture: 0, implementation: 0, revision: 0 };
    let status = unsafe { get_arch(card, &mut info) };
    if status != 0 {
        return Err(format!("NvAPI_GPU_GetArchInfo: status {status}"));
    }
    Ok(info.architecture)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Warning {
    LowBaseRate,
    CardTier,
    VideoMemory,
}

impl Warning {
    pub fn word(self) -> &'static str {
        match self {
            Warning::LowBaseRate => "low_base_fps",
            Warning::CardTier => "card_tier",
            Warning::VideoMemory => "vram_8gb",
        }
    }
}

pub const LOW_BASE_FPS: f64 = 40.0;

const SMALL_CARD_MB: u64 = 8704;

pub fn warnings(generator: Generator, m: Multiplier) -> Vec<Warning> {
    let mut found = Vec::new();
    if base_rate().and_then(|b| b.judged()).is_some_and(|fps| fps < LOW_BASE_FPS) {
        found.push(Warning::LowBaseRate);
    }
    let generated = match m {
        Multiplier::Dynamic => dlssfg::offered_by(generator).unwrap_or(1),
        m => m.generated(),
    };
    if generated >= 5 && tier().below_rtx50() {
        found.push(Warning::CardTier);
    }
    if video_memory_mb().is_some_and(|mb| mb <= SMALL_CARD_MB) {
        found.push(Warning::VideoMemory);
    }
    found
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BaseRate {
    pub run_average: f64,
    pub last_minute: f64,
    pub stable_minute: Option<f64>,
    pub seconds: u32,
}

impl BaseRate {
    pub fn judged(&self) -> Option<f64> {
        (self.seconds >= 10).then(|| self.stable_minute.unwrap_or(self.last_minute))
    }
}

const WORLD_DRAWS: f64 = 500.0;

struct Rate {
    minute: VecDeque<f64>,
    frames: f64,
    seconds: f64,
    counted: u32,
    stable: Option<f64>,
    presents: u64,
}

static RATE: Mutex<Rate> =
    Mutex::new(Rate { minute: VecDeque::new(), frames: 0.0, seconds: 0.0, counted: 0, stable: None, presents: 0 });

fn rate() -> std::sync::MutexGuard<'static, Rate> {
    RATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn base_rate() -> Option<BaseRate> {
    let r = rate();
    if r.counted == 0 || r.minute.is_empty() {
        return None;
    }
    Some(BaseRate {
        run_average: r.frames / r.seconds.max(1e-3),
        last_minute: r.minute.iter().sum::<f64>() / r.minute.len() as f64,
        stable_minute: r.stable,
        seconds: r.counted,
    })
}

pub(crate) fn second(fps: f64, draws_per_frame: f64, seconds: f64) {
    let presents = crate::overlay::presents::shown();
    let mut r = rate();
    let shown = presents.saturating_sub(r.presents) as f64 / seconds.max(1e-3);
    r.presents = presents;
    let world = draws_per_frame >= WORLD_DRAWS && fps > 0.0;
    crate::overlay::limiter::world(world);
    super::segment::second(fps, seconds, world);
    if world {
        r.frames += fps * seconds;
        r.seconds += seconds;
        r.counted += 1;
        if r.minute.len() == 60 {
            r.minute.pop_front();
        }
        r.minute.push_back(fps);
        if r.minute.len() == 60 {
            let mean = r.minute.iter().sum::<f64>() / 60.0;
            if r.minute.iter().all(|v| (v - mean).abs() <= mean / 5.0) {
                r.stable = Some(mean);
            }
        }
    }
    drop(r);
    super::clarity::second(fps, shown, world);
    crate::overlay::presents::window::second(world);
    super::automatic::second(fps, seconds, world);
    let each = dlssfg::generated_each();
    if let (Some(generator), true) = (dlssfg::running(), each > 0) {
        tracing::info!(
            "frame generation shows {shown:.1} fps: {} {}x{}, the title's {fps:.1} fps",
            generator.name(),
            each + 1,
            if dlssfg::dynamic() { " (dynamic)" } else { "" }
        );
    }
}

#[cfg(test)]
pub(super) fn seconds_kept<T>(f: impl FnOnce() -> T) -> T {
    super::segment::kept(|| {
        let none = Rate { minute: VecDeque::new(), frames: 0.0, seconds: 0.0, counted: 0, stable: None, presents: 0 };
        let was = std::mem::replace(&mut *rate(), none);
        let out = f();
        *rate() = was;
        out
    })
}
