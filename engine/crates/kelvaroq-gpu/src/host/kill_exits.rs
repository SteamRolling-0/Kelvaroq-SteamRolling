// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_shader::emit::Vendor;

pub(super) fn line(setting: Option<&str>, leaves: bool, goes_on: bool, vendor: Vendor) -> String {
    let setting = match setting.map(str::trim) {
        Some("0") => "0",
        Some("1") => "1",
        Some("go-on") => "go-on",
        _ => "auto",
    };
    let maker = match vendor {
        Vendor::Amd => "AMD",
        Vendor::Nvidia => "NVIDIA",
        Vendor::Intel => "Intel",
        Vendor::Other => "other",
    };
    let outcome = match (leaves, goes_on) {
        (true, _) => "on",
        (false, true) => "go-on",
        (false, false) => "off",
    };
    format!("kill exits: {setting} -> {outcome} ({maker})")
}
