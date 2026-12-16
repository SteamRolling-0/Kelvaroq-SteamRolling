use std::sync::{LazyLock, OnceLock};

pub static WIDE: LazyLock<bool> =
    LazyLock::new(|| std::env::var_os("KELVAROQ_VRAM_WIDE_LIMITS").is_none_or(|v| v != "0"));

static HEADROOM: LazyLock<bool> = LazyLock::new(|| {
    let on = headroom_on(std::env::var("KELVAROQ_VRAM_AUTO_HEADROOM").ok().as_deref());
    tracing::info!(
        on,
        "card memory: large-card headroom on by default (KELVAROQ_VRAM_AUTO_HEADROOM=0 turns it off)"
    );
    on
});

fn headroom_on(value: Option<&str>) -> bool {
    !matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("0" | "off")
    )
}

pub const LEGACY: [u64; 14] = [
    0, 4096, 5120, 6144, 7168, 8192, 9216, 10240, 11264, 12288, 13312, 14336, 15360, 16384,
];

pub fn accepts(mib: u64, wide: bool) -> bool {
    if wide {
        mib == 0 || (2048..=i32::MAX as u64).contains(&mib)
    } else {
        LEGACY.contains(&mib)
    }
}

#[cfg(feature = "menu-captures")]
thread_local! {
    pub static CAPTURE: std::cell::Cell<Option<(u64, u64)>> = const { std::cell::Cell::new(None) };
}

fn capacity() -> u64 {
    #[cfg(feature = "menu-captures")]
    if let Some((bytes, _)) = CAPTURE.get() {
        return bytes;
    }
    static BYTES: OnceLock<u64> = OnceLock::new();
    if crate::host::made().is_none() {
        return 0;
    }
    let bytes = *BYTES.get_or_init(crate::host::dedicated_memory);
    match crate::memory::ballast::emulated() {
        0 => bytes,
        emulated => bytes.min(emulated),
    }
}

fn steps(dedicated_mib: u64, wide: bool) -> Vec<u64> {
    if !wide {
        return LEGACY.to_vec();
    }
    let gib = dedicated_mib.min(i32::MAX as u64) / 1024;
    let mut list: Vec<_> = LEGACY.into_iter().filter(|&n| n <= dedicated_mib).collect();
    list.extend((18..=gib).step_by(2).map(|n| n * 1024));
    list
}

fn step(list: &[u64], saved: u64, direction: i32) -> u64 {
    let index = match list.binary_search(&saved) {
        Ok(i) => i as i32 + direction,
        Err(i) => i as i32 - i32::from(direction < 0),
    };
    list[index.rem_euclid(list.len() as i32) as usize]
}

pub fn menu_steps() -> Vec<u64> {
    let dedicated = if *WIDE { capacity() >> 20 } else { 0 };
    steps(dedicated, *WIDE)
}

pub fn next_mib(saved: u64, direction: i32) -> u64 {
    step(&menu_steps(), saved, direction)
}

fn working_target(budget: u64, dedicated: u64, automatic: bool) -> u64 {
    if automatic && dedicated >= (20 << 30) {
        budget.saturating_sub((budget / 12).max(2 << 30))
    } else {
        super::rules::target(budget)
    }
}

pub(super) fn target(budget: u64) -> u64 {
    if !*HEADROOM {
        return super::rules::target(budget);
    }
    working_target(budget, capacity(), super::requested() == 0)
}

pub fn applied_mib() -> Option<(u64, u64)> {
    #[cfg(feature = "menu-captures")]
    let sample = CAPTURE.get().map(|(_, budget)| budget);
    #[cfg(not(feature = "menu-captures"))]
    let sample = None;
    let budget = sample.or_else(|| super::last_budget().map(|(bytes, _)| bytes))?;
    Some((budget >> 20, target(budget) >> 20))
}
