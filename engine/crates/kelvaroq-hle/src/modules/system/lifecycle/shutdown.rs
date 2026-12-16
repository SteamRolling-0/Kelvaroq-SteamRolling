// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{SUSPEND_GRACE, lock_app_state_routines};
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::{Console::*, Threading::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quit {
    Window,
    WindowGone,
    Menu,
    Title(u32),
    Launcher,
    Timer,
    Interrupt,
    NewGame,
    Prepare(u32),
    Restart,
}

pub const RESTART_CODE: u32 = 3011;

pub fn launcher_relaunches() -> bool {
    std::env::var("KELVAROQ_LAUNCHER_RELAUNCHES").is_ok_and(|v| v.trim() == "1")
}

pub fn restart() {
    if launcher_relaunches() {
        tracing::info!(code = RESTART_CODE, "restart: asked by the player (F10), exit 3011: the launcher starts the game again");
        quit(Quit::Restart);
    } else {
        let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
        tracing::info!(
            ?args,
            "restart: asked by the player (F10): the engine starts again with its command line once the title has suspended"
        );
        quit_then(Quit::Restart, Box::new(move || super::spawn_relaunch(args)));
    }
}

impl Quit {
    fn code(self) -> u32 {
        match self {
            Quit::Title(code) | Quit::Prepare(code) => code,
            Quit::Restart if launcher_relaunches() => RESTART_CODE,
            _ => 0,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Quit::Window => "the window's close",
            Quit::WindowGone => "the game window was destroyed",
            Quit::Menu => "the layer's menu",
            Quit::Title(_) => "the title ended itself",
            Quit::Launcher => "the launcher asked",
            Quit::Timer => "KELVAROQ_EXIT_AFTER_SECONDS",
            Quit::Interrupt => "Ctrl+C or the console's close",
            Quit::NewGame => "a new game (XLaunchNewGame)",
            Quit::Prepare(_) => "the prepare pass ended",
            Quit::Restart => "a restart asked by the player (F10)",
        }
    }

    fn suspends(self) -> bool {
        !matches!(self, Quit::Title(_) | Quit::Prepare(_))
    }

    fn packed(self) -> u64 {
        let kind: u64 = match self {
            Quit::Window => 1,
            Quit::WindowGone => 10,
            Quit::Menu => 2,
            Quit::Title(_) => 3,
            Quit::Launcher => 4,
            Quit::Timer => 5,
            Quit::Interrupt => 6,
            Quit::NewGame => 7,
            Quit::Prepare(_) => 8,
            Quit::Restart => 9,
        };
        kind << 32 | u64::from(self.code())
    }

    fn unpacked(word: u64) -> Option<Quit> {
        let code = word as u32;
        Some(match word >> 32 {
            1 => Quit::Window,
            10 => Quit::WindowGone,
            2 => Quit::Menu,
            3 => Quit::Title(code),
            4 => Quit::Launcher,
            5 => Quit::Timer,
            6 => Quit::Interrupt,
            7 => Quit::NewGame,
            8 => Quit::Prepare(code),
            9 => Quit::Restart,
            _ => return None,
        })
    }
}

static WHY: AtomicU64 = AtomicU64::new(0);
static REQUEST: OnceLock<OwnedHandle> = OnceLock::new();
static ENDING: OnceLock<OwnedHandle> = OnceLock::new();
static THEN: Mutex<Option<Box<dyn FnOnce() + Send>>> = Mutex::new(None);
static STEP: AtomicU8 = AtomicU8::new(0);
const STEPS: [&str; 6] = [
    "not begun",
    "the title's suspend routines",
    "the new game's start",
    "the card's queues and the swap chain",
    "the caches",
    "ExitProcess (the drivers let go)",
];
static EXIT: OnceLock<(Instant, u32, bool)> = OnceLock::new();

pub fn event_name(pid: u32) -> String {
    format!("Local\\Kelvaroq-Quit-{pid}")
}

pub fn signal(pid: u32) -> io::Result<bool> {
    let name: Vec<u16> = event_name(pid).encode_utf16().chain([0]).collect();
    unsafe {
        let handle = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if handle.is_null() {
            let error = io::Error::last_os_error();
            return if error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) { Ok(false) } else { Err(error) };
        }
        let handle = OwnedHandle::from_raw_handle(handle);
        if SetEvent(handle.as_raw_handle()) == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(true)
}

fn say_pid() {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "kelvaroq-state pid {}", std::process::id());
    let _ = out.flush();
}

pub fn clean() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("KELVAROQ_CLEAN_SHUTDOWN").map_or(true, |v| v.trim() != "0"))
}

pub fn deadline() -> Duration {
    let s = std::env::var("KELVAROQ_QUIT_DEADLINE_S")
        .ok()
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(15, |s| s.clamp(2, 120));
    Duration::from_secs(s)
}

pub fn quit(why: Quit) {
    ask(why, None);
}

pub(crate) fn quit_then(why: Quit, then: Box<dyn FnOnce() + Send>) {
    ask(why, Some(then));
}

fn ask(why: Quit, then: Option<Box<dyn FnOnce() + Send>>) {
    let Some(request) = REQUEST.get().filter(|_| clean()) else {
        super::end_guest(why.name(), then.unwrap_or_else(|| Box::new(|| {})));
        return;
    };
    if WHY.compare_exchange(0, why.packed(), Ordering::AcqRel, Ordering::Acquire).is_err() {
        return;
    }
    if let Some(then) = then {
        *THEN.lock().unwrap_or_else(|e| e.into_inner()) = Some(then);
    }
    unsafe { SetEvent(request.as_raw_handle()) };
}

pub fn exit_clean(why: Quit) -> ! {
    if !clean() {
        kelvaroq_gpu::diag::unclean_end::clean_exit();
        unsafe { TerminateProcess(GetCurrentProcess(), why.code()) };
        loop {
            std::thread::park();
        }
    }
    if WHY.compare_exchange(0, why.packed(), Ordering::AcqRel, Ordering::Acquire).is_err() {
        loop {
            unsafe { WaitForSingleObject(GetCurrentProcess(), INFINITE) };
        }
    }
    begin(why);
    finish()
}

pub fn requested() -> bool {
    WHY.load(Ordering::Acquire) != 0
}

unsafe extern "system" fn control(event: u32) -> i32 {
    match event {
        CTRL_C_EVENT => {
            quit(Quit::Interrupt);
            1
        }
        CTRL_CLOSE_EVENT => {
            quit(Quit::Interrupt);
            unsafe { WaitForSingleObject(GetCurrentProcess(), INFINITE) };
            1
        }
        _ => 0,
    }
}

pub fn watch_parent() -> io::Result<()> {
    let folder = std::env::args_os().nth(2).map(std::path::PathBuf::from);
    let wait = deadline() + Duration::from_secs(5);
    unsafe {
        let parent = GetStdHandle(STD_INPUT_HANDLE);
        let ending = GetStdHandle(STD_ERROR_HANDLE);
        let pid = GetProcessId(parent);
        if pid == 0 {
            return Err(io::Error::last_os_error());
        }
        match WaitForMultipleObjects(2, [parent, ending].as_ptr(), 0, INFINITE) {
            WAIT_OBJECT_0 => Ok(()),
            1 => match WaitForSingleObject(parent, wait.as_millis() as u32) {
                WAIT_OBJECT_0 => Ok(()),
                WAIT_TIMEOUT if TerminateProcess(parent, 0) != 0 => {
                    if let Some(folder) = folder {
                        let line = format!(
                            "{} the engine (process {pid}) had not ended {} s after its clean exit began: the watcher ended it\n",
                            utc_now(),
                            wait.as_secs()
                        );
                        let _ = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(folder.join("quit-watch.txt"))
                            .and_then(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
                    }
                    Ok(())
                }
                _ => Err(io::Error::last_os_error()),
            },
            _ => Err(io::Error::last_os_error()),
        }
    }
}

fn timer(seconds: Option<&str>) -> io::Result<u64> {
    seconds.unwrap_or("0").trim().parse::<u64>().map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidInput, "KELVAROQ_EXIT_AFTER_SECONDS requires whole seconds")
    })
}

pub fn install_shutdown_handling() -> io::Result<()> {
    start_profile_checkpoints();
    install_with(|| {
        let mut watcher = Command::new(std::env::current_exe()?);
        watcher.arg("--watch-shutdown");
        if let Some(folder) = kelvaroq_core::logging::log_dir() {
            watcher.arg(folder);
        }
        Ok(watcher)
    })
}

fn install_with(watcher: impl FnOnce() -> io::Result<Command>) -> io::Result<()> {
    if !clean() {
        tracing::info!("quit: the clean exit is off (KELVAROQ_CLEAN_SHUTDOWN=0): the title is suspended, then the process terminated");
        say_pid();
        return Ok(());
    }
    let seconds = timer(std::env::var("KELVAROQ_EXIT_AFTER_SECONDS").ok().as_deref())?;
    let ending = start_watcher(watcher()?)?;
    let name: Vec<u16> = event_name(std::process::id()).encode_utf16().chain([0]).collect();
    let request = unsafe {
        let handle = CreateEventW(std::ptr::null(), 1, 0, name.as_ptr());
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(handle)
    };
    let waited = request.try_clone()?;
    REQUEST.set(request).map_err(|_| io::Error::other("the quit event is already made"))?;
    let _ = ENDING.set(ending);
    say_pid();
    std::thread::Builder::new().name("kelvaroq-quit".into()).spawn(move || {
        let start = Instant::now();
        loop {
            let timeout = if seconds == 0 {
                INFINITE
            } else {
                let left = Duration::from_secs(seconds).saturating_sub(start.elapsed());
                left.as_millis().min(u128::from(INFINITE - 1)) as u32
            };
            if unsafe { WaitForSingleObject(waited.as_raw_handle(), timeout) } == WAIT_OBJECT_0 {
                break;
            }
            if seconds != 0 && start.elapsed() >= Duration::from_secs(seconds) {
                let _ = WHY.compare_exchange(0, Quit::Timer.packed(), Ordering::AcqRel, Ordering::Acquire);
                break;
            }
        }
        let _ = WHY.compare_exchange(0, Quit::Launcher.packed(), Ordering::AcqRel, Ordering::Acquire);
        let why = Quit::unpacked(WHY.load(Ordering::Acquire)).unwrap_or(Quit::Launcher);
        begin(why);
        if why.suspends() {
            suspend();
        }
        if let Some(then) = THEN.lock().unwrap_or_else(|e| e.into_inner()).take() {
            STEP.store(2, Ordering::Relaxed);
            then();
        }
        finish()
    })?;
    unsafe { SetConsoleCtrlHandler(None, 0) };
    if unsafe { SetConsoleCtrlHandler(Some(control), 1) } == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_INVALID_HANDLE as i32) {
            return Err(error);
        }
    }
    tracing::info!(
        event = %event_name(std::process::id()),
        deadline_s = deadline().as_secs(),
        exit_after_s = seconds,
        "quit: the clean exit is ready: every door (the window's close, the menu, the title, the launcher's event) ends the \
         game the same way, under a watchdog (KELVAROQ_CLEAN_SHUTDOWN=0: the old end)"
    );
    Ok(())
}

fn begin(why: Quit) {
    use kelvaroq_gpu::diag::exit_origin::{self, Event};

    write_profile();
    let save = !matches!(why, Quit::Prepare(_));
    let _ = EXIT.set((Instant::now(), why.code(), save));
    if let Some(ending) = ENDING.get() {
        unsafe { SetEvent(ending.as_raw_handle()) };
    }
    let wait = deadline();
    let code = why.code();
    let _ = std::thread::Builder::new().name("kelvaroq-quit-watchdog".into()).spawn(move || {
        std::thread::sleep(wait);
        let step = STEPS[usize::from(STEP.load(Ordering::Relaxed)).min(STEPS.len() - 1)];
        kelvaroq_core::logging::append(&format!(
            "{} ERROR quit: the clean exit took more than {} s (at: {step}): the process is ended at once",
            utc_now(),
            wait.as_secs()
        ));
        unsafe { TerminateProcess(GetCurrentProcess(), code) };
    });
    exit_origin::record(match why {
        Quit::Title(_) => Event::TitleQuit(code),
        _ => Event::OtherQuit(code),
    });
    tracing::info!(
        why = why.name(),
        code,
        deadline_s = wait.as_secs(),
        "quit: the game ends cleanly (the windows hidden, the title's suspend, the card's queues, the caches, then ExitProcess)"
    );
    kelvaroq_gpu::presentation::window::shutdown_trace(&format!(
        "exit requested: {}, code {code}",
        why.name()
    ));
    kelvaroq_gpu::presentation::window::hide_for_quit();
    crate::modules::input::gameinput::release_pads();
}

fn suspend() {
    STEP.store(1, Ordering::Relaxed);
    let began = Instant::now();
    let callbacks = lock_app_state_routines().clone();
    let count = callbacks.len();
    let (done, suspended) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new().name("kelvaroq-suspend".into()).spawn(move || {
        kelvaroq_tracy::thread_name("kelvaroq: title suspend routines");
        crate::modules::system::placement::title_thread();
        for (_, routine, context) in callbacks {
            routine(1, context as _);
        }
        let _ = done.send(());
    });
    let finished = spawned.is_ok() && suspended.recv_timeout(SUSPEND_GRACE).is_ok();
    tracing::info!(
        routines = count,
        finished,
        ms = began.elapsed().as_millis() as u64,
        "quit: the title's suspend routines {}",
        if finished { "ran" } else { "did not finish in time; the exit goes on" }
    );
}

fn finish() -> ! {
    STEP.store(3, Ordering::Relaxed);
    crate::modules::storage::xgamesave::flush_updates();
    crate::modules::system::xmem::alias_pool_line("at the exit");
    let (left, waited_ms) = kelvaroq_gpu::pipeline::stop_making(Duration::from_secs(5));
    tracing::info!(left, waited_ms, "quit: no new pipeline; the ones being made are done");
    kelvaroq_gpu::presentation::window::shutdown_trace(&format!(
        "pipeline creation stopped: {left} left after {waited_ms} ms"
    ));
    kelvaroq_gpu::presentation::window::exit_with_gpu_idle(|| {
        let (began, code, save) = *EXIT.get().unwrap_or(&(Instant::now(), 0, true));
        STEP.store(4, Ordering::Relaxed);
        let caches = Instant::now();
        if save {
            kelvaroq_gpu::pipeline::save_pipeline_cache();
        }
        STEP.store(5, Ordering::Relaxed);
        tracing::info!(
            code,
            caches_ms = caches.elapsed().as_millis() as u64,
            ms = began.elapsed().as_millis() as u64,
            "quit: the card is idle and the caches written; the process ends (ExitProcess)"
        );
        kelvaroq_core::logging::flush();
        unsafe { ExitProcess(code) }
    })
}

fn utc_now() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    utc(now.as_secs(), now.subsec_millis())
}

fn utc(secs: u64, ms: u32) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{ms:03}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

fn start_watcher(mut watcher: Command) -> io::Result<OwnedHandle> {
    let (event, parent) = unsafe {
        let handle = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let event = OwnedHandle::from_raw_handle(handle);
        let me = GetCurrentProcess();
        let mut copy = std::ptr::null_mut();
        if DuplicateHandle(
            me,
            me,
            me,
            &mut copy,
            PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
            0,
            0,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        (event, OwnedHandle::from_raw_handle(copy))
    };
    watcher
        .stdin(Stdio::from(parent))
        .stderr(Stdio::from(event.try_clone()?))
        .stdout(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    Ok(event)
}

pub fn wait_if_requested() {
    if requested() {
        unsafe { WaitForSingleObject(GetCurrentProcess(), INFINITE) };
    }
}

struct ProfileRuntime {
    write: unsafe extern "C" fn() -> i32,
    reset: unsafe extern "C" fn(),
}

fn profile_runtime() -> Option<&'static ProfileRuntime> {
    static RUNTIME: OnceLock<Option<ProfileRuntime>> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
            type Found = unsafe extern "system" fn() -> isize;
            let (write, reset) = unsafe {
                let image = GetModuleHandleW(std::ptr::null());
                (
                    GetProcAddress(image, c"__llvm_profile_write_file".as_ptr().cast())?,
                    GetProcAddress(image, c"__llvm_profile_reset_counters".as_ptr().cast())?,
                )
            };
            Some(unsafe {
                ProfileRuntime {
                    write: std::mem::transmute::<Found, unsafe extern "C" fn() -> i32>(write),
                    reset: std::mem::transmute::<Found, unsafe extern "C" fn()>(reset),
                }
            })
        })
        .as_ref()
}

static PROFILE_ENDED: AtomicBool = AtomicBool::new(false);

fn write_profile_part(runtime: &ProfileRuntime, last: bool) -> Option<i32> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _held = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    if PROFILE_ENDED.load(Ordering::Acquire) {
        return None;
    }
    if last {
        PROFILE_ENDED.store(true, Ordering::Release);
    }
    unsafe {
        let failed = (runtime.write)();
        if failed == 0 {
            (runtime.reset)();
        }
        Some(failed)
    }
}

#[cold]
#[inline(never)]
fn write_profile() {
    let Some(runtime) = profile_runtime() else {
        return;
    };
    if let Some(failed) = write_profile_part(runtime, true) {
        tracing::info!(failed, "quit: the instrumented build's profile written (0) or not (any other value)");
    }
}

fn checkpoint_every(value: Option<&str>) -> Option<Duration> {
    let seconds = value.map_or(Some(30), |v| v.trim().parse::<u64>().ok())?;
    (seconds > 0).then_some(Duration::from_secs(seconds))
}

#[cold]
#[inline(never)]
fn start_profile_checkpoints() {
    let Some(runtime) = profile_runtime() else {
        return;
    };
    let Some(every) = checkpoint_every(std::env::var("KELVAROQ_PGO_CHECKPOINT_S").ok().as_deref()) else {
        tracing::info!("instrumented build: no checkpoint (KELVAROQ_PGO_CHECKPOINT_S): the counts are written at the exit only");
        return;
    };
    let started = std::thread::Builder::new()
        .name("kelvaroq-pgo-checkpoints".into())
        .spawn(move || {
            let mut first = true;
            loop {
                std::thread::sleep(every);
                let Some(failed) = write_profile_part(runtime, false) else {
                    return;
                };
                if first || failed != 0 {
                    tracing::info!(failed, "instrumented build: profile checkpoint written (0) or not (any other value)");
                    first = false;
                }
            }
        })
        .is_ok();
    tracing::info!(
        every_s = every.as_secs(),
        started,
        "instrumented build: the counts are written at each checkpoint and at the exit"
    );
}
