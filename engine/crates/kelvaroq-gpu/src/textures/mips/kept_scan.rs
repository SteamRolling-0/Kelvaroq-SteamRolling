use std::sync::OnceLock;

use windows::core::Interface;

use super::Store;

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = parse(std::env::var("KELVAROQ_MIP_SCAN_LEAN").ok().as_deref());
        tracing::info!(
            on,
            "mip handles: the passes over the kept textures and the handles read the heaps' pieces {} \
             (KELVAROQ_MIP_SCAN_LEAN{})",
            if on { "once a pass, the evacuation only the handles of the heap it empties" } else { "once a texture" },
            if on { "=0: once a texture, as before" } else { "=0" }
        );
        on
    })
}

fn parse(value: Option<&str>) -> bool {
    value.map(str::trim) != Some("0")
}

#[derive(Clone, Copy)]
pub(super) struct KeptPiece {
    pub(super) since: u64,
    pub(super) moment: u64,
    pub(super) recent: bool,
    pub(super) piece: Option<(usize, u64)>,
}

impl Store {
    pub(super) fn kept_pieces(&self) -> Vec<KeptPiece> {
        let now = std::time::Instant::now();
        let mut kept = Vec::with_capacity(self.kept.len());
        let mut textures = Vec::with_capacity(self.kept.len());
        for (&since, name) in &self.kept {
            let Some(s) = self.by_name.get(name) else { continue };
            kept.push(KeptPiece {
                since,
                moment: s.kept_moment,
                recent: now.saturating_duration_since(s.kept_at) < super::KEPT_RECENT,
                piece: None,
            });
            textures.push(s.hosted.made().map_or(0, |t| t.as_raw() as usize));
        }
        let pieces = crate::textures::heap::pieces_of(&textures);
        for ((k, texture), piece) in kept.iter_mut().zip(textures).zip(pieces) {
            if texture != 0 {
                k.piece = piece;
            }
        }
        kept
    }
}
