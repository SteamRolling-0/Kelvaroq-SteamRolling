// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;

const LANGUAGE: u16 = 0x0409;
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;

const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <!-- Windows 10 and Windows 11 -->
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#;

pub fn run() {
    println!("cargo:rerun-if-changed=assets/kelvaroq.ico");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=KELVAROQ_RES_BREAK");
    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if !windows || !msvc {
        return;
    }
    let ico = std::fs::read("assets/kelvaroq.ico").expect("assets/kelvaroq.ico");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let description = if std::env::var_os("KELVAROQ_RES_BREAK").is_some() { "Engine" } else { "Kelvaroq" };
    let res = resources(&ico, &version, description);
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("kelvaroq-engine.res");
    std::fs::write(&out, res).expect("writing the resources");
    println!("cargo:rustc-link-arg-bin=kelvaroq-engine={}", out.display());
    println!("cargo:rustc-link-arg-bin=kelvaroq-engine=/MANIFEST:NO");
}

fn pad4(v: &mut Vec<u8>) {
    while v.len() % 4 != 0 {
        v.push(0);
    }
}

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn entry(out: &mut Vec<u8>, kind: u16, name: u16, flags: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    out.extend_from_slice(&[0xff, 0xff]);
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&[0xff, 0xff]);
    out.extend_from_slice(&name.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&LANGUAGE.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(data);
    pad4(out);
}

fn block(key: &str, value: &[u8], text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0u8; 6];
    b.extend_from_slice(&utf16z(key));
    pad4(&mut b);
    b.extend_from_slice(value);
    for child in children {
        pad4(&mut b);
        b.extend_from_slice(child);
    }
    let length = b.len() as u16;
    let value_length = if text { (value.len() / 2) as u16 } else { value.len() as u16 };
    b[0..2].copy_from_slice(&length.to_le_bytes());
    b[2..4].copy_from_slice(&value_length.to_le_bytes());
    b[4..6].copy_from_slice(&u16::from(text || value.is_empty()).to_le_bytes());
    b
}

fn version_info(version: &str, description: &str) -> Vec<u8> {
    let mut n = [0u16; 4];
    for (i, part) in version.split(['.', '-', '+']).take(3).enumerate() {
        n[i] = part.parse().unwrap_or(0);
    }
    let ms = (u32::from(n[0]) << 16) | u32::from(n[1]);
    let ls = (u32::from(n[2]) << 16) | u32::from(n[3]);
    let mut fixed = Vec::new();
    for v in [0xFEEF_04BDu32, 0x0001_0000, ms, ls, ms, ls, 0x3F, 0, 0x0004_0004, 1, 0, 0, 0] {
        fixed.extend_from_slice(&v.to_le_bytes());
    }
    let file_version = format!("{}.{}.{}.0", n[0], n[1], n[2]);
    let strings: Vec<Vec<u8>> = [
        ("CompanyName", "Kelvaroq"),
        ("FileDescription", description),
        ("FileVersion", file_version.as_str()),
        ("InternalName", "kelvaroq-engine"),
        ("OriginalFilename", "kelvaroq-engine.exe"),
        ("ProductName", "Kelvaroq"),
        ("ProductVersion", version),
    ]
    .iter()
    .map(|(k, v)| block(k, &utf16z(v), true, &[]))
    .collect();
    let table = block("040904B0", &[], true, &strings);
    let string_info = block("StringFileInfo", &[], true, &[table]);
    let translation = [LANGUAGE.to_le_bytes(), 1200u16.to_le_bytes()].concat();
    let var = block("Translation", &translation, false, &[]);
    let var_info = block("VarFileInfo", &[], true, &[var]);
    block("VS_VERSION_INFO", &fixed, false, &[string_info, var_info])
}

fn resources(ico: &[u8], version: &str, description: &str) -> Vec<u8> {
    let word = |at: usize| u16::from_le_bytes([ico[at], ico[at + 1]]);
    let dword = |at: usize| u32::from_le_bytes([ico[at], ico[at + 1], ico[at + 2], ico[at + 3]]);
    assert!(ico.len() >= 6 && word(0) == 0 && word(2) == 1, "an .ico file");
    let count = word(4) as usize;
    let mut out = vec![0u8; 32];
    out[4] = 32;
    out[8..10].copy_from_slice(&[0xff, 0xff]);
    out[12..14].copy_from_slice(&[0xff, 0xff]);
    let mut group = Vec::new();
    group.extend_from_slice(&[0, 0, 1, 0]);
    group.extend_from_slice(&(count as u16).to_le_bytes());
    for i in 0..count {
        let at = 6 + 16 * i;
        let (size, offset) = (dword(at + 8) as usize, dword(at + 12) as usize);
        let id = (i + 1) as u16;
        entry(&mut out, RT_ICON, id, 0x1010, &ico[offset..offset + size]);
        group.extend_from_slice(&ico[at..at + 12]);
        group.extend_from_slice(&id.to_le_bytes());
    }
    entry(&mut out, RT_GROUP_ICON, 1, 0x1030, &group);
    entry(&mut out, RT_VERSION, 1, 0x0030, &version_info(version, description));
    entry(&mut out, RT_MANIFEST, 1, 0x1030, MANIFEST.as_bytes());
    out
}
