// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![windows_subsystem = "windows"]

use std::ffi::c_void;
use std::process::ExitCode;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
    PROCESS_VM_READ, TerminateProcess, WaitForSingleObject,
};

const LOOK_MS: u32 = 250;
const DEADLINE: u64 = (1 << 56) - 1;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let pid = args.next().and_then(|a| a.parse::<u32>().ok());
    let at = args.next().and_then(|a| usize::from_str_radix(a.trim_start_matches("0x"), 16).ok());
    let (Some(pid), Some(at)) = (pid, at) else {
        return ExitCode::from(2);
    };
    let (mut logs, mut state) = (None, None);
    for arg in args {
        match arg.strip_prefix("state=") {
            Some(a) => state = usize::from_str_radix(a.trim_start_matches("0x"), 16).ok(),
            None => logs = Some(std::path::PathBuf::from(arg)),
        }
    }
    let run = unsafe {
        OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)
    };
    if run.is_null() {
        return ExitCode::from(1);
    }
    let mut last = None;
    let stopping = watch(run, at, state, &mut last);
    let mut code = 0u32;
    let ended = unsafe { GetExitCodeProcess(run, &mut code) } != 0;
    if let (Some(logs), true, false) = (logs, ended, stopping)
        && let Some(text) = unreported(code, &now_utc(), last.as_ref().map(|l: &Last| (l.text.as_str(), l.age_ms())))
    {
        let (stem, body) = text;
        let _ = std::fs::write(logs.join(format!("{stem}.txt")), body);
    }
    unsafe { CloseHandle(run) };
    ExitCode::SUCCESS
}

struct Last {
    text: String,
    at_ms: u64,
}

impl Last {
    fn age_ms(&self) -> u64 {
        unsafe { GetTickCount64() }.saturating_sub(self.at_ms)
    }
}

fn watch(run: HANDLE, at: usize, state: Option<usize>, last: &mut Option<Last>) -> bool {
    let mut stopping = false;
    while unsafe { WaitForSingleObject(run, LOOK_MS) } == WAIT_TIMEOUT {
        if let Some(state) = state
            && let Some(text) = last_state(run, state)
        {
            *last = Some(Last { text, at_ms: unsafe { GetTickCount64() } });
        }
        let Some(word) = stop_word(run, at) else { continue };
        stopping = word != 0;
        if word == 0 {
            continue;
        }
        if unsafe { GetTickCount64() } >= word & DEADLINE {
            unsafe { TerminateProcess(run, (word >> 56) as u32) };
            return true;
        }
    }
    stopping
}

fn stop_word(run: HANDLE, at: usize) -> Option<u64> {
    let read = || {
        let mut word = 0u64;
        let ok = unsafe {
            ReadProcessMemory(run, at as *const c_void, (&raw mut word).cast(), size_of::<u64>(), null_mut())
        } != 0;
        ok.then_some(word)
    };
    let first = read()?;
    (read()? == first).then_some(first)
}

fn last_state(run: HANDLE, at: usize) -> Option<String> {
    let mut bytes = vec![0u8; kelvaroq_core::last_state::BYTES];
    let ok = unsafe {
        ReadProcessMemory(run, at as *const c_void, bytes.as_mut_ptr().cast(), bytes.len(), null_mut())
    } != 0;
    if !ok {
        return None;
    }
    kelvaroq_core::last_state::read(&bytes).map(|(_, text)| text).filter(|t| !t.is_empty())
}

fn now_utc() -> [u16; 6] {
    use windows_sys::Win32::System::SystemInformation::GetSystemTime;
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { GetSystemTime(&mut t) };
    [t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond]
}

fn unreported(code: u32, at: &[u16; 6], state: Option<(&str, u64)>) -> Option<(String, String)> {
    const CONTROL_C: u32 = 0xC000_013A;
    if code < 0xC000_0000 || code == CONTROL_C {
        return None;
    }
    let what = match code {
        0xC000_0409 => {
            "a fast fail: a library ended the process itself, as the graphics driver's shader compiler \
             does when it runs out of memory"
        }
        0xC000_00FD => "a stack overflow",
        0xC000_0005 => "an access violation",
        0xC000_0142 => "a library that failed to start",
        0xC000_012D => "the system's commit limit reached",
        0xC000_0017 => "memory refused by the system",
        _ => "an exception",
    };
    let [y, mo, d, h, mi, s] = *at;
    let stem = format!("crash-{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}");
    let mut text = format!(
        "cause: crash\ncode: 0x{code:08X}\ntime: {y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z\nsummary: The game \
         ended at once, without its own report: Windows stopped it with code 0x{code:08X}, {what}.\nwritten by: \
         the stop watcher (kelvaroq-watch), after the run had gone; no backtrace, no minidump: the engine's log \
         beside this file holds what came before.\n"
    );
    if let Some((state, ms)) = state {
        text.push_str(&format!("engine state: as the engine left it, read {ms} ms before the end:\n"));
        for line in state.lines() {
            text.push_str("  ");
            text.push_str(line);
            text.push('\n');
        }
    }
    Some((stem, text))
}
