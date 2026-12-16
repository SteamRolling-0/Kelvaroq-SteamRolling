use super::{
    Aspect, Config, Layout, SCREEN_LINES, SCREEN_WIDTH_MAX, Shape, fit, imposed_output, larger,
    screen_output_size, shapes_match,
};
use std::sync::OnceLock;

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var("KELVAROQ_CHOSEN_SIZE")
            .as_deref()
            .map(str::trim)
            != Ok("0")
    })
}

fn supported([w, h]: [u32; 2]) -> bool {
    (720..=SCREEN_LINES).contains(&h)
        && (1280..=SCREEN_WIDTH_MAX).contains(&w)
        && w.is_multiple_of(8)
        && (w as u64) * 10 >= (h as u64) * 16
        && w * 9 <= h * 32
}

fn stage(shape: Shape, size: Option<[u32; 2]>, snap: bool) -> Option<[u32; 2]> {
    match shape {
        Shape::Own => None,
        Shape::Screen => screen_output_size(size?),
        Shape::Wide21 | Shape::Wide32 => shape.ratio().map(|r| imposed_output(r, size, snap)),
    }
}

fn resolve(
    config: &Config,
    shape: Shape,
    monitor: Option<[u32; 2]>,
    on: bool,
    snap: bool,
    lines_on: bool,
) -> Option<[u32; 2]> {
    if !on {
        return None;
    }
    let size = match config.size {
        Some(size) => size,
        None if config.lines.is_none() && config.shape.is_some() => {
            let native = monitor?;
            if !shapes_match(stage(shape, monitor, snap)?, native) {
                return None;
            }
            native
        }
        None => return None,
    };
    (supported(size) && (lines_on || stage(shape, Some(size), snap).is_none())).then_some(size)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    Default,
    Listed([u32; 2]),
    Wide { stage: [u32; 2], scene: [u32; 2] },
}

fn plan(
    config: &Config,
    shape: Shape,
    monitor: Option<[u32; 2]>,
    on: bool,
    snap: bool,
    lines_on: bool,
) -> Output {
    let size = resolve(config, shape, monitor, on, snap, lines_on);
    let Some(full) = stage(shape, size.or(monitor), snap) else {
        return size.map_or(Output::Default, Output::Listed);
    };
    let scene = match size {
        Some(size) => scene(full, size),
        None => super::lines_output(full, config.lines, lines_on),
    };
    Output::Wide { stage: full, scene }
}

pub fn output_for(shape: Shape) -> Output {
    let config = super::config();
    let monitor = (shape != Shape::Own).then(super::shape_monitor).flatten();
    if let Some(scene) = super::native_x::scene(&config, shape, monitor) {
        return super::native_x::centred(scene);
    }
    plan(
        &config,
        shape,
        monitor,
        enabled(),
        super::snap_wanted(),
        super::wide_lines_on(),
    )
}

pub(super) fn explicit(config: &Config) -> Option<[u32; 2]> {
    resolve(
        config,
        Shape::of_config(config),
        None,
        enabled(),
        super::snap_wanted(),
        super::wide_lines_on(),
    )
}

fn scene(full: [u32; 2], size: [u32; 2]) -> [u32; 2] {
    if shapes_match(full, size) {
        return size;
    }
    let [_, _, w, h] = fit(full, size);
    if h < 720 {
        return super::lines_output(full, Some(720), true);
    }
    [
        ((w + 4) / 8 * 8).min(size[0]),
        (h.div_ceil(2) * 2).min(size[1]),
    ]
}

pub(super) fn place(
    picture: [u32; 2],
    size: [u32; 2],
    client: [u32; 2],
    aspect: Aspect,
    fitted: bool,
) -> Layout {
    let same = shapes_match(size, client);
    let buffers = if same && (!fitted || !larger(size, client)) {
        size
    } else {
        client
    };
    let [x, y, w, h] = if same {
        [0, 0, buffers[0], buffers[1]]
    } else {
        fit(size, buffers)
    };
    let picture = if aspect == Aspect::Stretch || shapes_match(picture, size) {
        [x, y, w, h]
    } else {
        let [dx, dy, pw, ph] = fit(picture, [w, h]);
        [x + dx, y + dy, pw, ph]
    };
    Layout { buffers, picture }
}


#[cfg(test)]
mod tests {
    use super::{Output, plan, supported};
    use crate::presentation::display::{Config, Shape};

    #[test]
    fn supports_native_16_10_resolution() {
        assert!(supported([2560, 1600]));
        assert!(supported([1920, 1200]));
        assert!(!supported([1920, 1080]));
    }

    #[test]
    fn plans_native_16_10_screen_output_without_letterboxing() {
        let config = Config {
            size: Some([2560, 1600]),
            shape: Some(Shape::Screen),
            ..Config::default()
        };
        assert_eq!(
            plan(&config, Shape::Screen, None, true, true, true),
            Output::Wide {
                stage: [3456, 2160],
                scene: [2560, 1600],
            }
        );
    }
}
