use super::{File, ShaderKind, checked};
use crate::pipeline::translator::shadow_tiles;
use std::path::Path;
use std::sync::OnceLock;

const FULL: &str = "07c93bfb77fecebb";
const FULLRES: &str = "4e816e1ef600ddcf";

fn kernels(linear: bool) -> [(&'static str, &'static [u8]); 2] {
    [
        (
            FULL,
            if linear {
                include_bytes!(concat!(env!("OUT_DIR"), "/full.dxil")).as_slice()
            } else {
                include_bytes!(concat!(env!("OUT_DIR"), "/full_legacy.dxil")).as_slice()
            },
        ),
        (
            FULLRES,
            include_bytes!(concat!(env!("OUT_DIR"), "/fullres.dxil")),
        ),
    ]
}

fn alternate(hash: &str, bytes: &[u8], installed: Option<&File>) -> Result<File, String> {
    let name = format!("embedded/{hash}.compute.dxil");
    let mut file = checked(
        Path::new(&name),
        bytes.to_vec(),
        "compute",
        ShaderKind::Compute,
    )?;
    let base = installed.ok_or("missing ray pass")?;
    if base.views.is_empty() || (hash == FULL && (!base.heap || base.interface.is_none())) {
        return Err("missing structure declarations".to_owned());
    }
    file.views.clone_from(&base.views);
    file.heap = base.heap;
    file.interface.clone_from(&base.interface);
    Ok(file)
}

pub(super) fn select(hash: &str, stage: &str, installed: Option<&File>) -> Option<&'static File> {
    if stage != "compute" || !shadow_tiles::enabled() {
        return None;
    }
    static FILES: [OnceLock<Option<File>>; 2] = [const { OnceLock::new() }; 2];
    let forms = kernels(kelvaroq_shader::shadow_atlas::enabled());
    let index = forms.iter().position(|&(h, _)| h == hash)?;
    FILES[index]
        .get_or_init(|| {
            alternate(hash, forms[index].1, installed)
                .map_err(|why| {
                    tracing::warn!(hash, %why, "whole-tile kernel unavailable");
                })
                .ok()
        })
        .as_ref()
}

pub(in crate::pipeline) fn feed_context(h: &mut blake3::Hasher) {
    if shadow_tiles::enabled() {
        for (hash, bytes) in kernels(kelvaroq_shader::shadow_atlas::enabled()) {
            if !bytes.is_empty() {
                h.update(hash.as_bytes());
                h.update(blake3::hash(bytes).as_bytes());
            }
        }
    }
}
