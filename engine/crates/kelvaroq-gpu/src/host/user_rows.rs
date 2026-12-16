// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_shader::emit::Vendor;

pub(super) fn line(setting: Option<&str>, on: bool, vendor: Vendor) -> String {
    let setting = match setting.map(str::trim) {
        Some("0") => "0",
        Some("1") => "1",
        _ => "auto",
    };
    let maker = match vendor {
        Vendor::Amd => "AMD",
        Vendor::Nvidia => "NVIDIA",
        Vendor::Intel => "Intel",
        Vendor::Other => "other",
    };
    format!("user data dynamic row: {setting} -> {} ({maker})", if on { "on" } else { "off" })
}
