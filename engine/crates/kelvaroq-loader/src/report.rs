// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) mod assertions;

use std::ffi::c_void;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{Read as _, Seek as _, Write as _};
use std::mem::ManuallyDrop;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::{
    CloseHandle, EXCEPTION_ACCESS_VIOLATION, EXCEPTION_ILLEGAL_INSTRUCTION, EXCEPTION_PRIV_INSTRUCTION,
    EXCEPTION_STACK_OVERFLOW, GENERIC_READ, GENERIC_WRITE, HANDLE, HMODULE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Storage::FileSystem::{CREATE_NEW, CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ};
use windows_sys::Win32::System::Console::{GetStdHandle, STD_OUTPUT_HANDLE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, EXCEPTION_POINTERS, EXCEPTION_RECORD, IMAGEHLP_LINEW64, IncludeModuleCallback as INCLUDE_MODULE, IncludeThreadCallback as INCLUDE_THREAD,
    MINIDUMP_CALLBACK_INFORMATION, MINIDUMP_CALLBACK_INPUT, MINIDUMP_CALLBACK_OUTPUT, MINIDUMP_EXCEPTION_INFORMATION,
    MINIDUMP_TYPE, MemoryCallback as MEMORY, MiniDumpNormal, MiniDumpWithFullMemoryInfo, MiniDumpWithHandleData,
    MiniDumpWithIndirectlyReferencedMemory, MiniDumpWithThreadInfo, MiniDumpWithUnloadedModules, MiniDumpWriteDump,
    ModuleCallback as MODULE, RemoveMemoryCallback as REMOVE_MEMORY, RtlCaptureContext, ThreadCallback as THREAD, ThreadExCallback as THREAD_EX,
    RtlCaptureStackBackTrace, SYMBOL_INFOW, SYMOPT_DEFERRED_LOADS, SYMOPT_FAIL_CRITICAL_ERRORS, SYMOPT_LOAD_LINES,
    SYMOPT_NO_PROMPTS, SYMOPT_UNDNAME, SetUnhandledExceptionFilter, SymCleanup, SymFromAddrW, SymGetLineFromAddrW64,
    SymInitializeW, SymLoadModuleExW, SymSetOptions,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, LoadLibraryW};
use windows_sys::Win32::System::ProcessStatus::{K32EnumProcessModulesEx, K32GetModuleFileNameExW, LIST_MODULES_ALL};
use windows_sys::Win32::System::SystemInformation::{
    GetSystemWindowsDirectoryW, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CreateEventW, CreateProcessW, GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId,
    GetCurrentThreadStackLimits, INFINITE, OpenProcess, OpenThread, PROCESS_INFORMATION, PROCESS_QUERY_INFORMATION,
    PROCESS_VM_READ, ResetEvent, STARTF_FORCEOFFFEEDBACK, STARTUPINFOW, SetEvent, Sleep, TerminateProcess,
    THREAD_QUERY_LIMITED_INFORMATION, WaitForSingleObject,
};

use crate::crash::{MSVC_THROW_CODE, MSVC_THROW_MAGIC, describe_memory, describe_throw, dump_instruction_bytes, format_module_offset, locate, walk_stack_into};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cause {
    Crash,
    DeviceRemoved,
    Hang,
    OutOfMemory,
    Other,
    StartUp,
    Unsupported,
}

impl Cause {
    pub fn name(self) -> &'static str {
        match self {
            Cause::Crash => "crash",
            Cause::DeviceRemoved => "device-removed",
            Cause::Hang => "hang",
            Cause::OutOfMemory => "out-of-memory",
            Cause::Unsupported => "unsupported",
            Cause::Other | Cause::StartUp => "other",
        }
    }

    pub fn exit_code(self) -> u32 {
        match self {
            Cause::Crash | Cause::Other => 3,
            Cause::DeviceRemoved => 4,
            Cause::Hang => 5,
            Cause::OutOfMemory => 6,
            Cause::StartUp => 1,
            Cause::Unsupported => 2,
        }
    }
}

static ENGINE: OnceLock<String> = OnceLock::new();
static SERIES_S: AtomicBool = AtomicBool::new(false);
static HINTS: AtomicBool = AtomicBool::new(true);
static PAGEFILE: AtomicBool = AtomicBool::new(true);
static ZERO_READS: AtomicU64 = AtomicU64::new(0);
static SECTIONS: Mutex<Vec<(&'static str, fn() -> String)>> = Mutex::new(Vec::new());
static EXE: OnceLock<Exe> = OnceLock::new();

struct Exe {
    name: String,
    path: Vec<u16>,
    dir: Vec<u16>,
    pdb: bool,
}

pub fn set_engine(line: String) {
    let _ = ENGINE.set(line);
}

pub fn set_console(series_s: bool) {
    SERIES_S.store(series_s, Ordering::Relaxed);
}

pub fn add_section(title: &'static str, text: fn() -> String) {
    SECTIONS.lock().unwrap_or_else(|e| e.into_inner()).push((title, text));
}

pub fn note_zero_read() {
    ZERO_READS.fetch_add(1, Ordering::Relaxed);
}

pub fn stopping() -> Option<u32> {
    (OWNER.load(Ordering::Acquire) != 0).then(|| STOP_EXIT_CODE.load(Ordering::Acquire))
}

const BACKTRACE: usize = 32;
const THREAD_FRAMES: usize = 16;
const DEADLINE_MS: u32 = 30_000;
const TITLE_FILTER_MS: u32 = 5_000;
const STOP_WATCH_MS: u32 = 40_000;
const TITLE_FILTER_WATCH_MS: u32 = 8_000;
pub const WATCHER_EXE: &str = "kelvaroq-watch.exe";
const CATCHING_THREADS: [&str; 1] = ["kelvaroq-splash"];

static OWNER: AtomicU32 = AtomicU32::new(0);
static STOP_EXIT_CODE: AtomicU32 = AtomicU32::new(0);
static REPORT_THREAD: AtomicU32 = AtomicU32::new(0);
static REPORT_THREAD_STARTED: AtomicBool = AtomicBool::new(false);
static REQUEST: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static REQUEST_POSTED: AtomicUsize = AtomicUsize::new(0);
static REPORT_WRITTEN: AtomicUsize = AtomicUsize::new(0);
static RESUME: AtomicUsize = AtomicUsize::new(0);
static STOP_WORD: AtomicU64 = AtomicU64::new(0);
static WILD_SAID: AtomicBool = AtomicBool::new(false);
static WILD_THREAD: AtomicU32 = AtomicU32::new(0);
static WILD_AT: AtomicUsize = AtomicUsize::new(0);

struct Request<'a> {
    cause: Cause,
    code: u32,
    summary: &'a str,
    detail: &'a str,
    exception: *const EXCEPTION_POINTERS,
    context: *const CONTEXT,
    thread: u32,
    stack: (usize, usize),
    frames: &'a [u64],
    bytes: u64,
    commit: bool,
    keep: bool,
    said: bool,
}

static PARACHUTE_MB: AtomicU64 = AtomicU64::new(0);
static PARACHUTE: AtomicUsize = AtomicUsize::new(0);

fn parachute_mb(value: Option<&str>) -> u64 {
    value.and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(64).min(512)
}

pub fn arm_parachute() {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
    let bytes = (PARACHUTE_MB.load(Ordering::Relaxed) << 20) as usize;
    if bytes == 0 || PARACHUTE.load(Ordering::Acquire) != 0 {
        return;
    }
    let allocate = |extra| {
        unsafe { VirtualAlloc(null(), bytes, MEM_COMMIT | MEM_RESERVE | extra, PAGE_READWRITE) as usize }
    };
    let mut at = 0;
    if kelvaroq_core::prefer_high_reserve() {
        at = allocate(0x0010_0000);
    }
    if at == 0 {
        at = allocate(0);
    }
    if at != 0 && PARACHUTE.compare_exchange(0, at, Ordering::AcqRel, Ordering::Acquire).is_err() {
        unsafe { windows_sys::Win32::System::Memory::VirtualFree(at as *mut c_void, 0, windows_sys::Win32::System::Memory::MEM_RELEASE) };
    }
}

pub fn release_parachute() -> u64 {
    let at = PARACHUTE.swap(0, Ordering::AcqRel);
    if at == 0 {
        return 0;
    }
    unsafe { windows_sys::Win32::System::Memory::VirtualFree(at as *mut c_void, 0, windows_sys::Win32::System::Memory::MEM_RELEASE) };
    PARACHUTE_MB.load(Ordering::Relaxed) << 20
}

pub fn install() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        let _ = exe();
        redact_system_names();
        HINTS.store(std::env::var_os("KELVAROQ_CRASH_HINTS").is_none_or(|v| v != "0"), Ordering::Relaxed);
        PAGEFILE.store(std::env::var_os("KELVAROQ_CRASH_PAGEFILE").is_none_or(|v| v != "0"), Ordering::Relaxed);
        PARACHUTE_MB.store(parachute_mb(std::env::var("KELVAROQ_CRASH_PARACHUTE_MB").ok().as_deref()), Ordering::Relaxed);
        arm_parachute();
        unsafe { LoadLibraryW(windows_sys::core::w!("dbgcore.dll")) };
        let event = |manual: bool| (unsafe { CreateEventW(null(), i32::from(manual), 0, null()) }) as usize;
        REQUEST_POSTED.store(event(false), Ordering::Release);
        REPORT_WRITTEN.store(event(true), Ordering::Release);
        RESUME.store(event(false), Ordering::Release);
        let events = [&REQUEST_POSTED, &REPORT_WRITTEN, &RESUME].iter().all(|e| e.load(Ordering::Acquire) != 0);
        if events && std::thread::Builder::new().name("kelvaroq-crash-report".into()).spawn(run_report_thread).is_ok() {
            REPORT_THREAD_STARTED.store(true, Ordering::Release);
        }
        if let Err(e) = start_watcher() {
            tracing::warn!("crash report: no stop watcher ({e}); a stop's deadlines are kept by the run alone");
        }
        let _ = unsafe { std::ptr::from_ref(&ON_PROCESS_END).read_volatile() };
        unsafe { SetUnhandledExceptionFilter(Some(crate::crash::unhandled_filter)) };
        let default = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            default(info);
            crate::crash::note_panic(info);
            let me = current_thread_id();
            if me == REPORT_THREAD.load(Ordering::Acquire) || CATCHING_THREADS.contains(&lookup_thread_name(me).as_str()) {
                return;
            }
            let message = info
                .payload()
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
                .unwrap_or("no message");
            let (cause, summary, commit) = panic_stop(message, PAGEFILE.load(Ordering::Relaxed));
            stop_with(cause, 0, &summary, &format!("panic: {info}"), 0, commit);
        }));
    });
}

fn commit_limit_message(message: &str) -> bool {
    message.contains("(os error 1455)") || message.contains("Os { code: 1455,")
}

fn panic_stop(message: &str, pagefile: bool) -> (Cause, String, bool) {
    if pagefile && commit_limit_message(message) {
        let summary = "Windows reached its commit limit (os error 1455).".to_owned();
        return (Cause::OutOfMemory, summary, true);
    }
    (Cause::Crash, format!("The engine stopped on an internal error: {}", one_line(message, 200)), false)
}

fn redact_system_names() {
    use kelvaroq_core::privacy::redact;
    use windows_sys::Win32::System::SystemInformation::{
        ComputerNameDnsDomain, ComputerNameDnsFullyQualified, ComputerNameDnsHostname, ComputerNameNetBIOS,
        ComputerNamePhysicalDnsDomain, ComputerNamePhysicalDnsFullyQualified, ComputerNamePhysicalDnsHostname,
        ComputerNamePhysicalNetBIOS, GetComputerNameExW,
    };
    for (key, with) in [
        ("USERPROFILE", "%USERPROFILE%"),
        ("OneDrive", "%OneDrive%"),
        ("OneDriveConsumer", "%OneDrive%"),
        ("OneDriveCommercial", "%OneDrive%"),
    ] {
        let Some(short) = std::env::var_os(key).and_then(|long| short_form(&long)) else { continue };
        redact(&short, with, false);
        if short.as_bytes().get(1) == Some(&b':') {
            redact(&short[2..], with, false);
        }
        for name in short.split(['\\', '/']).filter(|name| name.contains('~')) {
            redact(name, with, true);
        }
    }
    let formats = [
        (ComputerNameNetBIOS, "<computer>"),
        (ComputerNameDnsHostname, "<computer>"),
        (ComputerNameDnsFullyQualified, "<computer>"),
        (ComputerNamePhysicalNetBIOS, "<computer>"),
        (ComputerNamePhysicalDnsHostname, "<computer>"),
        (ComputerNamePhysicalDnsFullyQualified, "<computer>"),
        (ComputerNameDnsDomain, "<domain>"),
        (ComputerNamePhysicalDnsDomain, "<domain>"),
    ];
    for (format, with) in formats {
        let mut name = [0u16; 256];
        let mut n = name.len() as u32;
        if unsafe { GetComputerNameExW(format, name.as_mut_ptr(), &mut n) } != 0 && (n as usize) < name.len() {
            redact(&String::from_utf16_lossy(&name[..n as usize]), with, true);
        }
    }
}

fn short_form(long: &std::ffi::OsStr) -> Option<String> {
    use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
    let wide: Vec<u16> = long.encode_wide().chain([0]).collect();
    let mut short = [0u16; 1024];
    let n = unsafe { GetShortPathNameW(wide.as_ptr(), short.as_mut_ptr(), short.len() as u32) } as usize;
    let short = (n != 0 && n < short.len()).then(|| String::from_utf16_lossy(&short[..n]))?;
    (!short.eq_ignore_ascii_case(&long.to_string_lossy())).then_some(short)
}

fn exe() -> Option<&'static Exe> {
    if let Some(exe) = EXE.get() {
        return Some(exe);
    }
    let path = std::env::current_exe().ok()?;
    let dir = path.parent()?.to_owned();
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let pdb = [stem.clone(), stem.replace('-', "_")].iter().any(|s| dir.join(format!("{s}.pdb")).is_file());
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let exe = Exe {
        name: path.file_name()?.to_string_lossy().into_owned(),
        path: wide(&path),
        dir: wide(&dir),
        pdb,
    };
    Some(EXE.get_or_init(|| exe))
}

pub fn stop(cause: Cause, code: u32, summary: &str, detail: &str) -> ! {
    stop_with(cause, code, summary, detail, 0, false)
}

pub fn out_of_memory(bytes: u64) -> ! {
    stop_with(Cause::OutOfMemory, 0, "", "", bytes, commit_exhausted())
}

fn stop_with(cause: Cause, code: u32, summary: &str, detail: &str, bytes: u64, commit: bool) -> ! {
    let mut frames = [0u64; BACKTRACE];
    let mut raw = [null_mut::<c_void>(); BACKTRACE];
    let n = usize::from(unsafe { RtlCaptureStackBackTrace(1, BACKTRACE as u32, raw.as_mut_ptr(), null_mut()) });
    for (to, from) in frames.iter_mut().zip(&raw[..n]) {
        *to = *from as u64;
    }
    let mut context = crate::crash::AlignedContext(unsafe { std::mem::zeroed() });
    unsafe { RtlCaptureContext(&mut context.0) };
    let request = Request {
        cause,
        code,
        summary,
        detail,
        exception: null(),
        context: &context.0,
        thread: current_thread_id(),
        stack: stack_limits(),
        frames: &frames[..n],
        bytes,
        commit,
        keep: false,
        said: false,
    };
    post_request(&request);
    end_process_with(cause.exit_code())
}

/// # Safety
/// `info` is the exception being dispatched.
pub(crate) unsafe fn unhandled(info: *const EXCEPTION_POINTERS) {
    let (record, context) = unsafe { (&*(*info).ExceptionRecord, &*(*info).ContextRecord) };
    let me = current_thread_id();
    let said = record.ExceptionCode == EXCEPTION_ACCESS_VIOLATION
        && WILD_AT.load(Ordering::Acquire) == record.ExceptionAddress as usize
        && WILD_THREAD.compare_exchange(me, 0, Ordering::AcqRel, Ordering::Acquire).is_ok();
    let request = Request {
        cause: infer_cause(record, context),
        code: record.ExceptionCode as u32,
        summary: "",
        detail: "",
        exception: info,
        context: null(),
        thread: me,
        stack: stack_limits(),
        frames: &[],
        bytes: 0,
        commit: false,
        keep: true,
        said,
    };
    if !post_request(&request) {
        end_process_with(STOP_EXIT_CODE.load(Ordering::Acquire));
    }
}

/// # Safety
/// `info` is the exception being dispatched.
pub(crate) unsafe fn wild_jump(info: *const EXCEPTION_POINTERS) {
    if WILD_SAID.swap(true, Ordering::AcqRel) {
        return;
    }
    let (record, context) = unsafe { (&*(*info).ExceptionRecord, &*(*info).ContextRecord) };
    let me = current_thread_id();
    WILD_AT.store(record.ExceptionAddress as usize, Ordering::Release);
    WILD_THREAD.store(me, Ordering::Release);
    let request = Request {
        cause: infer_cause(record, context),
        code: record.ExceptionCode as u32,
        summary: "",
        detail: "Written as the fault happened: a jump to where no code is, which Windows may end without a report.",
        exception: info,
        context: null(),
        thread: me,
        stack: stack_limits(),
        frames: &[],
        bytes: 0,
        commit: false,
        keep: true,
        said: false,
    };
    if !post_request(&request) {
        end_process_with(STOP_EXIT_CODE.load(Ordering::Acquire));
    }
    resumed();
}

pub fn end() -> ! {
    if let Some(last) = AT_CRASH.get() {
        let _ = std::panic::catch_unwind(last);
    }
    end_process_with(stopping().unwrap_or(Cause::Crash.exit_code()))
}

static AT_CRASH: std::sync::OnceLock<fn()> = std::sync::OnceLock::new();

pub fn at_crash(last: fn()) {
    let _ = AT_CRASH.set(last);
}

/// # Safety
/// `info` is the exception being dispatched.
pub unsafe fn title_filter_may_run(info: *const EXCEPTION_POINTERS) -> bool {
    let record = unsafe { &*(*info).ExceptionRecord };
    record.ExceptionCode != EXCEPTION_STACK_OVERFLOW
        && format_module_offset(record.ExceptionAddress as usize).is_some_and(|m| m.starts_with("kelvaroq-image-"))
}

pub fn title_filter_starts() {
    tell_watcher(STOP_EXIT_CODE.load(Ordering::Acquire), TITLE_FILTER_WATCH_MS);
}

#[used]
#[unsafe(link_section = ".CRT$XLY")]
static ON_PROCESS_END: unsafe extern "system" fn(*mut c_void, u32, *mut c_void) = on_process_end;

unsafe extern "system" fn on_process_end(_: *mut c_void, reason: u32, _: *mut c_void) {
    const DLL_PROCESS_DETACH: u32 = 0;
    if reason == DLL_PROCESS_DETACH && OWNER.load(Ordering::Acquire) != 0 {
        end_process_with(STOP_EXIT_CODE.load(Ordering::Acquire));
    }
}

fn start_watcher() -> std::io::Result<()> {
    let program = std::env::current_exe()?;
    let watcher = program.with_file_name(WATCHER_EXE);
    if !watcher.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("{WATCHER_EXE} is not beside the program")));
    }
    let dir = program.parent().unwrap_or(Path::new("."));
    let wide = |s: &std::ffi::OsStr| s.encode_wide().collect::<Vec<u16>>();
    let application: Vec<u16> = wide(watcher.as_os_str()).into_iter().chain([0]).collect();
    let folder: Vec<u16> = wide(dir.as_os_str()).into_iter().chain([0]).collect();
    let pid = unsafe { GetCurrentProcessId() };
    let logs: Vec<u16> = kelvaroq_core::logging::log_dir()
        .map(|dir| [u16::from(b' '), u16::from(b'"')].into_iter().chain(wide(dir.as_os_str())).chain([u16::from(b'"')]).collect())
        .unwrap_or_default();
    let mut line: Vec<u16> = [u16::from(b'"')]
        .into_iter()
        .chain(wide(watcher.as_os_str()))
        .chain(format!("\" {pid} {:#x}", (&raw const STOP_WORD) as usize).encode_utf16())
        .chain(format!(" state={:#x}", kelvaroq_core::last_state::address()).encode_utf16())
        .chain(logs)
        .chain([0])
        .collect();
    let mut startup: STARTUPINFOW = unsafe { std::mem::zeroed() };
    startup.cb = size_of::<STARTUPINFOW>() as u32;
    startup.dwFlags = STARTF_FORCEOFFFEEDBACK;
    let mut started: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        CreateProcessW(
            application.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            CREATE_NO_WINDOW,
            null(),
            folder.as_ptr(),
            &startup,
            &mut started,
        )
    } != 0;
    if !ok {
        return Err(std::io::Error::last_os_error());
    }
    unsafe {
        CloseHandle(started.hThread);
        CloseHandle(started.hProcess);
    }
    Ok(())
}

fn tell_watcher(code: u32, ms: u32) {
    let word = if ms == 0 {
        0
    } else {
        let now = unsafe { GetTickCount64() };
        (u64::from(code & 0xff) << 56) | ((now + u64::from(ms)) & ((1 << 56) - 1))
    };
    STOP_WORD.store(word, Ordering::Release);
}

pub fn resumed() {
    arm_parachute();
    tell_watcher(0, 0);
    REQUEST.store(null_mut(), Ordering::Release);
    unsafe { ResetEvent(REPORT_WRITTEN.load(Ordering::Acquire) as HANDLE) };
    STOP_EXIT_CODE.store(0, Ordering::Release);
    OWNER.store(0, Ordering::Release);
    kelvaroq_core::logging::go_on();
    unsafe { SetEvent(RESUME.load(Ordering::Acquire) as HANDLE) };
}

fn post_request(request: &Request) -> bool {
    let me = current_thread_id();
    release_parachute();
    claim_stop(me, request.cause.exit_code());
    kelvaroq_core::logging::hold_back();
    if !REPORT_THREAD_STARTED.load(Ordering::Acquire) || me == REPORT_THREAD.load(Ordering::Acquire) {
        write(request, &mut Buffers::new());
        return true;
    }
    REQUEST.store(std::ptr::from_ref(request).cast_mut().cast(), Ordering::Release);
    unsafe {
        SetEvent(REQUEST_POSTED.load(Ordering::Acquire) as HANDLE);
        WaitForSingleObject(REPORT_WRITTEN.load(Ordering::Acquire) as HANDLE, DEADLINE_MS) == WAIT_OBJECT_0
    }
}

fn claim_stop(me: u32, exit: u32) {
    loop {
        match OWNER.compare_exchange(0, me, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => {
                STOP_EXIT_CODE.store(exit, Ordering::Release);
                tell_watcher(exit, STOP_WATCH_MS);
                return;
            }
            Err(owner) if owner == me || me == REPORT_THREAD.load(Ordering::Acquire) => {
                end_process_with(STOP_EXIT_CODE.load(Ordering::Acquire))
            }
            Err(_) => unsafe { Sleep(50) },
        }
    }
}

fn end_process_with(code: u32) -> ! {
    unsafe { TerminateProcess(GetCurrentProcess(), code) };
    loop {
        unsafe { Sleep(INFINITE) };
    }
}

fn current_thread_id() -> u32 {
    unsafe { GetCurrentThreadId() }
}

fn stack_limits() -> (usize, usize) {
    let (mut low, mut high) = (0, 0);
    unsafe { GetCurrentThreadStackLimits(&mut low, &mut high) };
    (low, high)
}

fn run_report_thread() {
    REPORT_THREAD.store(current_thread_id(), Ordering::Release);
    let mut buffers = Buffers::new();
    loop {
        unsafe { WaitForSingleObject(REQUEST_POSTED.load(Ordering::Acquire) as HANDLE, INFINITE) };
        let at = REQUEST.swap(null_mut(), Ordering::AcqRel);
        if at.is_null() {
            continue;
        }
        let request = unsafe { &*at.cast::<Request>() };
        let (keep, exit) = (request.keep, STOP_EXIT_CODE.load(Ordering::Acquire));
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| write(request, &mut buffers)));
        unsafe { SetEvent(REPORT_WRITTEN.load(Ordering::Acquire) as HANDLE) };
        if !keep || unsafe { WaitForSingleObject(RESUME.load(Ordering::Acquire) as HANDLE, TITLE_FILTER_MS) } != WAIT_OBJECT_0 {
            end_process_with(exit);
        }
    }
}

struct Buffers {
    text: String,
    clean: String,
    wide: Vec<u16>,
    line: String,
    stem: String,
    frames: Vec<u64>,
    around: Vec<(usize, usize)>,
    handles: Vec<HMODULE>,
    foreign: Vec<(String, Foreign)>,
    mods: Vec<String>,
}

impl Buffers {
    fn new() -> Self {
        Buffers {
            text: String::with_capacity(256 << 10),
            clean: String::with_capacity(256 << 10),
            wide: Vec::with_capacity(1024),
            line: String::with_capacity(1024),
            stem: String::with_capacity(64),
            frames: Vec::with_capacity(crate::crash::MAX_FRAMES),
            around: Vec::with_capacity(AROUND_RANGES),
            handles: vec![null_mut(); MODULES_MOST],
            foreign: Vec::with_capacity(FOREIGN_MOST),
            mods: Vec::with_capacity(MODS_MOST),
        }
    }
}

fn write(request: &Request, b: &mut Buffers) {
    if request.said {
        return;
    }
    let Some(dir) = kelvaroq_core::logging::log_dir() else { return };
    let _ = std::fs::create_dir_all(dir);
    let now = Utc::now();
    let Some(mut file) = create_report(dir, &now, b) else { return };
    let exit = request.cause.exit_code();
    third_party(&mut b.handles, &mut b.foreign);
    game_mods(&mut b.mods);
    b.text.clear();
    write_header(request, &now, &b.foreign, &b.mods, &mut b.text);
    flush(&mut file, b);
    b.line.clear();
    let _ = writeln!(b.line, "crash report: {}\\{}.txt", dir.display(), b.stem);
    print_out(b.line.as_bytes());
    b.line.clear();
    let _ = write!(b.line, "crash report: {}.txt written (cause {}, exit code {exit})", b.stem, request.cause.name());
    kelvaroq_core::logging::append(&b.line);
    detail(request, b, &mut file);
    b.text.push_str("\nlast log lines (at most 200, oldest first):\n");
    let text = &mut b.text;
    let got = kelvaroq_core::logging::recent_lines(&mut |line| {
        text.push_str("  ");
        text.push_str(line);
        text.push('\n');
    });
    if !got {
        b.text.push_str("  (none: the log was being written when the run stopped)\n");
    }
    flush(&mut file, b);
    if !matches!(request.cause, Cause::OutOfMemory | Cause::StartUp | Cause::Unsupported) {
        dump(dir, request, b);
        flush(&mut file, b);
    }
}

fn create_report(dir: &Path, now: &Utc, b: &mut Buffers) -> Option<File> {
    for n in 1..10 {
        b.stem.clear();
        let _ = write!(b.stem, "crash-{:04}{:02}{:02}-{:02}{:02}{:02}", now.year, now.month, now.day, now.hour, now.minute, now.second);
        if n > 1 {
            let _ = write!(b.stem, "-{n}");
        }
        if let Some(file) = create(dir, &b.stem, "txt", &mut b.wide) {
            return Some(file);
        }
    }
    None
}

fn create(dir: &Path, stem: &str, ext: &str, wide: &mut Vec<u16>) -> Option<File> {
    wide.clear();
    wide.extend(dir.as_os_str().encode_wide());
    wide.push(u16::from(b'\\'));
    wide.extend(stem.encode_utf16());
    wide.push(u16::from(b'.'));
    wide.extend(ext.encode_utf16());
    wide.push(0);
    let handle = unsafe {
        CreateFileW(wide.as_ptr(), GENERIC_READ | GENERIC_WRITE, FILE_SHARE_READ, null(), CREATE_NEW, FILE_ATTRIBUTE_NORMAL, null_mut())
    };
    (handle != INVALID_HANDLE_VALUE && !handle.is_null()).then(|| unsafe { File::from_raw_handle(handle) })
}

fn flush(file: &mut File, b: &mut Buffers) {
    kelvaroq_core::privacy::scrub_into(&b.text, &mut b.clean);
    let _ = file.write_all(b.clean.as_bytes());
    b.text.clear();
}

fn print_out(bytes: &[u8]) {
    let handle = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return;
    }
    let mut out = ManuallyDrop::new(unsafe { File::from_raw_handle(handle) });
    let _ = out.write_all(bytes);
}

fn write_header(request: &Request, now: &Utc, foreign: &[(String, Foreign)], mods: &[String], out: &mut String) {
    let engine = ENGINE.get().map_or("kelvaroq unknown unknown", String::as_str);
    let console = if SERIES_S.load(Ordering::Relaxed) { "series-s" } else { "series-x" };
    let _ = writeln!(out, "cause: {}", request.cause.name());
    let _ = writeln!(out, "code: 0x{:08X}", request.code);
    let _ = writeln!(out, "engine: {engine}");
    let _ = writeln!(out, "console: {console}");
    let _ = writeln!(
        out,
        "time: {:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        now.year, now.month, now.day, now.hour, now.minute, now.second
    );
    out.push_str("summary: ");
    let from = out.len();
    if !request.summary.is_empty() {
        out.push_str(&one_line(request.summary, 300));
    } else if !request.exception.is_null() {
        exception_summary(request.cause, unsafe { &*(*request.exception).ExceptionRecord }, out);
    } else if request.cause == Cause::OutOfMemory && request.bytes != 0 {
        let _ = write!(
            out,
            "The game ran out of memory: a request for {:.1} MB could not be met.",
            request.bytes as f64 / (1 << 20) as f64
        );
    } else {
        out.push_str(match request.cause {
            Cause::Crash => "The game crashed.",
            Cause::DeviceRemoved => "The graphics card stopped working and the device was removed.",
            Cause::Hang => "The game stopped responding.",
            Cause::OutOfMemory => "The game ran out of memory.",
            Cause::Other => "The engine could not go on.",
            Cause::StartUp => "The engine could not start.",
            Cause::Unsupported => "This PC cannot run the engine.",
        });
    }
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    zero_read_sentence(request.cause, ZERO_READS.load(Ordering::Relaxed), from, out);
    mod_sentence(mods, from, out);
    foreign_sentence(foreign, from, out);
    let hints = HINTS.load(Ordering::Relaxed);
    hint_line(request.cause, foreign, hints, HINT_RULES, out);
    let from_exception = !request.exception.is_null();
    let word = commit_limited(request.cause, request.code, from_exception, request.commit);
    pagefile_hint_line(word, hints && PAGEFILE.load(Ordering::Relaxed), out);
    out.push_str("\n\n");
}

type HintRule = (&'static str, fn(Cause, &[(String, Foreign)]) -> bool);

const HINT_RULES: &[HintRule] = &[];

fn hint_line(cause: Cause, foreign: &[(String, Foreign)], hints: bool, rules: &[HintRule], out: &mut String) {
    for (word, applies) in rules {
        if hints && applies(cause, foreign) {
            out.push_str("\nhint: ");
            out.push_str(word);
        }
    }
}

fn commit_limited(cause: Cause, code: u32, from_exception: bool, flagged: bool) -> bool {
    cause == Cause::OutOfMemory && (flagged || (from_exception && matches!(code, 0xC000_012D | 0xC000_0005)))
}

fn pagefile_hint_line(commit: bool, say: bool, out: &mut String) {
    if commit && say {
        out.push_str("
hint: pagefile");
    }
}

fn one_line(text: &str, most: usize) -> String {
    let mut line: String = text.trim().chars().map(|c| if c.is_control() { ' ' } else { c }).take(most).collect();
    if text.trim().chars().count() > most {
        line.push_str("...");
    }
    line
}

fn exception_summary(cause: Cause, record: &EXCEPTION_RECORD, out: &mut String) {
    let code = record.ExceptionCode as u32;
    let at = record.ExceptionAddress as usize;
    if cause == Cause::Hang {
        out.push_str("The game stopped responding and its own watchdog ended it after 30 seconds without progress.");
        return;
    }
    if cause == Cause::Crash
        && let Some(check) = assertions::at(code, at)
    {
        out.push_str(check.summary());
        return;
    }
    let what = exception_name(code);
    let place = match format_module_offset(at).as_deref().and_then(|m| m.split('+').next()) {
        Some(m) if m.starts_with("kelvaroq-image-") => "in the game's code".to_owned(),
        Some(m) if exe().is_some_and(|e| e.name.eq_ignore_ascii_case(m)) => "in the engine".to_owned(),
        Some(m) => format!("in {m}"),
        None => "outside any module".to_owned(),
    };
    if cause == Cause::OutOfMemory {
        let _ = write!(out, "The game ran out of memory ({what} {place}).");
    } else {
        let _ = write!(out, "The game crashed: {what} {place}.");
    }
}

fn exception_name(code: u32) -> &'static str {
    match code {
        0xC000_0005 => "an access violation",
        0xC000_0006 => "an in-page error (a read from a file or the page file failed)",
        0xC000_0008 => "an invalid handle",
        0xC000_0017 => "a failed memory allocation",
        0xC000_001D => "an illegal instruction",
        0xC000_008C..=0xC000_0093 => "a floating-point exception",
        0xC000_0094 => "an integer division by zero",
        0xC000_0095 => "an integer overflow",
        0xC000_0096 => "a privileged instruction",
        0xC000_00FD => "a stack overflow",
        0xC000_012D => "the system's commit limit reached",
        0xC000_0374 => "a heap corruption",
        0xC000_0409 => "a stack buffer overrun",
        0x8000_0003 => "a breakpoint (a failed assertion)",
        0xE06D_7363 => "an uncaught C++ exception",
        _ => "an unhandled exception",
    }
}

fn infer_cause(record: &EXCEPTION_RECORD, context: &CONTEXT) -> Cause {
    let code = record.ExceptionCode as u32;
    let p = record.ExceptionInformation;
    if matches!(code, 0xC000_0017 | 0xC000_012D) {
        return Cause::OutOfMemory;
    }
    if code == MSVC_THROW_CODE as u32 && record.NumberParameters >= 4 && p[0] == MSVC_THROW_MAGIC {
        let what = unsafe { describe_throw(&p) };
        if what.contains("bad_alloc@std") || what.contains("bad_array_new_length@std") {
            return Cause::OutOfMemory;
        }
    }
    if record.ExceptionCode == EXCEPTION_ACCESS_VIOLATION {
        if watchdog_kill(record, context) {
            return Cause::Hang;
        }
        if commit_exhausted() {
            return Cause::OutOfMemory;
        }
    }
    Cause::Crash
}

fn watchdog_kill(record: &EXCEPTION_RECORD, context: &CONTEXT) -> bool {
    const KILL_MARK: u32 = 0x4d8b_d421;
    let p = record.ExceptionInformation;
    if record.NumberParameters < 2 || p[0] != 1 || p[1] != 0 {
        return false;
    }
    let c = context;
    let registers = [c.Rax, c.Rbx, c.Rcx, c.Rdx, c.Rsi, c.Rdi, c.R8, c.R9, c.R10, c.R11, c.R12, c.R13, c.R14, c.R15];
    if registers.iter().any(|&r| r as u32 == KILL_MARK) {
        return true;
    }
    let at = c.Rip as usize;
    let n = (0x1000 - (at & 0xfff)).min(15);
    let bytes = unsafe { std::slice::from_raw_parts(at as *const u8, n) };
    bytes.windows(4).any(|w| w == KILL_MARK.to_le_bytes()) || crate::hooks::watchdog_kill_at(at, bytes)
}

fn commit_exhausted() -> bool {
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    let known = unsafe { GlobalMemoryStatusEx(&mut m) } != 0;
    known && m.ullAvailPageFile < (64u64 << 20).max(m.ullTotalPageFile / 100)
}

fn detail(request: &Request, b: &mut Buffers, file: &mut File) {
    let mut sections: Vec<(&'static str, fn() -> String)> = match SECTIONS.try_lock() {
        Ok(s) => s.clone(),
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner().clone(),
        Err(std::sync::TryLockError::WouldBlock) => Vec::new(),
    };
    if let Some(i) = sections.iter().position(|(title, _)| *title == "graphics card") {
        let (title, text) = sections.remove(i);
        let _ = writeln!(b.text, "{title}: {}", text());
    }
    let _ = writeln!(b.text, "thread: {} \"{}\"", request.thread, lookup_thread_name(request.thread));
    foreign_line(&b.foreign, &mut b.text);
    mods_line(&b.mods, &mut b.text);
    exec_line(regions(), EXEC_BLOCK_MOST, &mut b.text);
    flush(file, b);
    b.frames.clear();
    let mut first_is_return = true;
    if !request.exception.is_null() {
        let (record, context) = unsafe { (&*(*request.exception).ExceptionRecord, &*(*request.exception).ContextRecord) };
        exception_detail(record, context, &mut b.text);
        flush(file, b);
        walk_stack_into(*context, request.stack.0, request.stack.1, &mut b.frames);
        first_is_return = false;
    } else {
        b.frames.extend_from_slice(request.frames);
    }
    if request.cause != Cause::Unsupported {
        backtrace(&b.frames, first_is_return, request.cause != Cause::OutOfMemory, &mut b.text);
        flush(file, b);
    }
    if !request.detail.is_empty() {
        b.text.push('\n');
        b.text.push_str(request.detail.trim_end());
        b.text.push('\n');
        flush(file, b);
    }
    for (title, text) in sections {
        let _ = writeln!(b.text, "\n{title}: {}", text());
        flush(file, b);
    }
    if request.cause == Cause::Hang {
        b.text.push_str("\nevery thread's stack:\n");
        crate::stacks::stacks_text(&mut b.text, THREAD_FRAMES);
        flush(file, b);
    }
}

const MODULES_MOST: usize = 2048;
const FOREIGN_MOST: usize = 64;
const FOREIGN_NAME_MOST: usize = 64;
const FOREIGN_NAMED: usize = 5;
const SUMMARY_MOST: usize = 300;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Foreign {
    Overlay,
    Other,
    TitleDll,
}

fn foreign_kind(path: &str, windows: &str, engine: &str, program: &str) -> Option<Foreign> {
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    if kelvaroq_core::overlays::overlay(name).is_some() {
        return Some(Foreign::Overlay);
    }
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let below = |folder: &str| {
        let folder = folder.trim_end_matches(['\\', '/']);
        let at = folder.len();
        let there = !folder.is_empty()
            && path.len() > at + 1
            && path.as_bytes()[..at].eq_ignore_ascii_case(folder.as_bytes())
            && matches!(path.as_bytes()[at], b'\\' | b'/');
        if there { path.get(at + 1..) } else { None }
    };
    if below(windows).is_some() {
        return None;
    }
    if let Some(rest) = below(engine) {
        return (!ours(rest, program)).then_some(Foreign::Other);
    }
    let lower = path.to_ascii_lowercase();
    let known = ["\\program files\\", "\\program files (x86)\\"].iter().any(|p| {
        lower.find(p).is_some_and(|at| {
            let rest = &lower[at + p.len()..];
            KNOWN_MAKERS.iter().any(|m| rest.starts_with(m) && rest[m.len()..].starts_with(['\\', ' ']))
        })
    });
    let models = lower.contains(r"\nvidia\ngx\");
    (!known && !models).then_some(Foreign::Other)
}

const OWN_FILES: [&str; 2] = [WATCHER_EXE, "SDL3.dll"];
const OWN_FOLDERS: [&str; 5] = ["D3D12", "streamline", "fsr", "mfg-unlocker", "xess"];

fn ours(rest: &str, program: &str) -> bool {
    let mut parts = rest.split(['\\', '/']);
    match (parts.next(), parts.next(), parts.next()) {
        (Some(file), None, None) => {
            !file.is_empty() && (file.eq_ignore_ascii_case(program) || OWN_FILES.iter().any(|f| file.eq_ignore_ascii_case(f)))
        }
        (Some(folder), Some(file), None) => {
            OWN_FOLDERS.iter().any(|f| folder.eq_ignore_ascii_case(f))
                && Path::new(file).extension().is_some_and(|e| e.eq_ignore_ascii_case("dll"))
        }
        _ => false,
    }
}

const GAME_PACKAGES: [(&str, &[&str]); 1] = [(
    "b99f876b74d4a77f",
    &[
        "2d3fbea0ca5034e7",
        "45d7eba75627fecc",
        "cb71456919aada87",
        "f2a1938cf34f2ba6",
        "f44b2f3a6ef11c20",
        "345f8fae916c114a",
        "95bce527c07445b8",
        "f452bc2ac7e14232",
        "d95512cd543ff1d0",
        "e22a29b5b8c13d8e",
        "94c14778034a2d97",
        "91da5bacf0e48db9",
        "e3127aea4d9f259d",
        "c9318672cf88e2e2",
        "e8388c1df34bdb18",
        "b3f52a5f64056847",
    ],
)];

fn image_fingerprint(path: &str) -> Option<&str> {
    const PREFIX: &str = "kelvaroq-image-";
    let name = path.rsplit(['\\', '/']).next()?;
    let rest = name.get(PREFIX.len()..)?;
    let hex = rest.get(..16)?;
    let named = name[..PREFIX.len()].eq_ignore_ascii_case(PREFIX) && rest[16..].eq_ignore_ascii_case(".dll");
    (named && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(hex)
}

fn title_dll_foreign(build: &str, image: &str, packages: &[(&str, &[&str])]) -> bool {
    packages.iter().find(|(program, _)| program.eq_ignore_ascii_case(build)).is_some_and(|(_, dlls)| {
        !image.eq_ignore_ascii_case(build) && !dlls.iter().any(|d| d.eq_ignore_ascii_case(image))
    })
}

fn bytes_at<const N: usize>(at: usize) -> Option<[u8; N]> {
    let (_, end) = readable(at)?;
    (at.checked_add(N)? <= end).then(|| unsafe { (at as *const [u8; N]).read_unaligned() })
}

fn pe_headers(base: usize) -> Option<(usize, usize)> {
    let pe = base.checked_add(u32::from_le_bytes(bytes_at(base.checked_add(0x3C)?)?) as usize)?;
    let signature = bytes_at::<4>(pe)? == *b"PE\0\0";
    let magic = u16::from_le_bytes(bytes_at(pe.checked_add(0x18)?)?) == 0x20B;
    let size = u32::from_le_bytes(bytes_at(pe.checked_add(0x18 + 0x38)?)?) as usize;
    (signature && magic).then_some((pe, size))
}

fn image_is_dll(base: usize) -> Option<bool> {
    let (pe, _) = pe_headers(base)?;
    Some(u16::from_le_bytes(bytes_at(pe.checked_add(0x16)?)?) & 0x2000 != 0)
}

fn export_name(base: usize) -> Option<String> {
    let (pe, size) = pe_headers(base)?;
    let exports = u32::from_le_bytes(bytes_at(pe.checked_add(0x18 + 0x70)?)?) as usize;
    if exports == 0 || exports.checked_add(0x28)? > size {
        return None;
    }
    let name = u32::from_le_bytes(bytes_at(base.checked_add(exports + 0x0C)?)?) as usize;
    if name == 0 || name >= size {
        return None;
    }
    let mut out = String::new();
    for i in 0..=FOREIGN_NAME_MOST {
        match bytes_at::<1>(base.checked_add(name + i)?)?[0] {
            0 => return (!out.is_empty()).then_some(out),
            b @ 0x21..=0x7E if i < FOREIGN_NAME_MOST => out.push(char::from(b)),
            _ => return None,
        }
    }
    None
}

const KNOWN_MAKERS: [&str; 9] = [
    "microsoft",
    "windows",
    "windowsapps",
    "common files\\microsoft",
    "nvidia corporation",
    "amd",
    "ati technologies",
    "intel",
    "bonjour",
];

fn third_party(handles: &mut [HMODULE], foreign: &mut Vec<(String, Foreign)>) {
    foreign.clear();
    let mut windows = [0u16; 260];
    let n = unsafe { GetSystemWindowsDirectoryW(windows.as_mut_ptr(), windows.len() as u32) } as usize;
    let windows = String::from_utf16_lossy(&windows[..n.min(windows.len())]);
    let engine = exe().map_or(String::new(), |e| String::from_utf16_lossy(e.dir.strip_suffix(&[0]).unwrap_or(&e.dir)));
    let program = exe().map_or("", |e| e.name.as_str());
    let process = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, GetCurrentProcessId()) };
    if process.is_null() {
        return;
    }
    let mut needed = 0u32;
    let listed = unsafe {
        K32EnumProcessModulesEx(process, handles.as_mut_ptr(), size_of_val(handles) as u32, &mut needed, LIST_MODULES_ALL)
    } != 0;
    let count = if listed { (needed as usize / size_of::<HMODULE>()).min(handles.len()) } else { 0 };
    let mut path = [0u16; 1024];
    let mut file = |module: HMODULE| {
        let n = unsafe { K32GetModuleFileNameExW(process, module, path.as_mut_ptr(), path.len() as u32) } as usize;
        (n != 0).then(|| String::from_utf16_lossy(&path[..n.min(path.len())]))
    };
    let build = handles[..count]
        .iter()
        .filter(|&&module| in_title(module as usize) && image_is_dll(module as usize) == Some(false))
        .find_map(|&module| file(module).and_then(|p| image_fingerprint(&p).map(str::to_owned)));
    for &module in &handles[..count] {
        if foreign.len() == foreign.capacity() {
            continue;
        }
        let Some(path) = file(module) else { continue };
        if in_title(module as usize) || image_fingerprint(&path).is_some() {
            if let (Some(build), Some(image)) = (build.as_deref(), image_fingerprint(&path))
                && title_dll_foreign(build, image, &GAME_PACKAGES)
            {
                let name = export_name(module as usize).unwrap_or_else(|| path.rsplit(['\\', '/']).next().unwrap_or(&path).to_owned());
                foreign.push((name.chars().filter(|c| !c.is_control()).take(FOREIGN_NAME_MOST).collect(), Foreign::TitleDll));
            }
            continue;
        }
        if let Some(kind) = foreign_kind(&path, &windows, &engine, program) {
            let name = path.rsplit(['\\', '/']).next().unwrap_or(&path);
            foreign.push((name.chars().filter(|c| !c.is_control()).take(FOREIGN_NAME_MOST).collect(), kind));
        }
    }
    unsafe { CloseHandle(process) };
    foreign.sort_by_key(|&(_, kind)| kind == Foreign::Overlay);
}

fn foreign_sentence(foreign: &[(String, Foreign)], from: usize, out: &mut String) {
    if foreign.is_empty() {
        return;
    }
    let room = SUMMARY_MOST.saturating_sub(out[from..].chars().count());
    for named in (0..=foreign.len().min(FOREIGN_NAMED)).rev() {
        let mut sentence = String::from(" Third-party modules in the game: ");
        if named == 0 {
            let _ = write!(sentence, "{}.", foreign.len());
        } else {
            for (i, (name, _)) in foreign[..named].iter().enumerate() {
                if i > 0 {
                    sentence.push_str(if i + 1 == named && named == foreign.len() { " and " } else { ", " });
                }
                sentence.push_str(name);
            }
            if named < foreign.len() {
                let _ = write!(sentence, " and {} more", foreign.len() - named);
            }
            sentence.push('.');
        }
        if sentence.chars().count() <= room {
            out.push_str(&sentence);
            return;
        }
    }
}

fn foreign_line(foreign: &[(String, Foreign)], out: &mut String) {
    if foreign.is_empty() {
        out.push_str("third-party modules: none\n");
        return;
    }
    let _ = write!(out, "third-party modules ({}, a fault may be theirs):", foreign.len());
    for (i, (name, kind)) in foreign.iter().enumerate() {
        out.push_str(if i == 0 { " " } else { ", " });
        out.push_str(name);
        match kind {
            _ if kelvaroq_core::overlays::nvidia_capture(name) => {
                out.push_str(" (NVIDIA capture module, which the NVIDIA app loads with its overlay off too)")
            }
            Foreign::Overlay => out.push_str(" (overlay)"),
            Foreign::TitleDll => out.push_str(" (mapped as the title's, not in the game's package)"),
            Foreign::Other => {}
        }
    }
    out.push('\n');
}

const MODS_MOST: usize = 8;
const MOD_NAME_MOST: usize = 32;
const MODS_NAMED: usize = 3;

static GAME_MODS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn game_mod(text: &str) -> Option<&str> {
    let (tag, rest) = text.trim().split_once(": ")?;
    let word = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.');
    if tag.is_empty() || tag.len() > MOD_NAME_MOST || !tag.bytes().all(word) {
        return None;
    }
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let run_time = rest.strip_prefix('[').and_then(|r| r.split_once("] ")).is_some_and(|(time, _)| {
        time.trim_start().split_once('.').is_some_and(|(s, f)| digits(s) && digits(f))
    });
    let count = rest.match_indices("(mod ").any(|(at, _)| {
        rest[at + 5..].split_once(')').and_then(|(inside, _)| inside.split_once(" of ")).is_some_and(|(n, m)| digits(n) && digits(m))
    });
    (run_time || count).then_some(tag)
}

fn title_text(line: &str) -> Option<&str> {
    let (head, text) = line.split_once(" title: ")?;
    let level = head.trim_end().rsplit(' ').next()?;
    matches!(level, "TRACE" | "DEBUG" | "INFO" | "WARN" | "ERROR").then_some(text)
}

pub(crate) fn note_title_line(line: &str) {
    let Some(name) = game_mod(line) else { return };
    let mut mods = GAME_MODS.lock().unwrap_or_else(|e| e.into_inner());
    if mods.len() < MODS_MOST && !mods.iter().any(|m| m.eq_ignore_ascii_case(name)) {
        mods.push(name.to_owned());
    }
}

fn game_mods(mods: &mut Vec<String>) {
    mods.clear();
    let mut add = |name: &str| {
        if mods.len() < MODS_MOST && !mods.iter().any(|m| m.eq_ignore_ascii_case(name)) {
            mods.push(name.to_owned());
        }
    };
    match GAME_MODS.try_lock() {
        Ok(noted) => noted.iter().for_each(|m| add(m)),
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner().iter().for_each(|m| add(m)),
        Err(std::sync::TryLockError::WouldBlock) => {}
    }
    kelvaroq_core::logging::recent_lines(&mut |line| {
        if let Some(name) = title_text(line).and_then(game_mod) {
            add(name);
        }
    });
}

fn zero_read_sentence(cause: Cause, zero_reads: u64, from: usize, out: &mut String) {
    const SENTENCE: &str = " A game file gave only zeros where its data should be: the game's \
                            files on this PC look damaged or incomplete. Copy them again.";
    if cause == Cause::Crash
        && zero_reads != 0
        && out[from..].chars().count() + SENTENCE.chars().count() <= SUMMARY_MOST
    {
        out.push_str(SENTENCE);
    }
}

fn mod_sentence(mods: &[String], from: usize, out: &mut String) {
    if mods.is_empty() {
        return;
    }
    let room = SUMMARY_MOST.saturating_sub(out[from..].chars().count());
    for named in (0..=mods.len().min(MODS_NAMED)).rev() {
        let mut sentence = String::new();
        if named == 0 {
            if mods.len() == 1 {
                sentence.push_str(" A game mod was active.");
            } else {
                let _ = write!(sentence, " {} game mods were active.", mods.len());
            }
        } else {
            sentence.push_str(if mods.len() == 1 { " A game mod was active: " } else { " Game mods were active: " });
            for (i, name) in mods[..named].iter().enumerate() {
                if i > 0 {
                    sentence.push_str(if i + 1 == named && named == mods.len() { " and " } else { ", " });
                }
                sentence.push_str(name);
            }
            if named < mods.len() {
                let _ = write!(sentence, " and {} more", mods.len() - named);
            }
            sentence.push('.');
        }
        if sentence.chars().count() <= room {
            out.push_str(&sentence);
            return;
        }
    }
}

fn mods_line(mods: &[String], out: &mut String) {
    if mods.is_empty() {
        out.push_str("game mods in the title's output: none\n");
        return;
    }
    let _ = write!(out, "game mods in the title's output ({}, a fault may be theirs): {}", mods.len(), mods.join(", "));
    out.push('\n');
}

const EXEC_BLOCK_MOST: usize = 64 << 10;
const EXEC_PAST_NAMED: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ExecBlock {
    base: usize,
    bytes: usize,
    writable: bool,
}

fn exec_blocks(regions: impl Iterator<Item = (usize, usize, u32, u32, u32)>, each: &mut dyn FnMut(ExecBlock)) {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_IMAGE};
    let mut block: Option<ExecBlock> = None;
    for (allocation, size, protect, state, kind) in regions {
        let access = protect & 0xFF;
        if state != MEM_COMMIT || kind == MEM_IMAGE || !matches!(access, 0x10 | 0x20 | 0x40 | 0x80) {
            continue;
        }
        let writable = matches!(access, 0x40 | 0x80);
        match block.as_mut() {
            Some(b) if b.base == allocation => {
                b.bytes += size;
                b.writable |= writable;
            }
            _ => {
                if let Some(b) = block.replace(ExecBlock { base: allocation, bytes: size, writable }) {
                    each(b);
                }
            }
        }
    }
    if let Some(b) = block {
        each(b);
    }
}

fn regions() -> impl Iterator<Item = (usize, usize, u32, u32, u32)> {
    use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
    let mut at = 0usize;
    std::iter::from_fn(move || {
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { VirtualQuery(at as *const c_void, &mut info, size_of_val(&info)) } == 0 {
            return None;
        }
        let next = (info.BaseAddress as usize).checked_add(info.RegionSize).filter(|&n| n > at)?;
        at = next;
        Some((info.AllocationBase as usize, info.RegionSize, info.Protect, info.State, info.Type))
    })
}

fn exec_line(regions: impl Iterator<Item = (usize, usize, u32, u32, u32)>, most: usize, out: &mut String) {
    let (mut blocks, mut bytes, mut past, mut past_bytes) = (0usize, 0usize, 0usize, 0usize);
    let mut named = [ExecBlock::default(); EXEC_PAST_NAMED];
    exec_blocks(regions, &mut |b| {
        blocks += 1;
        bytes += b.bytes;
        if b.bytes > most {
            if past < EXEC_PAST_NAMED {
                named[past] = b;
            }
            past += 1;
            past_bytes += b.bytes;
        }
    });
    let mb = |n: usize| n as f64 / (1 << 20) as f64;
    let _ = write!(out, "private executable memory: {blocks} blocks, {:.2} MB", mb(bytes));
    if past == 0 {
        let _ = writeln!(out, ", none larger than the {} KB of the engine's, the drivers' and the overlays' own", most >> 10);
        return;
    }
    let _ = write!(
        out,
        "; {past} larger than the {} KB of the engine's, the drivers' and the overlays' own, {:.2} MB (a third party's code may be there):",
        most >> 10,
        mb(past_bytes)
    );
    for (i, b) in named[..past.min(EXEC_PAST_NAMED)].iter().enumerate() {
        let access = if b.writable { "read-write-execute" } else { "read-execute" };
        let _ = write!(out, "{} {:.2} MB {access} at {:#x}", if i == 0 { "" } else { "," }, mb(b.bytes), b.base);
    }
    if past > EXEC_PAST_NAMED {
        let _ = write!(out, " and {} more", past - EXEC_PAST_NAMED);
    }
    out.push('\n');
}

pub(crate) fn lookup_thread_name(id: u32) -> String {
    unsafe {
        let handle = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, id);
        if handle.is_null() {
            return String::new();
        }
        let name = crate::stacks::read_thread_name(handle);
        windows_sys::Win32::Foundation::CloseHandle(handle);
        name
    }
}

fn exception_detail(record: &EXCEPTION_RECORD, context: &CONTEXT, out: &mut String) {
    exception_detail_with_instructions(record, context, out, crate::crash::crash_instruction_on());
}

fn exception_detail_with_instructions(
    record: &EXCEPTION_RECORD,
    context: &CONTEXT,
    out: &mut String,
    crash_instruction: bool,
) {
    let code = record.ExceptionCode as u32;
    let at = record.ExceptionAddress as usize;
    let p = record.ExceptionInformation;
    let count = (record.NumberParameters as usize).min(p.len());
    let _ = writeln!(
        out,
        "exception: 0x{code:08X} ({}) at {}",
        exception_name(code),
        locate(at)
    );
    if let Some(check) = assertions::at(code, at) {
        check.detail(context, out);
    }
    if record.ExceptionCode == EXCEPTION_ACCESS_VIOLATION && count >= 2 {
        let kind = match p[0] {
            0 => "read",
            1 => "write",
            8 => "execute",
            _ => "access",
        };
        let _ = writeln!(out, "  {kind} at {:#x}: {}", p[1], describe_memory(p[1]));
    } else if code == MSVC_THROW_CODE as u32 && count >= 4 && p[0] == MSVC_THROW_MAGIC {
        let _ = writeln!(out, "  thrown: {}", unsafe { describe_throw(&p) });
    }
    let read_or_write_fault =
        record.ExceptionCode == EXCEPTION_ACCESS_VIOLATION && count >= 2 && p[0] != 8;
    if record.ExceptionCode == EXCEPTION_ILLEGAL_INSTRUCTION
        || record.ExceptionCode == EXCEPTION_PRIV_INSTRUCTION
        || (crash_instruction && read_or_write_fault)
    {
        let _ = writeln!(out, "  instruction: {}", unsafe {
            dump_instruction_bytes(at)
        });
    }
    if count > 0 {
        out.push_str("  parameters:");
        for v in &p[..count] {
            let _ = write!(out, " {v:#x}");
        }
        out.push('\n');
    }
    let c = context;
    let _ = writeln!(
        out,
        "registers:\n  rip {:#x} rsp {:#x} rbp {:#x} rax {:#x} rbx {:#x} rcx {:#x} rdx {:#x} rsi {:#x} rdi {:#x}",
        c.Rip, c.Rsp, c.Rbp, c.Rax, c.Rbx, c.Rcx, c.Rdx, c.Rsi, c.Rdi
    );
    let _ = writeln!(
        out,
        "  r8 {:#x} r9 {:#x} r10 {:#x} r11 {:#x} r12 {:#x} r13 {:#x} r14 {:#x} r15 {:#x} eflags {:#x}",
        c.R8, c.R9, c.R10, c.R11, c.R12, c.R13, c.R14, c.R15, c.EFlags
    );
}

fn backtrace(frames: &[u64], first_is_return: bool, named: bool, out: &mut String) {
    if frames.is_empty() {
        return;
    }
    let symbols = named.then(Symbols::open).flatten();
    let mut lines: Vec<(String, String)> = Vec::with_capacity(frames.len());
    for (i, &pc) in frames.iter().take(BACKTRACE).enumerate() {
        let at = if i > 0 || first_is_return { pc.saturating_sub(1) } else { pc };
        let name = symbols.as_ref().map(|s| s.name(at)).unwrap_or_default();
        lines.push((locate(pc as usize), name));
    }
    let machinery = |name: &str| {
        name.contains("panicking") || name.contains("rust_begin_unwind") || name.starts_with("kelvaroq_loader::report::")
    };
    let skip = lines.iter().take(24).rposition(|(_, name)| machinery(name)).map_or(0, |i| i + 1);
    out.push_str("backtrace:\n");
    for (i, (place, name)) in lines.iter().enumerate().skip(skip) {
        let _ = writeln!(out, "  #{:<2} {place}{}{name}", i - skip, if name.is_empty() { "" } else { "  " });
    }
}

struct Symbols {
    process: HANDLE,
}

impl Symbols {
    fn open() -> Option<Symbols> {
        let exe = exe()?;
        if !exe.pdb {
            return None;
        }
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, GetCurrentProcessId());
            if process.is_null() {
                return None;
            }
            SymSetOptions(SYMOPT_UNDNAME | SYMOPT_DEFERRED_LOADS | SYMOPT_LOAD_LINES | SYMOPT_FAIL_CRITICAL_ERRORS | SYMOPT_NO_PROMPTS);
            if SymInitializeW(process, exe.dir.as_ptr(), 0) == 0 {
                CloseHandle(process);
                return None;
            }
            let base = GetModuleHandleW(null()) as u64;
            if SymLoadModuleExW(process, null_mut(), exe.path.as_ptr(), null(), base, 0, null(), 0) == 0 {
                SymCleanup(process);
                CloseHandle(process);
                return None;
            }
            Some(Symbols { process })
        }
    }

    fn name(&self, at: u64) -> String {
        const NAME_CAP: usize = 512;
        #[repr(C)]
        struct SymbolRecord {
            info: SYMBOL_INFOW,
            room: [u16; NAME_CAP],
        }
        let mut named: SymbolRecord = unsafe { std::mem::zeroed() };
        named.info.SizeOfStruct = size_of::<SYMBOL_INFOW>() as u32;
        named.info.MaxNameLen = NAME_CAP as u32;
        let mut displacement = 0u64;
        if unsafe { SymFromAddrW(self.process, at, &mut displacement, &mut named.info) } == 0 {
            return String::new();
        }
        let len = (named.info.NameLen as usize).min(NAME_CAP);
        let name = unsafe {
            let start = (&raw const named).cast::<u8>().add(std::mem::offset_of!(SYMBOL_INFOW, Name)).cast::<u16>();
            String::from_utf16_lossy(std::slice::from_raw_parts(start, len))
        };
        let mut text = format!("{name}+{displacement:#x}");
        let mut line = IMAGEHLP_LINEW64 { SizeOfStruct: size_of::<IMAGEHLP_LINEW64>() as u32, ..Default::default() };
        let mut column = 0u32;
        unsafe {
            if SymGetLineFromAddrW64(self.process, at, &mut column, &mut line) != 0 && !line.FileName.is_null() {
                let len = (0..4096).take_while(|&i| *line.FileName.add(i) != 0).count();
                let file = String::from_utf16_lossy(std::slice::from_raw_parts(line.FileName, len));
                let _ = write!(text, " ({}:{})", short_path(&file), line.LineNumber);
            }
        }
        text
    }
}

impl Drop for Symbols {
    fn drop(&mut self) {
        unsafe {
            SymCleanup(self.process);
            CloseHandle(self.process);
        }
    }
}

fn short_path(path: &str) -> &str {
    for root in ["crates", "apps", "library"] {
        let found = [format!("\\{root}\\"), format!("/{root}/")].iter().filter_map(|r| path.rfind(r.as_str())).max();
        if let Some(at) = found {
            return &path[at + 1..];
        }
    }
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

static TITLE_IMAGES: [(AtomicUsize, AtomicUsize); 8] = [const { (AtomicUsize::new(0), AtomicUsize::new(0)) }; 8];

static TITLE_DATA: [(AtomicUsize, AtomicUsize); 32] = [const { (AtomicUsize::new(0), AtomicUsize::new(0)) }; 32];

const SCN_MEM_WRITE: u32 = 0x8000_0000;

pub(crate) fn title_image(base: usize) {
    let (pe, size) = unsafe {
        let pe = base + (base as *const u8).add(0x3C).cast::<u32>().read_unaligned() as usize;
        (pe, (pe as *const u8).add(0x18 + 0x38).cast::<u32>().read_unaligned() as usize)
    };
    for (b, e) in &TITLE_IMAGES {
        if b.load(Ordering::Acquire) == base || b.compare_exchange(0, base, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            e.store(base + size, Ordering::Release);
            break;
        }
    }
    let (count, table) = unsafe {
        let count = (pe as *const u8).add(6).cast::<u16>().read_unaligned() as usize;
        let optional = (pe as *const u8).add(20).cast::<u16>().read_unaligned() as usize;
        (count, pe + 24 + optional)
    };
    for i in 0..count {
        let section = (table + 40 * i) as *const u8;
        let (length, rva, flags) = unsafe {
            (
                section.add(8).cast::<u32>().read_unaligned() as usize,
                section.add(12).cast::<u32>().read_unaligned() as usize,
                section.add(36).cast::<u32>().read_unaligned(),
            )
        };
        if flags & SCN_MEM_WRITE != 0 && length != 0 && rva + length <= size {
            title_data(base + rva, base + rva + length);
        }
    }
}

fn title_data(start: usize, end: usize) {
    for (s, e) in &TITLE_DATA {
        if s.load(Ordering::Acquire) == start || s.compare_exchange(0, start, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            e.store(end, Ordering::Release);
            return;
        }
    }
}

fn in_title(at: usize) -> bool {
    TITLE_IMAGES.iter().any(|(b, e)| {
        let b = b.load(Ordering::Acquire);
        b != 0 && at >= b && at < e.load(Ordering::Acquire)
    })
}

fn in_title_data(at: usize) -> bool {
    TITLE_DATA.iter().any(|(s, e)| {
        let s = s.load(Ordering::Acquire);
        s != 0 && at >= s && at < e.load(Ordering::Acquire)
    })
}

struct Started {
    id: AtomicU32,
    teb: AtomicUsize,
    low: AtomicUsize,
    high: AtomicUsize,
}

static STARTED: [Started; 1024] = [const {
    Started { id: AtomicU32::new(0), teb: AtomicUsize::new(0), low: AtomicUsize::new(0), high: AtomicUsize::new(0) }
}; 1024];

fn current_teb() -> usize {
    let teb: usize;
    unsafe { std::arch::asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly, preserves_flags)) };
    teb
}

pub(crate) fn thread_started() {
    let (id, teb, (low, high)) = (current_thread_id(), current_teb(), stack_limits());
    for s in &STARTED {
        if s.id.load(Ordering::Acquire) == id || s.id.compare_exchange(0, id, Ordering::AcqRel, Ordering::Acquire).is_ok() {
            s.teb.store(teb, Ordering::Release);
            s.low.store(low, Ordering::Release);
            s.high.store(high, Ordering::Release);
            return;
        }
    }
}

pub(crate) fn thread_ended() {
    let id = current_thread_id();
    if let Some(s) = STARTED.iter().find(|s| s.id.load(Ordering::Acquire) == id) {
        s.high.store(0, Ordering::Release);
        s.id.store(0, Ordering::Release);
    }
}

fn started(id: u32) -> Option<(usize, usize, usize)> {
    let s = STARTED.iter().find(|s| id != 0 && s.id.load(Ordering::Acquire) == id)?;
    let high = s.high.load(Ordering::Acquire);
    (high != 0).then(|| (s.teb.load(Ordering::Acquire), s.low.load(Ordering::Acquire), high))
}

const DUMP_MOST: u64 = 24 << 20;
const AROUND: usize = 128 << 10;
const AROUND_MOST: usize = 12 << 20;
const AROUND_RANGES: usize = 4096;
const STACK_MOST: usize = 512 << 10;
const STACKS_MOST: usize = 4 << 20;
const TLS_BLOCK_MOST: usize = 64 << 10;
const TLS_MOST: usize = 1 << 20;
const DATA_AROUND: usize = 2 << 10;
const DATA_MOST: usize = 3 << 20;
const SCAN_MOST: usize = 1 << 20;
const FAULT_AROUND: usize = 4 << 10;
const FAULT_LINKS: usize = 16;
const FAULT_MOST: usize = 256 << 10;

const DUMP_LEVELS: [(MINIDUMP_TYPE, bool, bool, &str); 4] = [
    (
        MiniDumpWithHandleData | MiniDumpWithIndirectlyReferencedMemory | MiniDumpWithFullMemoryInfo,
        true,
        true,
        "handles, memory the stacks point to, the address space's map",
    ),
    (MiniDumpWithHandleData | MiniDumpWithIndirectlyReferencedMemory, true, true, "handles, memory the stacks point to"),
    (
        MiniDumpWithHandleData | MiniDumpWithIndirectlyReferencedMemory,
        false,
        true,
        "handles, memory the stacks point to, without the memory around the registers",
    ),
    (0, false, false, "small: stacks, modules, thread times"),
];

fn readable(at: usize) -> Option<(usize, usize)> {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_GUARD, PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE, PAGE_WRITECOPY,
        VirtualQuery,
    };
    if at < 0x1_0000 {
        return None;
    }
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let readable = unsafe { VirtualQuery(at as *const c_void, &mut info, size_of_val(&info)) } != 0
        && info.State == MEM_COMMIT
        && info.Protect & (PAGE_GUARD | PAGE_NOACCESS) == 0
        && info.Protect & (PAGE_READONLY | PAGE_READWRITE | PAGE_WRITECOPY) != 0;
    readable.then(|| (info.BaseAddress as usize, info.BaseAddress as usize + info.RegionSize))
}

fn word_at(at: usize) -> Option<usize> {
    let (_, end) = readable(at)?;
    (at.checked_add(8)? <= end).then(|| unsafe { (at as *const usize).read_unaligned() })
}

fn title_tls(teb: usize, index: u32, size: usize) -> Option<(usize, usize)> {
    if teb == 0 || size == 0 {
        return None;
    }
    let array = word_at(teb + 0x58)?;
    let block = word_at(array.checked_add(8 * index as usize)?)?;
    let (_, end) = readable(block)?;
    let end = end.min(block.saturating_add(size.min(TLS_BLOCK_MOST)));
    (end > block).then_some((block, end))
}

#[derive(Clone, Copy, Default)]
struct More {
    stacks: usize,
    stack_threads: u32,
    tls: usize,
    tls_threads: u32,
    data: usize,
    fault: usize,
}

struct Around<'a> {
    ranges: &'a mut Vec<(usize, usize)>,
    bytes: usize,
    threads: u32,
    next: usize,
    registers: bool,
    more_on: bool,
    more: More,
    hide: [Option<(usize, usize)>; 2],
    hidden: usize,
}

impl<'a> Around<'a> {
    fn new(ranges: &'a mut Vec<(usize, usize)>, registers: bool, more_on: bool) -> Self {
        ranges.clear();
        let hide = process_strings();
        Around { ranges, bytes: 0, threads: 0, next: 0, registers, more_on, more: More::default(), hide, hidden: 0 }
    }

    fn push(&mut self, start: usize, end: usize) -> usize {
        if end <= start || self.ranges.len() == self.ranges.capacity() || self.ranges.iter().any(|&(s, e)| s <= start && end <= e) {
            return 0;
        }
        self.ranges.push((start, end));
        end - start
    }

    fn thread(&mut self, c: &CONTEXT) {
        self.threads += 1;
        for v in registers(c) {
            if self.bytes >= AROUND_MOST {
                continue;
            }
            let Some((lo, hi)) = readable(v) else { continue };
            let start = v.saturating_sub(AROUND).max(lo) & !0xFFF;
            let end = (v.saturating_add(AROUND).min(hi) + 0xFFF) & !0xFFF;
            let end = end.min(start + (AROUND_MOST - self.bytes));
            self.bytes += self.push(start, end);
        }
    }

    fn thread_more(&mut self, id: u32, sp: usize, stack_base: usize) {
        let mut own = None;
        if let Some((teb, low, high)) = started(id) {
            if high != stack_base
                && !(low..high).contains(&sp)
                && self.more.stacks < STACKS_MOST
                && let Some((lo, hi)) = readable(high - 1)
            {
                let end = hi.min(high);
                let start = lo.max(low).max(end.saturating_sub(STACK_MOST)).max(end.saturating_sub(STACKS_MOST - self.more.stacks));
                let n = self.push(start, end);
                if n > 0 {
                    self.more.stacks += n;
                    self.more.stack_threads += 1;
                    own = Some((start, end));
                }
            }
            if let Some(index) = crate::tls::title_tls_index()
                && self.more.tls < TLS_MOST
                && let Some((start, end)) = title_tls(teb, index, crate::tls::title_tls_size())
            {
                let n = self.push(start, end.min(start + (TLS_MOST - self.more.tls)));
                if n > 0 {
                    self.more.tls += n;
                    self.more.tls_threads += 1;
                }
            }
        }
        self.scan(sp, stack_base);
        if let Some((start, end)) = own {
            self.scan(start, end);
        }
    }

    fn fault(&mut self, c: &CONTEXT) {
        let registers = registers(c);
        for v in registers {
            self.fault_pages(v, FAULT_AROUND);
        }
        for v in registers {
            let Some((lo, hi)) = readable(v) else { continue };
            let mut at = v.saturating_sub(8 * FAULT_LINKS).max(lo) & !7;
            let to = v.saturating_add(8 * FAULT_LINKS).min(hi);
            while at + 8 <= to && self.more.fault < FAULT_MOST && self.ranges.len() < self.ranges.capacity() {
                let w = unsafe { (at as *const usize).read() };
                at += 8;
                if !self.ranges.iter().any(|&(s, e)| s <= w && w < e) {
                    self.fault_pages(w, 0);
                }
            }
        }
    }

    fn fault_pages(&mut self, at: usize, around: usize) {
        if self.more.fault >= FAULT_MOST {
            return;
        }
        let Some((lo, hi)) = readable(at) else { return };
        let start = at.saturating_sub(around).max(lo) & !0xFFF;
        let end = ((at.saturating_add(around.max(1)).min(hi) + 0xFFF) & !0xFFF).min(hi);
        let end = end.min(start + (FAULT_MOST - self.more.fault));
        self.more.fault += self.push(start, end);
    }

    fn scan(&mut self, start: usize, end: usize) {
        let Some((_, hi)) = readable(start) else { return };
        let end = end.min(hi).min(start.saturating_add(SCAN_MOST));
        let mut at = (start + 7) & !7;
        while at + 8 <= end && self.more.data < DATA_MOST && self.ranges.len() < self.ranges.capacity() {
            let v = unsafe { (at as *const usize).read() };
            at += 8;
            if !in_title_data(v) || self.ranges.iter().any(|&(s, e)| s <= v && v < e) {
                continue;
            }
            let Some((lo, hi)) = readable(v) else { continue };
            let from = v.saturating_sub(DATA_AROUND).max(lo) & !0xFFF;
            let to = ((v.saturating_add(DATA_AROUND).min(hi) + 0xFFF) & !0xFFF).min(hi);
            let to = to.min(from + (DATA_MOST - self.more.data));
            self.more.data += self.push(from, to);
        }
    }
}

fn registers(c: &CONTEXT) -> [usize; 16] {
    [c.Rax, c.Rbx, c.Rcx, c.Rdx, c.Rsi, c.Rdi, c.Rbp, c.Rsp, c.R8, c.R9, c.R10, c.R11, c.R12, c.R13, c.R14, c.R15]
        .map(|r| r as usize)
}

unsafe extern "system" fn dump_callback(
    param: *mut c_void,
    input: *const MINIDUMP_CALLBACK_INPUT,
    output: *mut MINIDUMP_CALLBACK_OUTPUT,
) -> windows_sys::core::BOOL {
    unsafe {
        let around = &mut *param.cast::<Around>();
        match std::ptr::addr_of!((*input).CallbackType).read_unaligned() as i32 {
            INCLUDE_THREAD | INCLUDE_MODULE | MODULE | THREAD_EX => 1,
            THREAD => {
                let c: CONTEXT = std::ptr::addr_of!((*input).Anonymous.Thread.Context).read_unaligned();
                if around.registers && in_title(c.Rip as usize) {
                    around.thread(&c);
                }
                if around.more_on {
                    let id = std::ptr::addr_of!((*input).Anonymous.Thread.ThreadId).read_unaligned();
                    let base = std::ptr::addr_of!((*input).Anonymous.Thread.StackBase).read_unaligned() as usize;
                    around.thread_more(id, c.Rsp as usize, base);
                }
                1
            }
            MEMORY => match around.ranges.get(around.next) {
                Some(&(start, end)) => {
                    around.next += 1;
                    std::ptr::addr_of_mut!((*output).Anonymous.Anonymous1.MemoryBase).write_unaligned(start as u64);
                    std::ptr::addr_of_mut!((*output).Anonymous.Anonymous1.MemorySize).write_unaligned((end - start) as u32);
                    1
                }
                None => 0,
            },
            REMOVE_MEMORY => match around.hide.iter().flatten().nth(around.hidden) {
                Some(&(start, end)) => {
                    around.hidden += 1;
                    std::ptr::addr_of_mut!((*output).Anonymous.Anonymous1.MemoryBase).write_unaligned(start as u64);
                    std::ptr::addr_of_mut!((*output).Anonymous.Anonymous1.MemorySize).write_unaligned((end - start) as u32);
                    1
                }
                None => 0,
            },
            _ => 0,
        }
    }
}

fn process_strings() -> [Option<(usize, usize)>; 2] {
    let pages = |start: usize, size: usize| {
        (start != 0 && size != 0 && size < 16 << 20).then(|| (start & !0xFFF, (start + size + 0xFFF) & !0xFFF))
    };
    let peb: usize;
    unsafe { std::arch::asm!("mov {}, gs:[0x60]", out(reg) peb, options(nostack, readonly, preserves_flags)) };
    let params = if peb == 0 { 0 } else { unsafe { ((peb + 0x20) as *const usize).read() } };
    if params == 0 {
        return [None, None];
    }
    let (size, environment, environment_size) = unsafe {
        ((params as *const u32).read() as usize, ((params + 0x80) as *const usize).read(), ((params + 0x3F0) as *const usize).read())
    };
    [pages(environment, environment_size), pages(params, size)]
}

fn dump(dir: &Path, request: &Request, b: &mut Buffers) {
    let stem = b.stem.clone();
    let Some(mut file) = create(dir, &stem, "dmp", &mut b.wide) else { return };
    let mut record: EXCEPTION_RECORD = unsafe { std::mem::zeroed() };
    record.ExceptionCode = (if request.code != 0 { request.code } else { 0xE000_0000 | request.cause.exit_code() }) as i32;
    if !request.context.is_null() {
        record.ExceptionAddress = (unsafe { (*request.context).Rip }) as *mut c_void;
    }
    let mut pointers = EXCEPTION_POINTERS { ExceptionRecord: &raw mut record, ContextRecord: request.context.cast_mut() };
    let exception = if !request.exception.is_null() {
        request.exception.cast_mut()
    } else if !request.context.is_null() {
        &raw mut pointers
    } else {
        null_mut()
    };
    let info = MINIDUMP_EXCEPTION_INFORMATION { ThreadId: request.thread, ExceptionPointers: exception, ClientPointers: 0 };
    let info = if exception.is_null() { null() } else { &raw const info };
    let fault = if request.exception.is_null() {
        null()
    } else {
        unsafe { (*request.exception).ContextRecord.cast_const() }
    };
    let last = DUMP_LEVELS.len() - 1;
    let (mut written, mut size, mut around, mut more, mut level) = (false, 0, (0, 0), More::default(), last);
    for i in 0..DUMP_LEVELS.len() {
        (written, size, around, more) = write_dump(&mut file, i, info, fault, &mut b.around);
        if written && (size <= DUMP_MOST || i == last) {
            level = i;
            break;
        }
    }
    let masked = written && mask_dump(&mut file);
    drop(file);
    b.text.clear();
    if !masked {
        let _ = std::fs::remove_file(dir.join(format!("{stem}.dmp")));
        b.text.push_str("\nminidump: not written\n");
        return;
    }
    let _ = write!(b.text, "\nminidump: {stem}.dmp, {:.1} MB ({}", size as f64 / (1 << 20) as f64, DUMP_LEVELS[level].3);
    let mb = |bytes: usize| bytes as f64 / (1 << 20) as f64;
    if more.fault > 0 {
        let _ = write!(b.text, "; {} KB around the exception's registers", more.fault >> 10);
    }
    if around.1 > 0 {
        let _ = write!(b.text, "; {:.1} MB around the registers of {} thread(s) in the game's code", mb(around.0), around.1);
    }
    if more.stack_threads > 0 {
        let _ = write!(b.text, "; the own stacks of {} thread(s) on a fiber, {:.1} MB", more.stack_threads, mb(more.stacks));
    }
    if more.tls_threads > 0 {
        let _ = write!(b.text, "; the title's TLS blocks of {} thread(s), {:.1} MB", more.tls_threads, mb(more.tls));
    }
    if more.data > 0 {
        let _ = write!(b.text, "; {:.1} MB of title data the stacks point to", mb(more.data));
    }
    b.text.push(')');
    if level < last {
        let small = format!("{stem}.small");
        if let Some(mut file) = create(dir, &small, "dmp", &mut b.wide) {
            let (written, size, _, _) = write_dump(&mut file, last, info, fault, &mut b.around);
            let masked = written && mask_dump(&mut file);
            drop(file);
            if masked {
                let _ = write!(b.text, "; the small one beside it: {small}.dmp, {:.1} MB", size as f64 / (1 << 20) as f64);
            } else {
                let _ = std::fs::remove_file(dir.join(format!("{small}.dmp")));
            }
        }
    }
    b.text.push('\n');
}

fn write_dump(
    file: &mut File,
    level: usize,
    info: *const MINIDUMP_EXCEPTION_INFORMATION,
    fault: *const CONTEXT,
    ranges: &mut Vec<(usize, usize)>,
) -> (bool, u64, (usize, u32), More) {
    let (kind, registers, more_on, _) = DUMP_LEVELS[level];
    let mut state = Around::new(ranges, registers, more_on);
    if !fault.is_null() {
        state.fault(unsafe { &*fault });
    }
    let callback = MINIDUMP_CALLBACK_INFORMATION { CallbackRoutine: Some(dump_callback), CallbackParam: (&raw mut state).cast() };
    let written = file.set_len(0).is_ok()
        && file.rewind().is_ok()
        && unsafe {
            MiniDumpWriteDump(
                GetCurrentProcess(),
                GetCurrentProcessId(),
                file.as_raw_handle() as HANDLE,
                MiniDumpNormal | MiniDumpWithThreadInfo | MiniDumpWithUnloadedModules | kind,
                info,
                null(),
                &callback,
            )
        } != 0;
    let size = file.metadata().map_or(0, |m| m.len());
    (written, size, (state.bytes, state.threads), state.more)
}

fn mask_dump(file: &mut File) -> bool {
    let mut data = Vec::new();
    file.rewind().is_ok() && file.read_to_end(&mut data).is_ok() && {
        kelvaroq_core::privacy::mask(&mut data);
        file.rewind().is_ok() && file.write_all(&data).is_ok() && kelvaroq_core::privacy::left(&data) == 0
    }
}

struct Utc {
    year: i64,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
}

impl Utc {
    fn now() -> Utc {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()) as i64;
        Utc::at(secs)
    }

    fn at(secs: i64) -> Utc {
        let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
        Utc {
            year: yoe + era * 400 + i64::from(month <= 2),
            month,
            day,
            hour: (rem / 3600) as u32,
            minute: (rem % 3600 / 60) as u32,
            second: (rem % 60) as u32,
        }
    }
}
