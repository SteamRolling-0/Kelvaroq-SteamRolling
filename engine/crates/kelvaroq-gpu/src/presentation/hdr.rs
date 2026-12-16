// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020,
    DXGI_FORMAT, DXGI_FORMAT_R16G16B16A16_FLOAT,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_HDR_METADATA_HDR10, DXGI_HDR_METADATA_TYPE_HDR10,
    DXGI_SWAP_CHAIN_COLOR_SPACE_SUPPORT_FLAG_PRESENT, IDXGIFactory1, IDXGIOutput6, IDXGISwapChain3,
    IDXGISwapChain4,
};
use windows::core::Interface;

mod next;
mod tone;
pub use next::{chosen, next_mode, next_peak, set_next_mode, set_next_peak};
pub use tone::{
    BLACK_UNIT, BLACKS, DEFAULT_PAPER, PAPER_WHITES, black_asked, chosen_tone, configure_tone,
    next_black, next_paper, paper_forced, paper_white, set_next_black, set_next_paper,
};

pub const SWITCH: &str = "KELVAROQ_HDR";
pub const PEAK_SWITCH: &str = "KELVAROQ_HDR_PEAK_NITS";
pub const UI_SWITCH: &str = "KELVAROQ_HDR_UI_NITS";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Auto,
    On,
    Off,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Auto, Mode::On, Mode::Off];

    pub const fn word(self) -> &'static str {
        match self {
            Mode::Auto => "auto",
            Mode::On => "on",
            Mode::Off => "off",
        }
    }

    pub fn of_word(word: &str) -> Option<Mode> {
        match word.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Mode::Auto),
            "on" | "1" => Some(Mode::On),
            "off" | "0" => Some(Mode::Off),
            _ => None,
        }
    }

    pub fn index(self) -> usize {
        Mode::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }
}

pub const DEFAULT_MODE: Mode = Mode::Off;

pub const PEAKS: [u32; 8] = [0, 400, 600, 800, 1000, 1500, 2000, 4000];

pub const UI_WHITE: f32 = 200.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Luminance {
    pub min: f32,
    pub max: f32,
    pub full_frame: f32,
}

impl Luminance {
    pub const CONSOLE_DEFAULT: Luminance = Luminance {
        min: 0.01,
        max: 1000.0,
        full_frame: 1000.0,
    };

    pub fn sane(self) -> Luminance {
        let d = Luminance::CONSOLE_DEFAULT;
        let max = if self.max.is_finite() && (100.0..=10_000.0).contains(&self.max) {
            self.max
        } else {
            d.max
        };
        let min = if self.min.is_finite() && (0.0..=1.0).contains(&self.min) {
            self.min
        } else {
            d.min
        };
        let full_frame = if self.full_frame.is_finite() && self.full_frame >= 80.0 {
            self.full_frame.min(max)
        } else {
            max
        };
        Luminance {
            min,
            max,
            full_frame,
        }
    }

    pub fn with_peak(self, nits: u32) -> Luminance {
        if !(100..=10_000).contains(&nits) {
            return self;
        }
        let max = nits as f32;
        Luminance {
            min: self.min,
            max,
            full_frame: self.full_frame.min(max),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub name: String,
    pub monitor: isize,
    pub hdr: bool,
    pub luminance: Luminance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Given,
    SwitchOff,
    ScreenSdr,
    NoScreen,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub mode: Mode,
    pub given: Option<Luminance>,
    pub why: Why,
    pub screen: Option<Screen>,
    pub peak: u32,
    pub black: u32,
}

pub fn decide(mode: Mode, own: Option<&Screen>, all: &[Screen], peak: u32, black: u32) -> Decision {
    let screen = match (mode, own) {
        (Mode::Off, _) => own,
        (_, Some(own)) => Some(own),
        (Mode::On, None) => all.iter().find(|s| s.hdr),
        (Mode::Auto, None) => None,
    };
    let (given, why) = match (mode, screen) {
        (Mode::Off, _) => (None, Why::SwitchOff),
        (_, None) => (None, Why::NoScreen),
        (_, Some(s)) if !s.hdr => (None, Why::ScreenSdr),
        (_, Some(s)) => (
            Some(s.luminance.sane().with_peak(peak).with_black(black)),
            Why::Given,
        ),
    };
    Decision {
        mode,
        given,
        why,
        screen: screen.cloned(),
        peak,
        black,
    }
}

static CHOICE: Mutex<Option<(Mode, u32)>> = Mutex::new(None);

pub fn configure(mode: Mode, peak: u32) {
    *CHOICE.lock().unwrap_or_else(|e| e.into_inner()) = Some((mode, peak));
}

pub fn forced() -> Option<Mode> {
    let value = std::env::var(SWITCH).ok()?;
    let mode = Mode::of_word(&value);
    if mode.is_none() {
        static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !SAID.swap(true, Ordering::Relaxed) {
            tracing::warn!(value = %value, "HDR: {SWITCH} takes auto, 1 or 0; the settings' choice is used");
        }
    }
    mode
}

pub fn asked() -> Mode {
    forced()
        .or_else(|| {
            CHOICE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .map(|c| c.0)
        })
        .unwrap_or(DEFAULT_MODE)
}

pub fn peak_forced() -> Option<u32> {
    std::env::var(PEAK_SWITCH)
        .ok()?
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|n| (100..=10_000).contains(n))
}

pub fn peak_asked() -> u32 {
    peak_forced()
        .or_else(|| {
            CHOICE
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .map(|c| c.1)
        })
        .unwrap_or(0)
}

pub fn ui_white() -> f32 {
    static NITS: OnceLock<f32> = OnceLock::new();
    *NITS.get_or_init(|| paper_white(std::env::var(UI_SWITCH).ok().as_deref(), chosen_tone().0))
}

static DECIDED: OnceLock<Decision> = OnceLock::new();

fn title_luminance(decision: &Decision, link: bool) -> Option<Luminance> {
    let mut value = decision.given?;
    if link
        && (100..=10_000).contains(&decision.peak)
        && let Some(screen) = &decision.screen
    {
        let panel = screen.luminance.sane();
        if panel.full_frame == panel.max {
            value.full_frame = value.max;
        }
    }
    Some(value)
}

static LINK_PEAK: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
    std::env::var("KELVAROQ_HDR_LINK_PEAK").is_ok_and(|v| v.trim() == "1")
});

pub fn answer(preference: u32) -> Option<Luminance> {
    let decision = DECIDED.get_or_init(|| {
        let mode = asked();
        let all = if mode == Mode::Off {
            Vec::new()
        } else {
            screens()
        };
        let own = own_screen(&all);
        let decision = decide(
            mode,
            own.map(|i| &all[i]),
            &all,
            peak_asked(),
            black_asked(),
        );
        tracing::info!(
            mode = mode.word(),
            forced = forced().is_some(),
            why = ?decision.why,
            screen = decision.screen.as_ref().map(|s| s.name.as_str()),
            screen_hdr = decision.screen.as_ref().map(|s| s.hdr),
            reported = ?decision.screen.as_ref().map(|s| s.luminance),
            peak = decision.peak,
            black = decision.black,
            paper_white = ui_white(),
            given = ?title_luminance(&decision, *LINK_PEAK),
            metadata = ?decision.given,
            screens = all.len(),
            "HDR: the title's answer (it renders HDR, with its own HDR settings, only when given)"
        );
        decision
    });
    static ASKED: AtomicU64 = AtomicU64::new(0);
    let n = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
    tracing::debug!(
        preference,
        n,
        enabled = decision.given.is_some(),
        "HDR: the title asks for HDR mode"
    );
    title_luminance(decision, *LINK_PEAK)
}

pub fn given() -> Option<Luminance> {
    DECIDED.get().and_then(|d| d.given)
}

pub fn decision() -> Option<&'static Decision> {
    DECIDED.get()
}

pub fn on() -> bool {
    given().is_some()
}

pub fn screens() -> Vec<Screen> {
    let mut all = Vec::new();
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return all;
        };
        for a in 0.. {
            let Ok(adapter) = factory.EnumAdapters1(a) else {
                break;
            };
            for o in 0.. {
                let Ok(output) = adapter.EnumOutputs(o) else {
                    break;
                };
                let Ok(desc) = output.cast::<IDXGIOutput6>().and_then(|o| o.GetDesc1()) else {
                    continue;
                };
                let end = desc
                    .DeviceName
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(desc.DeviceName.len());
                let name = String::from_utf16_lossy(&desc.DeviceName[..end]);
                if all
                    .iter()
                    .any(|s: &Screen| s.name.eq_ignore_ascii_case(&name))
                {
                    continue;
                }
                all.push(Screen {
                    name,
                    monitor: desc.Monitor.0 as isize,
                    hdr: desc.ColorSpace == DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020,
                    luminance: Luminance {
                        min: desc.MinLuminance,
                        max: desc.MaxLuminance,
                        full_frame: desc.MaxFullFrameLuminance,
                    },
                });
            }
        }
    }
    all
}

fn own_screen(all: &[Screen]) -> Option<usize> {
    use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
    let window = crate::presentation::window::game().or_else(crate::host::shown_window);
    if let Some(hwnd) = window {
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }.0 as isize;
        if let Some(i) = all.iter().position(|s| s.monitor == monitor) {
            return Some(i);
        }
    }
    let name = crate::presentation::display::home_name()?;
    all.iter()
        .position(|s| s.name.eq_ignore_ascii_case(name.trim()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScreenHdr {
    On(f32),
    Off,
    Unable,
    Unknown,
}

pub fn screen_hdr() -> ScreenHdr {
    static LAST: Mutex<Option<(std::time::Instant, ScreenHdr)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, state)) = *last
        && at.elapsed() < std::time::Duration::from_secs(2)
    {
        return state;
    }
    let all = screens();
    let state = match own_screen(&all).map(|i| &all[i]) {
        None => ScreenHdr::Unknown,
        Some(s) if s.hdr => ScreenHdr::On(s.luminance.sane().max),
        Some(s) => match advanced_colour(&s.name) {
            Some(true) => ScreenHdr::Off,
            Some(false) => ScreenHdr::Unable,
            None => ScreenHdr::Unknown,
        },
    };
    *last = Some((std::time::Instant::now(), state));
    state
}

fn advanced_colour(name: &str) -> Option<bool> {
    use windows::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO,
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
        QueryDisplayConfig,
    };
    let (mut paths, mut modes) = (0u32, 0u32);
    if unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) }
        .is_err()
    {
        return None;
    }
    let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
    let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
    let queried = unsafe {
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut paths,
            path.as_mut_ptr(),
            &mut modes,
            mode.as_mut_ptr(),
            None,
        )
    };
    if queried.is_err() {
        return None;
    }
    for p in &path[..(paths as usize).min(path.len())] {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
        source.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
        source.header.adapterId = p.sourceInfo.adapterId;
        source.header.id = p.sourceInfo.id;
        if unsafe { DisplayConfigGetDeviceInfo(&mut source.header) } != 0 {
            continue;
        }
        let end = source
            .viewGdiDeviceName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(32);
        if !String::from_utf16_lossy(&source.viewGdiDeviceName[..end]).eq_ignore_ascii_case(name) {
            continue;
        }
        let mut colour = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
        colour.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO;
        colour.header.size = size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32;
        colour.header.adapterId = p.targetInfo.adapterId;
        colour.header.id = p.targetInfo.id;
        if unsafe { DisplayConfigGetDeviceInfo(&mut colour.header) } != 0 {
            return None;
        }
        let bits = unsafe { colour.Anonymous.value };
        return Some(bits & 1 != 0 && bits & 4 == 0);
    }
    None
}

pub mod space {
    pub const G22_P709: u32 = 0;
    pub const G10_P709: u32 = 1;
    pub const G2084_P2020: u32 = 12;
    pub const G10_P2020: u32 = 0x1000_0000;
    pub const G10_P3: u32 = 0x1000_0001;
    pub const G2084_P3: u32 = 0x1000_0002;
    pub const G2084_P709: u32 = 0x1000_0003;
}

pub fn is_hdr(space: u32) -> bool {
    use space::*;
    matches!(
        space,
        G10_P709 | G2084_P2020 | G10_P2020 | G10_P3 | G2084_P3 | G2084_P709
    )
}

pub fn decoding(space: u32) -> (u32, u32) {
    use space::*;
    match space {
        G2084_P2020 => (2, 2),
        G2084_P3 => (2, 1),
        G2084_P709 => (2, 0),
        G10_P2020 => (1, 2),
        G10_P3 => (1, 1),
        G10_P709 => (1, 0),
        _ => (0, 0),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrangement {
    pub scene: usize,
    pub interface: Option<usize>,
    pub recording: Vec<usize>,
    pub left: Vec<usize>,
}

pub fn arrange(spaces: &[u32]) -> Option<Arrangement> {
    let scene = spaces.iter().position(|&s| is_hdr(s))?;
    let interface = scene.checked_sub(1);
    let recording: Vec<usize> = (scene + 1..spaces.len())
        .filter(|&i| !is_hdr(spaces[i]))
        .collect();
    let left: Vec<usize> = (0..spaces.len())
        .filter(|&i| i != scene && Some(i) != interface && !recording.contains(&i))
        .collect();
    Some(Arrangement {
        scene,
        interface,
        recording,
        left,
    })
}

static FRAME: AtomicU64 = AtomicU64::new(pack(space::G22_P709, None));

const fn pack(scene: u32, interface: Option<u32>) -> u64 {
    let over = match interface {
        Some(s) => s,
        None => u32::MAX,
    };
    (over as u64) << 32 | scene as u64
}

pub(crate) fn set_frame(scene: u32, interface: Option<u32>) {
    FRAME.store(pack(scene, interface), Ordering::Relaxed);
}

pub(crate) fn frame() -> (u32, Option<u32>) {
    let v = FRAME.load(Ordering::Relaxed);
    let over = (v >> 32) as u32;
    (v as u32, (over != u32::MAX).then_some(over))
}

static OUTPUT: AtomicU8 = AtomicU8::new(0);

pub fn output_pq() -> bool {
    OUTPUT.load(Ordering::Relaxed) == 1
}

pub fn output_refused() -> bool {
    OUTPUT.load(Ordering::Relaxed) == 2
}

pub const FORMAT: DXGI_FORMAT =
    windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R10G10B10A2_UNORM;

pub(crate) fn show_on(swap_chain: &IDXGISwapChain3) -> bool {
    let Some(luminance) = given() else {
        return false;
    };
    let space = DXGI_COLOR_SPACE_RGB_FULL_G2084_NONE_P2020;
    unsafe {
        let support = swap_chain.CheckColorSpaceSupport(space).unwrap_or(0);
        let present = support & DXGI_SWAP_CHAIN_COLOR_SPACE_SUPPORT_FLAG_PRESENT.0 as u32 != 0;
        let set = if present {
            swap_chain.SetColorSpace1(space).map_err(|e| e.to_string())
        } else {
            Err("not offered".into())
        };
        if let Err(why) = &set {
            let _ = swap_chain.SetColorSpace1(DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709);
            OUTPUT.store(2, Ordering::Relaxed);
            crate::presentation::display::set_output_space(
                crate::presentation::display::OutputSpace::Sdr,
            );
            tracing::warn!(
                support,
                why = %why,
                "HDR: the swap chain cannot show PQ over BT.2020 (Windows shows this screen in SDR): the title's HDR \
                 picture is written in SDR"
            );
            return false;
        }
        let metadata = hdr10(luminance);
        let bytes = std::slice::from_raw_parts(
            std::ptr::from_ref(&metadata).cast::<u8>(),
            size_of::<DXGI_HDR_METADATA_HDR10>(),
        );
        let told = swap_chain
            .cast::<IDXGISwapChain4>()
            .and_then(|c| c.SetHDRMetaData(DXGI_HDR_METADATA_TYPE_HDR10, Some(bytes)));
        OUTPUT.store(1, Ordering::Relaxed);
        crate::presentation::display::set_output_space(
            crate::presentation::display::OutputSpace::Hdr10,
        );
        tracing::info!(
            support,
            max = metadata.MaxMasteringLuminance,
            min_ten_thousandths = metadata.MinMasteringLuminance,
            max_frame_average = metadata.MaxFrameAverageLightLevel,
            metadata = ?told.as_ref().map_err(|e| e.message()),
            ui_white = ui_white(),
            "HDR: the swap chain shows PQ over BT.2020 (HDR10), with the luminances the title was told"
        );
    }
    true
}

pub const BT2020: [[f32; 2]; 4] = [
    [0.708, 0.292],
    [0.170, 0.797],
    [0.131, 0.046],
    [0.3127, 0.3290],
];

pub fn hdr10(luminance: Luminance) -> DXGI_HDR_METADATA_HDR10 {
    let xy = |[x, y]: [f32; 2]| [(x * 50_000.0).round() as u16, (y * 50_000.0).round() as u16];
    let l = luminance.sane();
    DXGI_HDR_METADATA_HDR10 {
        RedPrimary: xy(BT2020[0]),
        GreenPrimary: xy(BT2020[1]),
        BluePrimary: xy(BT2020[2]),
        WhitePoint: xy(BT2020[3]),
        MaxMasteringLuminance: l.max.round() as u32,
        MinMasteringLuminance: (l.min * 10_000.0).round() as u32,
        MaxContentLightLevel: l.max.round().min(65_535.0) as u16,
        MaxFrameAverageLightLevel: l.full_frame.round().min(65_535.0) as u16,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Transfer {
    Srgb,
    ScRgb,
    Pq { min: f32, max: f32 },
}

pub fn transfer(format: DXGI_FORMAT) -> Transfer {
    if output_pq() {
        let l = given().unwrap_or(Luminance::CONSOLE_DEFAULT).sane();
        return Transfer::Pq {
            min: l.min,
            max: l.max,
        };
    }
    if format == DXGI_FORMAT_R16G16B16A16_FLOAT {
        Transfer::ScRgb
    } else {
        Transfer::Srgb
    }
}

pub(crate) fn painting(format: DXGI_FORMAT) -> (u32, f32) {
    if output_pq() && format == FORMAT {
        (2, ui_white())
    } else if format == DXGI_FORMAT_R16G16B16A16_FLOAT {
        (1, 0.0)
    } else {
        (0, 0.0)
    }
}

pub const PQ_M1: f32 = 2610.0 / 16384.0;
pub const PQ_M2: f32 = 2523.0 / 4096.0 * 128.0;
pub const PQ_C1: f32 = 3424.0 / 4096.0;
pub const PQ_C2: f32 = 2413.0 / 4096.0 * 32.0;
pub const PQ_C3: f32 = 2392.0 / 4096.0 * 32.0;

pub fn pq_encode(y: f32) -> f32 {
    let p = if y.is_finite() {
        y.clamp(0.0, 1.0)
    } else {
        0.0
    }
    .powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * p) / (1.0 + PQ_C3 * p)).powf(PQ_M2)
}

pub fn pq_decode(e: f32) -> f32 {
    let p = if e.is_finite() {
        e.clamp(0.0, 1.0)
    } else {
        0.0
    }
    .powf(1.0 / PQ_M2);
    ((p - PQ_C1).max(0.0) / (PQ_C2 - PQ_C3 * p)).powf(1.0 / PQ_M1)
}

#[allow(clippy::excessive_precision)]
pub const BT709_TO_BT2020: [[f32; 3]; 3] = [
    [0.627_403_9, 0.329_283_0, 0.043_313_1],
    [0.069_097_3, 0.919_540_4, 0.011_362_3],
    [0.016_391_4, 0.088_013_3, 0.895_595_3],
];

#[allow(clippy::excessive_precision)]
pub const P3_TO_BT2020: [[f32; 3]; 3] = [
    [0.753_833_0, 0.198_597_4, 0.047_569_6],
    [0.045_743_8, 0.941_777_2, 0.012_478_9],
    [-0.001_210_3, 0.017_601_7, 0.983_608_6],
];

#[allow(clippy::excessive_precision)]
pub const BT2020_TO_BT709: [[f32; 3]; 3] = [
    [1.660_491_0, -0.587_641_1, -0.072_849_9],
    [-0.124_550_5, 1.132_899_9, -0.008_349_4],
    [-0.018_150_8, -0.100_578_9, 1.118_729_7],
];

pub fn mul(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2])
}

pub fn pq_to_sdr(codes: [u16; 3], white: f32) -> [u8; 3] {
    let nits =
        codes.map(|c| pq_decode(f32::from(c.min(1023)) / 1023.0) * 10_000.0 / white.max(1.0));
    let rgb = mul(&BT2020_TO_BT709, nits);
    rgb.map(|v| {
        let v = v.clamp(0.0, 1.0);
        let c = if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (c.clamp(0.0, 1.0) * 255.0).round() as u8
    })
}
