// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later
use std::{collections::HashMap, sync::LazyLock};
use windows::{
    Win32::{Globalization::GetUserDefaultUILanguage, System::Registry::*},
    core::w,
};

pub(crate) static MODERN: LazyLock<bool> = LazyLock::new(|| {
    std::env::var_os("KELVAROQ_LAUNCHER_UI")
        .or_else(|| std::env::var_os("KELVAROQ_LAUNCHER_V2"))
        .is_some_and(|v| v != "0")
});
pub(crate) static DARK: LazyLock<bool> = LazyLock::new(|| {
    if let Ok(s) = std::env::var("KELVAROQ_LAUNCHER_DARK") {
        return s == "1";
    }
    let mut light = 1u32;
    let mut size = 4;
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        );
    }
    light == 0
});
const CODES: [&str; 9] = ["en", "fr", "es", "de", "it", "pt-BR", "ru", "pl", "zh-CN"];

fn codes() -> &'static [&'static str] {
    if std::env::var_os("KELVAROQ_LANGS_39").is_some_and(|v| v == "0") {
        &CODES[..7]
    } else {
        &CODES
    }
}

fn code_of(tag: &str) -> Option<&'static str> {
    let tag = tag.trim();
    codes()
        .iter()
        .find(|c| c.eq_ignore_ascii_case(tag))
        .or_else(|| {
            let lower = tag.to_ascii_lowercase();
            let mut parts = lower.split(['-', '_']);
            let primary = parts.next()?;
            if primary == "zh" && !matches!(parts.next(), None | Some("cn" | "sg" | "hans")) {
                return None;
            }
            codes().iter().find(|c| {
                c.split('-')
                    .next()
                    .is_some_and(|p| p.eq_ignore_ascii_case(primary))
            })
        })
        .copied()
}
fn shared_language() -> Option<&'static str> {
    let path = std::env::var_os("KELVAROQ_GRAPHICS_FILE")
        .filter(|p| !p.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            Some(
                std::path::PathBuf::from(std::env::var_os("APPDATA")?)
                    .join("Kelvaroq")
                    .join("graphics.json"),
            )
        })?;
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    if value.get("format")?.as_str()? != "kelvaroq-graphics" {
        return None;
    }
    let code = value.get("language")?.as_str().unwrap_or("system");
    Some(
        codes()
            .iter()
            .find(|c| c.eq_ignore_ascii_case(code))
            .copied()
            .unwrap_or_else(windows_language),
    )
}
fn windows_language() -> &'static str {
    let id = unsafe { GetUserDefaultUILanguage() };
    match id & 0x3ff {
        4 if matches!(id, 0x0004 | 0x0804 | 0x1004) && codes().contains(&"zh-CN") => "zh-CN",
        12 => "fr",
        10 => "es",
        7 => "de",
        16 => "it",
        22 => "pt-BR",
        25 => "ru",
        21 if codes().contains(&"pl") => "pl",
        _ => "en",
    }
}
fn resolve() -> &'static str {
    if !*MODERN || std::env::var_os("KELVAROQ_LAUNCHER_I18N").is_some_and(|v| v == "0") {
        return "fr";
    }
    if let Ok(code) = std::env::var("KELVAROQ_LANGUAGE")
        && let Some(code) = code_of(&code)
    {
        return code;
    }
    let stored = || -> Option<&'static str> {
        let path = std::path::PathBuf::from(std::env::var_os("APPDATA")?)
            .join("Kelvaroq")
            .join("settings");
        let value: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        let code = value.get("language")?.as_str()?;
        codes().iter().find(|c| **c == code).copied()
    };
    shared_language().or_else(stored).unwrap_or("en")
}
fn language() -> &'static str {
    use std::time::{Duration, Instant};
    static CURRENT: std::sync::Mutex<Option<(Instant, &'static str)>> = std::sync::Mutex::new(None);
    let mut current = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, code)) = *current
        && at.elapsed() < Duration::from_secs(1)
    {
        return code;
    }
    let code = resolve();
    *current = Some((Instant::now(), code));
    code
}
static TABLES: LazyLock<HashMap<&'static str, HashMap<&'static str, &'static str>>> =
    LazyLock::new(|| {
        [
            ("en", include_str!("locales/en.json")),
            ("fr", include_str!("locales/fr.json")),
            ("es", include_str!("locales/es.json")),
            ("de", include_str!("locales/de.json")),
            ("it", include_str!("locales/it.json")),
            ("pt-BR", include_str!("locales/pt-BR.json")),
            ("ru", include_str!("locales/ru.json")),
            ("pl", include_str!("locales/pl.json")),
            ("zh-CN", include_str!("locales/zh-CN.json")),
        ]
        .into_iter()
        .map(|(code, json)| {
            (
                code,
                serde_json::from_str::<HashMap<String, String>>(json)
                    .expect("tested desktop resources")
                    .into_iter()
                    .map(|(k, v)| (&*Box::leak(k.into_boxed_str()), &*Box::leak(v.into_boxed_str())))
                    .collect::<HashMap<&'static str, &'static str>>(),
            )
        })
        .collect()
    });
pub(crate) fn t(key: &str) -> &'static str {
    TABLES[language()][key]
}
#[allow(dead_code)]
pub(crate) fn tf(key: &str, args: &[&dyn std::fmt::Display]) -> String {
    fill(t(key), args)
}
#[allow(dead_code)]
fn fill(text: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut text = text.to_owned();
    for (i, arg) in args.iter().enumerate() {
        text = text.replace(&format!("{{{i}}}"), &arg.to_string());
    }
    text
}
pub(crate) fn english() -> bool {
    language() == "en"
}
pub(crate) fn tone(light: u32, dark: u32) -> u32 {
    if *DARK { dark } else { light }
}

pub(crate) static RESTYLE: LazyLock<bool> = LazyLock::new(|| {
    *MODERN && std::env::var_os("KELVAROQ_LAUNCHER_NATIVE_STYLE").is_none_or(|v| v != "0")
});

pub(crate) fn enable_dpi() {
    if *RESTYLE {
        use windows::Win32::UI::HiDpi::*;
        let _ =
            unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    }
}
