// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::{ID3D12Resource, Interface, Pieces, pieces};

impl Pieces {
    fn mixed_size(&self, key: usize) -> Option<u64> {
        let &(heap, bytes) = self.by_texture.get(&key)?;
        if !self.kept_textures.contains(&key) || self.targets.contains(&heap) {
            return None;
        }
        let size = *self.sizes.get(&heap)?;
        let taken = *self.by_heap.get(&heap)?;
        let kept = *self.kept_by_heap.get(&heap)?;
        let active = taken.checked_sub(kept)?;
        (bytes > 0 && bytes <= kept && taken <= size && active >= size.div_ceil(2)).then_some(bytes)
    }
}

pub(in crate::textures) fn mixed_pieces() -> impl Fn(&ID3D12Resource) -> Option<u64> {
    let guard = pieces();
    move |texture| guard.as_ref()?.mixed_size(texture.as_raw() as usize)
}
