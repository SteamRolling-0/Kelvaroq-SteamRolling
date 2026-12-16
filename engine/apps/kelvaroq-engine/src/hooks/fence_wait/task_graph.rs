use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Once, OnceLock};
use std::time::Instant;

use kelvaroq_game::task_graph::{CodeRange, TaskGraph, for_image};
use windows_sys::Win32::Foundation::{GetLastError, SetLastError};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;

mod pool;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Report,
    Demand,
    All,
}

impl Mode {
    fn parse(value: &str) -> Result<Option<Self>, &str> {
        match value.trim() {
            "" | "1" => Ok(Some(Self::Demand)),
            "report" => Ok(Some(Self::Report)),
            "all" => Ok(Some(Self::All)),
            "0" => Ok(None),
            other => Err(other),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Report => "report",
            Self::Demand => "1",
            Self::All => "all",
        }
    }
}

struct Binding {
    frame_return: usize,
    pools: usize,
    signal: unsafe extern "system" fn(usize, u32),
    mode: Mode,
}

static BINDING: OnceLock<Binding> = OnceLock::new();
static ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static FRAME_THREAD: AtomicU32 = AtomicU32::new(0);

fn ranges(table: &TaskGraph) -> impl Iterator<Item = CodeRange> {
    [table.finish, table.frame_call, table.signal]
        .into_iter()
        .chain(table.layout)
}

fn checked_install<'a>(
    digest: &str,
    read: impl Fn(CodeRange) -> &'a [u8],
    place: impl FnOnce(&TaskGraph) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let table = for_image(digest).ok_or_else(|| anyhow::anyhow!("unknown executable"))?;
    for range in ranges(table) {
        anyhow::ensure!(
            read(range) == range.bytes,
            "different code at title+{:#x}",
            range.rva
        );
    }
    place(table)
}

pub(super) fn install(hash: &str, base: usize) {
    let value = std::env::var("KELVAROQ_JOIN_WAKE").unwrap_or_default();
    let mode = match Mode::parse(&value) {
        Ok(Some(mode)) => mode,
        Ok(None) => {
            tracing::info!(
                "task graph: join wake off (KELVAROQ_JOIN_WAKE=0: the title's join alone, as before)"
            );
            return;
        }
        Err(other) => {
            tracing::warn!(
                "task graph: join wake off (KELVAROQ_JOIN_WAKE={other} is not 0, 1, report or all)"
            );
            return;
        }
    };
    let read = |r: CodeRange| unsafe {
        std::slice::from_raw_parts((base + r.rva) as *const u8, r.bytes.len())
    };
    let result = checked_install(hash, read, |table| {
        unsafe {
            kelvaroq_loader::detour(
                base + table.finish.rva,
                &table.finish.bytes[..5],
                &[],
                entry as *const () as usize,
                &ORIGINAL,
            )?;
            let binding = Binding {
                frame_return: base + table.frame_call.rva + table.frame_call.bytes.len(),
                pools: base + table.pools,
                signal: std::mem::transmute::<usize, unsafe extern "system" fn(usize, u32)>(
                    base + table.signal.rva,
                ),
                mode,
            };
            let _ = BINDING.set(binding);
            kelvaroq_hle::diag::guest_waits::enable();
        }
        Ok(())
    });
    match result {
        Ok(()) => tracing::info!(
            mode = mode.name(),
            "task graph: join wake placed (KELVAROQ_JOIN_WAKE=0: the title's join alone, as before)"
        ),
        Err(error) => {
            static WARNING: Once = Once::new();
            WARNING.call_once(|| tracing::warn!("task graph: join hook skipped ({error})"));
        }
    }
}

#[unsafe(naked)]
unsafe extern "system" fn entry(_graph: usize) -> usize {
    core::arch::naked_asm!("mov rdx, [rsp]", "jmp {join}", join = sym finish)
}

unsafe extern "system" fn finish(graph: usize, caller: usize) -> usize {
    let original: unsafe extern "system" fn(usize) -> usize =
        unsafe { std::mem::transmute(ORIGINAL.load(Ordering::Acquire)) };
    let run = || unsafe { original(graph) };
    let Some(binding) = BINDING.get() else {
        return run();
    };
    let tid = unsafe { GetCurrentThreadId() };
    if caller == binding.frame_return && FRAME_THREAD.load(Ordering::Relaxed) == 0 {
        let _ = FRAME_THREAD.compare_exchange(0, tid, Ordering::Relaxed, Ordering::Relaxed);
    }
    if tid != FRAME_THREAD.load(Ordering::Relaxed) {
        return run();
    }

    let start = Instant::now();
    let unfinished = || {
        unsafe { AtomicU32::from_ptr((graph + 0x48) as *mut u32) }.load(Ordering::Acquire) as i32
            > 0
    };
    let saved = unsafe { GetLastError() };
    let sample = pool::review(
        binding.mode,
        unfinished,
        |index| unsafe { pool::snapshot(binding.pools, index) },
        |index, target| unsafe { (binding.signal)(binding.pools + index * pool::STRIDE, target) },
    );
    unsafe { SetLastError(saved) };
    let result = run();
    kelvaroq_hle::diag::guest_waits::join(
        start.elapsed(),
        sample.queued,
        sample.stranded,
        sample.asked,
        sample.additional,
    );
    result
}
