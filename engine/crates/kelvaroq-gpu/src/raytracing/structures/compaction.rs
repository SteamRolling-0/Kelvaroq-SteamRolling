use std::sync::LazyLock;

static INHERIT: LazyLock<bool> = LazyLock::new(|| {
    std::env::var("KELVAROQ_RT_KEEP_COMPACTION").map_or(true, |s| s.trim() != "0")
});

pub(super) fn after_build(requested: bool, updating: bool, source_allows: bool) -> bool {
    requested || (*INHERIT && updating && source_allows)
}
