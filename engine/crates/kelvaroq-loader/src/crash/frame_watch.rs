use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

static IMAGE: AtomicUsize = AtomicUsize::new(0);
const STOP: usize = 0x2279daa;
const LIMIT: usize = 0x2279b74;
const THREE_FRAMES: [u8; 9] = [0x83, 0xf9, 3, 0x0f, 0x82, 0xc4, 1, 0, 0];
const EXIT: [u8; 12] = [
    0x3c, 1, 0x77, 5, 0xf6, 0xc3, 1, 0x74, 0x97, 0xcc, 0xeb, 0x94,
];

pub(crate) fn register(base: usize, hash: &blake3::Hash) {
    let value = std::env::var_os("KELVAROQ_FRAME_WATCH_RESUME");
    let image = crate::report::assertions::selected(base, hash, value.as_deref());
    IMAGE.store(image, Ordering::Release);
}

pub(crate) fn forget(base: usize) {
    let _ = IMAGE.compare_exchange(base, 0, Ordering::AcqRel, Ordering::Acquire);
}

fn matches_at<const N: usize>(address: usize, expected: &[u8; N]) -> bool {
    let mut bytes = [0u8; N];
    let mut copied = 0;
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            address as *const _,
            bytes.as_mut_ptr().cast(),
            N,
            &mut copied,
        )
    };
    ok != 0 && copied == N && &bytes == expected
}

fn advance(base: usize, address: usize, rip: &mut u64) -> bool {
    if base == 0 || address.checked_sub(base) != Some(STOP) || *rip != address as u64 {
        return false;
    }
    if !matches_at(base + LIMIT, &THREE_FRAMES) || !matches_at(address - 9, &EXIT) {
        return false;
    }
    *rip += 1;
    true
}

pub(super) fn resume(address: usize, rip: &mut u64) -> bool {
    advance(IMAGE.load(Ordering::Acquire), address, rip)
}
