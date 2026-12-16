// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use windows::Win32::Graphics::Direct3D12::ID3D12Resource;

use crate::device::object::This;
use crate::host::HostList;
use crate::submission::descriptor::View;

use super::{Root, State};

const TABLE_SLOT: usize = 1;
const IMAGE_ENTRIES: [u32; 2] = [22, 23];

const R32_UINT: u32 = 42;
const TEXTURE2D: u32 = 4;

impl State {
    pub(super) fn rayless_light(&mut self, list: &HostList, word: u32) {
        let mut images: Vec<ID3D12Resource> = Vec::with_capacity(IMAGE_ENTRIES.len());
        for entry in IMAGE_ENTRIES {
            match self.resolve_image(entry) {
                Ok(image) => {
                    if !images.contains(&image) {
                        images.push(image);
                    }
                }
                Err(why) => {
                    crate::raytracing::absent::light::left(why);
                    return;
                }
            }
        }
        if crate::raytracing::absent::light::record(list, &images, word) {
            self.after_foreign(list);
        }
    }

    fn resolve_image(&self, entry: u32) -> Result<ID3D12Resource, &'static str> {
        let Some(&Root::Table(table)) = self.roots_ref(true).get(TABLE_SLOT) else {
            return Err("no view table at the resolve's root parameter 1");
        };
        let at = table
            .checked_add(u64::from(entry) * 32)
            .ok_or("a table past the address space")?;
        let Some(View::Unordered(object, _, words)) = crate::submission::descriptor::view(at)
        else {
            return Err("the resolve's image entry is not an unordered view of a texture object");
        };
        if let Some(w) = words
            && (crate::textures::resource::pc_format(w[0]) != R32_UINT
                || w[1] != TEXTURE2D
                || w[2] != 0
                || w[3] != 0)
        {
            return Err("the resolve's image view is not R32_UINT, 2D, first mip and plane");
        }
        crate::textures::resource::host_copy_made(object as This)
            .map(|copy| copy.texture.clone())
            .ok_or("the resolve's image has no host texture")
    }
}
