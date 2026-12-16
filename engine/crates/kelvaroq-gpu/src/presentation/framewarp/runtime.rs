// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::Unavailable;

pub(crate) const FILE: &str = "nvngx_latewarp.dll";

pub(crate) const PINNED: [(&str, &str); 1] = [(
    "310.7.0.0",
    "4cd075c1602458f731480db39c8c84965fb15c36e77c5ecc3304a6c199a893d2",
)];

const SIGNER: &str = "NVIDIA Corporation";

pub(crate) struct Checked {
    pub(crate) path: PathBuf,
    pub(crate) version: &'static str,
    _held: OwnedHandle,
}

static RUNTIME: OnceLock<Result<Checked, (Unavailable, String)>> = OnceLock::new();

pub(crate) fn runtime() -> Result<&'static Checked, (Unavailable, &'static str)> {
    RUNTIME
        .get_or_init(find_and_check)
        .as_ref()
        .map_err(|(why, words)| (*why, words.as_str()))
}

fn folders() -> Vec<PathBuf> {
    let program = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let named = |var: &str| {
        std::env::var_os(var)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let mut folders: Vec<PathBuf> = Vec::new();
    folders.extend(named("KELVAROQ_DLSS_PATH"));
    folders.extend(
        named("KELVAROQ_STREAMLINE_DIR").or_else(|| program.as_ref().map(|p| p.join("streamline"))),
    );
    folders.extend(program);
    folders
}

fn find_and_check() -> Result<Checked, (Unavailable, String)> {
    let folders = folders();
    let Some(path) = folders.iter().map(|f| f.join(FILE)).find(|p| p.is_file()) else {
        let looked = folders
            .iter()
            .map(|f| f.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return Err((
            Unavailable::NoRuntime,
            format!("{FILE} is in none of {looked}"),
        ));
    };
    check(&path)
}

pub(crate) fn check(path: &Path) -> Result<Checked, (Unavailable, String)> {
    let held = open_held(path).map_err(|e| {
        (
            Unavailable::NoRuntime,
            format!(
                "{} could not be opened alone for reading ({e})",
                path.display()
            ),
        )
    })?;
    let bytes = read_all(&held).map_err(|e| {
        (
            Unavailable::NoRuntime,
            format!("{} could not be read ({e})", path.display()),
        )
    })?;
    let digest = crate::platform::sha256(&bytes).ok_or((
        Unavailable::NoRuntime,
        "the system's SHA-256 refused the file".to_owned(),
    ))?;
    let signer = signed_by(path, &held);
    let version = decide(&digest, signer.as_deref()).map_err(|why| {
        let words = match why {
            Unavailable::UnknownBuild => format!(
                "{} (sha256 {digest}) is none of the builds known here ({})",
                path.display(),
                PINNED
                    .iter()
                    .map(|(v, _)| *v)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            _ => format!(
                "{}: {}",
                path.display(),
                signer
                    .as_ref()
                    .err()
                    .map_or("not signed by NVIDIA Corporation", String::as_str)
            ),
        };
        (why, words)
    })?;
    Ok(Checked {
        path: std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()),
        version,
        _held: held,
    })
}

pub(crate) fn decide(
    digest: &str,
    signer: Result<&str, &String>,
) -> Result<&'static str, Unavailable> {
    match signer {
        Ok(name) if name == SIGNER => {}
        _ => return Err(Unavailable::Unsigned),
    }
    PINNED
        .iter()
        .find(|(_, sha)| sha.eq_ignore_ascii_case(digest))
        .map(|(v, _)| *v)
        .ok_or(Unavailable::UnknownBuild)
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn open_held(path: &Path) -> std::io::Result<OwnedHandle> {
    use windows_sys::Win32::Foundation::{GENERIC_READ, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, OPEN_EXISTING,
    };
    let name = wide(path);
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(std::io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn read_all(held: &OwnedHandle) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::from(held.try_clone()?);
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn signed_by(path: &Path, held: &OwnedHandle) -> Result<String, String> {
    match crate::presentation::framegen::streamline::authenticode_signer(
        path,
        Some(held.as_raw_handle()),
    ) {
        Ok(Some(name)) => Ok(name),
        Ok(None) => Err("its signer could not be read".to_owned()),
        Err(code) => Err(format!("its signature is not valid ({code:#010x})")),
    }
}

pub(crate) fn loaded_is_checked(checked: &Checked) -> Result<(), String> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
    let name = wide(Path::new(FILE));
    let module = unsafe { GetModuleHandleW(name.as_ptr()) };
    if module.is_null() {
        return Ok(());
    }
    let mut buffer = vec![0u16; 32_768];
    let len =
        unsafe { GetModuleFileNameW(module, buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        return Err("the loaded runtime's path could not be read".to_owned());
    }
    let loaded = PathBuf::from(String::from_utf16_lossy(&buffer[..len]));
    let same = match (
        std::fs::canonicalize(&loaded),
        std::fs::canonicalize(&checked.path),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => loaded
            .as_os_str()
            .eq_ignore_ascii_case(checked.path.as_os_str()),
    };
    if same {
        return Ok(());
    }
    match check(&loaded) {
        Ok(other) => {
            tracing::info!(loaded = %loaded.display(), version = other.version, "frame warp: NGX loaded another copy of the runtime, of a pinned build");
            Ok(())
        }
        Err((_, why)) => Err(format!(
            "NGX loaded {} instead of the file checked: {why}",
            loaded.display()
        )),
    }
}
