use super::{Generation, abi, api_error};
use std::sync::LazyLock;

static MINIMAL: LazyLock<bool> = LazyLock::new(|| {
    std::env::var("KELVAROQ_STREAMLINE_MINIMAL")
        .ok()
        .is_none_or(|v| v.trim() != "0")
});

impl Generation {
    pub(super) fn active_count(&self, count: u32) -> bool {
        self.on && self.generated == count
    }
}

static KEEP: LazyLock<bool> =
    LazyLock::new(|| keep_by(std::env::var("KELVAROQ_STREAMLINE_KEEP").ok().as_deref()));

fn keep_by(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

pub(super) fn for_mode(mode: u32, generated: u32, size: [u32; 2]) -> abi::DlssgOptions {
    let hints = (!*MINIMAL).then(|| (super::buffers().unwrap_or_default(), size));
    options(mode, generated, hints, *KEEP)
}

fn options(
    mode: u32,
    generated: u32,
    hints: Option<(u32, [u32; 2])>,
    keep: bool,
) -> abi::DlssgOptions {
    let mut options = abi::DlssgOptions::new(mode);
    options.generated = generated.max(1);
    options.on_error = Some(api_error as abi::ErrorCallback);
    if keep {
        options.flags = abi::DLSSG_KEEP_WHEN_OFF;
    }
    if let Some((count, [width, height])) = hints {
        options.flags = abi::DLSSG_KEEP_WHEN_OFF;
        options.back_buffers = count;
        options.color_width = width;
        options.color_height = height;
    }
    options
}
