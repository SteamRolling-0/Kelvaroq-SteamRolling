// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

mod binding;
mod start;
mod title_dlls;

use std::num::NonZeroUsize;
use std::os::windows::ffi::OsStrExt as _;
use std::path::Path;

use anyhow::{Context as _, bail};
use windows_sys::Win32::System::LibraryLoader::LoadLibraryExW;
use windows_sys::Win32::System::Memory::PAGE_READWRITE;

pub use binding::{BindReport, MissingImport, WithTitleDlls};
pub use title_dlls::{load_title_dll, load_title_dlls};

#[derive(Debug, Clone)]
pub struct LoadedImage {
    handle: NonZeroUsize,
    info: kelvaroq_image::Image,
}

impl LoadedImage {
    pub fn base(&self) -> usize {
        self.handle.get()
    }

    pub fn info(&self) -> &kelvaroq_image::Image {
        &self.info
    }
}

pub fn load(prepared: &crate::PreparedImage, dir: &Path) -> anyhow::Result<LoadedImage> {
    kelvaroq_core::ensure_outside_repo(dir)?;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let path = dir.join(prepared.file_name());
    store(&path, &prepared.bytes)?;

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mapped = NonZeroUsize::new(unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), 0) } as usize);
    let Some(handle) = mapped else {
        let why = std::io::Error::last_os_error();
        let hint = match prepared.info.has_relocations {
            true => "",
            false => " (image has no relocations; its preferred base may be taken)",
        };
        bail!("LoadLibraryExW({}) failed: {why}{hint}", path.display());
    };
    let module = handle.get();
    if !prepared.info.is_dll() {
        unsafe { crate::tls::redirect(module, &prepared.info) }?;
        crate::report::assertions::register(module, &prepared.original_hash);
        crate::crash::frame_watch::register(module, &prepared.original_hash);
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    unsafe { crate::console_rewrite::apply(module, &prepared.info, &name) };
    tracing::debug!(
        base = format_args!("{module:#x}"),
        preferred = format_args!("{:#x}", prepared.info.image_base),
        path = %path.display(),
        "image mapped"
    );
    let image = LoadedImage { handle, info: prepared.info.clone() };
    crate::threads::register(&image);
    Ok(image)
}

fn store(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let unchanged = std::fs::metadata(path).is_ok_and(|m| m.len() == bytes.len() as u64)
        && std::fs::read(path).is_ok_and(|old| old == bytes);
    if !unchanged {
        let staged = path.with_extension("tmp");
        std::fs::write(&staged, bytes).with_context(|| format!("writing {}", staged.display()))?;
        std::fs::rename(&staged, path).with_context(|| format!("renaming to {}", path.display()))?;
    }
    Ok(())
}

unsafe fn write_slot(slot: usize, value: usize, rva: u32) -> anyhow::Result<()> {
    let had = unsafe { crate::tls::reprotect(slot, 8, PAGE_READWRITE) }
        .map_err(|e| anyhow::anyhow!("VirtualProtect(IAT slot {rva:#x}) failed: {e}"))?;
    unsafe {
        (slot as *mut usize).write_volatile(value);
        let _ = crate::tls::reprotect(slot, 8, had);
    }
    Ok(())
}
