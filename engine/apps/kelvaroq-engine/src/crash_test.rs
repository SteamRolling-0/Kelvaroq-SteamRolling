// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::Duration;

#[derive(Clone, Copy, Debug)]
enum Test {
    Panic,
    Exception,
    StackOverflow,
    Abort,
    DeviceRemoved,
    Hang,
    OutOfMemory,
    Pagefile,
}

pub fn arm() {
    let Ok(asked) = std::env::var("KELVAROQ_CRASH_TEST") else { return };
    let (what, after) = match asked.split_once('@') {
        Some((what, seconds)) => (what.trim(), seconds.trim().parse::<f64>().ok()),
        None => (asked.trim(), None),
    };
    let test = match what {
        "panic" => Test::Panic,
        "exception" => Test::Exception,
        "stack-overflow" => Test::StackOverflow,
        "abort" => Test::Abort,
        "device-removed" => Test::DeviceRemoved,
        "hang" => Test::Hang,
        "out-of-memory" => Test::OutOfMemory,
        "pagefile" => Test::Pagefile,
        _ => {
            tracing::warn!(
                "crash test: KELVAROQ_CRASH_TEST={asked} names no test (panic, exception, stack-overflow, abort, \
                 device-removed, hang, out-of-memory, pagefile); none is run"
            );
            return;
        }
    };
    let after = after.filter(|s| s.is_finite()).unwrap_or(30.0).max(0.0);
    tracing::warn!("crash test: KELVAROQ_CRASH_TEST={asked}: the run stops on purpose ({test:?}) {after} s after the title starts");
    let spawned = std::thread::Builder::new().name("kelvaroq-crash-test".into()).spawn(move || {
        std::thread::sleep(Duration::from_secs_f64(after));
        tracing::warn!("crash test: now ({test:?})");
        run(test);
    });
    if let Err(e) = spawned {
        tracing::warn!("crash test: no thread to run it ({e})");
    }
}

fn run(test: Test) {
    use kelvaroq_hle::modules::graphics::d3d12x::crash_test as gpu;
    match test {
        Test::Panic => panic!("crash test: a panic asked for by KELVAROQ_CRASH_TEST"),
        Test::Exception => unsafe { std::arch::asm!("mov dword ptr [{0}], 0", in(reg) 0x10usize, options(nostack)) },
        Test::StackOverflow => {
            std::hint::black_box(deeper(0));
        }
        Test::Abort => {
            unsafe extern "C" {
                fn abort() -> !;
            }
            unsafe { abort() }
        }
        Test::DeviceRemoved => {
            if !gpu::remove_device_for_test() {
                tracing::warn!("crash test: no host device to remove");
            }
        }
        Test::Hang => gpu::stall_submissions_for_test(),
        Test::OutOfMemory => gpu::out_of_memory_for_test(64 << 20),
        Test::Pagefile => {
            let e = std::io::Error::from_raw_os_error(1455);
            panic!("crash test: a commit failure asked for by KELVAROQ_CRASH_TEST: {e}");
        }
    }
}

#[inline(never)]
fn deeper(depth: u64) -> u64 {
    let mut room = [0u8; 4096];
    room[(depth % 4096) as usize] = depth as u8;
    let room = std::hint::black_box(room);
    if depth == u64::MAX {
        return 0;
    }
    deeper(depth + 1) + u64::from(room[0])
}
