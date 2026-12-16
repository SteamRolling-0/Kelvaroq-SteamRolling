// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::{Arc, OnceLock, Weak};

use crate::device::object::This;
use crate::memory::alias_pool;
use crate::textures::resource::{self, HostTexture};

fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_READBACK_ALIAS").is_some_and(|s| s == "1"))
}

fn writer(reader: This) -> Option<(This, Arc<HostTexture>)> {
    if !resource::title_fills(reader) || resource::host_wrote(reader) {
        return None;
    }
    let source = resource::alias_of(reader).or_else(|| {
        let address = resource::address_of(reader);
        if address == 0 || !alias_pool::rules::copy_other_layout() {
            return None;
        }
        alias_pool::readback::writer(reader as usize, address).map(|object| object as This)
    })?;
    let copy = resource::readback_writer(source, reader)?;
    let desc = unsafe { copy.texture.GetDesc() };
    if copy.shape()[2] != 1 || !matches!(resource::element(desc.Format.0 as u32), Some((_, 1))) {
        return None;
    }
    Some((source, copy))
}

#[derive(Clone)]
pub(crate) struct Source {
    reader: usize,
    writer: Option<Weak<HostTexture>>,
}

impl Source {
    pub(super) fn for_item(reader: This) -> Option<(Self, Arc<HostTexture>)> {
        let mut source = Self {
            reader: reader as usize,
            writer: None,
        };
        if !resource::title_fills(reader) || resource::host_wrote(reader) {
            return Some((source, resource::host_copy(reader)?));
        }
        if !enabled() && !super::item::enabled() {
            return None;
        }
        let (_, copy) = writer(reader)?;
        if super::item::enabled() {
            tracing::info!(
                view = %resource::shape(reader),
                placed = resource::made_for_views(reader),
                shared = copy.shared(),
                selected = enabled(),
                fsr_output = ?super::origin::recent(&copy).output,
                "readback item alias candidate"
            );
        }
        source.writer = Some(Arc::downgrade(&copy));
        enabled().then_some((source, copy))
    }

    pub(crate) fn aliased(&self) -> bool {
        self.writer.is_some()
    }

    pub(crate) fn resolve(&self) -> Option<(This, Arc<HostTexture>)> {
        let reader = self.reader as This;
        let Some(expected) = &self.writer else {
            return Some((reader, resource::host_copy(reader)?));
        };
        let (source, copy) = writer(reader)?;
        expected
            .ptr_eq(&Arc::downgrade(&copy))
            .then_some((source, copy))
    }
}
