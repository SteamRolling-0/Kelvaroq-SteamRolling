use super::{KEPT_RECENT, Store};
use std::sync::OnceLock;
use std::time::Duration;

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = cap_on(std::env::var("KELVAROQ_MIP_KEPT_CAP").ok().as_deref());
        tracing::info!(
            on,
            "mip store: the kept mip textures held to a twenty-fourth of the card's target, 128 to 512 MB, \
             whatever the card's size; one let go less than 10 s ago stays while the use is under the \
             budget (KELVAROQ_MIP_KEPT_CAP: on unless 0)"
        );
        on
    })
}

fn cap_on(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub(super) const KEPT_LEAST: u64 = 128 << 20;
pub(super) const KEPT_MOST: u64 = 512 << 20;

pub(super) fn allowance(target: Option<u64>) -> u64 {
    target.map_or(0, |bytes| (bytes / 24).clamp(KEPT_LEAST, KEPT_MOST))
}

fn recent_held(age: Duration, under: bool) -> bool {
    under && age < KEPT_RECENT
}

impl Store {
    pub(super) fn limit_kept(&mut self) {
        if self.kept_target.is_none() {
            return;
        }
        let cap = allowance(self.kept_target);
        while self.kept_bytes > cap {
            let oldest = self.kept.first_key_value().and_then(|(_, name)| self.by_name.get(name));
            if oldest.is_some_and(|s| recent_held(s.kept_at.elapsed(), self.kept_under)) {
                break;
            }
            if self.drop_oldest(self.looked).is_none() {
                break;
            }
        }
    }
}
