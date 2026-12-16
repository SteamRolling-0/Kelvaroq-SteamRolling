// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use windows::Win32::Foundation::{GENERIC_READ, HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS, DeleteObject, HGDIOBJ,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory, IWICPalette,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, GCLP_HICON, GCLP_HICONSM, HICON, ICON_BIG, ICON_SMALL, ICONINFO, IMAGE_ICON, LR_DEFAULTCOLOR,
    LoadImageW, SM_CXICON, SM_CXSMICON, SendMessageW, SetClassLongPtrW, SetWindowTextW, WM_SETICON,
};
use windows::core::{BOOL, PCWSTR};

pub const ENGINE: &str = "Kelvaroq";

const GAME_CONFIG_FILE: &str = "MicrosoftGame.config";

const LOGOS: [&str; 4] = ["Square44x44Logo", "Square150x150Logo", "Square480x480Logo", "StoreLogo"];

const NAME_MOST: usize = 200;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Visuals {
    pub name: Option<String>,
    pub name_from: &'static str,
    pub logos: Vec<String>,
    pub background: Option<[u8; 3]>,
    pub identity: Option<String>,
    pub languages: Vec<String>,
}

pub fn parse(manifest: &str, exe: &str) -> Visuals {
    let exe = strip_folder(exe);
    let mut visuals = Visuals::default();
    let mut default_name = None;
    let mut override_name = None;
    let mut shell_seen = false;
    for (tag, attrs, _) in start_tags(manifest) {
        match strip_namespace(tag) {
            "ShellVisuals" if !shell_seen => {
                shell_seen = true;
                default_name = attribute(attrs, "DefaultDisplayName").filter(|n| !n.trim().is_empty());
                for logo in LOGOS {
                    if let Some(file) = attribute(attrs, logo).filter(|f| !f.trim().is_empty())
                        && !visuals.logos.contains(&file)
                    {
                        visuals.logos.push(file);
                    }
                }
                visuals.background = attribute(attrs, "BackgroundColor").and_then(|c| parse_colour(&c));
            }
            "Executable" => {
                let named = attribute(attrs, "Name").is_some_and(|n| strip_folder(&n).eq_ignore_ascii_case(exe));
                if named && override_name.is_none() {
                    override_name = attribute(attrs, "OverrideDisplayName").filter(|n| !n.trim().is_empty());
                }
            }
            "Identity" if visuals.identity.is_none() => {
                visuals.identity = attribute(attrs, "Name").filter(|n| !n.is_empty());
            }
            "Resource" => {
                if let Some(language) = attribute(attrs, "Language").filter(|l| !l.is_empty()) {
                    visuals.languages.push(language);
                }
            }
            _ => {}
        }
    }
    (visuals.name, visuals.name_from) = match (override_name, default_name) {
        (Some(n), _) => (Some(n), "OverrideDisplayName"),
        (None, Some(n)) => (Some(n), "DefaultDisplayName"),
        (None, None) => (None, "none"),
    };
    visuals
}

pub fn caption_for(name: Option<&str>) -> String {
    match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(name) => format!("{ENGINE} - {name}"),
        None => ENGINE.to_owned(),
    }
}

pub fn resolve_name(visuals: &Visuals, dir: &Path, preferred: &[String]) -> (Option<String>, &'static str) {
    if let Some(raw) = &visuals.name {
        match resource_key(raw) {
            Some(key) => {
                let found = pri_string(dir, visuals.identity.as_deref(), &key)
                    .map(|s| (s, "resources.pri"))
                    .or_else(|| resw_string(dir, &key, &language_order(preferred, &visuals.languages)).map(|s| (s, "Resources.resw")));
                if let Some((name, from)) = found.and_then(|(s, from)| sanitize_name(&s).map(|s| (s, from))) {
                    return (Some(name), from);
                }
            }
            None => {
                if let Some(name) = sanitize_name(raw) {
                    return (Some(name), visuals.name_from);
                }
            }
        }
    }
    let folder = dir.file_name().and_then(|n| n.to_str()).and_then(sanitize_name);
    let from = if folder.is_some() { "folder" } else { "none" };
    (folder, from)
}

pub fn resource_key(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let scheme = "ms-resource:";
    if !raw.get(..scheme.len()).is_some_and(|head| head.eq_ignore_ascii_case(scheme)) {
        return None;
    }
    let rest = &raw[scheme.len()..];
    let rest = match rest.strip_prefix("//") {
        Some(r) => r.split_once('/').map_or("", |(_, path)| path),
        None => rest,
    };
    let rest = rest.trim_start_matches('/');
    if rest.is_empty() {
        return None;
    }
    Some(if rest.contains('/') { rest.to_owned() } else { format!("Resources/{rest}") })
}

pub fn language_order(preferred: &[String], declared: &[String]) -> Vec<String> {
    let mut order: Vec<String> = Vec::new();
    let mut add = |l: &str| {
        if !l.is_empty() && !order.iter().any(|o| o.eq_ignore_ascii_case(l)) {
            order.push(l.to_owned());
        }
    };
    for l in preferred {
        add(l);
        if let Some((parent, _)) = l.split_once('-') {
            add(parent);
        }
    }
    for l in declared {
        add(l);
    }
    order
}

pub fn resw_value(resw: &str, name: &str) -> Option<String> {
    for (tag, attrs, end) in start_tags(resw) {
        if strip_namespace(tag) != "data" || !attribute(attrs, "name").is_some_and(|n| n.eq_ignore_ascii_case(name)) {
            continue;
        }
        let rest = &resw[end..];
        let close = rest.find("</data>").unwrap_or(rest.len());
        let body = &rest[..close];
        let open = body.find("<value>")? + "<value>".len();
        let stop = body[open..].find("</value>")? + open;
        return Some(unescape_entities(&body[open..stop]));
    }
    None
}

const RESW_FOLDERS: [&str; 3] = ["", "Resources", "Strings"];

fn resw_string(dir: &Path, key: &str, languages: &[String]) -> Option<String> {
    let name = key.split_once('/').map_or(key, |(_, n)| n);
    for language in languages {
        for folder in RESW_FOLDERS {
            let file = dir.join(folder).join(language).join("Resources.resw");
            if let Ok(text) = std::fs::read_to_string(&file)
                && let Some(value) = resw_value(&text, name)
            {
                return Some(value);
            }
        }
    }
    None
}

#[link(name = "shlwapi")]
unsafe extern "system" {
    fn SHLoadIndirectString(source: *const u16, out: *mut u16, out_len: u32, reserved: *mut *mut c_void) -> i32;
}

fn pri_string(dir: &Path, identity: Option<&str>, key: &str) -> Option<String> {
    let pri = dir.join("resources.pri");
    let identity = identity?;
    if !pri.is_file() {
        return None;
    }
    let pri = std::path::absolute(&pri).ok()?;
    let source = format!("@{{{}? ms-resource://{identity}/{key}}}", pri.display());
    let source: Vec<u16> = source.encode_utf16().chain([0]).collect();
    let mut out = vec![0u16; 1024];
    let hr = unsafe { SHLoadIndirectString(source.as_ptr(), out.as_mut_ptr(), out.len() as u32, std::ptr::null_mut()) };
    if hr < 0 {
        return None;
    }
    let len = out.iter().position(|&c| c == 0).unwrap_or(out.len());
    Some(String::from_utf16_lossy(&out[..len]))
}

pub(crate) fn user_languages() -> Vec<String> {
    let (mut count, mut len) = (0u32, 0u32);
    unsafe {
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, None, &mut len).is_err() || len == 0 {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        if GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, Some(windows::core::PWSTR(buf.as_mut_ptr())), &mut len).is_err() {
            return Vec::new();
        }
        buf.split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

pub fn logo_files(dir: &Path, relative: &str) -> Vec<PathBuf> {
    let relative = relative.replace('\\', "/");
    let exact = dir.join(&relative);
    if exact.is_file() {
        return vec![exact];
    }
    let (Some(folder), Some(stem), Some(ext)) = (
        exact.parent(),
        exact.file_stem().and_then(|s| s.to_str()),
        exact.extension().and_then(|s| s.to_str()),
    ) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let head = format!("{stem}.").to_ascii_lowercase();
    let tail = format!(".{ext}").to_ascii_lowercase();
    let mut found: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_ascii_lowercase();
            let qualifiers = name.strip_prefix(&head).and_then(|n| n.strip_suffix(&tail)).unwrap_or_default();
            (qualifiers.contains("scale-") || qualifiers.contains("targetsize-")) && !qualifiers.contains("contrast-")
        })
        .collect();
    found.sort();
    found
}

pub fn plate(pixels: &mut [u8], background: Option<[u8; 3]>) {
    for px in pixels.chunks_exact_mut(4) {
        let a = u32::from(px[3]);
        match background {
            Some([r, g, b]) => {
                for (c, under) in px[..3].iter_mut().zip([b, g, r]) {
                    *c = (u32::from(*c) + u32::from(under) * (255 - a) / 255).min(255) as u8;
                }
                px[3] = 255;
            }
            None if a != 0 && a != 255 => {
                for c in &mut px[..3] {
                    *c = (u32::from(*c) * 255 / a).min(255) as u8;
                }
            }
            None => {}
        }
    }
}

struct Identity {
    wide: Vec<u16>,
    big: isize,
    small: isize,
}

static GAME_IDENTITY: OnceLock<Identity> = OnceLock::new();
pub fn set_game(dir: &Path, exe: &Path) {
    if GAME_IDENTITY.get().is_some() {
        return;
    }
    let (dir, exe) = (dir.to_path_buf(), exe.to_path_buf());
    let read = std::thread::Builder::new()
        .name("kelvaroq-identity".into())
        .spawn(move || {
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            let identity = build_identity(&dir, &exe);
            if com {
                unsafe { CoUninitialize() };
            }
            identity
        })
        .ok()
        .and_then(|t| t.join().ok());
    if let Some(identity) = read {
        let _ = GAME_IDENTITY.set(identity);
    }
}

pub fn read_text(path: &Path) -> String {
    let Ok(bytes) = std::fs::read(path) else {
        return String::new();
    };
    let utf16 = |pair: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| pair([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes.get(..2) {
        Some([0xff, 0xfe]) => utf16(u16::from_le_bytes),
        Some([0xfe, 0xff]) => utf16(u16::from_be_bytes),
        _ => String::from_utf8_lossy(&bytes).trim_start_matches('\u{feff}').to_owned(),
    }
}

fn build_identity(dir: &Path, exe: &Path) -> Identity {
    let manifest = read_text(&dir.join(GAME_CONFIG_FILE));
    let exe_name = exe.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let visuals = parse(&manifest, exe_name);
    let languages: Vec<String> = super::language().into_iter().chain(user_languages()).collect();
    let (name, name_from) = resolve_name(&visuals, dir, &languages);
    let caption = caption_for(name.as_deref());
    let (big, small) = unsafe {
        let dpi = GetDpiForSystem().max(96);
        (GetSystemMetricsForDpi(SM_CXICON, dpi).max(16) as u32, GetSystemMetricsForDpi(SM_CXSMICON, dpi).max(16) as u32)
    };
    let logos: Vec<PathBuf> = visuals.logos.iter().flat_map(|l| logo_files(dir, l)).collect();
    let game_logo = std::env::var_os("KELVAROQ_WINDOW_ICON").is_some_and(|v| v == "game");
    let (k_big, k_small) = if game_logo { (None, None) } else { (engine_icon(big), engine_icon(small)) };
    let kelvaroq = k_big.is_some() && k_small.is_some();
    let (big_icon, small_icon) = if kelvaroq {
        (k_big, k_small)
    } else {
        let icons = Icons::new(&logos);
        let make = |size| icons.as_ref().and_then(|i| i.icon(size, visuals.background));
        (make(big), make(small))
    };
    tracing::info!(
        name = name_from,
        logos = logos.len(),
        icon = big_icon.is_some() && small_icon.is_some(),
        icon_from = if kelvaroq { "kelvaroq" } else { "game" },
        big,
        small,
        "window: the game's name and icon from its package"
    );
    let wide = caption.encode_utf16().chain([0]).collect();
    let raw = |i: Option<HICON>| i.map_or(0, |i| i.0 as isize);
    Identity { wide, big: raw(big_icon), small: raw(small_icon.or(big_icon)) }
}

fn engine_icon(size: u32) -> Option<HICON> {
    unsafe {
        let module = GetModuleHandleW(None).ok()?;
        let icon = LoadImageW(Some(module.into()), PCWSTR(1 as _), IMAGE_ICON, size as i32, size as i32, LR_DEFAULTCOLOR).ok()?;
        Some(HICON(icon.0))
    }
}

pub fn dress(hwnd: HWND) {
    let Some(identity) = GAME_IDENTITY.get() else {
        return;
    };
    if hwnd.is_invalid() {
        return;
    }
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(identity.wide.as_ptr()));
    }
    icons_on(hwnd, identity);
}

fn icons_on(hwnd: HWND, identity: &Identity) {
    if identity.big == 0 {
        return;
    }
    unsafe {
        SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(identity.big)));
        SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(identity.small)));
        SetClassLongPtrW(hwnd, GCLP_HICON, identity.big);
        SetClassLongPtrW(hwnd, GCLP_HICONSM, identity.small);
    }
}

struct Icons {
    factory: IWICImagingFactory,
    images: Vec<(PathBuf, u32, u32)>,
}

impl Icons {
    fn new(files: &[PathBuf]) -> Option<Icons> {
        let factory: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }.ok()?;
        let mut images: Vec<(PathBuf, u32, u32)> = files
            .iter()
            .filter_map(|f| {
                let frame = decode_first_frame(&factory, f)?;
                let (mut w, mut h) = (0, 0);
                unsafe { frame.GetSize(&mut w, &mut h) }.ok()?;
                (w > 0 && h > 0).then(|| (f.clone(), w, h))
            })
            .collect();
        images.sort_by_key(|(_, w, h)| (*w).min(*h));
        (!images.is_empty()).then_some(Icons { factory, images })
    }

    fn icon(&self, size: u32, background: Option<[u8; 3]>) -> Option<HICON> {
        let (file, w, h) = self
            .images
            .iter()
            .find(|(_, w, h)| (*w).min(*h) >= size)
            .or(self.images.last())?;
        let scale = f64::from(size) / f64::from((*w).max(*h));
        let (sw, sh) = (((f64::from(*w) * scale).round() as u32).max(1), ((f64::from(*h) * scale).round() as u32).max(1));
        let source = decode_first_frame(&self.factory, file)?;
        let pixels = unsafe {
            let premultiplied = self.factory.CreateFormatConverter().ok()?;
            premultiplied
                .Initialize(
                    &source,
                    &GUID_WICPixelFormat32bppPBGRA,
                    WICBitmapDitherTypeNone,
                    None::<&IWICPalette>,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .ok()?;
            let scaler = self.factory.CreateBitmapScaler().ok()?;
            scaler.Initialize(&premultiplied, sw, sh, WICBitmapInterpolationModeFant).ok()?;
            let mut scaled = vec![0u8; (sw * sh * 4) as usize];
            scaler.CopyPixels(std::ptr::null(), sw * 4, &mut scaled).ok()?;
            scaled
        };
        let mut square = vec![0u8; (size * size * 4) as usize];
        let (x0, y0) = ((size - sw) / 2, (size - sh) / 2);
        for row in 0..sh {
            let from = (row * sw * 4) as usize;
            let to = (((y0 + row) * size + x0) * 4) as usize;
            square[to..to + (sw * 4) as usize].copy_from_slice(&pixels[from..from + (sw * 4) as usize]);
        }
        plate(&mut square, background);
        hicon(&square, size)
    }
}

fn decode_first_frame(factory: &IWICImagingFactory, file: &Path) -> Option<IWICBitmapSource> {
    let wide: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let decoder = factory
            .CreateDecoderFromFilename(PCWSTR(wide.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        windows::core::Interface::cast(&frame).ok()
    }
}

fn hicon(pixels: &[u8], size: u32) -> Option<HICON> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size as i32,
            biHeight: -(size as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    unsafe {
        let colour = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(HGDIOBJ(colour.0));
            return None;
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());
        let mask = CreateBitmap(size as i32, size as i32, 1, 1, None);
        let icon = CreateIconIndirect(&ICONINFO { fIcon: BOOL(1), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: colour });
        let _ = DeleteObject(HGDIOBJ(colour.0));
        let _ = DeleteObject(HGDIOBJ(mask.0));
        icon.ok()
    }
}

fn start_tags(text: &str) -> impl Iterator<Item = (&str, &str, usize)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        loop {
            let open = at + text[at..].find('<')?;
            let rest = &text[open..];
            let close = if rest.starts_with("<!--") {
                rest.find("-->").map(|e| e + 3)
            } else if rest.starts_with("<![CDATA[") {
                rest.find("]]>").map(|e| e + 3)
            } else {
                find_tag_end(rest)
            };
            let Some(close) = close else {
                at = text.len();
                return None;
            };
            at = open + close;
            let inner = &rest[1..close - 1];
            if inner.starts_with(['!', '?', '/']) {
                continue;
            }
            let inner = inner.strip_suffix('/').unwrap_or(inner);
            let name_end = inner.find(|c: char| c.is_whitespace()).unwrap_or(inner.len());
            return Some((&inner[..name_end], &inner[name_end..], at));
        }
    })
}

fn find_tag_end(rest: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in rest.char_indices() {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), _) if c == q => quote = None,
            (None, '>') => return Some(i + 1),
            _ => {}
        }
    }
    None
}

fn strip_namespace(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn attribute(attrs: &str, name: &str) -> Option<String> {
    let mut rest = attrs;
    loop {
        rest = rest.trim_start();
        let eq = rest.find('=')?;
        let key = rest[..eq].trim();
        let after = rest[eq + 1..].trim_start();
        let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let value_end = after[1..].find(quote)? + 1;
        if strip_namespace(key) == name {
            return Some(unescape_entities(&after[1..value_end]));
        }
        rest = &after[value_end + 1..];
    }
}

fn unescape_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let Some(semi) = rest.find(';').filter(|s| *s <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..semi];
        let c = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .map(|h| u32::from_str_radix(h, 16))
                .or_else(|| entity.strip_prefix('#').map(str::parse::<u32>))
                .and_then(|n| n.ok())
                .and_then(char::from_u32),
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn parse_colour(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim().strip_prefix('#')?;
    let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    match hex.len() {
        6 => Some([byte(0)?, byte(2)?, byte(4)?]),
        8 if byte(0)? != 0 => Some([byte(2)?, byte(4)?, byte(6)?]),
        _ => None,
    }
}

fn strip_folder(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn sanitize_name(name: &str) -> Option<String> {
    let one_line: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let words: Vec<&str> = one_line.split_whitespace().collect();
    let joined = words.join(" ");
    let cut: String = joined.chars().take(NAME_MOST).collect();
    (!cut.is_empty()).then_some(cut)
}
