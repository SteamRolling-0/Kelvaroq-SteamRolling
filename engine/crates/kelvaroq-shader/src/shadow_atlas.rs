pub const SWITCH: &str = "KELVAROQ_SHADOW_ATLAS_ORDER";

pub fn enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| chosen(std::env::var(SWITCH).ok().as_deref()))
}

fn chosen(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_linear_layout_is_the_default() {
        assert!(super::chosen(None));
        assert!(super::chosen(Some("1")) && super::chosen(Some("")));
        assert!(!super::chosen(Some("0")) && !super::chosen(Some(" 0 ")));
    }
}
