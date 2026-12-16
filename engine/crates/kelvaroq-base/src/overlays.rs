// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

const NVIDIA_CAPTURE: &str = "nvspcap";

pub const OVERLAYS: [(&str, &str); 14] = [
    ("gameoverlayrenderer", "Steam overlay"),
    ("discordhook", "Discord overlay"),
    ("rtsshooks", "RivaTuner Statistics Server (MSI Afterburner)"),
    ("graphics-hook", "OBS capture"),
    (NVIDIA_CAPTURE, "NVIDIA capture module"),
    ("eosovh", "Epic Games overlay"),
    ("igo64", "EA app overlay"),
    ("nahimic", "Nahimic audio overlay"),
    ("reshade", "ReShade"),
    ("specialk", "Special K"),
    ("bdcam", "Bandicam"),
    ("fraps", "Fraps"),
    ("dxtory", "Dxtory"),
    ("overwolf", "Overwolf"),
];

pub fn overlay(name: &str) -> Option<&'static str> {
    let file = file_name(name);
    OVERLAYS.iter().find(|(start, _)| starts_with_folded(file, start)).map(|&(_, shown)| shown)
}

pub fn nvidia_capture(name: &str) -> bool {
    starts_with_folded(file_name(name), NVIDIA_CAPTURE)
}

fn file_name(name: &str) -> &[u8] {
    let bytes = name.as_bytes();
    let from = bytes.iter().rposition(|&b| b == b'\\' || b == b'/').map_or(0, |at| at + 1);
    &bytes[from..]
}

fn starts_with_folded(file: &[u8], start: &str) -> bool {
    file.get(..start.len()).is_some_and(|head| head.eq_ignore_ascii_case(start.as_bytes()))
}
