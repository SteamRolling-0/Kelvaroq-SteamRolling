// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;
use windows::core::PCSTR;

pub(super) use super::containers::{Containers, Resolution};
use super::containers::{index_containers, resolve_once, short_hash};
use super::host::GraphicsState;
use super::{ContainerBytes, Shader};

pub(super) const FILE: &str = "created-pipelines.bin";
pub(super) const TAG: &[u8; 8] = b"VICPSOS1";
const CONTAINERS_FILE: &str = kelvaroq_core::store::CONTAINERS;
const SHADERS_LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(10);
pub(super) const QUADS_FILE: &str = "quad-pipelines.txt";

const STAGES: [&str; 8] = ["vertex", "pixel", "domain", "hull", "geometry", "compute", "amplification", "mesh"];

const INPUT_LAYOUT: u32 = 12;

pub(crate) struct Record {
    shaders: Vec<u8>,
    count: u8,
    state: Option<Vec<u8>>,
}

impl Record {
    pub(crate) fn new(stream: bool) -> Record {
        Record { shaders: Vec::new(), count: 0, state: stream.then(Vec::new) }
    }

    pub(crate) fn shader(&mut self, s: &Shader) {
        let (Some(stage), Ok(hash)) = (STAGES.iter().position(|&n| n == s.stage), u64::from_str_radix(&s.hash, 16))
        else {
            return;
        };
        self.shaders.push(stage as u8);
        self.shaders.extend_from_slice(&hash.to_le_bytes());
        self.count += 1;
    }

    /// # Safety
    /// `at` must point at a complete subobject of type `kind` spanning `size` bytes.
    pub(crate) unsafe fn subobject(&mut self, kind: u32, at: *const u8, size: usize) {
        let Some(state) = &mut self.state else { return };
        let mut data = Vec::new();
        if kind == INPUT_LAYOUT {
            unsafe {
                let layout = at.add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().read_unaligned();
                if layout.pInputElementDescs.is_null() {
                    return;
                }
                let elements = std::slice::from_raw_parts(layout.pInputElementDescs, layout.NumElements as usize);
                data.extend_from_slice(&layout.NumElements.to_le_bytes());
                for e in elements {
                    let name = CStr::from_ptr(e.SemanticName.0.cast()).to_bytes();
                    data.extend_from_slice(&(name.len() as u32).to_le_bytes());
                    data.extend_from_slice(name);
                    for field in [
                        e.SemanticIndex,
                        e.Format.0 as u32,
                        e.InputSlot,
                        e.AlignedByteOffset,
                        e.InputSlotClass.0 as u32,
                        e.InstanceDataStepRate,
                    ] {
                        data.extend_from_slice(&field.to_le_bytes());
                    }
                }
            }
        } else {
            data.extend_from_slice(unsafe { std::slice::from_raw_parts(at.add(4), size.saturating_sub(4)) });
        }
        state.extend_from_slice(&kind.to_le_bytes());
        state.extend_from_slice(&(data.len() as u32).to_le_bytes());
        state.extend_from_slice(&data);
    }

    pub(crate) fn state(&self) -> &[u8] {
        self.state.as_deref().unwrap_or_default()
    }

    fn body(&self) -> Vec<u8> {
        let mut body = vec![self.count];
        body.extend_from_slice(&self.shaders);
        body.push(u8::from(self.state.is_some()));
        body.extend_from_slice(self.state.as_deref().unwrap_or_default());
        body
    }
}

#[derive(Default)]
struct Noted {
    keys: HashSet<String>,
    fresh: Vec<(String, Vec<u8>)>,
    shaders: HashSet<String>,
    fresh_shaders: Vec<(String, ContainerBytes)>,
    quads: HashSet<String>,
    fresh_quads: Vec<String>,
}

static NOTED: Mutex<Option<Noted>> = Mutex::new(None);

pub(crate) fn note(key: &str, record: &Record, shaders: &[Arc<Shader>]) {
    if super::blobs::dir().is_none() {
        return;
    }
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = noted.get_or_insert_with(Noted::default);
    if noted.keys.insert(key.to_owned()) {
        super::prepare::created(key);
        let body = record.body();
        super::manifest::session::created(key, &body);
        noted.fresh.push((key.to_owned(), body));
        for s in shaders {
            if noted.shaders.insert(s.hash.clone()) {
                noted.fresh_shaders.push((s.hash.clone(), s.container.clone()));
            }
        }
    }
}

pub(super) fn noted_keys<R>(f: impl FnOnce(&HashSet<String>) -> R) -> R {
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    f(&noted.get_or_insert_with(Noted::default).keys)
}

pub(crate) fn note_quad_at_first_draw() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("KELVAROQ_QUAD_NOTE_KEPT").is_none_or(|v| v != "0"))
}

pub(crate) fn note_quad(key: &str) {
    if super::blobs::dir().is_none() {
        return;
    }
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = noted.get_or_insert_with(Noted::default);
    if noted.quads.insert(key.to_owned()) {
        noted.fresh_quads.push(key.to_owned());
    }
}

pub(crate) fn waiting() -> bool {
    NOTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .is_some_and(|n| !n.fresh.is_empty() || !n.fresh_shaders.is_empty() || !n.fresh_quads.is_empty())
}

struct ListIndex {
    keys: HashSet<String>,
    whole: u64,
    shaders: HashSet<String>,
    shaders_whole: u64,
    quads: HashSet<String>,
}

static LIST_INDEX: Mutex<Option<ListIndex>> = Mutex::new(None);

fn append(path: &Path, whole: u64, tag: &[u8; 8], bodies: &[(String, Vec<u8>)]) -> std::io::Result<u64> {
    let mut out = Vec::new();
    if whole == 0 {
        out.extend_from_slice(tag);
    }
    for (_, body) in bodies {
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
    }
    let mut file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
    file.set_len(whole)?;
    file.seek(SeekFrom::End(0))?;
    file.write_all(&out)?;
    file.sync_data()?;
    Ok(whole + out.len() as u64)
}

pub(crate) fn save() -> Option<std::io::Result<(usize, usize)>> {
    let dir = super::blobs::dir()?;
    let shaders_file = super::blobs::containers_file()?;
    let mut disk = LIST_INDEX.lock().unwrap_or_else(|e| e.into_inner());
    let (fresh, fresh_shaders, fresh_quads) = {
        let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
        let noted = noted.as_mut()?;
        (
            std::mem::take(&mut noted.fresh),
            std::mem::take(&mut noted.fresh_shaders),
            std::mem::take(&mut noted.fresh_quads),
        )
    };
    if fresh.is_empty() && fresh_shaders.is_empty() && fresh_quads.is_empty() {
        return None;
    }
    let disk = disk.get_or_insert_with(|| {
        let (records, whole) = parse(&std::fs::read(dir.join(FILE)).unwrap_or_default());
        ListIndex {
            keys: records.iter().map(Listed::key).collect(),
            whole,
            shaders: HashSet::new(),
            shaders_whole: 0,
            quads: quads(),
        }
    });
    let mut new_shaders: Vec<_> = fresh_shaders.into_iter().filter(|(hash, _)| !disk.shaders.contains(hash)).collect();
    let new: Vec<_> = fresh.into_iter().filter(|(key, _)| !disk.keys.contains(key)).collect();
    let new_quads: Vec<_> = fresh_quads.into_iter().filter(|key| !disk.quads.contains(key)).collect();
    let put_back = |new_shaders, new, new_quads: Vec<String>| {
        if let Some(noted) = NOTED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            noted.fresh_shaders.extend::<Vec<_>>(new_shaders);
            noted.fresh.extend::<Vec<_>>(new);
            noted.fresh_quads.extend(new_quads);
        }
    };
    if !new_shaders.is_empty()
        && let Err(e) = add_shaders(&shaders_file, disk, &mut new_shaders)
    {
        put_back(new_shaders, new, new_quads);
        return Some(Err(e));
    }
    if !new.is_empty() {
        match append(&dir.join(FILE), disk.whole, TAG, &new) {
            Ok(whole) => disk.whole = whole,
            Err(e) => {
                put_back(Vec::new(), new, new_quads);
                return Some(Err(e));
            }
        }
    }
    let count = new.len();
    disk.keys.extend(new.into_iter().map(|(key, _)| key));
    if !new_quads.is_empty() {
        let written = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(QUADS_FILE)).and_then(|mut file| {
            file.write_all(new_quads.iter().map(|key| format!("{key}\n")).collect::<String>().as_bytes())
        });
        match written {
            Ok(()) => disk.quads.extend(new_quads),
            Err(e) => {
                put_back(Vec::new(), Vec::new(), new_quads);
                return Some(Err(e));
            }
        }
    }
    Some(Ok((count, disk.keys.len())))
}

fn container_hash(container: &[u8]) -> String {
    short_hash(blake3::hash(container))
}

fn add_shaders(
    path: &Path,
    disk: &mut ListIndex,
    new: &mut Vec<(String, ContainerBytes)>,
) -> std::io::Result<()> {
    use kelvaroq_core::store;
    let _lock = store::Lock::take(&store::Lock::beside(path), SHADERS_LOCK_WAIT)?;
    let (from, bytes) = store::read_since(path, disk.shaders_whole)?;
    if from < disk.shaders_whole {
        disk.shaders.clear();
    }
    let (found, whole) = store::containers_in(&bytes, from);
    disk.shaders.extend(found.into_iter().map(container_hash));
    disk.shaders_whole = whole;
    new.retain(|(hash, _)| !disk.shaders.contains(hash));
    if new.is_empty() {
        return Ok(());
    }
    let bodies: Vec<&[u8]> = new
        .iter()
        .map(|(_, container)| container.as_ref())
        .collect();
    disk.shaders_whole = store::append_containers(path, disk.shaders_whole, &bodies)?;
    disk.shaders.extend(new.iter().map(|(hash, _)| hash.clone()));
    Ok(())
}

pub(super) fn containers() -> Containers {
    let began = std::time::Instant::now();
    let bytes = super::blobs::containers_file()
        .and_then(|path| std::fs::read(path).ok())
        .unwrap_or_default();
    let read = began.elapsed();
    let index = index_containers(&bytes, resolve_once());
    index.report_index(bytes.len(), read);
    index
}

pub(crate) fn quads() -> HashSet<String> {
    let Some(dir) = super::blobs::dir() else { return HashSet::new() };
    read_quads(dir).unwrap_or_default()
}

pub(super) fn read_quads(dir: &Path) -> std::io::Result<HashSet<String>> {
    match std::fs::read_to_string(dir.join(QUADS_FILE)) {
        Ok(listed) => Ok(listed.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HashSet::new()),
        Err(e) => Err(e),
    }
}

pub(crate) struct Listed {
    pub(crate) shaders: Vec<(&'static str, String)>,
    state: Option<Box<[u8]>>,
}

impl Listed {
    pub(crate) fn graphics(&self) -> Option<Arc<GraphicsState>> {
        let state = self.state.as_deref()?;
        Some(super::shared_state::share(state, || read_state(state)))
    }

    fn own_graphics(&self) -> Option<GraphicsState> {
        self.state.as_deref().map(read_state)
    }

    pub(crate) fn key(&self) -> String {
        let shaders = self.shaders.iter().map(|(stage, hash)| (*stage, hash.as_str()));
        super::make::key_of(shaders, self.own_graphics().as_ref())
    }
}

fn subobjects(state: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut at = Reader(state);
    std::iter::from_fn(move || {
        let kind = at.u32()?;
        let len = at.u32()? as usize;
        Some((kind, at.bytes(len)?))
    })
}

fn read_state(state: &[u8]) -> GraphicsState {
    let mut graphics = GraphicsState::default();
    for (kind, data) in subobjects(state) {
        if kind == INPUT_LAYOUT {
            let Some((names, elements)) = input_layout(data) else { continue };
            let layout =
                D3D12_INPUT_LAYOUT_DESC { pInputElementDescs: elements.as_ptr(), NumElements: elements.len() as u32 };
            let mut subobject = [0u64; 3];
            subobject[0] = u64::from(kind);
            unsafe {
                subobject.as_mut_ptr().cast::<u8>().add(8).cast::<D3D12_INPUT_LAYOUT_DESC>().write_unaligned(layout);
                graphics.read(kind, subobject.as_ptr().cast());
            }
            drop(names);
        } else {
            let mut subobject = [0u8; 4 + 336];
            subobject[..4].copy_from_slice(&kind.to_le_bytes());
            let len = data.len().min(336);
            subobject[4..4 + len].copy_from_slice(&data[..len]);
            unsafe { graphics.read(kind, subobject.as_ptr()) };
        }
    }
    graphics
}

fn input_layout(data: &[u8]) -> Option<(Vec<CString>, Vec<D3D12_INPUT_ELEMENT_DESC>)> {
    let mut at = Reader(data);
    let count = at.u32()?;
    let mut names = Vec::new();
    let mut fields = Vec::new();
    for _ in 0..count {
        let len = at.u32()? as usize;
        names.push(CString::new(at.bytes(len)?).ok()?);
        fields.push([at.u32()?, at.u32()?, at.u32()?, at.u32()?, at.u32()?, at.u32()?]);
    }
    let elements = names
        .iter()
        .zip(fields)
        .map(|(name, f)| D3D12_INPUT_ELEMENT_DESC {
            SemanticName: PCSTR(name.as_ptr().cast()),
            SemanticIndex: f[0],
            Format: DXGI_FORMAT(f[1] as i32),
            InputSlot: f[2],
            AlignedByteOffset: f[3],
            InputSlotClass: D3D12_INPUT_CLASSIFICATION(f[4] as i32),
            InstanceDataStepRate: f[5],
        })
        .collect();
    Some((names, elements))
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(taken)
    }

    fn u8(&mut self) -> Option<u8> {
        self.bytes(1).map(|b| b[0])
    }

    fn u32(&mut self) -> Option<u32> {
        self.bytes(4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes)
    }

    fn u64(&mut self) -> Option<u64> {
        self.bytes(8).and_then(|b| b.try_into().ok()).map(u64::from_le_bytes)
    }

    fn record(&mut self) -> Option<(usize, Listed)> {
        let len = self.u32()? as usize;
        Some((len, listed(self.bytes(len)?)?))
    }
}

pub(super) fn listed(body: &[u8]) -> Option<Listed> {
    let mut at = Reader(body);
    let mut shaders = Vec::new();
    for _ in 0..at.u8()? {
        let stage = *STAGES.get(usize::from(at.u8()?))?;
        shaders.push((stage, format!("{:016x}", at.u64()?)));
    }
    let state = match at.u8()? {
        0 => None,
        _ => {
            let state = at.0;
            while !at.0.is_empty() {
                at.u32()?;
                let len = at.u32()? as usize;
                at.bytes(len)?;
            }
            Some(state.into())
        }
    };
    Some(Listed { shaders, state })
}

fn parse(bytes: &[u8]) -> (Vec<Listed>, u64) {
    let mut records = Vec::new();
    if !bytes.starts_with(TAG) {
        return (records, 0);
    }
    let mut at = Reader(&bytes[TAG.len()..]);
    let mut whole = TAG.len();
    while let Some((len, record)) = at.record() {
        whole += 4 + len;
        records.push(record);
    }
    (records, whole as u64)
}

pub(crate) struct List {
    records: Vec<Listed>,
    _sharing: super::shared_state::Window<'static>,
}

impl std::ops::Deref for List {
    type Target = [Listed];

    fn deref(&self) -> &[Listed] {
        &self.records
    }
}

impl<'a> IntoIterator for &'a List {
    type Item = &'a Listed;
    type IntoIter = std::slice::Iter<'a, Listed>;

    fn into_iter(self) -> Self::IntoIter {
        self.records.iter()
    }
}

pub(crate) fn list() -> List {
    let sharing = super::shared_state::open();
    let records =
        super::blobs::dir().map(|dir| parse(&std::fs::read(dir.join(FILE)).unwrap_or_default()).0).unwrap_or_default();
    List { records, _sharing: sharing }
}

pub fn recorded_pipeline_count(dir: &Path) -> std::io::Result<usize> {
    let bytes = match std::fs::read(dir.join(FILE)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let Some(records) = bytes.strip_prefix(TAG) else { return Ok(0) };
    let mut at = Reader(records);
    Ok(std::iter::from_fn(|| at.record()).count())
}

pub(super) fn offline_list(dir: &Path) -> std::io::Result<Vec<Listed>> {
    let bytes = match std::fs::read(dir.join(FILE)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        other => other?,
    };
    let (list, whole) = parse(&bytes);
    if whole == 0 {
        return Err(std::io::Error::other("unrecognized saved pipeline list"));
    }
    if whole != bytes.len() as u64 {
        tracing::warn!(whole, "precompile: using complete records before an interrupted append");
    }
    Ok(list)
}

pub(super) fn variant_targets(list: &[Listed], quads: &HashSet<String>) -> HashSet<String> {
    list.iter().filter(|p| quads.contains(&p.key())).filter_map(|p| Some(p.own_graphics()?.target_set())).collect()
}

impl Listed {
    pub(super) fn shaders(
        &self,
        containers: &Containers,
        stats: &mut Resolution,
    ) -> Option<Vec<Arc<Shader>>> {
        containers.resolve(&self.shaders, stats)
    }
}

pub(super) fn list_stamp(dir: &Path) -> Option<String> {
    let shaders = super::blobs::containers_file().unwrap_or_else(|| dir.join(CONTAINERS_FILE));
    let mut stamp = String::new();
    for (file, path) in [(FILE, dir.join(FILE)), (CONTAINERS_FILE, shaders), (QUADS_FILE, dir.join(QUADS_FILE))] {
        let metadata = match std::fs::metadata(path) {
            Ok(m) => m,
            Err(e) if file == QUADS_FILE && e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        };
        use std::fmt::Write;
        write!(stamp, "{}:{} ", metadata.len(), metadata.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos()).ok()?;
    }
    Some(stamp)
}
