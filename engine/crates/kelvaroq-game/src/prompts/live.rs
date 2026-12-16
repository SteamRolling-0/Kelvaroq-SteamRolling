use kelvaroq_formats::ui_movie::{Still, UiMovie};

use super::keys::{Glyphs, Keycaps};
use super::{NotDrawn, Redrawn, icon_sheet, keyboard_copy, playstation_copy};

const CLASS: &str = "kelvaroq.ui.PromptLayers";
const SCRIPT: &[u8] = include_bytes!("live/PromptLayers.abc");

pub(super) fn movie(
    bytes: &[u8],
    caps: &Keycaps,
    glyphs: fn() -> Option<Box<dyn Glyphs>>,
    rule: Still,
) -> Result<Redrawn, NotDrawn> {
    let source = icon_sheet(bytes)?;
    let ids: Vec<_> = source.icons.iter().map(|icon| icon.clip).collect();
    let keys = keyboard_copy(bytes, caps, glyphs)?;
    let pad = playstation_copy(bytes)?;
    let keyboard = UiMovie::open(&keys.bytes).map_err(|_| NotDrawn::Untraceable)?;
    let pad = UiMovie::open(&pad.bytes).map_err(|_| NotDrawn::Untraceable)?;
    let (bytes, icons) = source
        .movie
        .with_layers(&ids, &keyboard, &pad, CLASS, SCRIPT, rule)
        .map_err(NotDrawn::Unlayered)?;
    Ok(Redrawn {
        bytes,
        icons,
        font: keys.font,
    })
}
