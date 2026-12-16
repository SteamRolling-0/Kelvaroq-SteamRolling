// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

#[cfg(feature = "diagnostics")]
use windows::Win32::Graphics::Direct3D12::D3D12_QUERY_TYPE_TIMESTAMP;

use super::HostList;
#[cfg(feature = "diagnostics")]
use super::STAMPS;
use crate::host::{dred_on, mesh_trail};

type MarkerNote = (String, Option<(u64, u64)>);

#[derive(Default)]
pub(in crate::host) struct MarkerNotes {
    entries: Vec<MarkerNote>,
    meshes: Vec<(usize, mesh_trail::Mesh)>,
}

impl std::ops::Deref for MarkerNotes {
    type Target = [MarkerNote];

    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}

impl MarkerNotes {
    pub(in crate::host) fn push(&mut self, note: MarkerNote, mesh: Option<mesh_trail::Mesh>) {
        if let Some(mesh) = mesh {
            self.meshes.push((self.entries.len(), mesh));
        }
        self.entries.push(note);
    }

    pub(in crate::host) fn mesh(&self, ordinal: usize) -> Option<&mesh_trail::Mesh> {
        let i = self.meshes.binary_search_by_key(&ordinal, |m| m.0).ok()?;
        Some(&self.meshes[i].1)
    }

    pub(in crate::host) fn clear(&mut self) {
        self.entries.clear();
        self.meshes.clear();
    }
}

impl HostList {
    #[cfg(feature = "diagnostics")]
    pub(crate) fn note_op(&self, what: impl FnOnce() -> String) {
        self.note(what, None, None);
    }

    #[cfg(feature = "diagnostics")]
    pub(crate) fn note_read(&self, what: impl FnOnce() -> String, range: (u64, u64)) {
        self.note(what, Some(range), None);
    }

    #[cfg(feature = "diagnostics")]
    fn note(
        &self,
        what: impl FnOnce() -> String,
        range: Option<(u64, u64)>,
        mesh: Option<mesh_trail::Mesh>,
    ) {
        if !dred_on() {
            crate::diag::capture::op(std::ptr::from_ref(self) as usize, what);
            return;
        }
        {
            let started = std::time::Instant::now();
            let at = self.notes.lock().unwrap_or_else(|e| e.into_inner()).len() as u32;
            if let Some((heap, _)) = self.stamps()
                && at < STAMPS - 1
            {
                unsafe { self.list.EndQuery(heap, D3D12_QUERY_TYPE_TIMESTAMP, at) };
            }
            let what = what();
            crate::diag::capture::op(std::ptr::from_ref(self) as usize, || what.clone());
            self.marker(what, range, mesh);
            crate::diag::copy_counts::add(
                crate::diag::copy_counts::C::NoteNs,
                started.elapsed().as_nanos() as u64,
            );
        }
    }

    #[cfg(not(feature = "diagnostics"))]
    pub(crate) fn note_program(&self, what: impl FnOnce() -> String) {
        if dred_on() {
            self.marker(what(), None, None);
        }
    }

    pub(crate) fn note_mesh(&self, what: impl FnOnce() -> String, mesh: Option<mesh_trail::Mesh>) {
        #[cfg(feature = "diagnostics")]
        self.note(what, None, mesh);
        #[cfg(not(feature = "diagnostics"))]
        if dred_on() {
            self.marker(what(), None, mesh);
        }
    }

    fn marker(&self, what: String, range: Option<(u64, u64)>, mesh: Option<mesh_trail::Mesh>) {
        self.list.marker(what.encode_utf16().chain([0]).collect());
        self.touch(super::touched::NOTES);
        self.notes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((what, range), mesh);
    }
}
