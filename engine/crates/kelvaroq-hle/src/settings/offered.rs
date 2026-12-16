// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_gpu::presentation::{antilag, framegen::xefg, upscale, upscale::ffx::Fsr4};
use serde_json::{Value, json};

fn entry(asked: bool, reason: Option<&str>, version: Option<String>) -> Value {
    if !asked {
        return json!({ "available": null, "reason": null, "reason_id": "not_asked", "version": null });
    }
    json!({
        "available": reason.is_none(),
        "reason": reason,
        "reason_id": null,
        "version": if reason.is_none() { version } else { None },
    })
}

pub(super) fn upscalers(card: bool) -> Value {
    use upscale::dlss::{self, DLSS, FSR, XESS};
    let asked = card && !dlss::native_at_start();
    json!({
        "dlss": entry(asked, dlss::unavailable(DLSS), dlss::model_version()),
        "fsr": with_fsr4(
            entry(asked, dlss::unavailable(FSR), upscale::fsr::version()),
            asked.then(upscale::fsr::fsr4).as_ref()
        ),
        "xess": entry(asked, dlss::unavailable(XESS), upscale::xess::version()),
    })
}

fn with_fsr4(mut fsr: Value, fsr4: Option<&Fsr4>) -> Value {
    if let Some(o) = fsr.as_object_mut() {
        o.insert(
            "fsr4".into(),
            json!({
                "offered": fsr4.is_some_and(|f| f.offered),
                "served": fsr4.and_then(|f| f.served.clone()),
                "reason_id": fsr4.and_then(|f| f.reason_id),
            }),
        );
    }
    fsr
}

pub(super) fn anti_lag(card: bool) -> Value {
    if !card {
        return entry(false, None, None);
    }
    sdk_sample(antilag::state(), antilag::unavailable(), antilag::reporting())
}

fn sdk_sample(state: Option<antilag::State>, reason: Option<&str>, report: bool) -> Value {
    let probed = state != Some(antilag::State::Bypassed) && (state.is_some() || reason.is_some());
    let mut result = entry(probed, reason, None);
    if report && let Some(sample) = state {
        result["state"] = json!(sample.word());
    }
    result
}

pub(super) fn low_latency(card: bool) -> Value {
    use kelvaroq_gpu::presentation::low_latency::{self, Row};
    let row = card.then(low_latency::row).flatten();
    let unarmed = match row {
        Some(Row::AntiLag) => low_latency::anti_lag_armed().err(),
        Some(Row::Xell) => low_latency::xell_armed().err(),
        _ => None,
    };
    let reason = (row == Some(Row::Xell)).then(low_latency::xell_unavailable).flatten();
    low_latency_value(low_latency::one_row(), row, unarmed, reason)
}

fn low_latency_value(
    one_row: bool,
    row: Option<kelvaroq_gpu::presentation::low_latency::Row>,
    unarmed: Option<kelvaroq_gpu::presentation::low_latency::Unarmed>,
    reason: Option<&str>,
) -> Value {
    use kelvaroq_gpu::presentation::low_latency::{Row, Unarmed, assignment};
    json!({
        "one_row": one_row,
        "row": row.map(|r| match r {
            Row::Reflex => "reflex",
            Row::AntiLag => "anti_lag",
            Row::Xell => "xell",
        }),
        "armed": row.map(|_| unarmed.is_none()),
        "unarmed": unarmed.map(assignment),
        "on_request": unarmed.map(|u| matches!(u, Unarmed::OnRequest(_))),
        "reason": reason,
    })
}

pub(super) fn xess_generation() -> Value {
    let most = xefg::offered();
    let why = xefg::unavailable();
    let mut e = entry(most.is_some() || why.is_some(), why, xefg::version());
    if let Some(o) = e.as_object_mut() {
        o.insert(
            "most".into(),
            most.filter(|_| why.is_none())
                .map_or(Value::Null, |n| json!(format!("{}x", n + 1))),
        );
    }
    e
}
