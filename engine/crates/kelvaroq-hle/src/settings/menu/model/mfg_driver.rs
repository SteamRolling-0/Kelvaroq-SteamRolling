use super::{
    Opt, State, choice_reason, dlssfg, locale, multiplier_text, offer::Tier, tr, unlocker,
};
use crate::settings::MFG_DRIVER;
use kelvaroq_gpu::overlay::adapter;

pub(super) struct Limit {
    tier: Tier,
    ngx: u32,
    unlocked: bool,
    enabled: bool,
    driver: Option<&'static str>,
}

impl Limit {
    pub(super) fn current() -> Self {
        let tier = adapter::current().unwrap_or(Tier::Unknown);
        let ngx = dlssfg::ngx_most();
        let enabled = *MFG_DRIVER;
        let driver = if enabled && tier == Tier::Rtx50 && matches!(ngx, 1 | 2) {
            adapter::nvidia_driver()
        } else {
            None
        };
        Self {
            tier,
            ngx,
            unlocked: unlocker::loaded(),
            enabled,
            driver,
        }
    }

    pub(super) fn reason(&self, generated: u32, most: u32) -> Option<String> {
        if generated <= most {
            return None;
        }
        if self.tier == Tier::Rtx40 && most == 1 && !self.unlocked {
            return Some(format!(
                "{} {}",
                tr("fg.unlock_in_launcher"),
                tr("fg.unlocker_hint")
            ));
        }
        if !self.enabled || self.tier != Tier::Rtx50 || most != self.ngx || generated > 3 {
            return None;
        }
        let blocked = match self.ngx {
            1 => "×3/×4",
            2 => "×4",
            _ => return None,
        };
        let version = self
            .driver
            .map_or_else(|| "NVIDIA".to_owned(), |v| format!("NVIDIA {v}"));
        Some(locale::format(
            &tr("fg.mfg_driver"),
            &[&version, &format!("×{}", most + 1), blocked],
        ))
    }
}

pub(super) fn locked(
    s: &State,
    o: &Opt,
    indices: impl Iterator<Item = usize>,
    label: impl Fn(&str, &str) -> String,
) -> Vec<String> {
    let advice = if *MFG_DRIVER
        && matches!(dlssfg::ngx_most(), 1 | 2)
        && adapter::current() == Some(Tier::Rtx50)
    {
        let limit = Limit::current();
        limit.reason(3, limit.ngx)
    } else {
        None
    };
    let mut shown = false;
    indices
        .filter_map(|k| {
            let why = choice_reason(s, o, k)?;
            if Some(&why) == advice.as_ref() {
                if shown {
                    return None;
                }
                shown = true;
                return Some(why);
            }
            Some(label(&multiplier_text(o.def.choices[k].text), &why))
        })
        .collect()
}
