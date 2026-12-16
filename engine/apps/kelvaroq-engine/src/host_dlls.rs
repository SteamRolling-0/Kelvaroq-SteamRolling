// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;
use std::ffi::{CStr, CString, OsStr, OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use kelvaroq_loader::LoadedImage;
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
};

#[repr(C)]
struct TitleInfo {
    struct_size: u32,
    version: u32,
    image_base: *mut c_void,
    image_size: u64,
    exe_path: *const u16,
}

const _: () = assert!(size_of::<TitleInfo>() == 32);
type Entry = unsafe extern "C" fn(*const TitleInfo) -> i32;

impl TitleInfo {
    fn new(image: &LoadedImage, exe: &Path) -> Result<Self> {
        let exe = std::path::absolute(exe).context("resolving title executable path")?;
        let path: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
        Ok(Self {
            struct_size: size_of::<Self>() as u32,
            version: 1,
            image_base: image.base() as *mut c_void,
            image_size: u64::from(image.info().size_of_image),
            exe_path: path.leak().as_ptr(),
        })
    }
}

fn paths(value: &OsStr) -> Vec<PathBuf> {
    let wide: Vec<u16> = value.encode_wide().collect();
    let mut seen = HashSet::new();
    wide.split(|&unit| unit == u16::from(b';'))
        .filter_map(|part| {
            let non_space = |unit: &u16| !matches!(*unit, 0x20 | 0x09);
            let start = part.iter().position(non_space)?;
            let end = part.iter().rposition(non_space)?;
            let path = OsString::from_wide(&part[start..=end]);
            seen.insert(path.to_string_lossy().to_lowercase())
                .then(|| PathBuf::from(path))
        })
        .collect()
}

fn compatibility_name(path: &Path) -> Result<CString> {
    const V1_ALIAS: &str = "e8a58f09790de50d3d968d7c52517d45d75d4ea96403fba1dd4030da631700bb";
    let bytes = std::fs::read(path).context("reading host DLL exports")?;
    let file = object::read::pe::PeFile64::parse(bytes.as_slice())?;
    if let Some(table) = file.export_table()? {
        for (pointer, _) in table.name_iter() {
            let name = table.name_from_pointer(pointer)?;
            if name.ends_with(b"_on_title_mapped")
                && blake3::hash(name).to_hex().as_str() == V1_ALIAS
            {
                return Ok(CString::new(name)?);
            }
        }
    }
    bail!("missing mapped-title callback")
}

fn notify(path: &Path, info: &TitleInfo) -> Result<()> {
    ensure!(path.is_absolute(), "expected an absolute DLL path");
    let module: HMODULE = crate::mods::load_library(path, |wide| unsafe {
        LoadLibraryExW(wide, std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH)
    })?;
    let lookup = |name: &CStr| unsafe { GetProcAddress(module, name.as_ptr().cast()) };
    let raw = match lookup(c"kelvaroq_on_title_mapped") {
        Some(entry) => entry,
        None => {
            lookup(&compatibility_name(path)?).context("could not resolve mapped-title callback")?
        }
    };
    let entry = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Entry>(raw) };
    let code = unsafe { entry(info) };
    ensure!(code == 0, "mapped-title callback returned {code}");
    Ok(())
}

pub(super) fn load(image: &LoadedImage, exe: &Path) {
    let Some(value) = std::env::var_os("KELVAROQ_LOAD_DLLS") else {
        return;
    };
    let paths = paths(&value);
    if paths.is_empty() {
        return;
    }
    let info = TitleInfo::new(image, exe);
    for path in paths {
        let result = match &info {
            Ok(info) => notify(&path, info),
            Err(error) => {
                println!("host dll       {path:?} refused: {error:#}");
                continue;
            }
        };
        match result {
            Ok(()) => println!("host dll       {path:?} loaded"),
            Err(error) => println!("host dll       {path:?} refused: {error:#}"),
        }
    }
}
