use super::{
    Block, DASH, DrawList, FAINT, Font, INK, Inputs, Rgba, Sample, Style, Upscaler, rates,
    unified_metrics,
};
use crate::device::console::Console;

pub(in crate::overlay) fn rate_text(
    st: &Sample,
    fps: f32,
    frame_ms: f32,
    displayed: f32,
) -> Option<String> {
    let w = &st.words;
    let r = rates(fps, displayed, st.generating.map(|(_, n)| n));
    let line = |value, ms, label: &str| {
        format!(
            "{} {} {label} · {} ms",
            w.number(value, 0),
            w.fps_unit,
            w.number(ms, 1)
        )
    };
    let headline = r.headline?;
    Some(
        if let Some(rendered) = r.generation.and_then(|g| g.rendered) {
            format!(
                "{} / {}",
                line(headline, r.headline_ms(frame_ms), &w.shown),
                line(rendered, frame_ms, &w.rendered)
            )
        } else {
            line(headline, frame_ms, &w.rendered)
        },
    )
}

pub(super) fn gpu_load(i: &Inputs) -> Option<f32> {
    let sensor = i.sample.gpu_busy.map(|v| v as f32);
    if unified_metrics() {
        sensor.filter(|&v| v <= 100.0)
    } else {
        sensor.or(i.per_second[2])
    }
}

pub(super) fn fit(
    out: &mut DrawList,
    font: &Font,
    style: Style,
    x: f32,
    base: f32,
    text: &str,
    room: f32,
    color: Rgba,
) -> f32 {
    if room <= 0.0 {
        return x;
    }
    let start = out.verts.len();
    let end = out.text(font, style, x, base, text, color, 0.0);
    let scale = (room / (end - x).max(1.0)).min(1.0);
    for v in &mut out.verts[start..] {
        v.pos[0] = x + (v.pos[0] - x) * scale;
    }
    x + (end - x) * scale
}

struct Configuration<'a> {
    profile: &'a str,
    output: String,
    render: String,
    dispatch: String,
    upscaler: String,
    generation: String,
}

fn resolution([w, h]: [u32; 2]) -> String {
    format!("{w}×{h}")
}

fn observed(st: &Sample, bench: bool, unified: bool) -> Configuration<'_> {
    let w = &st.words;
    let profile = &w.consoles[usize::from(st.console == Console::SeriesS)];
    let inactive = || {
        if st.scene || (bench && !unified) {
            w.off.clone()
        } else {
            DASH.to_string()
        }
    };
    use crate::overlay::upscaling::{Upscaling, View};
    let upscaler = match st.upscaling {
        Upscaling::Running(up, mode) => {
            let name = match up {
                Upscaler::Dlss => "DLSS",
                Upscaler::Fsr => "FSR",
                Upscaler::Xess => "XeSS",
            };
            if mode == 0 && up != Upscaler::Dlss && (unified || up == Upscaler::Fsr) {
                name.to_owned()
            } else {
                format!("{name} · {}", w.mode(mode))
            }
        }
        Upscaling::TitleAa => st.upscaling.label(w, if bench { View::Benchmark } else { View::Panel }, st.scene),
        Upscaling::Off => inactive(),
    };
    let generation = match st.generating {
        Some((generator, n)) if n > 0 => format!("{} {}×", generator.name(), n + 1),
        _ if unified && st.fg_suspended.is_some() => w.fg_suspended.clone(),
        _ => inactive(),
    };
    let (render, dispatch) = match st.render {
        Some(([rw, rh, ow, oh], moving)) => {
            let size = resolution([rw, rh]);
            let suffix = if moving && (unified || !bench) {
                format!(" · {}", w.dynamic)
            } else {
                String::new()
            };
            (
                format!("{size}{suffix}"),
                format!("{size} → {ow}×{oh}{suffix}"),
            )
        }
        None => (String::new(), String::new()),
    };
    Configuration {
        profile,
        output: st.output.map(resolution).unwrap_or_default(),
        render,
        dispatch,
        upscaler,
        generation,
    }
}

pub(super) fn configuration(out: &mut DrawList, b: &mut Block, st: &Sample, bench: bool) {
    let w = &st.words;
    let unified = unified_metrics();
    let fields = observed(st, bench, unified);
    let tone = |s: &str| {
        if s.is_empty() || s.starts_with(DASH) {
            FAINT
        } else {
            INK
        }
    };
    if unified || !bench {
        b.row(out, &w.game_output, &fields.output, tone(&fields.output));
    }
    b.row(out, &w.profile, fields.profile, INK);
    if !bench && let Some(mode) = st.reflex {
        b.row(out, &w.reflex, &w.reflex_levels[mode as usize], INK);
    }
    b.row(out, &w.upscaler, &fields.upscaler, tone(&fields.upscaler));
    b.row_fitting(
        out,
        &w.render,
        &[&fields.dispatch, &fields.render],
        tone(&fields.render),
    );
    b.row(
        out,
        &w.frame_generation,
        &fields.generation,
        tone(&fields.generation),
    );
    if unified || !bench {
        let [made, loaded, _, _] = st.pipelines;
        let count = if st.scene {
            (made + loaded).to_string()
        } else {
            DASH.to_string()
        };
        b.row(out, &w.pipelines, &count, tone(&count));
    }
}

pub(in crate::overlay) fn settings(st: &Sample, include_limit: bool) -> String {
    let f = observed(st, true, true);
    let w = &st.words;
    let rays = if !st.scene {
        "–"
    } else if st.rt_unavailable || crate::raytracing::structures::title_shadows_off() {
        &w.off
    } else {
        "DXR"
    };
    let mut parts = vec![
        f.profile.to_string(),
        format!("{} {}", w.upscaler, f.upscaler),
        format!("FG {}", f.generation),
        format!("RT {rays}"),
    ];
    if include_limit && let Some(limit) = st.limit {
        parts.push(format!("{} {}", w.limiter, w.limits[limit.index()]));
    }
    if !f.render.is_empty() {
        parts.push(format!("{} {}", w.render, f.render));
    }
    if !f.output.is_empty() {
        parts.push(format!("{} {}", w.game_output, f.output));
    }
    parts.join(" · ")
}
