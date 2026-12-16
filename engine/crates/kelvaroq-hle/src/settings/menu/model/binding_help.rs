use super::tr;
use crate::modules::input::gameinput::driving;
use crate::settings::bindings::{self, Action};
use crate::settings::{locale, profile::Profile};
use std::ffi::OsStr;
use std::sync::LazyLock;

fn enabled(value: Option<&OsStr>) -> bool {
    value.is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("on"))
}

pub(super) fn for_action(action: Action, profile: &Profile) -> String {
    static ON: LazyLock<bool> =
        LazyLock::new(|| enabled(std::env::var_os("KELVAROQ_DRIVING_LS_HINT").as_deref()));
    help(
        action,
        profile,
        *ON && driving::installed(),
        bindings::at,
        tr,
    )
}

fn help(
    action: Action,
    profile: &Profile,
    driving_keys: bool,
    at: fn(u16) -> u8,
    text: impl Fn(&str) -> String,
) -> String {
    let group = format!("{:?}", action.group()).to_ascii_lowercase();
    let group = text(&format!("menu.group.{group}"));
    let edit = text("menu.keys.help");
    let generic = format!("{group} · {edit}");
    if action != Action::LeftStickClick || !driving_keys {
        return generic;
    }

    let vk = at(driving::HORN_PLACE);
    if vk == 0
        || [profile.hotkey, profile.cycle_key].contains(&vk)
        || Action::ALL
            .into_iter()
            .any(|a| a != action && profile.keys.keys(a).contains(&vk))
    {
        return generic;
    }
    let label = bindings::key_label(vk);
    let hint = locale::format(&text("menu.keys.driving_ls"), &[&label]);
    format!("{hint} {generic}")
}
