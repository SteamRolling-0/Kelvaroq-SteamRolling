use std::sync::LazyLock;

fn enabled(exported: bool, setting: Option<&str>) -> bool {
    exported && setting.map(str::trim) != Some("0")
}

pub(crate) fn active() -> bool {
    static ACTIVE: LazyLock<bool> = LazyLock::new(|| {
        let compat = unsafe { super::proc_address("ntdll.dll", c"wine_get_version") }.is_some();
        enabled(
            compat,
            std::env::var("KELVAROQ_WINE_COMPAT").ok().as_deref(),
        )
    });
    *ACTIVE
}

pub(crate) const NVIDIA: u32 = 0x10de;
