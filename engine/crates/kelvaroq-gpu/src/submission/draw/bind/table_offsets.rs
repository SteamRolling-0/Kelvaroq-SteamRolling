use std::sync::LazyLock;

pub(super) fn enabled() -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| std::env::var("KELVAROQ_BIND_TABLE_SEARCH").as_deref() != Ok("0"));
    *ON
}

pub(super) fn lookup(
    tables: &[(u8, u32)],
    slot: u8,
    table_root: bool,
    enabled: bool,
) -> Option<u32> {
    if enabled && tables.len() >= 8 {
        if !table_root {
            return None;
        }
        let at = tables.binary_search_by_key(&slot, |entry| entry.0).ok()?;
        return Some(tables[at].1);
    }
    tables
        .iter()
        .find(|entry| entry.0 == slot && table_root)
        .map(|entry| entry.1)
}
