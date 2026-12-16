use crate::memory::card_budget::{self, Source, pressure::WARN_BY_SOURCE};
use crate::presentation::framegen::offer::{self, Tier};
use std::sync::{LazyLock, OnceLock};

pub static ENABLED: LazyLock<bool> =
    LazyLock::new(|| std::env::var_os("KELVAROQ_OVERLAY_ADAPTER").is_none_or(|v| v != "0"));

pub fn current() -> Option<Tier> {
    crate::host::made().map(|_| offer::tier())
}

pub fn device_id() -> Option<u32> {
    crate::host::made()
        .map(|_| crate::host::device_id())
        .filter(|id| *id != 0)
}

pub fn nvidia_driver() -> Option<&'static str> {
    static DRIVER: OnceLock<Option<String>> = OnceLock::new();
    crate::host::made()?;
    DRIVER
        .get_or_init(|| {
            if crate::host::vendor() != 0x10de {
                return None;
            }
            crate::host::driver_version()
                .filter(|&v| v != 0)
                .map(nvidia_release)
        })
        .as_deref()
}

pub(super) fn nvidia_release(version: u64) -> String {
    let number = ((version >> 16) & 0xffff) % 10 * 10_000 + (version & 0xffff);
    format!("{}.{:02}", number / 100, number % 100)
}

pub fn limit_mib() -> Option<u64> {
    ceiling(
        crate::memory::card_budget::requested(),
        crate::memory::ballast::emulated(),
    )
}

fn ceiling(asked: u64, emulated: u64) -> Option<u64> {
    [asked, emulated]
        .into_iter()
        .filter(|n| *n != 0)
        .min()
        .map(|n| n >> 20)
}

pub fn budget_mib() -> Option<u64> {
    budget_details().map(|(mib, _)| mib)
}

pub fn budget_details() -> Option<(u64, Option<&'static str>)> {
    let (bytes, source) = card_budget::last_budget()?;
    let mib = bytes >> 20;
    (mib != 0).then(|| (mib, WARN_BY_SOURCE.then(|| source.label_key())))
}

impl Source {
    pub(crate) fn label_key(self) -> &'static str {
        match self {
            Self::Dxgi => "panel.vram.source.dxgi",
            Self::Launcher => "panel.vram.source.launcher",
            Self::Margin => "panel.vram.source.margin",
            Self::Physical => "panel.vram.source.physical",
        }
    }
}

pub fn nvidia(tier: Tier) -> bool {
    matches!(
        tier,
        Tier::Rtx20 | Tier::Rtx30 | Tier::Rtx40 | Tier::Rtx50 | Tier::OtherNvidia
    )
}
