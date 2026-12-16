use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{
    FILETIME, GetLastError, SetLastError, WAIT_ABANDONED, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes, INFINITE};

pub(super) fn budget(value: &str, processors: impl FnOnce() -> usize) -> u32 {
    if matches!(value, "" | "auto") {
        return if processors() >= 12 { 50 } else { 0 };
    }
    value.parse::<u64>().unwrap_or_default().min(200) as u32
}

fn eligible(us: u32, ms: u32, alertable: bool) -> bool {
    us != 0 && ms != 0 && !alertable
}

fn poll(
    us: u32,
    mut elapsed: impl FnMut() -> Duration,
    mut check: impl FnMut() -> u32,
) -> Option<u32> {
    let deadline = Duration::from_micros(u64::from(us));
    let mut next = Duration::ZERO;
    loop {
        let now = elapsed();
        if now >= deadline {
            return None;
        }
        if now < next {
            std::hint::spin_loop();
            continue;
        }
        let status = check();
        if status != WAIT_TIMEOUT {
            return Some(status);
        }
        next = now + Duration::from_micros(1);
    }
}

fn remaining(ms: u32, elapsed: Duration) -> u32 {
    if ms == INFINITE {
        return INFINITE;
    }
    ms - elapsed.as_millis().min(u128::from(ms)) as u32
}

pub(super) fn wait(us: u32, ms: u32, alertable: bool, mut native: impl FnMut(u32) -> u32) -> u32 {
    if !eligible(us, ms, alertable) {
        return native(ms);
    }
    let before = thread_ticks();
    let start = Instant::now();
    let result = poll(us, || start.elapsed(), || native(0));
    let error = (result == Some(WAIT_FAILED)).then(|| unsafe { GetLastError() });
    let cpu = before
        .zip(thread_ticks())
        .and_then(|(a, b)| b.checked_sub(a));
    kelvaroq_gpu::diag::guest_waits::probe(
        matches!(result, Some(WAIT_OBJECT_0 | WAIT_ABANDONED)),
        cpu,
    );
    if let Some(error) = error {
        unsafe { SetLastError(error) };
    }
    result.unwrap_or_else(|| match remaining(ms, start.elapsed()) {
        0 => WAIT_TIMEOUT,
        left => native(left),
    })
}

fn thread_ticks() -> Option<u64> {
    let [mut born, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    let ok = unsafe {
        GetThreadTimes(
            GetCurrentThread(),
            &mut born,
            &mut ended,
            &mut kernel,
            &mut user,
        )
    };
    let ticks =
        |time: FILETIME| (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime);
    (ok != 0).then(|| ticks(kernel) + ticks(user))
}
