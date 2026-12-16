// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::io::Write as _;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, IDXGIAdapter,
    IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource, IDXGISwapChain3,
};
use windows::core::{IUnknown, Interface};
use windows_sys::Win32::System::Performance::QueryPerformanceFrequency;

pub(crate) const BAND: [u32; 2] = [512, 256];

const LINE: Duration = Duration::from_secs(5);

const REPEAT_SHARE: f64 = 0.1;

const SMALL_SHARE: f64 = 0.5;

pub(crate) fn watch(swap_chain: &IDXGISwapChain3) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    let Some(value) = std::env::var_os("KELVAROQ_SCREEN_FRAMES").filter(|v| !v.is_empty()) else {
        return;
    };
    ONCE.call_once(|| {
        let file = (value != "1").then(|| std::path::PathBuf::from(&value));
        match Screen::of(swap_chain) {
            Ok(screen) => {
                let spawned = std::thread::Builder::new()
                    .name("kelvaroq-screen-frames".into())
                    .spawn(move || run(screen, file));
                if let Err(e) = spawned {
                    tracing::warn!(error = %e, "screen frames: no thread (KELVAROQ_SCREEN_FRAMES)");
                }
            }
            Err(why) => {
                tracing::warn!("screen frames: nothing measured (KELVAROQ_SCREEN_FRAMES): {why}")
            }
        }
    });
}

struct Screen {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    output: IDXGIOutput1,
    duplication: IDXGIOutputDuplication,
    band: [u32; 4],
    staging: Option<ID3D11Texture2D>,
}

unsafe impl Send for Screen {}

impl Screen {
    fn of(swap_chain: &IDXGISwapChain3) -> Result<Screen, String> {
        unsafe {
            let output = swap_chain
                .GetContainingOutput()
                .map_err(|e| format!("no output holds the window ({e})"))?;
            let adapter: IDXGIAdapter = output
                .GetParent()
                .map_err(|e| format!("the output's card is not known ({e})"))?;
            let output: IDXGIOutput1 = output
                .cast()
                .map_err(|e| format!("no IDXGIOutput1 ({e})"))?;
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .map_err(|e| format!("no Direct3D 11 device on the output's card ({e})"))?;
            let device: ID3D11Device = device.ok_or("no Direct3D 11 device")?;
            let context = context.ok_or("no Direct3D 11 context")?;
            let duplication = duplicate(&output, &device)?;
            let desc = output
                .GetDesc()
                .map_err(|e| format!("the output's size is not known ({e})"))?;
            let r = desc.DesktopCoordinates;
            let size = [
                (r.right - r.left).max(0) as u32,
                (r.bottom - r.top).max(0) as u32,
            ];
            Ok(Screen {
                device,
                context,
                output,
                duplication,
                band: band_of(size),
                staging: None,
            })
        }
    }

    fn next(&mut self, timeout: u32) -> Result<Option<(i64, u32, Vec<u8>)>, String> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        let acquired = unsafe {
            self.duplication
                .AcquireNextFrame(timeout, &mut info, &mut resource)
        };
        match acquired {
            Ok(()) => {}
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
            Err(e) if e.code() == DXGI_ERROR_ACCESS_LOST => {
                self.duplication = duplicate(&self.output, &self.device)?;
                return Ok(None);
            }
            Err(e) => return Err(format!("the duplication stopped ({e})")),
        }
        let read = (|| -> Result<Option<(i64, u32, Vec<u8>)>, String> {
            if info.LastPresentTime == 0 {
                return Ok(None);
            }
            let texture: ID3D11Texture2D = resource
                .as_ref()
                .ok_or("no picture")?
                .cast()
                .map_err(|e| format!("the picture is no texture ({e})"))?;
            let bytes = self.band_of(&texture)?;
            Ok(Some((info.LastPresentTime, info.AccumulatedFrames, bytes)))
        })();
        unsafe {
            let _ = self.duplication.ReleaseFrame();
        }
        read
    }

    fn band_of(&mut self, texture: &ID3D11Texture2D) -> Result<Vec<u8>, String> {
        let [left, top, width, height] = self.band;
        unsafe {
            if self.staging.is_none() {
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                texture.GetDesc(&mut desc);
                if desc.Format.0 != 87 && desc.Format.0 != 28 {
                    return Err(format!(
                        "the desktop's format {} is not an 8-bit one (an HDR desktop?)",
                        desc.Format.0
                    ));
                }
                let staging = D3D11_TEXTURE2D_DESC {
                    Width: width,
                    Height: height,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: desc.Format,
                    SampleDesc: DXGI_SAMPLE_DESC {
                        Count: 1,
                        Quality: 0,
                    },
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                };
                let mut made = None;
                self.device
                    .CreateTexture2D(&staging, None, Some(&mut made))
                    .map_err(|e| format!("no read-back texture ({e})"))?;
                self.staging = made;
            }
            let staging = self.staging.as_ref().ok_or("no read-back texture")?;
            let area = D3D11_BOX {
                left,
                top,
                front: 0,
                right: left + width,
                bottom: top + height,
                back: 1,
            };
            self.context
                .CopySubresourceRegion(staging, 0, 0, 0, 0, texture, 0, Some(&area));
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(|e| format!("the band was not read ({e})"))?;
            let row = width as usize * 4;
            let mut bytes = Vec::with_capacity(row * height as usize);
            for y in 0..height as usize {
                let at = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize);
                bytes.extend_from_slice(std::slice::from_raw_parts(at, row));
            }
            self.context.Unmap(staging, 0);
            Ok(bytes)
        }
    }
}

fn duplicate(
    output: &IDXGIOutput1,
    device: &ID3D11Device,
) -> Result<IDXGIOutputDuplication, String> {
    let device: IUnknown = device
        .cast()
        .map_err(|e| format!("the device is no IUnknown ({e})"))?;
    unsafe { output.DuplicateOutput(&device) }.map_err(|e| {
        format!("the output was not duplicated ({e}; an HDR desktop, or another duplication?)")
    })
}

fn band_of(size: [u32; 2]) -> [u32; 4] {
    let width = BAND[0].min(size[0]).max(1);
    let height = BAND[1].min(size[1]).max(1);
    [
        (size[0] - width.min(size[0])) / 2,
        (size[1] - height.min(size[1])) / 2,
        width,
        height,
    ]
}

pub(crate) fn difference(a: &[u8], b: &[u8]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 255.0;
    }
    let (mut sum, mut n) = (0u64, 0u64);
    for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        sum += pa
            .iter()
            .zip(pb)
            .take(3)
            .map(|(x, y)| u64::from(x.abs_diff(*y)))
            .sum::<u64>();
        n += 3;
    }
    if n == 0 { 255.0 } else { sum as f64 / n as f64 }
}

#[derive(Default)]
pub(crate) struct Window {
    pub(crate) updates: Vec<(f64, u32, f64)>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Summary {
    pub(crate) updates: usize,
    pub(crate) folded: u64,
    pub(crate) repeats: usize,
    pub(crate) distinct_per_s: f64,
    pub(crate) distinct_gap_ms: f64,
    pub(crate) small_share: f64,
    pub(crate) median_difference: f64,
}

impl Window {
    pub(crate) fn summary(&self) -> Option<Summary> {
        if self.updates.len() < 2 {
            return None;
        }
        let mut differences: Vec<f64> = self.updates.iter().map(|u| u.2).collect();
        differences.sort_by(f64::total_cmp);
        let median = differences[differences.len() / 2];
        let repeat = |d: f64| d <= median * REPEAT_SHARE;
        let repeats = self.updates.iter().filter(|u| repeat(u.2)).count();
        let small = self
            .updates
            .iter()
            .filter(|u| u.2 < median * SMALL_SHARE)
            .count();
        let folded = self
            .updates
            .iter()
            .map(|u| u64::from(u.1.saturating_sub(1)))
            .sum();
        let distinct: Vec<f64> = self
            .updates
            .iter()
            .filter(|u| !repeat(u.2))
            .map(|u| u.0)
            .collect();
        let span = self.updates.last().map_or(0.0, |l| l.0) - self.updates[0].0;
        let mut gaps: Vec<f64> = distinct
            .windows(2)
            .map(|w| (w[1] - w[0]) * 1000.0)
            .collect();
        gaps.sort_by(f64::total_cmp);
        Some(Summary {
            updates: self.updates.len(),
            folded,
            repeats,
            distinct_per_s: if span > 0.0 {
                distinct.len() as f64 / span
            } else {
                0.0
            },
            distinct_gap_ms: gaps.get(gaps.len() / 2).copied().unwrap_or(0.0),
            small_share: small as f64 / self.updates.len() as f64,
            median_difference: median,
        })
    }
}

fn run(mut screen: Screen, file: Option<std::path::PathBuf>) {
    let mut hz = 0i64;
    unsafe { QueryPerformanceFrequency(&mut hz) };
    let hz = hz.max(1) as f64;
    let mut out = file.and_then(|path| match std::fs::File::create(&path) {
        Ok(f) => Some(std::io::BufWriter::new(f)),
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "screen frames: no file; the lines alone");
            None
        }
    });
    if let Some(out) = out.as_mut() {
        let _ = writeln!(out, "present_qpc,folded,difference");
    }
    tracing::info!(
        band = ?screen.band,
        "screen frames: each update of the screen compared with the one before, a line every 5 s (KELVAROQ_SCREEN_FRAMES)"
    );
    let mut before: Option<Vec<u8>> = None;
    let mut window = Window::default();
    let mut line_at = Instant::now() + LINE;
    loop {
        match screen.next(50) {
            Ok(Some((at, folded, bytes))) => {
                if let Some(last) = &before {
                    let d = difference(last, &bytes);
                    window.updates.push((at as f64 / hz, folded, d));
                    if let Some(out) = out.as_mut() {
                        let _ = writeln!(out, "{at},{},{d:.3}", folded.saturating_sub(1));
                    }
                }
                before = Some(bytes);
            }
            Ok(None) => {}
            Err(why) => {
                tracing::warn!("screen frames: stopped: {why}");
                return;
            }
        }
        if Instant::now() < line_at {
            continue;
        }
        line_at = Instant::now() + LINE;
        if let Some(s) = window.summary() {
            tracing::info!(
                updates = s.updates,
                folded = s.folded,
                repeats = s.repeats,
                distinct_per_s = format_args!("{:.1}", s.distinct_per_s),
                distinct_gap_ms = format_args!("{:.2}", s.distinct_gap_ms),
                small_steps_pct = format_args!("{:.1}", s.small_share * 100.0),
                median_difference = format_args!("{:.3}", s.median_difference),
                generated_confirmed = ?crate::presentation::framegen::confirmed::generated_per_frame(),
                "screen frames: the last 5 s as the screen showed them (updates, presents folded unseen, repeats, \
                 distinct pictures a second)"
            );
        }
        if let Some(out) = out.as_mut() {
            let _ = out.flush();
        }
        window = Window::default();
    }
}
