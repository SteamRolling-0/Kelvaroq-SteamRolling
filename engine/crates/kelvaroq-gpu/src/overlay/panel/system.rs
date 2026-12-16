// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, Once, OnceLock};
use std::time::Duration;

use super::super::upscaling::Upscaling;
use super::pacing::{self, Summary};
use super::words::Words;
use crate::memory::card_budget::{self, Source};
use crate::memory::host_pools::{Place, Pool};

pub(super) static VRAM_LABEL: LazyLock<bool> =
    LazyLock::new(|| std::env::var_os("KELVAROQ_VRAM_LABEL").is_some_and(|v| v == "1"));
mod cpu;
mod gpu_load;

pub(crate) fn log_settings() {
    tracing::info!("overlay KELVAROQ_CPU_LOAD_FIX={}", u8::from(cpu::enabled()));
}

#[derive(Debug, Default)]
pub(crate) struct Info {
    pub cpu: String,
    pub cores: u32,
    pub efficient_cores: u32,
    pub threads: u32,
    pub gpu: String,
    pub driver: String,
    pub os: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Textures {
    pub count: u64,
    pub card: u64,
    pub pc: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct Sample {
    pub words: Arc<Words>,
    pub vram: Option<(u64, u64)>,
    pub vram_source: Option<Source>,
    pub vram_capacity: u64,
    pub vram_cache: u64,
    pub dpi: Option<(u32, u32)>,
    pub cpu_total: Option<f32>,
    pub cpu_process: Option<f32>,
    pub cpu_busiest: Option<f32>,
    pub ram: Option<(u64, u64)>,
    pub private: Option<u64>,
    pub working_set: Option<u64>,
    pub commit: Option<(u64, u64)>,
    pub shared: Option<(u64, u64)>,
    pub refresh_hz: Option<u32>,
    pub screen: Option<(u32, u32)>,
    pub gpu_temp: Option<u32>,
    pub gpu_clock: Option<u32>,
    pub gpu_power: Option<f32>,
    pub gpu_busy: Option<u32>,
    pub pools: Vec<(Option<Pool>, u64)>,
    pub pools_rest: u64,
    pub textures: Option<Textures>,
    pub pipelines: [u64; 4],
    pub reflex: Option<crate::presentation::reflex::Mode>,
    pub anti_lag: Option<String>,
    pub xell: Option<String>,
    pub upscaling: Upscaling,
    pub suited: Upscaler,
    pub render: Option<([u32; 4], bool)>,
    pub generating: Option<(crate::presentation::framegen::dlssfg::Generator, u32)>,
    pub fg_suspended: Option<crate::presentation::framegen::automatic::Reason>,
    pub pacing: Option<Summary>,
    pub scene: bool,
    pub output: Option<[u32; 2]>,
    pub console: crate::device::console::Console,
    pub warning: Option<crate::memory::card_budget::pressure::Warning>,
    pub arc_limited: bool,
    pub rt_unavailable: bool,
    pub limit: Option<super::super::limiter::Limit>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Upscaler {
    Dlss,
    Fsr,
    Xess,
}

pub(crate) fn suited_upscaler(family: &str) -> Upscaler {
    match family {
        "rtx50" | "rtx40" | "rtx30" | "rtx20" => Upscaler::Dlss,
        "intel" => Upscaler::Xess,
        _ => Upscaler::Fsr,
    }
}

static WANTED: AtomicU8 = AtomicU8::new(0);
static PARKED: Mutex<Rounds> = Mutex::new(Rounds { changed: false });
static WAKE: Condvar = Condvar::new();
static LATEST: Mutex<Option<Arc<Sample>>> = Mutex::new(None);
static INFO: OnceLock<Info> = OnceLock::new();
static START: Once = Once::new();

const PERIOD: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Rounds {
    changed: bool,
}

impl Rounds {
    fn select(&mut self, level: u8, fix: bool, latest: &mut Option<Arc<Sample>>) {
        self.changed = fix;
        if level == 0 {
            *latest = None;
        } else if fix
            && level == 1
            && let Some(s) = latest
        {
            let s = Arc::make_mut(s);
            (s.cpu_total, s.cpu_process, s.cpu_busiest) = (None, None, None);
        }
    }

    fn begin(&mut self, sampler: &mut Sampler, slept: bool) {
        if std::mem::take(&mut self.changed) || slept {
            sampler.cpu.forget();
            sampler.gpu_load.pause();
        }
    }

    fn accepts(&self, level: u8) -> bool {
        !self.changed && level != 0
    }
}

pub(crate) fn want(level: u8) {
    if WANTED.load(Ordering::Relaxed) == level {
        return;
    }
    let mut parked = PARKED.lock().unwrap_or_else(|e| e.into_inner());
    if WANTED.load(Ordering::Relaxed) == level {
        return;
    }
    WANTED.store(level, Ordering::Release);
    let fix = cpu::enabled();
    if fix || level == 0 {
        let mut latest = LATEST.lock().unwrap_or_else(|e| e.into_inner());
        parked.select(level, fix, &mut latest);
        super::super::limiter::load::sensor(None);
    }
    if level == 0 {
        return;
    }
    START.call_once(|| {
        let started = std::thread::Builder::new().name("kelvaroq-panel".into()).spawn(run);
        if let Err(e) = started {
            tracing::warn!(error = %e, "no thread for the performance panel's figures");
        }
    });
    WAKE.notify_all();
}

#[cfg(feature = "menu-captures")]
pub(in crate::overlay) fn capture_sample() {
    let mut sample = Sampler::default().sample(false);
    sample.dpi = None;
    sample.vram = Some((3 << 30, 7 << 30));
    sample.vram_source = Some(Source::Dxgi);
    sample.vram_capacity = 8 << 30;
    *LATEST.lock().unwrap() = Some(Arc::new(sample));
}

pub(crate) fn latest() -> Option<Arc<Sample>> {
    LATEST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub(crate) fn info() -> Option<&'static Info> {
    INFO.get()
}

fn run() {
    let mut sampler = Sampler::default();
    loop {
        let level = {
            let mut parked = PARKED.lock().unwrap_or_else(|e| e.into_inner());
            let slept = WANTED.load(Ordering::Acquire) == 0;
            while WANTED.load(Ordering::Acquire) == 0 {
                parked = WAKE.wait(parked).unwrap_or_else(|e| e.into_inner());
            }
            parked.begin(&mut sampler, slept);
            WANTED.load(Ordering::Acquire)
        };
        if level >= 2 && INFO.get().is_none() {
            let _ = INFO.set(sampler.info());
        }
        let sample = sampler.sample(level >= 2);
        {
            let parked = PARKED.lock().unwrap_or_else(|e| e.into_inner());
            if parked.accepts(WANTED.load(Ordering::Acquire)) {
                super::super::limiter::load::sensor(sample.gpu_busy);
                *LATEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(sample));
            }
        }
        let parked = PARKED.lock().unwrap_or_else(|e| e.into_inner());
        let _ = WAKE
            .wait_timeout_while(parked, PERIOD, |p| {
                !p.changed && WANTED.load(Ordering::Acquire) == level
            })
            .unwrap_or_else(|e| e.into_inner());
    }
}

#[cfg(test)]
pub(super) fn sampled(advanced: bool) -> Sample {
    Sampler::default().sample(advanced)
}

#[derive(Default)]
struct Sampler {
    cpu: cpu::Meter,
    threads: u32,
    nvml: Option<Nvml>,
    gpu_load: gpu_load::Meter,
    evaluated: [u64; 3],
    window: Vec<f32>,
    hitches: crate::diag::hitch_window::Sampler,
    words: Option<Arc<Words>>,
    vram_capacity: u64,
}

impl Sampler {
    fn info(&mut self) -> Info {
        let (cores, efficient_cores, threads) = cpu_topology();
        self.threads = threads;
        let mut info =
            Info { cpu: clean_cpu_name(&cpu_brand()), cores, efficient_cores, threads, os: os_version(), ..Info::default() };
        if let Some((desc, driver)) = adapter() {
            let len = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
            info.gpu = clean_name(&String::from_utf16_lossy(&desc.Description[..len]));
            info.driver = driver;
            self.gpu_load = gpu_load::Meter::new(&desc);
            if desc.VendorId == 0x10DE {
                self.nvml = Nvml::open(&info.gpu);
            }
        }
        info
    }

    fn sample(&mut self, advanced: bool) -> Sample {
        let words = Words::load();
        let words = match &self.words {
            Some(w) if **w == words => w.clone(),
            _ => Arc::new(words),
        };
        self.words = Some(words.clone());
        let groups = crate::host::host().and_then(|h| h.video_memory_groups());
        if *VRAM_LABEL && self.vram_capacity == 0 {
            self.vram_capacity = crate::host::dedicated_memory();
        }
        let (vram, vram_source) = card_budget::panel_figures()
            .map(|(f, source)| (f.shown(), source))
            .unzip();
        let mut s = Sample {
            words,
            vram,
            vram_source,
            vram_capacity: self.vram_capacity,
            vram_cache: crate::memory::card_budget::pressure::cache_bytes(),
            dpi: crate::host::shown_dpi(),
            cpu_total: None,
            cpu_process: None,
            cpu_busiest: None,
            ram: None,
            private: None,
            working_set: None,
            commit: None,
            shared: None,
            refresh_hz: None,
            screen: None,
            gpu_temp: None,
            gpu_clock: None,
            gpu_power: None,
            gpu_busy: None,
            pools: Vec::new(),
            pools_rest: 0,
            textures: None,
            pipelines: crate::pipeline::host_counts(),
            reflex: None,
            anti_lag: None,
            xell: None,
            upscaling: Upscaling::sample(&mut self.evaluated),
            suited: if crate::host::host().is_some() {
                suited_upscaler(crate::presentation::framegen::offer::tier().word())
            } else {
                Upscaler::Fsr
            },
            render: None,
            generating: None,
            fg_suspended: None,
            pacing: None,
            scene: crate::diag::capture::scene_shown(),
            output: crate::presentation::display::title_output(),
            console: crate::device::console::current(),
            warning: super::warning::current(),
            arc_limited: crate::host::arc::load::visible(),
            rt_unavailable: crate::raytracing::structures::requested_but_off(),
            limit: super::super::limiter::shown(),
        };
        let generated = crate::presentation::framegen::dlssfg::generated_each();
        s.generating = crate::presentation::framegen::dlssfg::running().filter(|_| generated > 0).map(|g| (g, generated));
        s.fg_suspended = crate::presentation::framegen::automatic::suspension();
        if !advanced {
            self.gpu_load.pause();
            if pacing::in_simple_view() {
                super::super::perf::window(&mut self.window);
                let nearest_rank = crate::overlay::perf::unified_metrics();
                s.pacing = pacing::summary(&mut self.window, nearest_rank);
            }
            return s;
        }
        self.cpu.sample(self.threads, &mut s);
        memory(&mut s);
        s.shared = groups.map(|[_, shared]| (shared[1], shared[0]));
        if let Some((width, height, hz)) = display_mode() {
            s.screen = Some((width, height));
            s.refresh_hz = (hz > 1).then_some(hz);
        }
        if let Some(nvml) = &self.nvml {
            nvml.read(&mut s);
        }
        self.gpu_load.sample(&mut s);
        layer_memory(&mut s);
        if crate::presentation::antilag::reporting() {
            s.anti_lag = crate::presentation::antilag::state()
                .map(|state| crate::overlay::perf::translated(state.label()));
        }
        if s.anti_lag.is_none() {
            s.reflex = crate::presentation::reflex::in_effect();
        }
        s.xell = crate::presentation::reflex::xell_alone_in_effect().map(|mode| {
            let on = mode != crate::presentation::reflex::Mode::Off;
            crate::overlay::perf::translated(if on { "on" } else { "off" })
        });
        s.render = s.upscaling.render();
        let end = super::super::perf::window(&mut self.window);
        let captured = self.hitches.capture(&self.window, end);
        s.pacing = pacing::summary(&mut self.window, crate::overlay::perf::unified_metrics());
        if let (Some(window), Some(summary)) = (captured, s.pacing) {
            window.report(summary);
        }
        s
    }

}

fn memory(s: &mut Sample) {
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetPerformanceInfo, K32GetProcessMemoryInfo, PERFORMANCE_INFORMATION, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) } != 0 {
        s.ram = Some((m.ullTotalPhys.saturating_sub(m.ullAvailPhys), m.ullTotalPhys));
    }
    let mut c = PROCESS_MEMORY_COUNTERS_EX { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, ..Default::default() };
    if unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut c).cast(), c.cb) } != 0 {
        s.private = Some(c.PrivateUsage as u64);
        s.working_set = Some(c.WorkingSetSize as u64);
    }
    let mut p = PERFORMANCE_INFORMATION { cb: size_of::<PERFORMANCE_INFORMATION>() as u32, ..Default::default() };
    if unsafe { K32GetPerformanceInfo(&mut p, p.cb) } != 0 {
        let page = p.PageSize as u64;
        s.commit = Some((p.CommitTotal as u64 * page, p.CommitLimit as u64 * page));
    }
}

fn layer_memory(s: &mut Sample) {
    use std::sync::atomic::Ordering::Relaxed;
    let a = crate::memory::host_pools::now();
    let top: Vec<(Pool, u64)> = a.largest(Place::Card).into_iter().take(3).collect();
    s.pools_rest = a.total(Place::Card).saturating_sub(top.iter().map(|&(_, bytes)| bytes).sum());
    s.pools = top.into_iter().map(|(p, bytes)| (Some(p), bytes)).collect();
    if let Some((used, _)) = s.vram {
        s.pools.push((None, used.saturating_sub(a.total(Place::Card))));
    }
    let textures = |place: Place| {
        a.pools[Pool::Streamed as usize][place as usize] + a.pools[Pool::Textures as usize][place as usize]
    };
    s.textures = Some(Textures {
        count: crate::textures::resource::HOST_TEXTURES[0].load(Relaxed),
        card: textures(Place::Card),
        pc: textures(Place::Pc),
    });
}

fn cpu_brand() -> String {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;
        let highest = __cpuid(0x8000_0000).eax;
        if highest >= 0x8000_0004 {
            let mut bytes = Vec::with_capacity(48);
            for leaf in 0x8000_0002u32..=0x8000_0004 {
                let r = __cpuid(leaf);
                for word in [r.eax, r.ebx, r.ecx, r.edx] {
                    bytes.extend_from_slice(&word.to_le_bytes());
                }
            }
            let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
            return String::from_utf8_lossy(&bytes[..end]).into_owned();
        }
    }
    String::new()
}

fn clean_cpu_name(raw: &str) -> String {
    let raw = raw.split(" CPU @").next().unwrap_or(raw);
    let raw = raw.trim_end().strip_suffix(" Processor").unwrap_or(raw.trim_end());
    clean_name(raw)
}

fn clean_name(raw: &str) -> String {
    let mut text = raw.to_owned();
    for mark in ["(R)", "(r)", "(TM)", "(tm)", "\u{AE}", "\u{2122}"] {
        text = text.replace(mark, "");
    }
    let kept: String = text
        .chars()
        .map(|c| if (' '..='~').contains(&c) || ('\u{A0}'..='\u{FF}').contains(&c) { c } else { ' ' })
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cpu_topology() -> (u32, u32, u32) {
    use windows_sys::Win32::System::SystemInformation::{GetLogicalProcessorInformationEx, RelationProcessorCore};
    let mut len = 0u32;
    unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, std::ptr::null_mut(), &mut len) };
    let mut buffer = vec![0u64; (len as usize).div_ceil(8)];
    if len == 0
        || unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, buffer.as_mut_ptr().cast(), &mut len) } == 0
    {
        return (0, 0, 0);
    }
    let bytes = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), len as usize) };
    let classes = core_classes(bytes);
    let threads: u32 = classes.iter().map(|&(_, t)| t).sum();
    let lowest = classes.iter().map(|&(c, _)| c).min().unwrap_or(0);
    let highest = classes.iter().map(|&(c, _)| c).max().unwrap_or(0);
    let efficient = if highest > lowest { classes.iter().filter(|&&(c, _)| c == lowest).count() as u32 } else { 0 };
    (classes.len() as u32, efficient, threads)
}

fn core_classes(bytes: &[u8]) -> Vec<(u8, u32)> {
    let mut out = Vec::new();
    let mut at = 0usize;
    let u16_at = |b: &[u8], i: usize| b.get(i..i + 2).map(|s| u16::from_le_bytes([s[0], s[1]]));
    let u32_at = |b: &[u8], i: usize| b.get(i..i + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
    let u64_at = |b: &[u8], i: usize| {
        b.get(i..i + 8).map(|s| u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
    };
    while let (Some(kind), Some(size)) = (u32_at(bytes, at), u32_at(bytes, at + 4)) {
        let size = size as usize;
        if size < 32 || at + size > bytes.len() {
            break;
        }
        if kind == 0 {
            let class = bytes[at + 9];
            let groups = u16_at(bytes, at + 30).unwrap_or(0) as usize;
            let threads = (0..groups).filter_map(|g| u64_at(bytes, at + 32 + 16 * g)).map(u64::count_ones).sum();
            out.push((class, threads));
        }
        at += size;
    }
    out
}

fn os_version() -> String {
    crate::platform::windows().label()
}

fn display_mode() -> Option<(u32, u32, u32)> {
    use windows::Win32::Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO,
        MONITORINFOEXW, MonitorFromWindow,
    };
    let hwnd = crate::host::shown_window()?;
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFOEXW {
            monitorInfo: MONITORINFO { cbSize: size_of::<MONITORINFOEXW>() as u32, ..Default::default() },
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, (&raw mut info).cast()).as_bool() {
            return None;
        }
        let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        if !EnumDisplaySettingsW(windows::core::PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).as_bool() {
            return None;
        }
        (mode.dmPelsWidth > 0 && mode.dmPelsHeight > 0).then_some((mode.dmPelsWidth, mode.dmPelsHeight, mode.dmDisplayFrequency))
    }
}

fn adapter() -> Option<(windows::Win32::Graphics::Dxgi::DXGI_ADAPTER_DESC1, String)> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIAdapter1, IDXGIDevice, IDXGIFactory4};
    use windows::core::Interface;
    let host = crate::host::host()?;
    let (desc, version) = unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(host.device.GetAdapterLuid()).ok()?;
        (adapter.GetDesc1().ok()?, adapter.CheckInterfaceSupport(&IDXGIDevice::IID).ok())
    };
    let driver = version.map_or_else(String::new, |v| driver_version(v as u64, desc.VendorId));
    Some((desc, driver))
}

pub(crate) fn driver_version(v: u64, vendor: u32) -> String {
    let part = |shift: u32| (v >> shift) & 0xffff;
    let system = format!("{}.{}.{}.{}", part(48), part(32), part(16), part(0));
    if vendor == 0x10DE {
        format!("{} ({system})", crate::overlay::adapter::nvidia_release(v))
    } else {
        system
    }
}

struct Nvml {
    device: *mut c_void,
    temperature: unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32,
    clock: unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32,
    power: unsafe extern "C" fn(*mut c_void, *mut u32) -> i32,
    utilization: unsafe extern "C" fn(*mut c_void, *mut [u32; 2]) -> i32,
}

unsafe impl Send for Nvml {}

impl Nvml {
    fn open(name: &str) -> Option<Nvml> {
        type Init = unsafe extern "C" fn() -> i32;
        type Count = unsafe extern "C" fn(*mut u32) -> i32;
        type ByIndex = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
        type Name = unsafe extern "C" fn(*mut c_void, *mut u8, u32) -> i32;
        type Read2 = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
        type Read1 = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
        type Rates = unsafe extern "C" fn(*mut c_void, *mut [u32; 2]) -> i32;
        unsafe {
            let f = |n: &std::ffi::CStr| proc_address_only_system("nvml.dll", n);
            let init = std::mem::transmute::<*const c_void, Init>(f(c"nvmlInit_v2")?);
            let count = std::mem::transmute::<*const c_void, Count>(f(c"nvmlDeviceGetCount_v2")?);
            let by_index = std::mem::transmute::<*const c_void, ByIndex>(f(c"nvmlDeviceGetHandleByIndex_v2")?);
            let get_name = std::mem::transmute::<*const c_void, Name>(f(c"nvmlDeviceGetName")?);
            let nvml = |device| -> Option<Nvml> {
                Some(Nvml {
                    device,
                    temperature: std::mem::transmute::<*const c_void, Read2>(f(c"nvmlDeviceGetTemperature")?),
                    clock: std::mem::transmute::<*const c_void, Read2>(f(c"nvmlDeviceGetClockInfo")?),
                    power: std::mem::transmute::<*const c_void, Read1>(f(c"nvmlDeviceGetPowerUsage")?),
                    utilization: std::mem::transmute::<*const c_void, Rates>(f(c"nvmlDeviceGetUtilizationRates")?),
                })
            };
            if init() != 0 {
                tracing::info!("NVML did not start: no temperature, clock or power on the panel");
                return None;
            }
            let mut n = 0u32;
            if count(&mut n) != 0 || n == 0 {
                return None;
            }
            let mut devices = Vec::new();
            for i in 0..n.min(16) {
                let mut device = std::ptr::null_mut();
                if by_index(i, &mut device) != 0 {
                    continue;
                }
                let mut buffer = [0u8; 96];
                let named = get_name(device, buffer.as_mut_ptr(), buffer.len() as u32) == 0;
                let len = buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len());
                devices.push((device, named.then(|| clean_name(&String::from_utf8_lossy(&buffer[..len])))));
            }
            let chosen = devices
                .iter()
                .find(|(_, n)| n.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(name)))
                .or_else(|| (devices.len() == 1).then(|| &devices[0]))
                .map(|&(d, _)| d)?;
            let out = nvml(chosen);
            tracing::info!(found = out.is_some(), devices = devices.len(), "NVML for the panel's card sensors");
            out
        }
    }

    fn read(&self, s: &mut Sample) {
        let (mut temp, mut clock, mut power, mut busy) = (0u32, 0u32, 0u32, [0u32; 2]);
        unsafe {
            if (self.temperature)(self.device, 0, &mut temp) == 0 {
                s.gpu_temp = Some(temp);
            }
            if (self.clock)(self.device, 0, &mut clock) == 0 {
                s.gpu_clock = Some(clock);
            }
            if (self.power)(self.device, &mut power) == 0 {
                s.gpu_power = Some(power as f32 / 1000.0);
            }
            if (self.utilization)(self.device, &mut busy) == 0 {
                s.gpu_busy = Some(busy[0].min(100));
            }
        }
    }
}

unsafe fn proc_address_only_system(library: &str, name: &std::ffi::CStr) -> Option<*const c_void> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
    static MODULES: Mutex<Vec<(String, usize)>> = Mutex::new(Vec::new());
    let mut modules = MODULES.lock().unwrap_or_else(|e| e.into_inner());
    let module = match modules.iter().find(|(n, _)| n == library) {
        Some(&(_, m)) => m,
        None => {
            let wide: Vec<u16> = library.encode_utf16().chain([0]).collect();
            let m = unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) } as usize;
            modules.push((library.to_owned(), m));
            m
        }
    };
    if module == 0 {
        return None;
    }
    unsafe { GetProcAddress(module as _, name.as_ptr().cast()).map(|f| f as *const c_void) }
}
