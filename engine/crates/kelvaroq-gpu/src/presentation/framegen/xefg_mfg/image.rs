// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::c_void;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Page {
    pub(super) owned: bool,
    pub(super) image: bool,
    pub(super) committed: bool,
    pub(super) execute_read: bool,
    pub(super) covers: bool,
}

impl Page {
    pub(super) fn as_shipped(&self) -> bool {
        self.owned && self.image && self.committed && self.execute_read && self.covers
    }
}

pub(super) trait Module {
    fn version(&self) -> Option<[u16; 4]>;
    fn file(&self) -> Result<(u64, String), String>;
    fn read(&self, rva: u32, len: usize) -> Option<Vec<u8>>;
    fn page(&self, rva: u32, len: usize) -> Option<Page>;
    fn write(&mut self, rva: u32, bytes: &[u8]) -> Result<(), String>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Header {
    pub(super) timestamp: u32,
    pub(super) size_of_image: u32,
    pub(super) text: Option<(u32, u32)>,
}

pub(super) const HEADER_BYTES: usize = 0x1000;

pub(super) fn header(bytes: &[u8]) -> Option<Header> {
    let u16_at = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    if bytes.get(..2)? != b"MZ" {
        return None;
    }
    let pe = u32_at(0x3C)? as usize;
    let optional = pe + 24;
    let x64 = bytes.get(pe..pe + 4)? == b"PE\0\0"
        && u16_at(pe + 4)? == 0x8664
        && u16_at(optional)? == 0x20B;
    if !x64 {
        return None;
    }
    let sections = optional + usize::from(u16_at(pe + 20)?);
    let text = (0..usize::from(u16_at(pe + 6)?))
        .map(|i| sections + 40 * i)
        .find(|&at| bytes.get(at..at + 8) == Some(&b".text\0\0\0"[..]))
        .and_then(|at| {
            let (size, start) = (u32_at(at + 8)?, u32_at(at + 12)?);
            Some((start, start.checked_add(size)?))
        });
    Some(Header {
        timestamp: u32_at(pe + 8)?,
        size_of_image: u32_at(optional + 56)?,
        text,
    })
}

pub(super) fn fixed_version(resource: &[u8]) -> Option<[u16; 4]> {
    const KEY: &str = "VS_VERSION_INFO";
    const FIXED: usize = 40;
    let u16_at = |at: usize| {
        Some(u16::from_le_bytes(
            resource.get(at..at + 2)?.try_into().ok()?,
        ))
    };
    let u32_at = |at: usize| {
        Some(u32::from_le_bytes(
            resource.get(at..at + 4)?.try_into().ok()?,
        ))
    };
    let key_matches = KEY
        .encode_utf16()
        .enumerate()
        .all(|(i, c)| u16_at(6 + 2 * i) == Some(c));
    if !key_matches || u16_at(2)? < 52 || u32_at(FIXED)? != 0xFEEF_04BD {
        return None;
    }
    let (high, low) = (u32_at(FIXED + 8)?, u32_at(FIXED + 12)?);
    Some([
        (high >> 16) as u16,
        high as u16,
        (low >> 16) as u16,
        low as u16,
    ])
}

pub(super) struct Loaded {
    base: usize,
}

impl Loaded {
    pub(super) fn new(module: usize) -> Self {
        Loaded { base: module }
    }

    fn query(
        &self,
        rva: u32,
    ) -> Option<windows_sys::Win32::System::Memory::MEMORY_BASIC_INFORMATION> {
        use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        let address = self.base.checked_add(rva as usize)?;
        let got = unsafe {
            VirtualQuery(
                address as *const c_void,
                &mut info,
                std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        (got != 0).then_some(info)
    }
}

impl Module for Loaded {
    fn version(&self) -> Option<[u16; 4]> {
        use windows_sys::Win32::System::LibraryLoader::{
            FindResourceW, LoadResource, LockResource, SizeofResource,
        };
        const NAME: usize = 1;
        const KIND: usize = 16;
        let module = self.base as *mut c_void;
        let resource = unsafe {
            let found = FindResourceW(module, NAME as *const u16, KIND as *const u16);
            if found.is_null() {
                return None;
            }
            let size = SizeofResource(module, found) as usize;
            let data = LockResource(LoadResource(module, found)) as *const u8;
            if data.is_null() || size == 0 {
                return None;
            }
            std::slice::from_raw_parts(data, size)
        };
        fixed_version(resource)
    }

    fn file(&self) -> Result<(u64, String), String> {
        use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
        let mut path = vec![0u16; 32 * 1024];
        let len = unsafe {
            GetModuleFileNameW(
                self.base as *mut c_void,
                path.as_mut_ptr(),
                path.len() as u32,
            )
        } as usize;
        if len == 0 || len >= path.len() {
            return Err("the module's file name is not known".to_owned());
        }
        let path = String::from_utf16_lossy(&path[..len]);
        let bytes = std::fs::read(&path).map_err(|e| format!("{path} not read ({e})"))?;
        let digest =
            crate::platform::sha256(&bytes).ok_or("the system's SHA-256 refused the file")?;
        Ok((bytes.len() as u64, digest))
    }

    fn read(&self, rva: u32, len: usize) -> Option<Vec<u8>> {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY,
            PAGE_GUARD, PAGE_READONLY, PAGE_READWRITE, PAGE_WRITECOPY,
        };
        let readable = PAGE_READONLY
            | PAGE_READWRITE
            | PAGE_WRITECOPY
            | PAGE_EXECUTE_READ
            | PAGE_EXECUTE_READWRITE
            | PAGE_EXECUTE_WRITECOPY;
        let mut at = rva as usize;
        let end = rva as usize + len;
        while at < end {
            let info = self.query(at as u32)?;
            let usable = info.State == MEM_COMMIT
                && info.Protect & readable != 0
                && info.Protect & PAGE_GUARD == 0;
            if !usable {
                return None;
            }
            at = info.BaseAddress as usize + info.RegionSize - self.base;
        }
        let mut out = vec![0u8; len];
        unsafe {
            std::ptr::copy_nonoverlapping(
                (self.base + rva as usize) as *const u8,
                out.as_mut_ptr(),
                len,
            );
        }
        Some(out)
    }

    fn page(&self, rva: u32, len: usize) -> Option<Page> {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_IMAGE, PAGE_EXECUTE_READ};
        let info = self.query(rva)?;
        let end = self.base + rva as usize + len;
        Some(Page {
            owned: info.AllocationBase as usize == self.base,
            image: info.Type == MEM_IMAGE,
            committed: info.State == MEM_COMMIT,
            execute_read: info.Protect == PAGE_EXECUTE_READ,
            covers: end <= info.BaseAddress as usize + info.RegionSize,
        })
    }

    fn write(&mut self, rva: u32, bytes: &[u8]) -> Result<(), String> {
        use windows_sys::Win32::Foundation::GetLastError;
        use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
        use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let address = (self.base + rva as usize) as *mut c_void;
        let mut was = 0u32;
        if unsafe { VirtualProtect(address, bytes.len(), PAGE_EXECUTE_READWRITE, &mut was) } == 0 {
            return Err(format!(
                "the protection was not lifted (error {})",
                unsafe { GetLastError() }
            ));
        }
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), address.cast::<u8>(), bytes.len());
        }
        let mut lifted = 0u32;
        let restored = unsafe { VirtualProtect(address, bytes.len(), was, &mut lifted) } != 0;
        unsafe { FlushInstructionCache(GetCurrentProcess(), address, bytes.len()) };
        if restored {
            Ok(())
        } else {
            Err(format!(
                "the protection was not given back (error {})",
                unsafe { GetLastError() }
            ))
        }
    }
}
