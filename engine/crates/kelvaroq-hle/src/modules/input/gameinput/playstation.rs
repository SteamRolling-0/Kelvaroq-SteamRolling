// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::{Duration, Instant};

use super::{
    A, B, DOWN, LEFT, LEFT_SHOULDER, LEFT_STICK, MENU, PadState, RIGHT, RIGHT_SHOULDER,
    RIGHT_STICK, UP, VIEW, X, Y,
};

use super::route::{DUALSENSE, DUALSHOCK4, SONY};

pub(super) use super::dualsense::Sony;

const DONGLE: u16 = 0x0BA0;

impl Sony {
    pub(super) fn of(vendor: u16, product: u16) -> Option<Sony> {
        if vendor != SONY {
            None
        } else if DUALSHOCK4.contains(&product) {
            Some(Sony::DualShock4)
        } else if DUALSENSE.contains(&product) {
            Some(Sony::DualSense)
        } else {
            None
        }
    }

    #[cfg(windows)]
    pub(super) fn name(self) -> &'static str {
        match self {
            Sony::DualShock4 => "DualShock 4",
            Sony::DualSense => "DualSense",
        }
    }
}

const RESEND_FIRST: Duration = Duration::from_millis(250);
const RESEND_MOST: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Retry {
    at: Option<(Instant, Duration)>,
}

impl Retry {
    fn waits(&self, now: Instant) -> bool {
        self.at.is_some_and(|(at, _)| now < at)
    }

    fn failed(&mut self, now: Instant) {
        let pause = self
            .at
            .map_or(RESEND_FIRST, |(_, last)| (last * 2).min(RESEND_MOST));
        self.at = Some((now + pause, pause));
    }

    fn went(&mut self) {
        self.at = None;
    }
}

fn hat(value: u8) -> u32 {
    match value & 0xF {
        0 => UP,
        1 => UP | RIGHT,
        2 => RIGHT,
        3 => RIGHT | DOWN,
        4 => DOWN,
        5 => DOWN | LEFT,
        6 => LEFT,
        7 => LEFT | UP,
        _ => 0,
    }
}

const BUTTONS: [(usize, u8, u32); 11] = [
    (0, 0x10, X),
    (0, 0x20, A),
    (0, 0x40, B),
    (0, 0x80, Y),
    (1, 0x01, LEFT_SHOULDER),
    (1, 0x02, RIGHT_SHOULDER),
    (1, 0x10, VIEW),
    (1, 0x20, MENU),
    (1, 0x40, LEFT_STICK),
    (1, 0x80, RIGHT_STICK),
    (2, 0x02, VIEW),
];

const HOME: (usize, u8) = (2, 0x01);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Report {
    pub pad: PadState,
    pub home: bool,
}

fn axis(v: u8) -> f32 {
    let d = f32::from(v) - 128.0;
    if d >= 0.0 { d / 127.0 } else { d / 128.0 }
}

pub(super) fn read(pad: Sony, report: &[u8], bluetooth: bool) -> Option<Report> {
    let (sticks, triggers, buttons) = match (pad, report.first()?, bluetooth) {
        (Sony::DualSense, 0x01, false) => (1, 5, 8),
        (Sony::DualSense, 0x31, true) => (2, 6, 9),
        (Sony::DualSense, 0x01, true) => (1, 8, 5),
        (Sony::DualShock4, 0x01, _) => (1, 8, 5),
        (Sony::DualShock4, 0x11, _) => (3, 10, 7),
        _ => return None,
    };
    if report.len() < sticks + 4 || report.len() < triggers + 2 || report.len() < buttons + 3 {
        return None;
    }
    let bytes = &report[buttons..buttons + 3];
    let pad = PadState {
        buttons: BUTTONS
            .iter()
            .filter(|&&(byte, mask, _)| bytes[byte] & mask != 0)
            .fold(hat(bytes[0]), |all, &(_, _, bit)| all | bit),
        left_trigger: f32::from(report[triggers]) / 255.0,
        right_trigger: f32::from(report[triggers + 1]) / 255.0,
        left_x: axis(report[sticks]),
        left_y: -axis(report[sticks + 1]),
        right_x: axis(report[sticks + 2]),
        right_y: -axis(report[sticks + 3]),
    };
    Some(Report {
        pad,
        home: bytes[HOME.0] & HOME.1 != 0,
    })
}

fn dongle_empty(report: &[u8]) -> bool {
    report.len() >= 64 && report[0] == 0x01 && report[31] & 0x04 != 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Off,
    Auto,
    Both,
}

pub(super) fn mode() -> Mode {
    static MODE: std::sync::LazyLock<Mode> = std::sync::LazyLock::new(|| {
        let value = std::env::var("KELVAROQ_PS_PADS").unwrap_or_default();
        let mode = match value.trim() {
            "0" => Mode::Off,
            v if v.eq_ignore_ascii_case("off") => Mode::Off,
            v if v.eq_ignore_ascii_case("both") => Mode::Both,
            _ => Mode::Auto,
        };
        tracing::info!(?mode, "PlayStation pads (KELVAROQ_PS_PADS)");
        mode
    });
    *MODE
}

#[cfg(windows)]
mod discovery;

#[cfg(windows)]
pub(super) use host::{info, pads, release_all, rumble, seat, usb_dualsenses};

#[cfg(windows)]
mod host {
    use std::os::windows::io::{AsRawHandle, OwnedHandle};
    use std::sync::atomic::Ordering;
    use std::sync::{LazyLock, Mutex, PoisonError};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, GetLastError, HANDLE, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Storage::FileSystem::{ReadFile, WriteFile};
    use windows_sys::Win32::System::IO::{
        CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED,
    };
    use windows_sys::Win32::System::Threading::CreateEventW;

    use super::super::dualsense::{FREE, Haptics, Hold, Sent, report as out_report};
    use super::super::haptics;
    use super::super::pad_effects;
    use super::discovery::Reports;
    use super::{Report, Retry, Sony, dongle_empty, read as parse};

    mod scan;

    pub(super) const SCAN: Duration = Duration::from_secs(2);

    const QUIET_MS: u32 = 500;

    const WRITE_MS: u32 = 100;

    pub(super) const LIGHT_SETTLE: Duration = Duration::from_millis(3500);

    pub(super) const LIGHT_REFRESH: Duration = Duration::from_secs(1);

    struct Pad {
        id: u64,
        key: u64,
        kind: Sony,
        product: u16,
        bluetooth: bool,
        path: Vec<u16>,
        input_only: bool,
        mac: Option<[u8; 6]>,
        state: Option<Report>,
        rumble: (u16, u16),
        levels: (f32, f32),
        seated: bool,
        released: bool,
    }

    static RELEASING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    pub(in super::super) fn release_all(most: std::time::Duration) -> bool {
        RELEASING.store(true, Ordering::SeqCst);
        haptics::silence();
        let until = Instant::now() + most;
        loop {
            if lock().iter().all(|pad| pad.released) {
                return true;
            }
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    static PADS: Mutex<Vec<Pad>> = Mutex::new(Vec::new());

    fn lock() -> std::sync::MutexGuard<'static, Vec<Pad>> {
        PADS.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(in super::super) fn pads() -> Vec<(u64, u64, (Sony, Report))> {
        static STARTED: LazyLock<()> = LazyLock::new(|| {
            let spawned = std::thread::Builder::new()
                .name("kelvaroq-ps-pads".into())
                .spawn(|| {
                    loop {
                        scan::refresh();
                        std::thread::sleep(SCAN);
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!(%e, "PlayStation pads: no scan thread, none is read");
            }
        });
        LazyLock::force(&STARTED);
        scan::readings(&lock())
    }

    pub(in super::super) fn info(id: u64) -> Option<(Sony, u16, bool)> {
        lock()
            .iter()
            .find(|pad| pad.id == id)
            .map(|pad| (pad.kind, pad.product, pad.bluetooth))
    }

    pub(in super::super) fn rumble(id: u64, low: u16, high: u16, left: f32, right: f32) {
        if let Some(pad) = lock().iter_mut().find(|pad| pad.id == id) {
            pad.rumble = (low, high);
            pad.levels = (left, right);
        }
    }

    pub(in super::super) fn seat(ids: &[u64]) {
        for pad in lock().iter_mut() {
            pad.seated = ids.contains(&pad.id);
        }
    }

    pub(in super::super) fn usb_dualsenses() -> Vec<(u64, bool)> {
        lock()
            .iter()
            .filter(|pad| pad.kind == Sony::DualSense && !pad.bluetooth)
            .map(|pad| (pad.id, pad.seated && !pad.input_only))
            .collect()
    }

    fn write(handle: HANDLE, event: HANDLE, report: &[u8]) -> bool {
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event;
        let mut put = 0;
        let started = unsafe {
            WriteFile(
                handle,
                report.as_ptr(),
                report.len() as u32,
                std::ptr::null_mut(),
                &mut overlapped,
            )
        };
        if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
            return false;
        }
        if unsafe { GetOverlappedResultEx(handle, &overlapped, &mut put, WRITE_MS, 0) } != 0 {
            return true;
        }
        unsafe {
            CancelIoEx(handle, &overlapped);
            GetOverlappedResult(handle, &overlapped, &mut put, 1);
        }
        false
    }

    #[derive(Clone, Copy)]
    struct Link {
        pad: Sony,
        dongle: bool,
        bluetooth: bool,
        emulation: Haptics,
    }

    fn reader(device: OwnedHandle, id: u64, link: Link, mut reports: Reports) {
        let handle = device.as_raw_handle();
        let Link {
            pad: kind,
            dongle,
            bluetooth,
            emulation,
        } = link;
        let connected = Instant::now();
        let mut light_at: Option<Instant> = None;
        let set = |state: Option<Report>| {
            lock().iter_mut().find(|pad| pad.id == id).map(|pad| {
                pad.state = state;
                (pad.rumble, pad.levels, pad.seated)
            })
        };
        let (event, wrote) = unsafe {
            (
                CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
                CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()),
            )
        };
        let mut sent = Sent::default();
        let (mut wanted, mut levels, mut seated) = ((0u16, 0u16), (0.0f32, 0.0f32), false);
        let mut retry = Retry::default();
        let (mut failures, mut failed_said, mut back_said) = (0u32, false, false);
        let mut reports_sent = 0u64;
        let mut seen: Vec<u8> = Vec::new();
        let why = 'pad: loop {
            if event.is_null() {
                break 'pad "no event";
            }
            let releasing = RELEASING.load(Ordering::SeqCst);
            let (left, right, light) = if releasing {
                (FREE, FREE, None)
            } else {
                pad_effects::for_pad(kind, seated, levels)
            };
            let asked = haptics::Asked {
                kind,
                emulation,
                motors: wanted,
                releasing,
            };
            let plan = haptics::plan_for(id, asked, pad_effects::vibration());
            let hold = Hold {
                motors: plan.motors,
                left,
                right,
                light,
                haptics: plan.haptics,
                light_ready: connected.elapsed() >= LIGHT_SETTLE,
                light_stale: light_at.is_some_and(|at| at.elapsed() >= LIGHT_REFRESH),
            };
            if releasing
                && (reports.output == 0 || sent.next(&hold).is_none())
                && let Some(pad) = lock().iter_mut().find(|pad| pad.id == id)
            {
                pad.released = true;
            }
            if reports.output > 0
                && !wrote.is_null()
                && !retry.waits(Instant::now())
                && let Some((out, after)) = sent.next(&hold)
            {
                let report = out_report(kind, bluetooth, sent.sequence, reports.output, &out);
                pad_effects::said_sent(kind, bluetooth, &out, &report);
                reports_sent += 1;
                let went = write(handle, wrote, &report);
                if went {
                    if out.light.is_some() {
                        light_at = Some(Instant::now());
                    }
                    if out.light_setup {
                        tracing::info!(
                            pad = kind.name(),
                            bluetooth,
                            "a PlayStation pad's light bar follows the title's colours"
                        );
                    }
                    sent = after;
                    retry.went();
                } else {
                    retry.failed(Instant::now());
                }
                if went {
                    if failures > 0 && !back_said {
                        back_said = true;
                        tracing::info!(
                            pad = kind.name(),
                            bluetooth,
                            failures,
                            "a PlayStation pad's output report went out after failing"
                        );
                    }
                    failures = 0;
                } else {
                    failures = failures.saturating_add(1);
                    if !failed_said {
                        failed_said = true;
                        tracing::info!(
                            pad = kind.name(),
                            bluetooth,
                            "a PlayStation pad's output report did not go out"
                        );
                    }
                }
            }
            let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
            overlapped.hEvent = event;
            let mut got = 0;
            let started = unsafe {
                ReadFile(
                    handle,
                    reports.input.as_mut_ptr(),
                    reports.input.len() as u32,
                    std::ptr::null_mut(),
                    &mut overlapped,
                )
            };
            if started == 0 && unsafe { GetLastError() } != ERROR_IO_PENDING {
                break 'pad "read failed";
            }
            loop {
                let done =
                    unsafe { GetOverlappedResultEx(handle, &overlapped, &mut got, QUIET_MS, 0) };
                if done != 0 {
                    if got == 0 {
                        break 'pad "read nothing";
                    }
                    break;
                }
                if unsafe { GetLastError() } != WAIT_TIMEOUT {
                    break 'pad "read failed";
                }
                set(None);
                if !reports.keep_reading(&device, kind) {
                    unsafe {
                        CancelIoEx(handle, &overlapped);
                        GetOverlappedResult(handle, &overlapped, &mut got, 1);
                    }
                    break 'pad "not answering";
                }
            }
            let report = &reports.input[..got as usize];
            if let Some(&id) = report.first()
                && !seen.contains(&id)
            {
                seen.push(id);
                let bytes: Vec<String> =
                    report.iter().take(80).map(|b| format!("{b:02x}")).collect();
                tracing::info!(
                    pad = kind.name(),
                    bluetooth,
                    len = report.len(),
                    "PlayStation pad: first report {id:#04x}: {}",
                    bytes.join(" ")
                );
            }
            let state = if dongle && dongle_empty(report) {
                Some(None)
            } else {
                parse(kind, report, bluetooth).map(Some)
            };
            if let Some(state) = state
                && let Some((asked, asked_levels, in_seat)) = set(state)
            {
                wanted = asked;
                levels = asked_levels;
                seated = in_seat;
            }
        };
        tracing::info!(
            why,
            pad = kind.name(),
            bluetooth,
            reports_sent,
            "PlayStation pad disconnected"
        );
        haptics::gone(id);
        lock().retain(|pad| pad.id != id);
        unsafe {
            for event in [event, wrote] {
                if !event.is_null() {
                    CloseHandle(event);
                }
            }
        }
    }
}
