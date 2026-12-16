// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_shader::ResourceType;

use crate::device::object::This;
use crate::diag::refresh_asks::{Ask, Who};
use crate::host::HostList;
use crate::submission::descriptor::View;

#[cfg(feature = "diagnostics")]
use super::memo::{Asker, resolved_check};
use super::tables::Lasts;
use super::{CAST_USE, STORES};

#[derive(Clone, Copy)]
pub(super) enum Readiness {
    Read,
    Any,
    Held { writes: bool },
    Object,
    Texture,
}

impl Readiness {
    pub(super) fn lasts(self) -> Lasts {
        match self {
            Readiness::Read | Readiness::Any | Readiness::Texture => Lasts::Counts,
            Readiness::Held { .. } => Lasts::List,
            Readiness::Object => Lasts::Opening,
        }
    }
}

pub(super) fn answer_validity(steady: Option<Readiness>) -> Lasts {
    steady.map_or(Lasts::Counts, Readiness::lasts)
}

pub(super) fn readable(
    list: &HostList,
    kind: ResourceType,
    view: &View,
    staged: Option<&crate::submission::descriptor::stage::Taken>,
) -> Option<Readiness> {
    #[cfg(feature = "diagnostics")]
    use crate::submission::descriptor::host::drawstat;
    #[cfg(feature = "diagnostics")]
    let _timed = drawstat::span(drawstat::READABLE, drawstat::READABLE_T);
    crate::textures::events::retry::drawn(view);
    crate::textures::events::timing_picked(view);
    #[cfg(feature = "diagnostics")]
    crate::textures::events::picked(view);
    #[cfg(feature = "diagnostics")]
    if let View::Shader(resource, _) = view
        && crate::submission::descriptor::host::is_texture_view(view)
    {
        crate::textures::events::drawn_object(*resource as crate::device::object::This);
    }
    #[cfg(feature = "diagnostics")]
    let mut found = drawstat::OTHER;
    const UNORDERED_ACCESS: u32 = 0x8;
    if crate::submission::descriptor::stage::of_nothing(view) {
        #[cfg(feature = "diagnostics")]
        drawstat::add(found, 1);
        return Some(Readiness::Any);
    }
    let mut steady = None;
    let kept = staged.and_then(crate::submission::descriptor::stage::Taken::texture);
    #[cfg(feature = "diagnostics")]
    if let Some(kept) = kept {
        use crate::submission::descriptor::host::texture_check;
        drawstat::add(drawstat::TEXTURE_KEPT, 1);
        texture_check::compare(view, kept);
    }
    let fresh_placed;
    let placed = match kept {
        Some(kept) => kept.placed.as_ref(),
        None => {
            fresh_placed = crate::submission::descriptor::host::placed_texture(view);
            fresh_placed.as_ref()
        }
    };
    let view = placed.unwrap_or(view);
    let fresh;
    let copy = match staged.and_then(crate::submission::descriptor::stage::Taken::answer) {
        Some((resolved, _stamp, _range)) => {
            #[cfg(feature = "diagnostics")]
            {
                drawstat::add(drawstat::RESOLVED_STAGED, 1);
                let (shadow, address, len) = resolved;
                let now = crate::submission::descriptor::host::buffer_copy(view);
                resolved_check::compare(
                    Asker::TableView.words(),
                    "the staged view",
                    address,
                    len,
                    _stamp,
                    Some(_range),
                    Some((shadow, address, len)),
                    now.as_ref().map(|(s, a, l)| (&**s, *a, *l)),
                );
            }
            resolved.0.used_again();
            Some(resolved)
        }
        None if kept.is_some() => None,
        None => {
            #[cfg(feature = "diagnostics")]
            if crate::submission::descriptor::host::buffer_range(view).is_some_and(|r| r.1 > 0) {
                drawstat::add(drawstat::FINDS + Asker::TableView as usize, 1);
            }
            fresh = crate::submission::descriptor::host::buffer_copy(view);
            fresh.as_ref().map(|(copy, address, len)| (&**copy, *address, *len))
        }
    };
    if let Some((shadow, address, len)) = copy {
        crate::memory::census_paths::bound(shadow, address, len);
        let who = match kind {
            ResourceType::Srv => Who::TableSrv,
            ResourceType::Uav => Who::TableUav,
            ResourceType::Cbv => Who::TableCbv,
            _ => Who::TableOther,
        };
        let declared = kind == ResourceType::Uav && !shadow.writes_stay();
        if shadow.only_held() {
            let _first = shadow.owned_use(list, address, len, Ask::sized(who, len));
            steady = match (shadow.uploaded(), declared) {
                (_, true) => None,
                (true, false) => Some(Readiness::Object),
                (false, false) => Some(Readiness::Held { writes: shadow.writes_stay() }),
            };
            #[cfg(feature = "diagnostics")]
            {
                found = drawstat::BUFFER_OWNED;
                drawstat::add(if _first { drawstat::OWNED_FIRST } else { drawstat::OWNED_AGAIN }, 1);
                drawstat::add(drawstat::OWNED_OBJECT, u64::from(matches!(steady, Some(Readiness::Object))));
            }
        } else {
            shadow.refresh(list, address, len, Ask::sized(who, len));
            if !declared {
                steady = Some(Readiness::Read);
            }
            #[cfg(feature = "diagnostics")]
            {
                found = drawstat::BUFFER_REFRESH;
                drawstat::add(drawstat::REFRESHES, 1);
            }
        }
        #[cfg(feature = "diagnostics")]
        drawstat::add(drawstat::UNORDERED_DECLARED, u64::from(declared));
        if kind == ResourceType::Uav {
            if STORES.get() {
                shadow.gpu_writes(list, address, len);
            } else {
                #[cfg(feature = "diagnostics")]
                {
                    crate::diag::copy_counts::add(crate::diag::copy_counts::C::GpuWritesLeftOut, 1);
                    crate::diag::copy_counts::add(crate::diag::copy_counts::C::GpuWritesLeftOutBytes, len);
                }
            }
        }
    }
    #[cfg(feature = "diagnostics")]
    if found == drawstat::OTHER && view.is_buffer() {
        found = drawstat::BUFFER_NONE;
    }
    let mut asked = None;
    match (view, kind) {
        (View::Shader(resource, _), ResourceType::Srv) => {
            #[cfg(feature = "diagnostics")]
            if found == drawstat::OTHER {
                found = drawstat::TEXTURE;
            }
            let this = *resource as This;
            let side = match kept {
                Some(kept) => &kept.side,
                None => &*asked.insert(crate::submission::descriptor::host::TextureSide::of(view, placed.is_some())),
            };
            list.hair_trace.view(view, side);
            #[cfg(feature = "diagnostics")]
            drawstat::add(drawstat::TEXTURE_RESOLVED, u64::from(side.copy.is_some()));
            let alias = side.alias.map(|source| source as This);
            let aliased = alias.is_some_and(|source| crate::textures::host_copies::alias(list, this, source));
            let read_through = side.copy.as_ref().is_some_and(|copy| copy.reads_through());
            let aliased = aliased
                || (read_through
                    && crate::memory::alias_pool::written_through(this as usize, crate::textures::resource::address_of(this))
                        .is_some_and(|writer| crate::textures::host_copies::read_through(list, this, writer as This)));
            #[cfg(feature = "diagnostics")]
            if !aliased
                && let Some(copy) = &side.copy
                && copy.title_written()
            {
                crate::textures::host_copies::used(this);
            }
            #[cfg(not(feature = "diagnostics"))]
            let _ = aliased;
            if let Some(copy) = &side.copy {
                let written_here = side.cast && CAST_USE.with_borrow_mut(|c| c.read(*resource));
                if !written_here {
                    const SHADER_READ: u32 = 0x40 | 0x80;
                    list.uses(this, copy, SHADER_READ);
                }
                const DEPTH_STENCIL: u32 = 0x2;
                if placed.is_none() && alias.is_none() && !read_through && copy.flags() & DEPTH_STENCIL == 0 {
                    steady = Some(Readiness::Texture);
                }
            }
            #[cfg(feature = "diagnostics")]
            if let Some(copy) = &side.copy {
                let d = unsafe { copy.texture.GetDesc() };
                crate::diag::tan_pool::record_texture_read(*resource as usize, &d);
                if d.Flags.0 & 7 == 0 {
                    tracing::trace!(
                        resource = format_args!("{resource:#x}"),
                        ?d,
                        "texture read: a shader reads a texture the title fills"
                    );
                }
            }
        }
        (View::Unordered(resource, _, _), ResourceType::Uav) => {
            #[cfg(feature = "diagnostics")]
            if found == drawstat::OTHER {
                found = drawstat::TEXTURE_UNORDERED;
            }
            #[cfg(feature = "diagnostics")]
            crate::diag::capture::track_dumped_target(*resource as This);
            let side = match kept {
                Some(kept) => &kept.side,
                None => &*asked.insert(crate::submission::descriptor::host::TextureSide::of(view, placed.is_some())),
            };
            list.hair_trace.view(view, side);
            #[cfg(feature = "diagnostics")]
            if let Some(copy) = &side.copy {
                drawstat::add(drawstat::TEXTURE_RESOLVED, 1);
                let d = unsafe { copy.texture.GetDesc() };
                crate::diag::tan_pool::record_texture_write(*resource as usize, &d);
            }
            if let Some(copy) = &side.copy {
                list.uses(*resource as This, copy, UNORDERED_ACCESS);
                match &side.twin {
                    Some(twin) => list.holds_twin(twin),
                    None => CAST_USE.with_borrow_mut(|c| c.wrote(*resource)),
                }
            }
        }
        _ => {}
    }
    #[cfg(feature = "diagnostics")]
    drawstat::add(found, 1);
    steady
}
