// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_hle::platform;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum For {
    Run,
    Precompile,
}

pub(crate) fn check(asked_for: For) {
    if let Err(why) = platform::requirements() {
        stop(asked_for, &why)
    }
}

fn stop(asked_for: For, why: &platform::Unsupported) -> ! {
    kelvaroq_hle::settings::write_capabilities();
    tell_player(&why.summary);
    match asked_for {
        For::Run => kelvaroq_loader::report::stop(kelvaroq_loader::report::Cause::Unsupported, 0, &why.summary, &why.detail),
        For::Precompile => {
            println!("precompile-unsupported {}", why.summary);
            eprintln!("unsupported: {}", why.detail);
            std::process::exit(2)
        }
    }
}

fn tell_player(summary: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MB_TOPMOST, MessageBoxW};
    if std::env::var_os("KELVAROQ_LAUNCHER").is_some() {
        return;
    }
    let text: Vec<u16> = summary.encode_utf16().chain([0]).collect();
    let caption: Vec<u16> = "Kelvaroq".encode_utf16().chain([0]).collect();
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), caption.as_ptr(), MB_OK | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST)
    };
}
