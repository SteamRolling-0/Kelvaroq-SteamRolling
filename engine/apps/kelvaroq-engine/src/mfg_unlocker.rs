// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering::Relaxed};

use kelvaroq_hle::mfg_unlocker::{self as unlocker, Outcome};
use windows_sys::Win32::System::LibraryLoader::{LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};

const FOLDER: &str = "mfg-unlocker";
const DLL: &str = "MFGUnlocker.dll";
const SETTINGS: &str = "RTX40MFG-UI.ini";
const SHA256: &str = "ae31d1d40ad47c017e7a61c94b40ee828475ebc544bf4a84711c70b7fa46db7c";
const SIZE: u64 = 15_880_704;
const QUIET: [(&str, &str, u32); 4] = [
    ("Overlay", "ToggleKey", 135),
    ("Overlay", "FirstLaunchMenuShown", 1),
    ("Diagnostics", "Logging", 0),
    ("Compatibility", "GpuNameOverride", 0),
];

static STAGE: AtomicU8 = AtomicU8::new(0);

fn report_section() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| kelvaroq_loader::report::add_section("mfg unlocker", report));
}

pub(super) fn load() {
    report_section();
    if let Some(o) = unlocker::outcome().filter(|o| o.loaded) {
        println!(
            "mfg unlocker   loaded before the host device: MFG Unlocker {} (unofficial) on this {} ({}); {}",
            unlocker::VERSION,
            o.tier,
            o.reason_id,
            unlocker::route().map_or_else(|| "no route".to_owned(), |r| r.line())
        );
        return;
    }
    let tier = unlocker::family();
    let outcome = match decide(tier) {
        Err(outcome) => outcome,
        Ok(forced) => load_checked(tier, forced.then_some("KELVAROQ_MFG_UNLOCKER=force")),
    };
    if outcome.loaded {
        println!(
            "mfg unlocker   loaded: MFG Unlocker {} (unofficial) on this {tier}; {}",
            unlocker::VERSION,
            if outcome.tier == "rtx40" {
                format!("DLSS frame generation offered up to {}x", unlocker::MOST_GENERATED + 1)
            } else {
                format!("{} (it lifts nothing on this card)", outcome.reason)
            }
        );
    } else {
        println!("mfg unlocker   not loaded ({}): {}", outcome.reason_id, outcome.reason);
    }
    unlocker::set_outcome(outcome);
    STAGE.store(2, Relaxed);
}

fn decide(tier: &'static str) -> Result<bool, Outcome> {
    let no = |reason_id: &'static str, reason: String| Err(Outcome { loaded: false, reason_id, reason, tier });
    let asked = std::env::var("KELVAROQ_MFG_UNLOCKER").map(|v| v.trim().to_ascii_lowercase()).unwrap_or_default();
    match asked.as_str() {
        "0" | "off" | "false" | "no" => return no("off_by_env", "KELVAROQ_MFG_UNLOCKER=0".into()),
        "force" => return Ok(true),
        "" | "1" | "on" | "true" | "yes" => {}
        other => tracing::warn!("mfg unlocker: KELVAROQ_MFG_UNLOCKER={other} is not 0, 1 or force: ignored"),
    }
    if !unlocker::setting() {
        return no("off_by_player", "turned off in the launcher (graphics.json mfg_unlocker false)".into());
    }
    if unlocker::setting_given().is_none() {
        println!("mfg unlocker: on by default (unofficial)");
    }
    match tier {
        "rtx40" => Ok(false),
        "rtx50" => no("rtx50_native", "an RTX 50 runs multi frame generation natively: nothing to unlock".into()),
        "rtx30" | "rtx20" => no(
            if tier == "rtx30" { "rtx30_no_streamline" } else { "rtx20_no_streamline" },
            format!(
                "on an {} its frame generation route opens only inside Streamline's start-up, before the host device: \
                 it is loaded there only where the player turns on DLSS frame generation on an RTX 20 or 30 \
                 (graphics.json dlss_fg_rtx2030), and the route was not taken in this run",
                if tier == "rtx30" { "RTX 30" } else { "RTX 20" }
            ),
        ),
        "unknown" => no("unknown_card", "the card's family is not known".into()),
        other => no("no_target", format!("no NVIDIA RTX card it targets on this PC ({other})")),
    }
}

fn load_checked(tier: &'static str, forced_by: Option<&'static str>) -> Outcome {
    let no = |reason_id: &'static str, reason: String| Outcome { loaded: false, reason_id, reason, tier };
    let Some(home) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) else {
        return no("files_missing", "the engine's own folder is not known".into());
    };
    let dll = home.join(FOLDER).join(DLL);
    let settings = home.join(SETTINGS);
    let bytes = match std::fs::read(&dll) {
        Ok(bytes) => bytes,
        Err(e) => return no("files_missing", format!("{FOLDER}\\{DLL} is not there ({e})")),
    };
    let digest = sha256(&bytes);
    if bytes.len() as u64 != SIZE || digest.as_deref() != Some(SHA256) {
        return no(
            "files_changed",
            format!(
                "{FOLDER}\\{DLL} is not the {} release's ({} bytes, sha256 {}; expected {SIZE} bytes, {}...)",
                unlocker::VERSION,
                bytes.len(),
                digest.as_deref().map_or("not computed", |d| &d[..16]),
                &SHA256[..16]
            ),
        );
    }
    drop(bytes);
    let text = match std::fs::read_to_string(&settings) {
        Ok(text) => text,
        Err(e) => return no("files_missing", format!("{SETTINGS} is not beside the engine ({e})")),
    };
    let wrong: Vec<String> = QUIET
        .iter()
        .filter(|(section, key, value)| ini_value(&text, section, key) != Some(*value))
        .map(|(section, key, value)| format!("[{section}] {key}={value}"))
        .collect();
    if !wrong.is_empty() {
        return no("settings_changed", format!("{SETTINGS} beside the engine does not hold {}", wrong.join(", ")));
    }
    control_files();
    capture_lines();
    println!(
        "mfg unlocker   loading MFG Unlocker {} (unofficial) on this {tier}{}: {FOLDER}\\{DLL} (sha256 {}...), \
         its menu on F24, no log file of its own",
        unlocker::VERSION,
        forced_by.map_or_else(String::new, |by| format!(" ({by})")),
        &SHA256[..16]
    );
    STAGE.store(1, Relaxed);
    let loaded = crate::mods::load_library(&dll, |wide| unsafe {
        LoadLibraryExW(wide, std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH)
    });
    drain();
    match loaded {
        Ok(_) => Outcome {
            loaded: true,
            reason_id: if forced_by.is_some() { "forced" } else { "loaded" },
            reason: match forced_by {
                Some(by) => format!("{by} on this {tier}"),
                None => format!("loaded on this {tier}"),
            },
            tier,
        },
        Err(e) => no("load_failed", format!("LoadLibrary refused {FOLDER}\\{DLL}: {e}")),
    }
}

pub(super) fn before_device() {
    report_section();
    kelvaroq_hle::settings::read_route_setting();
    let route = decide_route();
    println!("mfg unlocker   {}", route.line());
    unlocker::set_route(route);
}

fn decide_route() -> unlocker::Route {
    use unlocker::{Route, RouteState};
    let off = |reason_id: &'static str, reason: String, tier: &'static str| Route {
        state: RouteState::Off,
        reason_id,
        reason,
        tier,
        sl_result: None,
        step: None,
    };
    let asked = std::env::var("KELVAROQ_DLSS_FG_RTX2030").map(|v| v.trim().to_ascii_lowercase()).unwrap_or_default();
    let forced = match asked.as_str() {
        "0" | "off" | "false" | "no" => return off("off_by_env", "KELVAROQ_DLSS_FG_RTX2030=0".into(), "not_checked"),
        "force" => true,
        "1" | "on" | "true" | "yes" => false,
        other => {
            if !other.is_empty() {
                tracing::warn!("mfg unlocker: KELVAROQ_DLSS_FG_RTX2030={other} is not 0, 1 or force: ignored");
            }
            if !unlocker::route_setting() {
                if let Some(cause) = unlocker::route_fallback() {
                    return off(
                        "off_after_failed_start",
                        format!(
                            "turned off by the launcher: the last start with it stopped {} \
                             (KELVAROQ_DLSS_ROUTE_FALLBACK={cause}); on again in the launcher or the menu",
                            if cause == "entering_world" { "as it entered the world" } else { "before the world" }
                        ),
                        "not_checked",
                    );
                }
                return off(
                    "off_by_player",
                    "turned off by the player (graphics.json dlss_fg_rtx2030 false; on by default since test.42)".into(),
                    "not_checked",
                );
            }
            false
        }
    };
    if std::env::var("KELVAROQ_MFG_UNLOCKER").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false" | "no")) {
        return off("off_by_env", "KELVAROQ_MFG_UNLOCKER=0".into(), "not_checked");
    }
    if unlocker::host_device_made() {
        return off(
            "too_late",
            "the host device was made before the route was decided: Streamline must start before it".into(),
            "not_checked",
        );
    }
    let tier = unlocker::family_before_device();
    if !forced && !matches!(tier, "rtx30" | "rtx20") {
        return off("no_target", format!("an RTX 20 or 30 takes it; this card is {tier}"), tier);
    }
    if !forced && let Some(path) = foreign_ngx_hook() {
        return off(
            "third_party_ngx",
            format!(
                "{} is loaded from the engine's folder: a third-party package that takes NGX for frame generation on \
                 these cards; MFG Unlocker is not loaded beside it (the two crash together). Nothing needs installing \
                 for this route: without that file, the files shipped with the engine are used",
                path.display()
            ),
            tier,
        );
    }
    let outcome = load_checked(tier, forced.then_some("KELVAROQ_DLSS_FG_RTX2030=force"));
    if !outcome.loaded {
        return Route {
            state: RouteState::Failed,
            reason_id: unlocker_reason(outcome.reason_id),
            reason: format!("MFG Unlocker not loaded: {}", outcome.reason),
            tier,
            sl_result: None,
            step: None,
        };
    }
    unlocker::set_outcome(Outcome {
        loaded: true,
        reason_id: if forced { "rtx2030_route_forced" } else { "rtx2030_route" },
        reason: format!(
            "loaded before the host device for DLSS frame generation on this {tier}{}",
            if forced { " (KELVAROQ_DLSS_FG_RTX2030=force)" } else { "" }
        ),
        tier,
    });
    STAGE.store(2, Relaxed);
    Route {
        state: RouteState::Taken,
        reason_id: if forced { "forced" } else { "on" },
        reason: format!(
            "MFG Unlocker {} loaded before the host device{}; Streamline starts with it",
            unlocker::VERSION,
            if forced { " (KELVAROQ_DLSS_FG_RTX2030=force)" } else { "" }
        ),
        tier,
        sl_result: None,
        step: None,
    }
}

fn foreign_ngx_hook() -> Option<PathBuf> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
    let name: Vec<u16> = "version.dll\0".encode_utf16().collect();
    let module = unsafe { GetModuleHandleW(name.as_ptr()) };
    if module.is_null() {
        return None;
    }
    let mut buffer = [0u16; 1024];
    let length = unsafe { GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if length == 0 || length >= buffer.len() {
        return None;
    }
    let path = PathBuf::from(String::from_utf16_lossy(&buffer[..length]));
    let folder = std::env::current_exe().ok()?.parent()?.to_path_buf();
    in_folder(&path, &folder).then_some(path)
}

fn in_folder(module: &Path, folder: &Path) -> bool {
    module.parent().is_some_and(|parent| parent.as_os_str().eq_ignore_ascii_case(folder.as_os_str()))
}

fn unlocker_reason(reason_id: &str) -> &'static str {
    match reason_id {
        "files_missing" => "unlocker_files_missing",
        "files_changed" => "unlocker_files_changed",
        "settings_changed" => "unlocker_settings_changed",
        "load_failed" => "unlocker_load_failed",
        _ => "unlocker_not_loaded",
    }
}

pub(super) fn super_resolution_checked(prepared: &Result<String, String>) -> Result<(), String> {
    let loaded_early =
        unlocker::outcome().is_some_and(|o| o.loaded && matches!(o.reason_id, "rtx2030_route" | "rtx2030_route_forced"));
    if !loaded_early {
        return Ok(());
    }
    let failed = match prepared {
        Err(why) => Some(format!("DLSS Super Resolution did not start with it: {why}")),
        Ok(_) => match kelvaroq_hle::dlss::probe_feature() {
            Ok(line) => {
                println!("mfg unlocker   DLSS Super Resolution works with it: {line}");
                None
            }
            Err(why) => Some(format!("DLSS Super Resolution made no feature with it: {why}")),
        },
    };
    let Some(why) = failed else { return Ok(()) };
    println!("mfg unlocker   {why}: DLSS frame generation on this RTX 20 or 30 let go for this run");
    unlocker::route_let_go("sr_failed", why.clone());
    Err(why)
}

fn control_files() {
    let folder = kelvaroq_hle::settings::graphics_folder().join(FOLDER);
    for (name, file) in [("RTX_MFG_CONFIG_PATH", "RTXMFG-Universal.json"), ("RTX_MFG_STATUS_PATH", "RTXMFG-Universal.status.json")] {
        let path = std::env::var_os(name).filter(|p| !p.is_empty()).map(PathBuf::from).unwrap_or_else(|| {
            let path = folder.join(file);
            unsafe { std::env::set_var(name, &path) };
            path
        });
        if let Some(parent) = path.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            tracing::warn!("mfg unlocker: its folder {} not made ({e}): its {file} is not kept", parent.display());
        }
    }
}

fn ini_value(text: &str, section: &str, key: &str) -> Option<u32> {
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with(';') || line.starts_with('#') || line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            inside = name.trim().eq_ignore_ascii_case(section);
            continue;
        }
        if inside
            && let Some((k, v)) = line.split_once('=')
            && k.trim().eq_ignore_ascii_case(key)
        {
            return v.trim().parse().ok();
        }
    }
    None
}

fn sha256(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
    let mut out = [0u8; 32];
    let len = u32::try_from(bytes.len()).ok()?;
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, bytes.as_ptr(), len, out.as_mut_ptr(), 32) };
    (status == 0).then(|| out.iter().map(|b| format!("{b:02x}")).collect())
}

fn report() -> String {
    match STAGE.load(Relaxed) {
        1 => format!("loading MFG Unlocker {} (its DllMain had not returned)", unlocker::VERSION),
        _ => unlocker::report_line(),
    }
}

static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
static PRINTED: AtomicU32 = AtomicU32::new(0);
const MOST_LINES: u32 = 5000;
const MOST_CHARS: usize = 2000;

thread_local! {
    static PENDING: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn capture_lines() {
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };
    const WIDE_TEXT: i32 = 0x4001_000A;
    unsafe extern "system" fn on_text(info: *mut EXCEPTION_POINTERS) -> i32 {
        let text = unsafe {
            let r = &*(*info).ExceptionRecord;
            if r.ExceptionCode != WIDE_TEXT || r.NumberParameters < 2 {
                return EXCEPTION_CONTINUE_SEARCH;
            }
            let (len, at) = (r.ExceptionInformation[0], r.ExceptionInformation[1] as *const u16);
            if at.is_null() || len == 0 || len > 1 << 16 {
                return EXCEPTION_CONTINUE_SEARCH;
            }
            let units = std::slice::from_raw_parts(at, len - 1);
            let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
            String::from_utf16_lossy(&units[..end])
        };
        take(text);
        EXCEPTION_CONTINUE_SEARCH
    }
    let handle = unsafe { AddVectoredExceptionHandler(0, Some(on_text)) };
    if handle.is_null() {
        tracing::warn!("mfg unlocker: its lines are not copied into the session log (no vectored handler)");
        return;
    }
    let spawned = std::thread::Builder::new().name("kelvaroq-mfg-lines".into()).spawn(|| {
        loop {
            std::thread::sleep(std::time::Duration::from_millis(250));
            drain();
        }
    });
    if let Err(e) = spawned {
        tracing::warn!("mfg unlocker: its lines' thread not started ({e})");
    }
}

fn take(text: String) {
    let _ = PENDING.try_with(|pending| {
        let Ok(mut pending) = pending.try_borrow_mut() else { return };
        if let Some(rest) = text.strip_prefix("[MfgUnlock] ") {
            *pending = Some(rest.to_owned());
        } else if let Some(rest) = text.strip_prefix("[RTXMFG single] ") {
            *pending = Some(format!("single: {rest}"));
        } else if let Some(line) = pending.as_mut() {
            line.push_str(&text);
        } else {
            return;
        }
        if !pending.as_ref().is_some_and(|line| line.ends_with('\n')) {
            return;
        }
        let mut done = pending.take().unwrap_or_default().trim_end().to_owned();
        if done.len() > MOST_CHARS {
            let mut cut = MOST_CHARS;
            while !done.is_char_boundary(cut) {
                cut -= 1;
            }
            done.truncate(cut);
        }
        if let Ok(mut lines) = LINES.try_lock() {
            lines.push(done);
        }
    });
}

fn drain() {
    let lines = std::mem::take(&mut *LINES.lock().unwrap_or_else(|e| e.into_inner()));
    for line in lines {
        match PRINTED.fetch_add(1, Relaxed) {
            n if n < MOST_LINES => tracing::info!("MFG Unlocker: {line}"),
            MOST_LINES => tracing::info!("MFG Unlocker: {MOST_LINES} lines copied; its next ones are not"),
            _ => {}
        }
    }
}
