use kelvaroq_formats::texture::{Dimension, Layout};

pub(super) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_VOLUME_MIPS").is_none_or(|v| v != "0"))
}

pub(super) fn active(layout: &Layout) -> bool {
    layout.desc.dimension == Dimension::Tex3d && enabled()
}

pub(super) fn groups(layout: &Layout, level: u32) -> u32 {
    if layout.desc.dimension != Dimension::Tex3d {
        layout.slices
    } else if enabled() {
        layout.count_depth_slices(level).div_ceil(layout.block[2])
    } else {
        1
    }
}

pub(super) fn planes(layout: &Layout, level: u32, group: u32) -> (u32, u32) {
    let step = layout.block[2];
    let z = group * step;
    (
        z,
        layout.count_depth_slices(level).saturating_sub(z).min(step),
    )
}

pub(super) fn span(layout: &Layout, level: u32, group: u32) -> (u64, u64) {
    let m = &layout.mips[level as usize];
    let start = u64::from(group) * layout.slice_size + m.offset;
    let extent = if m.tail.is_some() {
        layout.alignment
    } else {
        u64::from(m.pitch)
            * u64::from(m.rows)
            * u64::from(layout.desc.element_bytes)
            * u64::from(layout.block[2])
    };
    (start, start + extent)
}

pub(super) fn runs(layout: &Layout, first: u32) -> Vec<(u64, u64)> {
    (0..groups(layout, first))
        .map(|group| {
            let last = (first..layout.desc.mips)
                .rev()
                .find(|&level| group < groups(layout, level))
                .unwrap_or(first);
            let start = span(layout, last, group).0;
            let end = span(layout, first, group).1;
            (start, end - start)
        })
        .collect()
}
