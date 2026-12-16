// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use kelvaroq_shader::{ResourceType, RootType};

use crate::device::object::This;
use crate::host::HostList;
use crate::submission::descriptor::View;

use super::{Root, State};

#[cfg(feature = "diagnostics")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum UavTarget {
    Range(u64, u64),
    Texture(usize),
}

#[cfg(feature = "diagnostics")]
impl UavTarget {
    fn overlaps(&self, other: &UavTarget) -> bool {
        match (self, other) {
            (UavTarget::Range(a, b), UavTarget::Range(c, d)) => a < d && c < b,
            (UavTarget::Texture(a), UavTarget::Texture(b)) => a == b,
            _ => false,
        }
    }
}

#[cfg(feature = "diagnostics")]
struct BoundUav {
    key: UavTarget,
    ordering: u64,
    stored: Option<u64>,
}

#[cfg(feature = "diagnostics")]
#[derive(Default)]
pub(super) struct Views {
    list: u64,
    bound: Vec<BoundUav>,
    indirect: bool,
    keys: Vec<UavTarget>,
}

#[cfg(feature = "diagnostics")]
impl crate::host::Reuse for Views {
    fn reuse(&mut self) {
        self.list = 0;
        self.bound.reuse();
        self.indirect = false;
        self.keys.reuse();
    }
}

impl State {
    #[cfg(feature = "diagnostics")]
    pub(super) fn note_views(&mut self, list: &HostList, compute: bool, indirect: Option<Option<(u64, u64)>>) {
        let (calls, ordering) = crate::submission::barriers::epochs(list);
        let id = list.id();
        let mut views = std::mem::take(&mut self.views);
        if views.list != id {
            views.bound.clear();
            views.indirect = false;
            views.list = id;
        }
        views.keys.clear();
        let stores = self.collect_uav_targets(compute, &mut views.keys);
        if let Some(record) = indirect {
            use crate::submission::barriers::Execution;
            let first = !std::mem::replace(&mut views.indirect, true);
            let e = match record {
                None => Execution::Clamped,
                Some((at, len)) => {
                    let r = UavTarget::Range(at, at.saturating_add(len.max(1)));
                    match views.bound.iter().filter(|b| b.key.overlaps(&r)).map(|b| b.ordering).max() {
                        Some(last) => Execution::Bound(last < ordering),
                        None => Execution::Elsewhere,
                    }
                }
            };
            crate::submission::barriers::execution(e, first);
        }
        if views.keys.iter().any(|k| views.bound.iter().any(|b| b.stored == Some(calls) && b.key.overlaps(k))) {
            crate::submission::barriers::unordered(indirect.is_some());
        }
        let Views { bound, keys, .. } = &mut views;
        for k in keys.iter() {
            match bound.iter_mut().find(|b| b.key == *k) {
                Some(b) => {
                    b.ordering = ordering;
                    if stores {
                        b.stored = Some(calls);
                    }
                }
                None => bound.push(BoundUav { key: *k, ordering, stored: stores.then_some(calls) }),
            }
        }
        self.views = views;
    }

    #[cfg(feature = "diagnostics")]
    pub(super) fn unordered_textures(&self, compute: bool) -> Vec<usize> {
        let mut keys = Vec::new();
        self.collect_uav_targets(compute, &mut keys);
        keys.into_iter()
            .filter_map(|k| match k {
                UavTarget::Texture(resource) => Some(resource),
                UavTarget::Range(..) => None,
            })
            .collect()
    }

    #[cfg(feature = "diagnostics")]
    fn collect_uav_targets(&self, compute: bool, keys: &mut Vec<UavTarget>) -> bool {
        let Some(p) = crate::pipeline::host_pipeline(self.pipeline as This) else {
            return false;
        };
        let roots = self.roots_ref(compute);
        let mut stores = false;
        for stage in &p.stages {
            let t = stage.translated();
            stores |= t.stores || t.stores_images;
            for &(slot, _) in &stage.root_uavs {
                if slot >= kelvaroq_shader::emit::sites::SLOT_RTAS {
                    continue;
                }
                if let Some(&Root::View(address, size)) = roots.get(usize::from(slot)) {
                    keys.push(UavTarget::Range(address, address.saturating_add(size.max(4))));
                }
            }
            for u in t.used.iter().filter(|u| u.root == RootType::Table && u.kind == ResourceType::Uav) {
                let Some(&Root::Table(table)) = roots.get(usize::from(u.slot)) else {
                    continue;
                };
                let Some(view) = crate::submission::descriptor::view(table + u64::from(u.table_offset_dwords) * 4) else {
                    continue;
                };
                let key = match (crate::submission::descriptor::host::buffer_range(&view), &view) {
                    (Some((at, len)), _) => UavTarget::Range(at, at.saturating_add(len.max(1))),
                    (None, View::Unordered(r, _, desc)) => match crate::textures::resource::buffer_bytes(*r as This) {
                        Some((base, size)) if desc.is_none() => {
                            UavTarget::Range(base as u64, (base as u64).saturating_add(size.max(1)))
                        }
                        _ => UavTarget::Texture(*r),
                    },
                    (None, View::Placed(true, _, desc)) => {
                        UavTarget::Texture((u64::from(desc[10]) | u64::from(desc[11]) << 32) as usize)
                    }
                    _ => continue,
                };
                keys.push(key);
            }
        }
        stores
    }
}
