// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, HashSet};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::Diagnostics::Debug::{
    SEM_FAILCRITICALERRORS, SEM_NOOPENFILEERRORBOX, SetThreadErrorMode,
};
use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;

fn dll_name(name: &str) -> bool {
    !name.contains(['/', '\\', ':'])
        && Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
}

fn installed() -> Result<BTreeMap<String, PathBuf>> {
    let local = std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is unset")?;
    let local = Path::new(&local);
    anyhow::ensure!(local.is_absolute(), "LOCALAPPDATA must be an absolute path");
    let folder = local.join("Kelvaroq").join("mods");
    let entries = std::fs::read_dir(&folder).with_context(|| format!("reading {folder:?}"))?;
    let mut files = BTreeMap::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                println!("mods           could not read an entry in {folder:?}: {error}");
                continue;
            }
        };
        let name = entry.file_name();
        if let Some(name) = name.to_str().filter(|name| dll_name(name)) {
            let path = entry.path();
            if path.is_file() {
                files.entry(name.to_lowercase()).or_insert(path);
            }
        }
    }
    Ok(files)
}

pub(super) fn load_library(
    path: &Path,
    load: impl FnOnce(*const u16) -> HMODULE,
) -> io::Result<HMODULE> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut previous = 0;
    let changed = unsafe {
        SetThreadErrorMode(
            SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX,
            &mut previous,
        )
    };
    let module = load(wide.as_ptr());
    let result = if module.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(module)
    };
    if changed != 0 {
        unsafe { SetThreadErrorMode(previous, std::ptr::null_mut()) };
    }
    result
}

fn load_mod(path: &Path) {
    match load_library(path, |wide| unsafe { LoadLibraryW(wide) }) {
        Ok(_) => println!("mod            {path:?} loaded"),
        Err(error) => println!("mod            {path:?} refused: {error}"),
    }
}

pub(super) fn load() {
    let Some(value) = std::env::var_os("KELVAROQ_MODS") else {
        return;
    };
    let value = value.to_string_lossy();
    let mut names = value
        .split(';')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .peekable();
    if names.peek().is_none() {
        return;
    }
    let files = installed();
    if value.trim().eq_ignore_ascii_case("all") {
        match files {
            Ok(files) if files.is_empty() => println!("mods           no DLLs found"),
            Ok(files) => files.values().for_each(|path| load_mod(path)),
            Err(error) => println!("mods           could not list DLLs: {error:#}"),
        }
        return;
    }

    let mut seen = HashSet::new();
    for name in names {
        let key = name.to_lowercase();
        if !seen.insert(key.clone()) {
            continue;
        }
        if !dll_name(name) {
            println!("mod            {name:?} refused: expected a .dll file name");
            continue;
        }
        match &files {
            Ok(files) => match files.get(&key) {
                Some(path) => load_mod(path),
                None => println!("mod            {name:?} refused: file missing from mods folder"),
            },
            Err(error) => println!("mod            {name:?} refused: {error:#}"),
        }
    }
}
