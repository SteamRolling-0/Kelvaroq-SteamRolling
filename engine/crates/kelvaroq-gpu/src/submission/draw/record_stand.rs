// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::OsStr;
use std::sync::OnceLock;

fn requested(value: Option<&OsStr>) -> bool {
    value != Some(OsStr::new("0"))
}

pub(in crate::submission) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| requested(std::env::var_os("KELVAROQ_RECORD_STAND").as_deref()))
}

#[cfg(test)]
#[test]
fn record_stand_is_on_unless_turned_off() {
    assert!(requested(None));
    for v in ["1", "", "true", " 1", "1 ", "01"] {
        assert!(requested(Some(OsStr::new(v))));
    }
    assert!(!requested(Some(OsStr::new("0"))));
}
