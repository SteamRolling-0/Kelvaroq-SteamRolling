use std::ffi::c_void;
use std::sync::{LazyLock, OnceLock};
use std::time::Instant;

use super::Sample;

pub(super) fn enabled() -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| requested(std::env::var("KELVAROQ_CPU_LOAD_FIX").ok().as_deref()));
    *ON
}

fn requested(value: Option<&str>) -> bool {
    value != Some("0")
}

type ProcessTimes = ([u64; 2], Instant);

#[derive(Default)]
pub(super) struct Meter {
    system: Option<[u64; 3]>,
    process: Option<ProcessTimes>,
    each: Vec<[i64; 3]>,
    each_before: Vec<[i64; 3]>,
}

impl Meter {
    pub(super) fn forget(&mut self) {
        self.system = None;
        self.process = None;
        self.each_before.clear();
    }

    pub(super) fn sample(&mut self, threads: u32, s: &mut Sample) {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, GetProcessTimes, GetSystemTimes,
        };

        let ticks = |f: &FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
        let (mut idle, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        let system = (unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } != 0)
            .then(|| [ticks(&idle), ticks(&kernel), ticks(&user)]);
        let (mut created, mut exited) = (FILETIME::default(), FILETIME::default());
        let process = (unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut created,
                &mut exited,
                &mut kernel,
                &mut user,
            )
        } != 0)
            .then(|| ([ticks(&kernel), ticks(&user)], Instant::now()));
        if !processor_times(&mut self.each) {
            self.each.clear();
        }
        self.advance(system, process, threads, enabled(), s);
    }

    fn advance(
        &mut self,
        system: Option<[u64; 3]>,
        process: Option<ProcessTimes>,
        threads: u32,
        fix: bool,
        s: &mut Sample,
    ) {
        let total = interval(&mut self.system, system, fix).and_then(|(before, now)| {
            if fix {
                checked_busy(before, now)
            } else {
                busy(
                    now[0].wrapping_sub(before[0]),
                    now[1].wrapping_sub(before[1]) + now[2].wrapping_sub(before[2]),
                )
            }
        });
        let process = interval(&mut self.process, process, fix)
            .and_then(|(before, now)| process_load(before, now, threads, fix));
        (s.cpu_total, s.cpu_process) = (total, process);
        s.cpu_busiest = self.busiest(fix);
    }

    fn busiest(&mut self, fix: bool) -> Option<f32> {
        if self.each.is_empty() {
            if fix {
                self.each_before.clear();
            }
            return None;
        }
        std::mem::swap(&mut self.each, &mut self.each_before);
        if self.each.len() != self.each_before.len() {
            return None;
        }
        let mut pairs = self.each.iter().zip(&self.each_before);
        if fix {
            pairs.try_fold(0.0_f32, |max, (&before, &now)| {
                if before.iter().chain(&now).any(|&v| v < 0) {
                    return None;
                }
                checked_busy(before.map(|v| v as u64), now.map(|v| v as u64)).map(|v| max.max(v))
            })
        } else {
            pairs
                .filter_map(|(before, now)| {
                    let idle = now[0].wrapping_sub(before[0]).max(0) as u64;
                    let all = (now[1].wrapping_sub(before[1]) + now[2].wrapping_sub(before[2]))
                        .max(0) as u64;
                    busy(idle, all)
                })
                .reduce(f32::max)
        }
    }
}

fn interval<T: Copy>(previous: &mut Option<T>, now: Option<T>, fix: bool) -> Option<(T, T)> {
    let pair = previous.zip(now);
    if fix || now.is_some() {
        *previous = now;
    }
    pair
}

fn process_load(
    (before, at): ProcessTimes,
    (now, end): ProcessTimes,
    threads: u32,
    fix: bool,
) -> Option<f32> {
    let ticks = if fix {
        if threads == 0 {
            return None;
        }
        now[0]
            .checked_sub(before[0])?
            .checked_add(now[1].checked_sub(before[1])?)?
    } else {
        (now[0] + now[1]).saturating_sub(before[0] + before[1])
    };
    let wall = end.duration_since(at).as_secs_f64() * 1e7 * f64::from(threads.max(1));
    (wall > 0.0).then(|| (ticks as f64 / wall * 100.0).clamp(0.0, 100.0) as f32)
}

fn checked_busy(before: [u64; 3], now: [u64; 3]) -> Option<f32> {
    let idle = now[0].checked_sub(before[0])?;
    let kernel = now[1].checked_sub(before[1])?;
    let user = now[2].checked_sub(before[2])?;
    if idle > kernel {
        return None;
    }
    busy(idle, kernel.checked_add(user)?)
}

fn busy(idle: u64, all: u64) -> Option<f32> {
    (all > 0)
        .then(|| (all.saturating_sub(idle) as f64 / all as f64 * 100.0).clamp(0.0, 100.0) as f32)
}

fn processor_times(out: &mut Vec<[i64; 3]>) -> bool {
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Performance {
        idle: i64,
        kernel: i64,
        user: i64,
        _dpc: i64,
        _interrupt: i64,
        _interrupts: u32,
    }
    type Query = unsafe extern "system" fn(u32, *mut c_void, u32, *mut u32) -> i32;
    static QUERY: OnceLock<Option<Query>> = OnceLock::new();
    let Some(query) = *QUERY.get_or_init(|| unsafe {
        crate::platform::proc_address("ntdll.dll", c"NtQuerySystemInformation")
            .map(|f| std::mem::transmute::<*const c_void, Query>(f))
    }) else {
        return false;
    };
    let mut buffer = [Performance::default(); 64];
    let mut written = 0u32;
    let status = unsafe {
        query(
            8,
            buffer.as_mut_ptr().cast(),
            size_of_val(&buffer) as u32,
            &mut written,
        )
    };
    if status < 0 {
        return false;
    }
    let n = (written as usize / size_of::<Performance>()).min(buffer.len());
    out.clear();
    out.extend(buffer[..n].iter().map(|p| [p.idle, p.kernel, p.user]));
    n > 0
}
