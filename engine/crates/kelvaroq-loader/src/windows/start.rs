// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::Arc;

use anyhow::{Context as _, ensure};
use windows_sys::Win32::Foundation::FreeLibrary;

use super::LoadedImage;
use crate::{DLL_PROCESS_ATTACH, DLL_PROCESS_DETACH};

type Callback = unsafe extern "system" fn(module: *mut c_void, reason: u32, reserved: *mut c_void);
type DllMain = unsafe extern "system" fn(module: *mut c_void, reason: u32, reserved: *mut c_void) -> i32;
type Entry = unsafe extern "system" fn(argument: *mut c_void) -> u32;

const MIN_MAIN_STACK: usize = 1 << 20;

impl LoadedImage {
    pub(super) fn address(&self, rva: u32) -> usize {
        self.base() + rva as usize
    }

    fn dll_main(&self) -> Option<DllMain> {
        let has_one = self.info.is_dll() && self.info.entry_rva != 0;
        has_one.then(|| unsafe { std::mem::transmute::<usize, DllMain>(self.address(self.info.entry_rva)) })
    }

    /// # Safety
    /// The image is bound, and its code may run on this thread now.
    pub(crate) unsafe fn notify(&self, reason: u32, reserved: *mut c_void, with_main: bool) -> Option<i32> {
        let module = self.base() as *mut c_void;
        let callbacks = self.info.tls.as_ref().map_or(&[][..], |tls| tls.callback_rvas.as_slice());
        for &rva in callbacks {
            unsafe { std::mem::transmute::<usize, Callback>(self.address(rva))(module, reason, reserved) };
        }
        let main = self.dll_main().filter(|_| with_main)?;
        Some(unsafe { main(module, reason, reserved) })
    }

    /// # Safety
    /// The image's imports are bound.
    pub unsafe fn run_tls_callbacks(&self, reason: u32) {
        let _ = unsafe { self.notify(reason, null_mut(), false) };
    }

    /// # Safety
    /// The image's imports are bound, and the DLLs it depends on are attached.
    pub unsafe fn attach(&self) -> anyhow::Result<()> {
        let answer = unsafe { self.notify(DLL_PROCESS_ATTACH, null_mut(), true) };
        ensure!(answer != Some(0), "DllMain returned FALSE");
        crate::threads::mark_attached(self.base());
        Ok(())
    }

    /// # Safety
    /// No other thread runs the image's code.
    pub unsafe fn detach(&self) {
        crate::threads::mark_detached(self.base());
        let _ = unsafe { self.notify(DLL_PROCESS_DETACH, null_mut(), true) };
    }

    /// # Safety
    /// Every image is bound; nothing else runs the guest.
    pub unsafe fn spawn_main(
        self: Arc<Self>,
        dlls: Vec<(String, LoadedImage)>,
        on_start: fn(),
    ) -> anyhow::Result<std::thread::JoinHandle<anyhow::Result<u32>>> {
        ensure!(self.info.entry_rva != 0, "image has no entry point");
        let reserve = usize::try_from(self.info.stack_reserve).unwrap_or(usize::MAX);
        let thread = std::thread::Builder::new().name("title-main".into()).stack_size(reserve.max(MIN_MAIN_STACK));
        let main = move || unsafe { title_main(&self, &dlls, on_start) };
        thread.spawn(main).context("spawning title main thread")
    }

    /// # Safety
    /// No code of the image runs or will run, and nothing points into it any more.
    pub unsafe fn unload(self) {
        crate::report::assertions::forget(self.base());
        crate::crash::frame_watch::forget(self.base());
        crate::threads::forget(self.base());
        unsafe { FreeLibrary(self.base() as _) };
    }
}

unsafe fn title_main(executable: &LoadedImage, dlls: &[(String, LoadedImage)], on_start: fn()) -> anyhow::Result<u32> {
    on_start();
    #[cfg(feature = "diagnostics")]
    crate::tls_watch::arm_this_thread();
    for (name, dll) in dlls {
        unsafe { dll.attach() }.with_context(|| format!("attaching {name}"))?;
    }
    unsafe { executable.run_tls_callbacks(DLL_PROCESS_ATTACH) };
    crate::threads::mark_attached(executable.base());
    let entry = unsafe { std::mem::transmute::<usize, Entry>(executable.address(executable.info.entry_rva)) };
    Ok(unsafe { entry(null_mut()) })
}
