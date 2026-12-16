// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(non_snake_case)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Mutex, OnceLock};

use crate::modules::storage::files::host;
use crate::{HleModule, hle_export};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GroupAffinity {
    mask: usize,
    group: u16,
    reserved: [u16; 3],
}

const CONSOLE_PROCESSORS: usize = 14;

#[derive(Clone, Copy)]
enum CoreMapFailure {
    NotTold,
    Groups,
    Few(usize),
}

fn core_map() -> &'static Result<[u64; CONSOLE_PROCESSORS], CoreMapFailure> {
    static CORE_MAP: OnceLock<Result<[u64; CONSOLE_PROCESSORS], CoreMapFailure>> = OnceLock::new();
    CORE_MAP.get_or_init(|| {
        let cores = console_core_masks();
        match &cores {
            Ok(cores) => tracing::info!(
                "thread placement: a console processor is a host core; console processors 0 to {} are the host's \
                 processors {}",
                CONSOLE_PROCESSORS - 1,
                cores.iter().map(|&core| mask_ranges(core)).collect::<Vec<_>>().join(", ")
            ),
            Err(why) => tracing::info!(
                "thread placement: the host has no core for each of the console's {CONSOLE_PROCESSORS} processors \
                 ({}); the title's placement of its threads is not passed on",
                match why {
                    CoreMapFailure::NotTold => "it would not describe its cores".to_owned(),
                    CoreMapFailure::Groups => "its processors are in more than one group".to_owned(),
                    CoreMapFailure::Few(cores) => format!("it has {cores} cores of its fastest kind"),
                }
            ),
        }
        cores
    })
}

const RELATION_CORE: u32 = 0;
const RELATION_CACHE: u32 = 2;

fn processor_entries(relation: u32) -> Option<Vec<Vec<u8>>> {
    let describe = host!("kernel32.dll", "GetLogicalProcessorInformationEx": extern "system" fn(u32, *mut u8, *mut u32) -> i32);
    let mut len = 0u32;
    describe(relation, std::ptr::null_mut(), &mut len);
    let mut words = vec![0u64; (len as usize).div_ceil(8)];
    if len == 0 || describe(relation, words.as_mut_ptr().cast(), &mut len) == 0 {
        return None;
    }
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).take(len as usize).collect();
    let mut entries = Vec::new();
    let mut at = 0;
    while at + 8 <= bytes.len() {
        let size = read_le(&bytes, at + 4, 4) as usize;
        if size < 8 || at + size > bytes.len() {
            return None;
        }
        if read_le(&bytes, at, 4) as u32 == relation {
            entries.push(bytes[at..at + size].to_vec());
        }
        at += size;
    }
    Some(entries)
}

fn read_le(bytes: &[u8], at: usize, n: usize) -> u64 {
    bytes[at..at + n].iter().rev().fold(0u64, |v, &b| v << 8 | u64::from(b))
}

fn cores_with_class() -> Result<Vec<(u8, u64)>, CoreMapFailure> {
    const CORE_ENTRY_LEN: usize = 48;
    let mut found = Vec::new();
    for entry in processor_entries(RELATION_CORE).ok_or(CoreMapFailure::NotTold)? {
        if entry.len() < CORE_ENTRY_LEN {
            return Err(CoreMapFailure::NotTold);
        }
        if read_le(&entry, 30, 2) != 1 || read_le(&entry, 40, 2) != 0 {
            return Err(CoreMapFailure::Groups);
        }
        found.push((entry[9], read_le(&entry, 32, 8)));
    }
    Ok(found)
}

fn better_core_mask(allowed: u64, min: u32) -> Option<u64> {
    const CACHE_ENTRY_LEN: usize = 56;
    let cores = cores_with_class().ok()?;
    let caches: Vec<(u64, u64)> = processor_entries(RELATION_CACHE)
        .unwrap_or_default()
        .iter()
        .filter(|entry| entry.len() >= CACHE_ENTRY_LEN && entry[8] == 3 && read_le(entry, 48, 2) == 0)
        .map(|entry| (read_le(entry, 12, 4), read_le(entry, 40, 8)))
        .collect();
    let one = one_l3();
    let better = better_of(&cores, &caches, allowed, one, min)?;
    let all = better_of(&cores, &caches, allowed, false, min)?;
    if better != all {
        tracing::info!(
            better = mask_ranges(better),
            all = mask_ranges(all),
            "thread placement: L3 caches of the same size share the fastest cores; the first that gives the title \
             enough processors is taken, so that its threads and the layer's frame threads share one cache \
             (KELVAROQ_CORES_L3=all: all of them, as before)"
        );
    }
    Some(better)
}

fn better_of(cores: &[(u8, u64)], caches: &[(u64, u64)], allowed: u64, one: bool, min: u32) -> Option<u64> {
    let fastest = cores.iter().map(|core| core.0).max()?;
    let fast = cores.iter().filter(|core| core.0 == fastest).fold(0, |all, core| all | core.1);
    let shared: Vec<(u64, u64)> = caches.iter().copied().filter(|cache| cache.1 & fast != 0).collect();
    let largest = shared.iter().map(|cache| cache.0).max();
    let mut domains: Vec<u64> = shared.iter().filter(|cache| Some(cache.0) == largest).map(|cache| cache.1).collect();
    domains.sort_unstable_by_key(|mask| mask.trailing_zeros());
    if one && domains.len() > 1 {
        let enough = |mask: &&u64| (**mask & fast & allowed).count_ones() >= min.max(1);
        if let Some(first) = domains.iter().find(enough) {
            return Some(first & fast);
        }
    }
    let under = domains.iter().fold(0, |all, mask| all | mask);
    Some(if under & fast != 0 { under & fast } else { fast })
}

fn one_l3() -> bool {
    static ONE: OnceLock<bool> = OnceLock::new();
    *ONE.get_or_init(|| one_l3_asked(std::env::var("KELVAROQ_CORES_L3").ok().as_deref()))
}

fn one_l3_asked(value: Option<&str>) -> bool {
    !matches!(value.map(str::trim), Some("all" | "0" | "off"))
}

pub(crate) fn process_cores() -> Option<usize> {
    static CORES: OnceLock<Option<usize>> = OnceLock::new();
    *CORES.get_or_init(|| {
        let process = host!("kernel32.dll", "GetCurrentProcess": extern "system" fn() -> *mut c_void)();
        let get = host!("kernel32.dll", "GetProcessAffinityMask": extern "system" fn(*mut c_void, *mut usize, *mut usize) -> i32);
        let (mut allowed, mut system) = (0usize, 0usize);
        if get(process, &mut allowed, &mut system) == 0 {
            return None;
        }
        let cores = cores_with_class().ok()?;
        Some(cores.iter().filter(|core| core.1 & allowed as u64 != 0).count())
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlacementMode {
    #[default]
    Fast,
    Title,
    Free,
}

pub const WORDS: [&str; 3] = ["fast", "title", "free"];

impl PlacementMode {
    pub const ALL: [PlacementMode; 3] = [PlacementMode::Fast, PlacementMode::Title, PlacementMode::Free];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn word(self) -> &'static str {
        WORDS[self.index()]
    }

    pub fn of_word(word: &str) -> Option<PlacementMode> {
        PlacementMode::ALL.into_iter().find(|m| m.word().eq_ignore_ascii_case(word.trim()))
    }
}

static SETTING: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

pub fn set_setting(mode: PlacementMode) {
    SETTING.store(mode as u8, Relaxed);
    if let Some(decided) = PLACEMENT_MODE.get()
        && *decided != mode
    {
        tracing::info!(asked = mode.word(), kept = decided.word(), "thread placement: decided already; cpu_placement waits for the next start");
    }
}

fn setting() -> PlacementMode {
    PlacementMode::ALL.get(usize::from(SETTING.load(Relaxed))).copied().unwrap_or_default()
}

fn forced_of(value: Option<&str>) -> Option<PlacementMode> {
    let value = value.map(str::trim).filter(|v| !v.is_empty())?;
    Some(PlacementMode::of_word(value).unwrap_or_else(|| {
        tracing::warn!("thread placement: KELVAROQ_CORES={value} is none of fast, title and free; fast is used");
        PlacementMode::Fast
    }))
}

pub fn forced() -> Option<PlacementMode> {
    static FORCED: OnceLock<Option<PlacementMode>> = OnceLock::new();
    *FORCED.get_or_init(|| forced_of(std::env::var("KELVAROQ_CORES").ok().as_deref()))
}

fn mode_from(forced: Option<PlacementMode>, file: PlacementMode) -> (PlacementMode, &'static str) {
    match forced {
        Some(mode) => (mode, "KELVAROQ_CORES"),
        None => (file, "graphics.json's cpu_placement (fast where it has none)"),
    }
}

static PLACEMENT_MODE: OnceLock<PlacementMode> = OnceLock::new();

fn mode() -> PlacementMode {
    *PLACEMENT_MODE.get_or_init(|| {
        let (mode, by) = mode_from(forced(), setting());
        tracing::info!(mode = mode.word(), "thread placement: the mode as {by} says");
        if mode == PlacementMode::Free {
            tracing::info!("thread placement: free; nothing is bound");
        }
        mode
    })
}

pub fn start() {
    let mask = bind_mask();
    if cpu_set_report(std::env::var("KELVAROQ_HYBRID_CPUSETS").ok().as_deref()) {
        tracing::info!(
            mode = ?mode(),
            title_and_frame_mask = ?mask.map(|m| format!("{m:#x}")),
            "thread placement: KELVAROQ_HYBRID_CPUSETS=1"
        );
        kelvaroq_gpu::platform::processors::report_cpu_sets();
    } else {
        tracing::info!("thread placement: KELVAROQ_HYBRID_CPUSETS=0");
    }
    if mask.is_some() {
        kelvaroq_gpu::on_frame_thread(bind_frame_thread);
        #[cfg(feature = "diagnostics")]
        kelvaroq_gpu::on_report(report);
    }
}

fn cpu_set_report(value: Option<&str>) -> bool {
    value.map(str::trim) == Some("1")
}

fn bind_mask() -> Option<usize> {
    static BIND_MASK: OnceLock<Option<usize>> = OnceLock::new();
    *BIND_MASK.get_or_init(|| if mode() == PlacementMode::Fast { pick_bind_mask() } else { None })
}

fn pick_bind_mask() -> Option<usize> {
    let process = host!("kernel32.dll", "GetCurrentProcess": extern "system" fn() -> *mut c_void)();
    let get = host!("kernel32.dll", "GetProcessAffinityMask": extern "system" fn(*mut c_void, *mut usize, *mut usize) -> i32);
    let (mut allowed, mut system) = (0usize, 0usize);
    if get(process, &mut allowed, &mut system) == 0 {
        tracing::warn!("thread placement: the host would not say the process's processors; nothing is bound");
        return None;
    }
    let min = cores_min();
    let Some(better) = trial_mask(allowed as u64).or_else(|| better_core_mask(allowed as u64, min)) else {
        tracing::info!("thread placement: the host does not describe its cores in one group; nothing is bound");
        return None;
    };
    match bind_choice(better, allowed as u64, min) {
        BindChoice::AllAlike => {
            tracing::info!(
                processors = mask_ranges(allowed as u64),
                "thread placement: the host's cores are all alike to the process; nothing is bound"
            );
            None
        }
        BindChoice::TooFew(given) => {
            tracing::info!(
                better = mask_ranges(better & allowed as u64),
                "thread placement: the better cores give {given} processors, fewer than the {min} the title is made for; \
                 nothing is bound (KELVAROQ_CORES_MIN)"
            );
            None
        }
        BindChoice::Bind(wanted) => {
            tracing::info!(
                bound = mask_ranges(wanted),
                free = mask_ranges(allowed as u64),
                "thread placement: the title's threads and the layer's frame threads are bound to the host's better cores \
                 as each starts; every other thread (pipeline compiles, the layer's writers, storage and XMA, the host \
                 libraries' threads) runs on all of the process's processors"
            );
            Some(wanted as usize)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BindChoice {
    Bind(u64),
    AllAlike,
    TooFew(u32),
}

const CORES_MIN: u32 = CONSOLE_PROCESSORS as u32;

fn bind_choice(better: u64, allowed: u64, min: u32) -> BindChoice {
    let wanted = better & allowed;
    if wanted == 0 || wanted == allowed {
        return BindChoice::AllAlike;
    }
    let given = wanted.count_ones();
    if given < min { BindChoice::TooFew(given) } else { BindChoice::Bind(wanted) }
}

fn cores_min() -> u32 {
    let Ok(text) = std::env::var("KELVAROQ_CORES_MIN") else { return CORES_MIN };
    match text.trim().parse::<u32>() {
        Ok(min) => {
            tracing::info!(min, "thread placement: the better cores are bound to only when they give at least this many processors (KELVAROQ_CORES_MIN)");
            min
        }
        Err(_) => {
            tracing::warn!("thread placement: KELVAROQ_CORES_MIN={text} is not a number; {CORES_MIN} is used");
            CORES_MIN
        }
    }
}

fn trial_mask(allowed: u64) -> Option<u64> {
    let text = std::env::var("KELVAROQ_CORES_MASK").ok()?;
    match parse_mask(&text).map(|mask| mask & allowed) {
        Some(mask) if mask != 0 => {
            tracing::info!(
                better = mask_ranges(mask),
                process = mask_ranges(allowed),
                "thread placement: KELVAROQ_CORES_MASK={} stands for the host's better cores",
                text.trim()
            );
            Some(mask)
        }
        _ => {
            tracing::warn!(
                process = mask_ranges(allowed),
                "thread placement: KELVAROQ_CORES_MASK={text} is no hexadecimal mask naming some of the process's \
                 processors; the host's better cores are used"
            );
            None
        }
    }
}

fn parse_mask(text: &str) -> Option<u64> {
    let text = text.trim();
    let digits = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")).unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(digits, 16).ok().filter(|&mask| mask != 0)
}

#[derive(Clone, Copy)]
enum ThreadOwner {
    Title,
    Engine,
}

static BIND_COUNTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

fn bind_thread(thread: *mut c_void, side: ThreadOwner) {
    let Some(mask) = bind_mask() else { return };
    let set = host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize);
    if set(thread, mask) == 0 {
        if BIND_COUNTS[2].fetch_add(1, Relaxed) == 0 {
            tracing::warn!(
                error = %std::io::Error::last_os_error(),
                "thread placement: the host refused to bind a thread; it runs on all of the process's processors"
            );
        }
        return;
    }
    BIND_COUNTS[side as usize].fetch_add(1, Relaxed);
}

fn current_thread() -> *mut c_void {
    host!("kernel32.dll", "GetCurrentThread": extern "system" fn() -> *mut c_void)()
}

pub fn title_thread() {
    bind_thread(current_thread(), ThreadOwner::Title);
}

fn bind_frame_thread() {
    bind_thread(current_thread(), ThreadOwner::Engine);
}

#[cfg(feature = "diagnostics")]
fn report() {
    static LAST_LOGGED_COUNTS: Mutex<[u64; 3]> = Mutex::new([0; 3]);
    let now: [u64; 3] = std::array::from_fn(|i| BIND_COUNTS[i].load(Relaxed));
    let mut said = LAST_LOGGED_COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    if *said == now {
        return;
    }
    *said = now;
    tracing::debug!(
        "thread placement: bound to the better cores so far: {} title threads, {} of the layer's frame threads; \
         {} binds refused",
        now[0],
        now[1],
        now[2]
    );
}

const CREATE_SUSPENDED: u32 = 4;

pub extern "system" fn CreateThread(
    attributes: *const c_void,
    stack: usize,
    start: *const c_void,
    parameter: *mut c_void,
    flags: u32,
    id: *mut u32,
) -> *mut c_void {
    let create = host!("kernel32.dll", "CreateThread": extern "system" fn(*const c_void, usize, *const c_void, *mut c_void, u32, *mut u32) -> *mut c_void);
    if bind_mask().is_none() {
        return create(attributes, stack, start, parameter, flags, id);
    }
    let thread = create(attributes, stack, start, parameter, flags | CREATE_SUSPENDED, id);
    if thread.is_null() {
        return thread;
    }
    bind_thread(thread, ThreadOwner::Title);
    if flags & CREATE_SUSPENDED == 0 {
        host!("kernel32.dll", "ResumeThread": extern "system" fn(*mut c_void) -> u32)(thread);
    }
    thread
}

pub extern "system" fn SetThreadAffinityMask(thread: *mut c_void, mask: usize) -> usize {
    static AFFINITY_IGNORED_LOGGED: std::sync::Once = std::sync::Once::new();
    match bind_mask() {
        Some(bound) => {
            AFFINITY_IGNORED_LOGGED.call_once(|| {
                tracing::debug!(
                    asked = mask_ranges(mask as u64),
                    "thread placement: a title image places a thread with SetThreadAffinityMask; not passed on"
                )
            });
            bound
        }
        None => host!("kernel32.dll", "SetThreadAffinityMask": extern "system" fn(*mut c_void, usize) -> usize)(thread, mask),
    }
}

fn given_priority(asked: i32, raise: bool, max: Option<i32>) -> i32 {
    const IDLE: i32 = -15;
    const LOWEST: i32 = -2;
    const BELOW_NORMAL: i32 = -1;
    const TIME_CRITICAL: i32 = 15;
    if !(IDLE..=TIME_CRITICAL).contains(&asked) {
        return asked;
    }
    let raised = if raise && (IDLE..=LOWEST).contains(&asked) { BELOW_NORMAL } else { asked };
    match max {
        Some(max) if raised != TIME_CRITICAL => raised.min(max),
        _ => raised,
    }
}

fn raises_priorities() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("KELVAROQ_TITLE_PRIORITIES").is_some_and(|v| v == "1");
        if on {
            tracing::info!("thread priorities: a title thread asking for idle or lowest is given below normal (KELVAROQ_TITLE_PRIORITIES)");
        }
        on
    })
}

fn priority_max() -> Option<i32> {
    static MAX: OnceLock<Option<i32>> = OnceLock::new();
    *MAX.get_or_init(|| {
        let max = priority_max_for(std::env::var("KELVAROQ_TITLE_PRIORITY_MAX").ok().as_deref());
        if let Some(n) = max {
            tracing::info!(n, "thread priorities: the title's threads are held at this priority at most, time critical kept (KELVAROQ_TITLE_PRIORITY_MAX)");
        }
        max
    })
}

fn priority_max_for(value: Option<&str>) -> Option<i32> {
    match value.map(str::trim) {
        Some("off") => None,
        Some(v) => Some(v.parse::<i32>().map_or(0, |n| n.clamp(-1, 2))),
        None => Some(0),
    }
}

pub extern "system" fn SetThreadPriority(thread: *mut c_void, priority: i32) -> i32 {
    static ASKED: Mutex<Vec<i32>> = Mutex::new(Vec::new());
    let given = given_priority(priority, raises_priorities(), priority_max());
    {
        let mut asked = ASKED.lock().unwrap_or_else(|e| e.into_inner());
        if !asked.contains(&priority) {
            asked.push(priority);
            tracing::info!(asked = priority, given, "thread priorities: a title thread asks for this priority (said once per value)");
        }
    }
    let set = host!("kernel32.dll", "SetThreadPriority": extern "system" fn(*mut c_void, i32) -> i32);
    crate::modules::media::priority::apply(thread, given, || set(thread, given))
}

fn console_core_masks() -> Result<[u64; CONSOLE_PROCESSORS], CoreMapFailure> {
    let found = cores_with_class()?;
    let fastest = found.iter().map(|core| core.0).max().ok_or(CoreMapFailure::NotTold)?;
    let mut masks: Vec<u64> = found.iter().filter(|core| core.0 == fastest && core.1 != 0).map(|core| core.1).collect();
    masks.sort_unstable_by_key(|mask| mask.trailing_zeros());
    if masks.len() < CONSOLE_PROCESSORS {
        return Err(CoreMapFailure::Few(masks.len()));
    }
    Ok(std::array::from_fn(|k| masks[k]))
}

fn mask_ranges(mask: u64) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut n = 0;
    while n < 64 {
        if mask >> n & 1 == 0 {
            n += 1;
            continue;
        }
        let first = n;
        while n < 64 && mask >> n & 1 == 1 {
            n += 1;
        }
        out.push(if n - 1 == first { format!("{first}") } else { format!("{first}-{}", n - 1) });
    }
    out.join(", ")
}

enum MaskOutcome {
    Host(u64),
    Dropped,
    AsItIs,
}

fn placed(mask: u64) -> MaskOutcome {
    if mask == 0 || mask >> CONSOLE_PROCESSORS != 0 {
        return MaskOutcome::AsItIs;
    }
    match core_map() {
        Ok(cores) => MaskOutcome::Host(
            (0..CONSOLE_PROCESSORS).filter(|k| mask >> k & 1 == 1).fold(0, |host, k| host | cores[k]),
        ),
        Err(_) => MaskOutcome::Dropped,
    }
}

fn log_mask_once(mask: u64, host: Option<u64>, done: bool) {
    static LOGGED_MASKS: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    let mut said = LOGGED_MASKS.lock().unwrap_or_else(|e| e.into_inner());
    if said.contains(&mask) {
        return;
    }
    said.push(mask);
    match host {
        Some(host) => tracing::debug!(
            console = mask_ranges(mask),
            host = mask_ranges(host),
            accepted = done,
            "thread placement: the title places a thread on console processors; it runs on the host's"
        ),
        None => tracing::debug!(console = mask_ranges(mask), "thread placement: the title places a thread on console processors; not passed on"),
    }
}

pub extern "system" fn SetThreadGroupAffinity(
    thread: *mut c_void,
    affinity: *const GroupAffinity,
    previous: *mut GroupAffinity,
) -> i32 {
    let set = host!("kernel32.dll", "SetThreadGroupAffinity": extern "system" fn(*mut c_void, *const GroupAffinity, *mut GroupAffinity) -> i32);
    if affinity.is_null() {
        return set(thread, affinity, previous);
    }
    let asked = unsafe { affinity.read_unaligned() };
    let placed = if mode() == PlacementMode::Title { placed(asked.mask as u64) } else { MaskOutcome::Dropped };
    match placed {
        MaskOutcome::AsItIs => set(thread, affinity, previous),
        MaskOutcome::Host(mask) => {
            let host = GroupAffinity { mask: mask as usize, ..asked };
            let done = set(thread, &host, previous);
            log_mask_once(asked.mask as u64, Some(mask), done != 0);
            done
        }
        MaskOutcome::Dropped => {
            log_mask_once(asked.mask as u64, None, true);
            if previous.is_null() {
                return 1;
            }
            let get = host!("kernel32.dll", "GetThreadGroupAffinity": extern "system" fn(*mut c_void, *mut GroupAffinity) -> i32);
            get(thread, previous)
        }
    }
}

pub(crate) fn module() -> HleModule {
    HleModule {
        name: "placement",
        dlls: &[
            "kernel32.dll",
            "kernelbase.dll",
            "api-ms-win-core-processtopology-*",
            "api-ms-win-core-processthreads-*",
        ],
        exports: vec![
            hle_export!(SetThreadGroupAffinity),
            hle_export!(SetThreadAffinityMask),
            hle_export!(CreateThread),
            hle_export!(SetThreadPriority),
        ],
    }
}
