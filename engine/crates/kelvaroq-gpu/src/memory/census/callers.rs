// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, HashMap};
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Memory::{MEM_PRIVATE, MEM_RELEASE, MEM_RESERVE, PAGE_WRITECOMBINE};

const LARGE: usize = 1 << 20;

const SAMPLE: usize = 256 << 10;

const LISTED: usize = 10;

static NOTED: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

static TITLE_IMAGES: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());

static HOOKED_SLOTS: AtomicUsize = AtomicUsize::new(0);

struct System {
    virtual_alloc: usize,
    virtual_alloc_ex: usize,
    virtual_alloc2: usize,
    virtual_free: usize,
    virtual_free_ex: usize,
    nt_allocate: usize,
    nt_allocate_ex: usize,
    nt_free: usize,
    slots: Vec<(&'static [u8], Vec<usize>, usize)>,
}

fn system() -> Option<&'static System> {
    static SYSTEM: OnceLock<Option<System>> = OnceLock::new();
    SYSTEM.get_or_init(resolve).as_ref()
}

fn resolve() -> Option<System> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    let module = |name: &str| {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        unsafe { GetModuleHandleW(wide.as_ptr()) }
    };
    let (kernel32, kernelbase, ntdll) = (module("kernel32.dll"), module("kernelbase.dll"), module("ntdll.dll"));
    let find = |m: *mut c_void, symbol: &[u8]| -> usize {
        if m.is_null() {
            return 0;
        }
        unsafe { GetProcAddress(m, symbol.as_ptr()) }.map_or(0, |f| f as usize)
    };
    let both = |symbol: &[u8]| -> Vec<usize> {
        let mut v = vec![find(kernelbase, symbol), find(kernel32, symbol)];
        v.retain(|&a| a != 0);
        v.dedup();
        v
    };
    let system = System {
        virtual_alloc: find(kernelbase, b"VirtualAlloc\0"),
        virtual_alloc_ex: find(kernelbase, b"VirtualAllocEx\0"),
        virtual_alloc2: find(kernelbase, b"VirtualAlloc2\0"),
        virtual_free: find(kernelbase, b"VirtualFree\0"),
        virtual_free_ex: find(kernelbase, b"VirtualFreeEx\0"),
        nt_allocate: find(ntdll, b"NtAllocateVirtualMemory\0"),
        nt_allocate_ex: find(ntdll, b"NtAllocateVirtualMemoryEx\0"),
        nt_free: find(ntdll, b"NtFreeVirtualMemory\0"),
        slots: vec![
            (b"VirtualAlloc".as_slice(), both(b"VirtualAlloc\0"), virtual_alloc as *const () as usize),
            (b"VirtualAllocEx".as_slice(), both(b"VirtualAllocEx\0"), virtual_alloc_ex as *const () as usize),
            (b"VirtualAlloc2".as_slice(), both(b"VirtualAlloc2\0"), virtual_alloc2 as *const () as usize),
            (b"VirtualFree".as_slice(), both(b"VirtualFree\0"), virtual_free as *const () as usize),
            (b"VirtualFreeEx".as_slice(), both(b"VirtualFreeEx\0"), virtual_free_ex as *const () as usize),
            (
                b"NtAllocateVirtualMemory".as_slice(),
                vec![find(ntdll, b"NtAllocateVirtualMemory\0")],
                nt_allocate as *const () as usize,
            ),
            (
                b"NtAllocateVirtualMemoryEx".as_slice(),
                vec![find(ntdll, b"NtAllocateVirtualMemoryEx\0")],
                nt_allocate_ex as *const () as usize,
            ),
            (
                b"NtFreeVirtualMemory".as_slice(),
                vec![find(ntdll, b"NtFreeVirtualMemory\0")],
                nt_free as *const () as usize,
            ),
        ],
    };
    let all = [
        system.virtual_alloc,
        system.virtual_alloc_ex,
        system.virtual_alloc2,
        system.virtual_free,
        system.virtual_free_ex,
        system.nt_allocate,
        system.nt_allocate_ex,
        system.nt_free,
    ];
    all.iter().all(|&a| a != 0).then_some(system)
}

pub(super) fn install() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if system().is_none() {
            tracing::warn!(
                "memory owners: the virtual-memory functions were not all found; reservations are not noted by module"
            );
            return;
        }
        let watching = watch_loads();
        let modules = loaded_modules();
        for &m in &modules {
            patch(m);
        }
        tracing::info!(
            modules = modules.len(),
            slots = HOOKED_SLOTS.load(Relaxed),
            later_loads = watching,
            "memory owners: large reservations noted by the module that asks (KELVAROQ_MEMORY_CENSUS)"
        );
    });
}

pub(super) fn title_image(base: usize) {
    if system().is_none() {
        return;
    }
    let Some(bytes) = (unsafe { image_size(base) }) else {
        return;
    };
    TITLE_IMAGES.lock().unwrap_or_else(|e| e.into_inner()).push((base, bytes));
    patch(base);
}

fn loaded_modules() -> Vec<usize> {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::ProcessStatus::{K32EnumProcessModulesEx, LIST_MODULES_ALL};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut handles: Vec<*mut c_void> = vec![std::ptr::null_mut(); 1024];
    let mut needed = 0u32;
    let ok = unsafe {
        K32EnumProcessModulesEx(
            GetCurrentProcess(),
            handles.as_mut_ptr().cast(),
            (handles.len() * size_of::<usize>()) as u32,
            &mut needed,
            LIST_MODULES_ALL,
        )
    } != 0;
    if !ok {
        return Vec::new();
    }
    handles.truncate((needed as usize / size_of::<usize>()).min(handles.len()));
    let own = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    handles.into_iter().map(|h| h as usize).filter(|&h| h != 0 && h != own && !is_system_memory_module(h)).collect()
}

fn is_system_memory_module(base: usize) -> bool {
    let name = module_name(base).to_ascii_lowercase();
    matches!(name.as_str(), "ntdll.dll" | "kernel32.dll" | "kernelbase.dll")
}

fn watch_loads() -> bool {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    type Register = unsafe extern "system" fn(u32, usize, *mut c_void, *mut *mut c_void) -> i32;
    let ntdll: Vec<u16> = "ntdll.dll".encode_utf16().chain(Some(0)).collect();
    let Some(register) =
        (unsafe { GetProcAddress(GetModuleHandleW(ntdll.as_ptr()), c"LdrRegisterDllNotification".as_ptr().cast()) })
    else {
        return false;
    };
    let register: Register = unsafe { std::mem::transmute(register) };
    let mut cookie = std::ptr::null_mut();
    unsafe { register(0, loaded as *const () as usize, std::ptr::null_mut(), &mut cookie) >= 0 }
}

unsafe extern "system" fn loaded(reason: u32, data: *const c_void, _context: *mut c_void) {
    const LOADED: u32 = 1;
    if reason != LOADED || data.is_null() {
        return;
    }
    let base = unsafe { data.cast::<u8>().add(24).cast::<usize>().read_unaligned() };
    if base != 0 && !is_system_memory_module(base) {
        patch(base);
    }
}

unsafe fn image_size(base: usize) -> Option<usize> {
    let at = |offset: usize| base + offset;
    unsafe {
        if (at(0) as *const u16).read_unaligned() != 0x5A4D {
            return None;
        }
        let nt = at((at(0x3C) as *const u32).read_unaligned() as usize);
        if (nt as *const u32).read_unaligned() != 0x0000_4550 || ((nt + 24) as *const u16).read_unaligned() != 0x20B {
            return None;
        }
        Some(((nt + 24 + 56) as *const u32).read_unaligned() as usize)
    }
}

fn patch(base: usize) {
    let Some(system) = system() else { return };
    unsafe {
        let Some(size) = image_size(base) else { return };
        let nt = base + (base as *const u8).add(0x3C).cast::<u32>().read_unaligned() as usize;
        let directory = nt + 24 + 112 + 8;
        let (rva, len) = (
            (directory as *const u32).read_unaligned() as usize,
            ((directory + 4) as *const u32).read_unaligned() as usize,
        );
        if rva == 0 || len == 0 || rva + len > size {
            return;
        }
        let mut descriptor = base + rva;
        while descriptor + 20 <= base + rva + len {
            let field = |o: usize| ((descriptor + o) as *const u32).read_unaligned() as usize;
            let (names, dll, slots) = (field(0), field(12), field(16));
            if dll == 0 || slots == 0 {
                break;
            }
            if dll < size && wanted_library(base + dll, base + size) {
                let names = if names != 0 { names } else { slots };
                let mut i = 0;
                while names + i * 8 + 8 <= size && slots + i * 8 + 8 <= size {
                    let thunk = ((base + names + i * 8) as *const u64).read_unaligned();
                    if thunk == 0 {
                        break;
                    }
                    if thunk >> 63 == 0 && (thunk as usize) + 2 < size {
                        let name = c_name(base + thunk as usize + 2, base + size);
                        let slot = base + slots + i * 8;
                        if let Some((_, bound, hook)) = system.slots.iter().find(|(symbol, _, _)| *symbol == name) {
                            replace(slot, bound, *hook);
                        }
                    }
                    i += 1;
                }
            }
            descriptor += 20;
        }
    }
}

unsafe fn wanted_library(at: usize, end: usize) -> bool {
    let name = unsafe { c_name(at, end) }.to_ascii_lowercase();
    name.starts_with(b"kernel") || name.starts_with(b"api-ms-win-core-memory") || name.starts_with(b"ntdll")
}

unsafe fn c_name<'a>(at: usize, end: usize) -> &'a [u8] {
    let mut n = 0;
    while at + n < end && unsafe { *((at + n) as *const u8) } != 0 {
        n += 1;
    }
    unsafe { std::slice::from_raw_parts(at as *const u8, n) }
}

unsafe fn replace(slot: usize, bound: &[usize], hook: usize) {
    use windows_sys::Win32::System::Memory::{
        MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualProtect, VirtualQuery,
    };
    let cell = slot as *const AtomicUsize;
    if !bound.contains(&unsafe { &*cell }.load(Relaxed)) {
        return;
    }
    let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { VirtualQuery(slot as *const _, &mut m, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
        return;
    }
    let writable = if m.Protect & 0xF0 != 0 { PAGE_EXECUTE_READWRITE } else { PAGE_READWRITE };
    let mut old = 0;
    if unsafe { VirtualProtect(slot as *const c_void, 8, writable, &mut old) } == 0 {
        return;
    }
    unsafe { &*cell }.store(hook, Relaxed);
    let mut ignored = 0;
    unsafe { VirtualProtect(slot as *const c_void, 8, old, &mut ignored) };
    HOOKED_SLOTS.fetch_add(1, Relaxed);
}

#[inline(never)]
fn asker() -> usize {
    use windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace;
    let mut frame = std::ptr::null_mut();
    if unsafe { RtlCaptureStackBackTrace(2, 1, &mut frame, std::ptr::null_mut()) } == 1 { frame as usize } else { 0 }
}

fn note(base: usize, asker: usize) {
    NOTED.lock().unwrap_or_else(|e| e.into_inner()).insert(base, asker);
}

fn forget(base: usize) {
    NOTED.lock().unwrap_or_else(|e| e.into_inner()).remove(&base);
}

fn ours(process: HANDLE) -> bool {
    use windows_sys::Win32::System::Threading::{GetCurrentProcessId, GetProcessId};
    process as isize == -1 || unsafe { GetProcessId(process) == GetCurrentProcessId() }
}

fn originals() -> &'static System {
    system().expect("a hook runs only once the system's functions are found")
}

unsafe extern "system" fn virtual_alloc(at: *const c_void, size: usize, kind: u32, protect: u32) -> *mut c_void {
    type F = unsafe extern "system" fn(*const c_void, usize, u32, u32) -> *mut c_void;
    let made = unsafe { std::mem::transmute::<usize, F>(originals().virtual_alloc)(at, size, kind, protect) };
    if !made.is_null() && kind & MEM_RESERVE != 0 && size >= LARGE {
        note(made as usize, asker());
    }
    made
}

unsafe extern "system" fn virtual_alloc_ex(
    process: HANDLE,
    at: *const c_void,
    size: usize,
    kind: u32,
    protect: u32,
) -> *mut c_void {
    type F = unsafe extern "system" fn(HANDLE, *const c_void, usize, u32, u32) -> *mut c_void;
    let made =
        unsafe { std::mem::transmute::<usize, F>(originals().virtual_alloc_ex)(process, at, size, kind, protect) };
    if !made.is_null() && kind & MEM_RESERVE != 0 && size >= LARGE && ours(process) {
        note(made as usize, asker());
    }
    made
}

unsafe extern "system" fn virtual_alloc2(
    process: HANDLE,
    at: *const c_void,
    size: usize,
    kind: u32,
    protect: u32,
    parameters: *mut c_void,
    count: u32,
) -> *mut c_void {
    type F = unsafe extern "system" fn(HANDLE, *const c_void, usize, u32, u32, *mut c_void, u32) -> *mut c_void;
    let made = unsafe {
        std::mem::transmute::<usize, F>(originals().virtual_alloc2)(process, at, size, kind, protect, parameters, count)
    };
    if !made.is_null() && kind & MEM_RESERVE != 0 && size >= LARGE && ours(process) {
        note(made as usize, asker());
    }
    made
}

unsafe extern "system" fn virtual_free(at: *mut c_void, size: usize, kind: u32) -> i32 {
    type F = unsafe extern "system" fn(*mut c_void, usize, u32) -> i32;
    let done = unsafe { std::mem::transmute::<usize, F>(originals().virtual_free)(at, size, kind) };
    if done != 0 && kind & MEM_RELEASE != 0 {
        forget(at as usize);
    }
    done
}

unsafe extern "system" fn virtual_free_ex(process: HANDLE, at: *mut c_void, size: usize, kind: u32) -> i32 {
    type F = unsafe extern "system" fn(HANDLE, *mut c_void, usize, u32) -> i32;
    let done = unsafe { std::mem::transmute::<usize, F>(originals().virtual_free_ex)(process, at, size, kind) };
    if done != 0 && kind & MEM_RELEASE != 0 && ours(process) {
        forget(at as usize);
    }
    done
}

unsafe extern "system" fn nt_allocate(
    process: HANDLE,
    at: *mut *mut c_void,
    zero_bits: usize,
    size: *mut usize,
    kind: u32,
    protect: u32,
) -> i32 {
    type F = unsafe extern "system" fn(HANDLE, *mut *mut c_void, usize, *mut usize, u32, u32) -> i32;
    let status = unsafe {
        std::mem::transmute::<usize, F>(originals().nt_allocate)(process, at, zero_bits, size, kind, protect)
    };
    if status >= 0 && kind & MEM_RESERVE != 0 && ours(process) && unsafe { *size } >= LARGE {
        note(unsafe { *at } as usize, asker());
    }
    status
}

unsafe extern "system" fn nt_allocate_ex(
    process: HANDLE,
    at: *mut *mut c_void,
    size: *mut usize,
    kind: u32,
    protect: u32,
    parameters: *mut c_void,
    count: u32,
) -> i32 {
    type F = unsafe extern "system" fn(HANDLE, *mut *mut c_void, *mut usize, u32, u32, *mut c_void, u32) -> i32;
    let status = unsafe {
        std::mem::transmute::<usize, F>(originals().nt_allocate_ex)(process, at, size, kind, protect, parameters, count)
    };
    if status >= 0 && kind & MEM_RESERVE != 0 && ours(process) && unsafe { *size } >= LARGE {
        note(unsafe { *at } as usize, asker());
    }
    status
}

unsafe extern "system" fn nt_free(process: HANDLE, at: *mut *mut c_void, size: *mut usize, kind: u32) -> i32 {
    type F = unsafe extern "system" fn(HANDLE, *mut *mut c_void, *mut usize, u32) -> i32;
    let base = if at.is_null() { 0 } else { (unsafe { *at }) as usize };
    let status = unsafe { std::mem::transmute::<usize, F>(originals().nt_free)(process, at, size, kind) };
    if status >= 0 && kind & MEM_RELEASE != 0 && ours(process) {
        forget(base);
    }
    status
}

fn module_name(base: usize) -> String {
    use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
    let mut name = [0u16; 260];
    let n = unsafe { GetModuleFileNameW(base as *mut c_void, name.as_mut_ptr(), name.len() as u32) } as usize;
    let path = String::from_utf16_lossy(&name[..n.min(name.len())]);
    path.rsplit(['\\', '/']).next().unwrap_or_default().to_owned()
}

fn owner_of(asker: usize, titles: &[(usize, usize)]) -> String {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleHandleExW,
    };
    if titles.iter().any(|&(base, bytes)| (base..base + bytes).contains(&asker)) {
        return "the title".to_owned();
    }
    let mut module = std::ptr::null_mut();
    let found = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            asker as *const u16,
            &mut module,
        )
    } != 0;
    if found { module_name(module as usize) } else { "unknown code".to_owned() }
}

#[derive(Default, Clone, Copy)]
pub(super) struct Held {
    pub(super) committed: u64,
    pub(super) resident: f64,
    pub(super) allocations: u32,
}

pub(super) fn by_owner() -> Vec<(String, Held, Held)> {
    let noted: Vec<(usize, usize)> =
        NOTED.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(&b, &a)| (b, a)).collect();
    let titles = TITLE_IMAGES.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let mut names: HashMap<usize, String> = HashMap::new();
    let mut out: HashMap<String, (Held, Held)> = HashMap::new();
    let mut pages = Vec::new();
    for (base, asker) in noted {
        let regions = regions_of(base);
        if regions.is_empty() {
            continue;
        }
        let name = names.entry(asker).or_insert_with(|| owner_of(asker, &titles)).clone();
        let entry = out.entry(name).or_default();
        let (mut counted_plain, mut counted_wc) = (false, false);
        for (at, len, wc) in regions {
            let held = if wc { &mut entry.1 } else { &mut entry.0 };
            held.committed += len as u64;
            if wc {
                counted_wc = true
            } else {
                counted_plain = true
            }
            pages.clear();
            let n = len.div_ceil(SAMPLE).max(1);
            for i in 0..n {
                pages.push(at + i * (len / n) / 4096 * 4096);
            }
            held.resident += resident_share(&pages) * len as f64;
        }
        entry.0.allocations += u32::from(counted_plain);
        entry.1.allocations += u32::from(counted_wc);
    }
    let mut v: Vec<(String, Held, Held)> = out.into_iter().map(|(n, (p, w))| (n, p, w)).collect();
    v.sort_by_key(|(_, p, w)| std::cmp::Reverse(p.committed + w.committed));
    v
}

fn regions_of(base: usize) -> Vec<(usize, usize, bool)> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEMORY_BASIC_INFORMATION, VirtualQuery};
    let mut out = Vec::new();
    let mut at = base;
    loop {
        let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { VirtualQuery(at as *const _, &mut m, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            break;
        }
        if m.AllocationBase as usize != base || m.RegionSize == 0 {
            break;
        }
        if m.State == MEM_COMMIT && m.Type == MEM_PRIVATE {
            out.push((m.BaseAddress as usize, m.RegionSize, m.Protect & PAGE_WRITECOMBINE != 0));
        }
        at = m.BaseAddress as usize + m.RegionSize;
    }
    out
}

fn resident_share(pages: &[usize]) -> f64 {
    use windows_sys::Win32::System::ProcessStatus::{K32QueryWorkingSetEx, PSAPI_WORKING_SET_EX_INFORMATION};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    if pages.is_empty() {
        return 0.0;
    }
    let mut asked: Vec<PSAPI_WORKING_SET_EX_INFORMATION> = pages
        .iter()
        .map(|&p| PSAPI_WORKING_SET_EX_INFORMATION { VirtualAddress: p as *mut _, ..Default::default() })
        .collect();
    let cb = (asked.len() * size_of::<PSAPI_WORKING_SET_EX_INFORMATION>()) as u32;
    if unsafe { K32QueryWorkingSetEx(GetCurrentProcess(), asked.as_mut_ptr().cast(), cb) } == 0 {
        return 0.0;
    }
    let valid = asked.iter().filter(|p| unsafe { p.VirtualAttributes.Flags } & 1 != 0).count();
    valid as f64 / asked.len() as f64
}

pub(super) fn line(other: u64) {
    use std::fmt::Write;
    let mb = |b: u64| b >> 20;
    let owners = by_owner();
    let noted: u64 = owners.iter().map(|(_, p, _)| p.committed).sum();
    let mut listed = String::new();
    for (rank, (name, plain, wc)) in owners.iter().take(LISTED).enumerate() {
        let _ = write!(
            listed,
            "{}{} {}/{} in {}",
            if rank == 0 { "" } else { ", " },
            name,
            mb(plain.committed),
            mb(plain.resident as u64),
            plain.allocations
        );
        if wc.committed > 0 {
            let _ = write!(listed, " (write-combined {}/{})", mb(wc.committed), mb(wc.resident as u64));
        }
    }
    let heap = crate::out_of_memory::engine_heap_bytes()
        .map_or_else(|| "not counted in this build".to_owned(), |b| format!("{} MB", mb(b)));
    let shaders = crate::pipeline::kept();
    tracing::info!(
        "memory owners: other private by the module that reserved it, MB committed/in RAM in allocations: {}; not noted \
         (the system heap, the engine's own calls, reservations made before the hooks or through other pointers) {} MB; \
         {} import slots hooked; the engine's own heap blocks handed out (Rust) {}; the streamed arena's loaded \
         textures' pages given back to the system since the start {} MB; of the engine's heap, the shader containers \
         kept {} ({} MB) and their translations {} ({} MB of host code)",
        if listed.is_empty() { "none".to_owned() } else { listed },
        mb(other.saturating_sub(noted)),
        HOOKED_SLOTS.load(Relaxed),
        heap,
        mb(crate::textures::mips::given_up_bytes()),
        shaders[0],
        mb(shaders[1]),
        shaders[2],
        mb(shaders[3]),
    );
}
