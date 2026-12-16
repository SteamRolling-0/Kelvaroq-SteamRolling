// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, VecDeque};
use std::fs::OpenOptions;
use std::os::windows::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, OnceLock, RwLock};

use super::{OPT_BCPACK, OPT_MEMORY_SOURCE, OPT_ZLIB, Request};

pub(crate) fn check() -> bool {
    static CHECK: OnceLock<bool> = OnceLock::new();
    cfg!(feature = "diagnostics")
        && *CHECK.get_or_init(|| std::env::var_os("KELVAROQ_DSTORAGE_CACHE_CHECK").is_some_and(|v| v == "1"))
}

const MAGIC: &[u8; 16] = b"kvrq dstorage\0\0\0";
const FORMAT: u32 = 1;
const HEADER: u64 = 48;
const KEY: usize = 48;
const INDEX_ENTRY_LEN: usize = KEY + 8 + 4 + 4 + 4 + 4;
const DATA_MARKER: u32 = u32::from_le_bytes(*b"LDSR");
const DATA_HEAD_LEN: usize = 4 + 4 + KEY;
const WRITER_QUEUE_CAP: u64 = 256 << 20;
const FALLBACK_CAP_GB: u64 = 256;
const RESERVE_FLOOR: u64 = 10 << 30;
const BATCH_ENTRIES: usize = 32;
const BATCH_BYTES: u64 = 16 << 20;

const FILE_SHARE_READ: u32 = 1;
const FILE_SHARE_WRITE: u32 = 2;

const OFF: u8 = 0;
const LOADING: u8 = 1;
const READY: u8 = 2;
const FAILED: u8 = 3;
static STATE: AtomicU8 = AtomicU8::new(OFF);
static WRITER_OK: AtomicBool = AtomicBool::new(true);
static FULL: AtomicBool = AtomicBool::new(false);
static PENDING: AtomicU64 = AtomicU64::new(0);

static HITS: AtomicU64 = AtomicU64::new(0);
static BYTES_SERVED: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
static BAD: AtomicU64 = AtomicU64::new(0);
static MEMORY: AtomicU64 = AtomicU64::new(0);
static NOT_LOADED: AtomicU64 = AtomicU64::new(0);
static NO_FINGERPRINT: AtomicU64 = AtomicU64::new(0);
static STORED: AtomicU64 = AtomicU64::new(0);
static BYTES_WRITTEN: AtomicU64 = AtomicU64::new(0);
static ALREADY_INDEXED: AtomicU64 = AtomicU64::new(0);
static DROPPED: AtomicU64 = AtomicU64::new(0);
static CAP_DROPS: AtomicU64 = AtomicU64::new(0);
static CHECKED: AtomicU64 = AtomicU64::new(0);
static DIFFERENT: AtomicU64 = AtomicU64::new(0);
static ENTRIES: AtomicU64 = AtomicU64::new(0);
static DATA_SIZE: AtomicU64 = AtomicU64::new(0);

struct Store {
    data: PathBuf,
    cap: u64,
    index: RwLock<HashMap<u64, Loc>>,
    queue: Mutex<VecDeque<Entry>>,
    wake: Condvar,
    no_writer: AtomicBool,
}

impl Store {
    fn enqueue(&self, entry: Entry) -> bool {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if self.no_writer.load(Relaxed) {
            return false;
        }
        queue.push_back(entry);
        drop(queue);
        self.wake.notify_one();
        true
    }

    fn writer_gone(&self) -> usize {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        self.no_writer.store(true, Relaxed);
        let gone = queue.len();
        queue.clear();
        gone
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Loc {
    offset: u64,
    path_len: u32,
    len: u32,
    crc: u32,
}

impl Loc {
    fn next(files: &Files, path: &str, bytes: &[u8]) -> Loc {
        Loc::at(files.data_end, path, bytes)
    }

    fn at(offset: u64, path: &str, bytes: &[u8]) -> Loc {
        Loc {
            offset,
            path_len: path.len() as u32,
            len: bytes.len() as u32,
            crc: zlib_rs::crc32::crc32(0, bytes),
        }
    }

    fn stored_len(&self) -> u64 {
        (DATA_HEAD_LEN + self.path_len as usize + self.len as usize) as u64
    }
}

struct Entry {
    key: Key,
    path: Box<str>,
    bytes: Kept,
}

static DISK_CACHE: OnceLock<Store> = OnceLock::new();

pub(crate) fn open(dir: PathBuf) {
    let cap = std::env::var("KELVAROQ_DSTORAGE_CACHE_GB")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(FALLBACK_CAP_GB)
        << 30;
    let store = Store {
        data: dir.join("data.bin"),
        cap,
        index: RwLock::new(HashMap::new()),
        queue: Mutex::new(VecDeque::new()),
        wake: Condvar::new(),
        no_writer: AtomicBool::new(false),
    };
    if DISK_CACHE.set(store).is_err() {
        return;
    }
    STATE.store(LOADING, Relaxed);
    let started = std::thread::Builder::new()
        .name("dstorage store".into())
        .spawn(move || {
            let Some(store) = DISK_CACHE.get() else { return };
            match load(store, &dir, |dir| volume(dir, kelvaroq_core::bounded::on())) {
                Ok(files) => {
                    STATE.store(READY, Relaxed);
                    write(store, files);
                }
                Err(error) => {
                    STATE.store(FAILED, Relaxed);
                    let let_go = store.writer_gone();
                    tracing::warn!(dir = %dir.display(), %error, let_go, "dstorage store: cannot be opened; nothing is stored or served");
                }
            }
        });
    if started.is_err() {
        STATE.store(FAILED, Relaxed);
        if let Some(store) = DISK_CACHE.get() {
            store.writer_gone();
        }
    }
}

fn identity() -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    hash.update(&FORMAT.to_le_bytes());
    for part in kelvaroq_formats::bcpack::IDENTITY {
        hash.update(&(part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    *hash.finalize().as_bytes()
}

struct Files {
    data: std::fs::File,
    index: std::fs::File,
    data_end: u64,
    index_end: u64,
    cap: u64,
}

impl Files {
    fn fits(&self, len: u64) -> bool {
        self.fits_at(self.data_end, len)
    }

    fn fits_at(&self, at: u64, len: u64) -> bool {
        at.saturating_add(len) <= self.cap
    }
}

fn reserve(total: u64) -> u64 {
    RESERVE_FLOOR.max(total / 20)
}

fn held_cap(cap: u64, size: u64, space: Option<(u64, u64)>) -> u64 {
    let Some((free, total)) = space else { return cap };
    cap.min(size.saturating_add(free.saturating_sub(reserve(total)))).max(size)
}

fn volume(dir: &Path, on: bool) -> Option<(u64, u64)> {
    if !on {
        return None;
    }
    crate::modules::storage::local::host_space(dir)
}

fn cap_for(store: &Store, dir: &Path, size: u64, space: Option<(u64, u64)>) -> u64 {
    let cap = held_cap(store.cap, size, space);
    if cap < store.cap
        && let Some((free, total)) = space
    {
        tracing::info!(
            dir = %dir.display(),
            configured_gb = store.cap >> 30,
            held_gb = cap >> 30,
            free_gb = free >> 30,
            reserve_gb = reserve(total) >> 30,
            "dstorage store: cap held to the volume's free space less a reserve; past it, requests are \
             decoded and served without being stored (KELVAROQ_STORE_CLEAN, =0 off)"
        );
    }
    cap
}

fn seek_read_exact(file: &std::fs::File, mut out: &mut [u8], mut at: u64) -> std::io::Result<()> {
    while !out.is_empty() {
        match file.seek_read(out, at)? {
            0 => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            n => {
                out = &mut out[n..];
                at += n as u64;
            }
        }
    }
    Ok(())
}

fn seek_write_all(file: &std::fs::File, mut bytes: &[u8], mut at: u64) -> std::io::Result<()> {
    while !bytes.is_empty() {
        match file.seek_write(bytes, at)? {
            0 => return Err(std::io::ErrorKind::WriteZero.into()),
            n => {
                bytes = &bytes[n..];
                at += n as u64;
            }
        }
    }
    Ok(())
}

fn load(store: &Store, dir: &Path, space: impl Fn(&Path) -> Option<(u64, u64)>) -> std::io::Result<Files> {
    let open = |name: &str| {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(FILE_SHARE_READ)
            .open(dir.join(name))
    };
    let (data, index) = (open("data.bin")?, open("index.bin")?);
    let mut header = [0u8; HEADER as usize];
    header[..16].copy_from_slice(MAGIC);
    header[16..].copy_from_slice(&identity());
    let ours = |file: &std::fs::File| {
        let mut found = [0u8; HEADER as usize];
        seek_read_exact(file, &mut found, 0).is_ok() && found == header
    };
    if !(ours(&data) && ours(&index)) {
        let had = data.metadata()?.len();
        data.set_len(0)?;
        index.set_len(0)?;
        seek_write_all(&data, &header, 0)?;
        seek_write_all(&index, &header, 0)?;
        tracing::info!(
            dir = %dir.display(),
            emptied_mb = had >> 20,
            "dstorage store: new (another decoder, format or none before)"
        );
        return Ok(Files {
            data,
            index,
            data_end: HEADER,
            index_end: HEADER,
            cap: cap_for(store, dir, HEADER, space(dir)),
        });
    }
    let data_len = data.metadata()?.len();
    let index_len = index.metadata()?.len();
    let whole = (index_len - HEADER) as usize / INDEX_ENTRY_LEN;
    let mut records = vec![0u8; whole * INDEX_ENTRY_LEN];
    seek_read_exact(&index, &mut records, HEADER)?;
    let mut map = HashMap::with_capacity(whole);
    let (mut data_end, mut bad) = (HEADER, 0u64);
    for record in records.chunks_exact(INDEX_ENTRY_LEN) {
        let word = |at: usize| u32::from_le_bytes(record[at..at + 4].try_into().unwrap_or_default());
        let own = word(INDEX_ENTRY_LEN - 4);
        let loc = Loc {
            offset: u64::from_le_bytes(record[KEY..KEY + 8].try_into().unwrap_or_default()),
            path_len: word(KEY + 8),
            len: word(KEY + 12),
            crc: word(KEY + 16),
        };
        if zlib_rs::crc32::crc32(0, &record[..INDEX_ENTRY_LEN - 4]) != own
            || loc.offset < HEADER
            || loc.offset.saturating_add(loc.stored_len()) > data_len
        {
            bad += 1;
            continue;
        }
        let key = Key(record[..KEY].try_into().unwrap_or([0; KEY]));
        map.insert(key.hash(), loc);
        data_end = data_end.max(loc.offset + loc.stored_len());
    }
    let index_end = HEADER + (whole * INDEX_ENTRY_LEN) as u64;
    if index_len > index_end {
        index.set_len(index_end)?;
    }
    if data_len > data_end {
        data.set_len(data_end)?;
    }
    ENTRIES.store(map.len() as u64, Relaxed);
    DATA_SIZE.store(data_end, Relaxed);
    tracing::info!(
        dir = %dir.display(),
        entries = map.len(),
        mb = data_end >> 20,
        cap_gb = store.cap >> 30,
        bad_records = bad,
        torn_index_bytes = index_len - index_end,
        unindexed_data_bytes = data_len - data_end,
        "dstorage store: read"
    );
    *store.index.write().unwrap_or_else(|e| e.into_inner()) = map;
    Ok(Files {
        data,
        index,
        data_end,
        index_end,
        cap: cap_for(store, dir, data_end, space(dir)),
    })
}

fn batch_on(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

fn batching() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| batch_on(std::env::var("KELVAROQ_STORE_BATCH").ok().as_deref()))
}

fn write(store: &Store, mut files: Files) {
    let batched = batching();
    let most = if batched { BATCH_ENTRIES } else { 1 };
    let mut batch = Vec::with_capacity(most);
    loop {
        {
            let mut queue = store.queue.lock().unwrap_or_else(|e| e.into_inner());
            while queue.is_empty() {
                queue = store.wake.wait(queue).unwrap_or_else(|e| e.into_inner());
            }
            take_batch(&mut queue, most, BATCH_BYTES, &mut batch);
        }
        let stored = store_taken(store, &mut files, &batch, batched);
        batch.clear();
        if let Err(error) = stored {
            WRITER_OK.store(false, Relaxed);
            tracing::warn!(%error, "dstorage store: a write failed; nothing more is stored in this run");
            store.queue.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }
}

fn take_batch(queue: &mut VecDeque<Entry>, most: usize, budget: u64, batch: &mut Vec<Entry>) {
    let mut bytes = 0u64;
    while batch.len() < most {
        let Some(next) = queue.front() else { break };
        bytes = bytes.saturating_add(next.bytes.0.len() as u64);
        if !batch.is_empty() && bytes > budget {
            break;
        }
        batch.extend(queue.pop_front());
    }
}

fn store_taken(store: &Store, files: &mut Files, batch: &[Entry], batched: bool) -> std::io::Result<()> {
    if batched {
        store_batch(store, files, batch)
    } else {
        batch.iter().try_for_each(|entry| store_one(store, files, entry))
    }
}

fn store_one(store: &Store, files: &mut Files, entry: &Entry) -> std::io::Result<()> {
    let hash = entry.key.hash();
    if store.index.read().unwrap_or_else(|e| e.into_inner()).contains_key(&hash) {
        ALREADY_INDEXED.fetch_add(1, Relaxed);
        return Ok(());
    }
    let bytes = &entry.bytes.0;
    let loc = Loc::next(files, &entry.path, bytes);
    if !files.fits(loc.stored_len()) {
        past_cap(files.cap);
        return Ok(());
    }
    append(files, &entry.key, &entry.path, bytes, loc)?;
    publish(store, files, &[(hash, loc)]);
    Ok(())
}

fn store_batch(store: &Store, files: &mut Files, batch: &[Entry]) -> std::io::Result<()> {
    let looked_up: Vec<(u64, bool)> = {
        let index = store.index.read().unwrap_or_else(|e| e.into_inner());
        batch
            .iter()
            .map(|entry| {
                let hash = entry.key.hash();
                (hash, index.contains_key(&hash))
            })
            .collect()
    };
    let mut locs: Vec<(u64, Loc)> = Vec::with_capacity(batch.len());
    let mut records = Vec::with_capacity(batch.len() * INDEX_ENTRY_LEN);
    let mut end = files.data_end;
    for (entry, (hash, indexed)) in batch.iter().zip(looked_up) {
        if indexed || locs.iter().any(|&(stored, _)| stored == hash) {
            ALREADY_INDEXED.fetch_add(1, Relaxed);
            continue;
        }
        let bytes = &entry.bytes.0;
        let loc = Loc::at(end, &entry.path, bytes);
        if !files.fits_at(end, loc.stored_len()) {
            past_cap(files.cap);
            continue;
        }
        let head = data_head(&entry.key, &entry.path, loc);
        seek_write_all(&files.data, &head, end)?;
        seek_write_all(&files.data, bytes, end + head.len() as u64)?;
        index_record(&entry.key, loc, &mut records);
        end += loc.stored_len();
        locs.push((hash, loc));
    }
    if locs.is_empty() {
        return Ok(());
    }
    seek_write_all(&files.index, &records, files.index_end)?;
    files.data_end = end;
    files.index_end += records.len() as u64;
    publish(store, files, &locs);
    Ok(())
}

fn past_cap(cap: u64) {
    if !FULL.swap(true, Relaxed) {
        tracing::debug!(
            cap_gb = cap >> 30,
            "dstorage store: full (KELVAROQ_DSTORAGE_CACHE_GB, or the volume's free space less a reserve); \
             nothing more is stored"
        );
    }
    CAP_DROPS.fetch_add(1, Relaxed);
}

fn publish(store: &Store, files: &Files, locs: &[(u64, Loc)]) {
    let entries = {
        let mut index = store.index.write().unwrap_or_else(|e| e.into_inner());
        index.extend(locs.iter().copied());
        index.len()
    };
    STORED.fetch_add(locs.len() as u64, Relaxed);
    BYTES_WRITTEN.fetch_add(locs.iter().map(|(_, loc)| u64::from(loc.len)).sum::<u64>(), Relaxed);
    ENTRIES.store(entries as u64, Relaxed);
    DATA_SIZE.store(files.data_end, Relaxed);
}

fn append(files: &mut Files, key: &Key, path: &str, bytes: &[u8], loc: Loc) -> std::io::Result<()> {
    let head = data_head(key, path, loc);
    let mut record = Vec::with_capacity(INDEX_ENTRY_LEN);
    index_record(key, loc, &mut record);
    seek_write_all(&files.data, &head, loc.offset)?;
    seek_write_all(&files.data, bytes, loc.offset + head.len() as u64)?;
    seek_write_all(&files.index, &record, files.index_end)?;
    files.data_end += loc.stored_len();
    files.index_end += INDEX_ENTRY_LEN as u64;
    Ok(())
}

fn data_head(key: &Key, path: &str, loc: Loc) -> Vec<u8> {
    let mut head = Vec::with_capacity(DATA_HEAD_LEN + path.len());
    head.extend_from_slice(&DATA_MARKER.to_le_bytes());
    head.extend_from_slice(&loc.path_len.to_le_bytes());
    head.extend_from_slice(&key.0);
    head.extend_from_slice(path.as_bytes());
    head
}

fn index_record(key: &Key, loc: Loc, out: &mut Vec<u8>) {
    let start = out.len();
    out.extend_from_slice(&key.0);
    out.extend_from_slice(&loc.offset.to_le_bytes());
    for word in [loc.path_len, loc.len, loc.crc] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    let crc = zlib_rs::crc32::crc32(0, &out[start..]);
    out.extend_from_slice(&crc.to_le_bytes());
}

pub(crate) struct FileFingerprint {
    path: Box<str>,
    path_hash: u64,
    pub(super) size: u64,
    time: u64,
}

impl FileFingerprint {
    pub(crate) fn of(path: &str, file: &std::fs::File) -> Option<FileFingerprint> {
        let meta = file.metadata().ok()?;
        let path: Box<str> = path.to_lowercase().into();
        Some(FileFingerprint {
            path_hash: fnv(path.as_bytes()),
            path,
            size: meta.file_size(),
            time: meta.last_write_time(),
        })
    }
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key([u8; KEY]);

impl Key {
    fn of(file: &FileFingerprint, request: &Request) -> Key {
        let mut key = [0u8; KEY];
        let decoding = request.options & (OPT_ZLIB | OPT_BCPACK);
        let intermediate = if decoding & OPT_ZLIB != 0 { request.intermediate_size } else { 0 };
        let words = [file.path_hash, file.size, file.time, request.offset];
        for (i, w) in words.iter().enumerate() {
            key[i * 8..i * 8 + 8].copy_from_slice(&w.to_le_bytes());
        }
        let small = [request.source_size, intermediate, request.destination_size, decoding as u32];
        for (i, w) in small.iter().enumerate() {
            key[32 + i * 4..36 + i * 4].copy_from_slice(&w.to_le_bytes());
        }
        Key(key)
    }

    fn hash(&self) -> u64 {
        fnv(&self.0)
    }
}

pub(crate) struct StoreQuery<'a> {
    key: Key,
    file: &'a FileFingerprint,
}

pub(crate) fn wanted<'a>(request: &Request, file: Option<&'a FileFingerprint>) -> Option<StoreQuery<'a>> {
    if request.options & OPT_BCPACK == 0 {
        return None;
    }
    match STATE.load(Relaxed) {
        LOADING | READY => {}
        _ => return None,
    }
    if request.options & OPT_MEMORY_SOURCE != 0 {
        MEMORY.fetch_add(1, Relaxed);
        return None;
    }
    let Some(file) = file else {
        NO_FINGERPRINT.fetch_add(1, Relaxed);
        return None;
    };
    Some(StoreQuery {
        key: Key::of(file, request),
        file,
    })
}

pub(crate) struct Stored {
    record: Vec<u8>,
    start: usize,
}

impl Stored {
    pub(crate) fn bytes(&self) -> &[u8] {
        &self.record[self.start..]
    }
}

enum Unread {
    NoReader,
    Bad,
}

pub(crate) struct Kept(Vec<u8>);

impl Kept {
    fn counted(bytes: &[u8]) -> Kept {
        Kept(bytes.to_vec())
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        PENDING.fetch_sub(self.0.len() as u64, Relaxed);
    }
}

impl StoreQuery<'_> {
    pub(crate) fn get(&self) -> Option<Stored> {
        if STATE.load(Relaxed) != READY {
            NOT_LOADED.fetch_add(1, Relaxed);
            return None;
        }
        let store = DISK_CACHE.get()?;
        let hash = self.key.hash();
        let Some(loc) = store.index.read().unwrap_or_else(|e| e.into_inner()).get(&hash).copied() else {
            MISSES.fetch_add(1, Relaxed);
            return None;
        };
        match self.read(store, loc) {
            Ok(stored) => {
                HITS.fetch_add(1, Relaxed);
                BYTES_SERVED.fetch_add(u64::from(loc.len), Relaxed);
                Some(stored)
            }
            Err(Unread::NoReader) => {
                NOT_LOADED.fetch_add(1, Relaxed);
                None
            }
            Err(Unread::Bad) => {
                BAD.fetch_add(1, Relaxed);
                let mut index = store.index.write().unwrap_or_else(|e| e.into_inner());
                if index.get(&hash) == Some(&loc) {
                    index.remove(&hash);
                }
                None
            }
        }
    }

    fn read(&self, store: &Store, loc: Loc) -> Result<Stored, Unread> {
        thread_local! {
            static DATA_READER: std::cell::OnceCell<Option<std::fs::File>> = const { std::cell::OnceCell::new() };
        }
        let mut record = vec![0u8; loc.stored_len() as usize];
        let read = DATA_READER.with(|reader| {
            let file = reader.get_or_init(|| {
                OpenOptions::new()
                    .read(true)
                    .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                    .open(&store.data)
                    .ok()
            });
            file.as_ref().map(|f| seek_read_exact(f, &mut record, loc.offset).is_ok())
        });
        let Some(read) = read else {
            return Err(Unread::NoReader);
        };
        let start = DATA_HEAD_LEN + loc.path_len as usize;
        let ok = read
            && record[..4] == DATA_MARKER.to_le_bytes()
            && record[4..8] == loc.path_len.to_le_bytes()
            && record[8..DATA_HEAD_LEN] == self.key.0
            && record[DATA_HEAD_LEN..start] == *self.file.path.as_bytes()
            && zlib_rs::crc32::crc32(0, &record[start..]) == loc.crc;
        if ok { Ok(Stored { record, start }) } else { Err(Unread::Bad) }
    }

    pub(crate) fn keep(&self, bytes: &[u8]) -> Option<Kept> {
        if !WRITER_OK.load(Relaxed) || STATE.load(Relaxed) == FAILED {
            return None;
        }
        if FULL.load(Relaxed) {
            CAP_DROPS.fetch_add(1, Relaxed);
            return None;
        }
        let n = bytes.len() as u64;
        if PENDING.fetch_add(n, Relaxed) + n > WRITER_QUEUE_CAP {
            PENDING.fetch_sub(n, Relaxed);
            DROPPED.fetch_add(1, Relaxed);
            return None;
        }
        Some(Kept::counted(bytes))
    }

    pub(crate) fn put(self, bytes: Kept) {
        let Some(store) = DISK_CACHE.get() else { return };
        let entry = Entry {
            key: self.key,
            path: self.file.path.clone(),
            bytes,
        };
        store.enqueue(entry);
    }

    pub(crate) fn checked(&self, request: &Request, stored: &[u8], decoded: Option<&[u8]>) {
        CHECKED.fetch_add(1, Relaxed);
        if decoded == Some(stored) {
            return;
        }
        let n = DIFFERENT.fetch_add(1, Relaxed) + 1;
        if n <= 8 || n.is_power_of_two() {
            let first = decoded.map(|d| d.iter().zip(stored).position(|(a, b)| a != b));
            tracing::warn!(
                mismatches = n,
                path = &*self.file.path,
                offset = request.offset,
                source_size = request.source_size,
                destination_size = request.destination_size,
                options = format_args!("{:#x}", request.options),
                stored = stored.len(),
                decoded = ?decoded.map(<[u8]>::len),
                first_difference = ?first,
                "dstorage store: a stored result differs from its decode"
            );
        }
    }
}

#[cfg(feature = "diagnostics")]
pub(crate) fn report() {
    let take = |a: &AtomicU64| a.swap(0, Relaxed);
    let state = match STATE.load(Relaxed) {
        OFF => "off",
        LOADING => "being read",
        READY if FULL.load(Relaxed) => "full",
        READY if !WRITER_OK.load(Relaxed) => "on, not writing",
        READY => "on",
        _ => "failed",
    };
    let mb = |b: u64| b as f64 / 1e6;
    tracing::debug!(
        "dstorage store ({state}): BCPack requests served {} ({:.1} MB), not found {}, bad entries {}, \
         not looked up: memory source {}, store not read yet {}, file not known {}; stored {} ({:.1} MB), \
         already stored {}, not stored: writer's queue full {}, over the cap {}; in the store {} entries, \
         {:.2} GB; checked {}, different {}",
        take(&HITS),
        mb(take(&BYTES_SERVED)),
        take(&MISSES),
        take(&BAD),
        take(&MEMORY),
        take(&NOT_LOADED),
        take(&NO_FINGERPRINT),
        take(&STORED),
        mb(take(&BYTES_WRITTEN)),
        take(&ALREADY_INDEXED),
        take(&DROPPED),
        take(&CAP_DROPS),
        ENTRIES.load(Relaxed),
        DATA_SIZE.load(Relaxed) as f64 / 1e9,
        take(&CHECKED),
        take(&DIFFERENT),
    );
}
