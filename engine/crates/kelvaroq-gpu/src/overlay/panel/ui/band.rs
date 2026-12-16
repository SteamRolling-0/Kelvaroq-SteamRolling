use super::{DrawList, Inputs, MARGIN, Rect, compiling, displayed, rate, simple_metrics, warning};

const RATES: f32 = 288.0;
const GAP: f32 = 24.0;
const GRAPH: f32 = 212.0;
const METRICS: f32 = 232.0;
pub(super) const WIDTH: f32 = 32.0 + RATES + GRAPH + METRICS + 2.0 * GAP;

pub(in crate::overlay::panel) fn fits(size: [u32; 2], scale: f32) -> bool {
    size[0] as f32 >= (WIDTH + 2.0 * MARGIN) * scale
        && size[1] as f32 >= (232.0 + 2.0 * MARGIN) * scale
}

pub(super) fn body(
    out: &mut DrawList,
    i: &Inputs,
    x: f32,
    top: f32,
    width: f32,
    s: f32,
) -> (f32, Option<Rect>) {
    let (font, w) = (i.font, &*i.sample.words);
    let right = x + RATES * s;
    let base = rate(out, font, w, i, x, top, right, s);
    let left_end = displayed(out, font, w, i, x, base + 12.0 * s, right, s);
    let left_end = super::one_low::line(out, font, w, i.sample.pacing, x, left_end, RATES * s, s);
    let graph_x = right + GAP * s;
    let metrics_x = graph_x + (GRAPH + GAP) * s;
    let right_end = simple_metrics(out, i, metrics_x, top, METRICS * s, s);
    let bottom = left_end.max(right_end);
    let graph = Rect::new(graph_x, top, GRAPH * s, bottom - top);
    let mut end = bottom;
    if i.sample.pipelines[3] != 0
        || i.sample.warning.is_some()
        || i.sample.arc_limited
        || i.sample.rt_unavailable
    {
        let y = compiling(out, font, w, i, x, bottom + 14.0 * s, width, s);
        end = warning(out, font, w, i, x, y, width, s);
    }
    (end - top, Some(graph))
}
