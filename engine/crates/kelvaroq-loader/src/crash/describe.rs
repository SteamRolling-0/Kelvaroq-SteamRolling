// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::{CStr, c_char};
use std::fmt::Write as _;

use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW,
    GetModuleHandleExW,
};
use windows_sys::Win32::System::Memory::{
    MEM_FREE, MEM_IMAGE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_GUARD, VirtualQuery,
};

const LONGEST_INSTRUCTION: usize = 15;
const PATH_CHARS: usize = 260;
const MOST_TYPES: usize = 64;
const INTEGER_TYPES: [&str; 4] = [".H", ".I", ".J", ".K"];
const STD_EXCEPTION: &str = ".?AVexception@std@@";

pub fn locate(address: usize) -> String {
    format_module_offset(address).unwrap_or_else(|| format!("{address:#x}"))
}

pub(crate) fn module_of(address: usize) -> Option<HMODULE> {
    let mut module: HMODULE = std::ptr::null_mut();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let found = unsafe { GetModuleHandleExW(flags, address as *const u16, &mut module) } != 0;
    found.then_some(module)
}

pub(crate) fn region_at(address: usize) -> Option<MEMORY_BASIC_INFORMATION> {
    let mut region: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let written = unsafe { VirtualQuery(address as *const _, &mut region, size_of::<MEMORY_BASIC_INFORMATION>()) };
    (written != 0).then_some(region)
}

pub(crate) fn format_module_offset(address: usize) -> Option<String> {
    let module = module_of(address)?;
    let mut path = [0u16; PATH_CHARS];
    let len = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), PATH_CHARS as u32) } as usize;
    let path = String::from_utf16_lossy(&path[..len.min(PATH_CHARS)]);
    let file = path.rsplit_once('\\').map_or(path.as_str(), |(_, file)| file);
    Some(format!("{file}+{:#x}", address - module as usize))
}

pub(crate) fn describe_memory(address: usize) -> String {
    let Some(region) = region_at(address) else {
        return "outside the address space".to_owned();
    };
    let state = match region.State {
        MEM_FREE => Some("nothing mapped there"),
        MEM_RESERVE => Some("reserved, never committed"),
        _ => (region.Protect & PAGE_GUARD != 0).then_some("a guard page"),
    };
    if let Some(words) = state {
        return words.to_owned();
    }
    let protection = protection_words(region.Protect);
    match format_module_offset(address).filter(|_| region.Type == MEM_IMAGE) {
        Some(place) => format!("{protection}, in {place}"),
        None => protection,
    }
}

const PROTECTIONS: [&str; 8] = [
    "no access",
    "read-only",
    "read-write",
    "copy-on-write",
    "execute-only",
    "read-execute",
    "read-write-execute",
    "copy-on-write, executable",
];

fn protection_words(protect: u32) -> String {
    let base = protect & 0xFF;
    match base.is_power_of_two() {
        true => PROTECTIONS[base.trailing_zeros() as usize].to_owned(),
        false => format!("protection {protect:#x}"),
    }
}

/// # Safety
/// `p` holds the four parameters of a live MSVC x64 throw.
pub(crate) unsafe fn describe_throw(p: &[usize]) -> String {
    let (object, throw_info, module) = (p[1], p[2], p[3]);
    let at_rva = |field: usize| module + unsafe { (field as *const u32).read_unaligned() } as usize;
    let types = at_rva(throw_info + 12);
    let count = unsafe { (types as *const u32).read_unaligned() } as usize;
    let name_of = |i: usize| {
        let catchable = at_rva(types + 4 + 4 * i);
        let descriptor = at_rva(catchable + 4);
        unsafe { CStr::from_ptr((descriptor + 16) as *const c_char) }.to_string_lossy().into_owned()
    };
    let names: Vec<String> = (0..count.min(MOST_TYPES)).map(name_of).collect();
    let Some(first) = names.first() else {
        return String::new();
    };
    let mut text = first.clone();
    if INTEGER_TYPES.contains(&first.as_str()) && object != 0 {
        let value = unsafe { (object as *const u32).read_unaligned() };
        let _ = write!(text, " = {value:#010x}");
    } else if object != 0 && names.iter().any(|n| n == STD_EXCEPTION) {
        let message = unsafe { ((object + 8) as *const *const c_char).read_unaligned() };
        if !message.is_null() {
            let _ = write!(text, ": {}", unsafe { CStr::from_ptr(message) }.to_string_lossy());
        }
    }
    text
}

/// # Safety
/// The page of `at` is readable from `at` on.
pub(crate) unsafe fn dump_instruction_bytes(at: usize) -> String {
    let page_left = 0x1000 - (at & 0xFFF);
    let bytes = unsafe { std::slice::from_raw_parts(at as *const u8, LONGEST_INSTRUCTION.min(page_left)) };
    let mut text = String::with_capacity(3 * bytes.len());
    for (k, byte) in bytes.iter().enumerate() {
        let gap = if k == 0 { "" } else { " " };
        let _ = write!(text, "{gap}{byte:02x}");
    }
    text
}
