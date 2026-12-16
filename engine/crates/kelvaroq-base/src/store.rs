// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const SHARED_ENV: &str = "KELVAROQ_SHARED_CACHE_DIR";
pub const SHARED_NAME: &str = "shared";
pub const CONSOLES: [&str; 2] = ["series-x", "series-s"];
pub const TRANSLATIONS: &str = "shaders";
pub const BLOBS: &str = "blobs";
pub const CONTAINERS: &str = "created-shaders.bin";
pub const CONTAINERS_TAG: &[u8; 8] = b"VICPSHD1";
pub const JOURNAL: &str = "warm-keys.txt";
pub const MARKER: &str = "shared-store.txt";
pub const MARKER_VERSION: u32 = 1;

const MIGRATE_LOCK_WAIT: Duration = Duration::from_secs(60);

const COPYING: &str = ".kelvaroq-copying-";

#[cfg(not(windows))]
const ABANDONED_AFTER: Duration = Duration::from_secs(60);

pub fn shared_dir(cache: &Path) -> Option<PathBuf> {
    shared_dir_with(cache, std::env::var_os(SHARED_ENV).as_deref())
}

pub fn shared_dir_with(cache: &Path, set: Option<&OsStr>) -> Option<PathBuf> {
    if let Some(set) = set.filter(|v| !v.is_empty()) {
        let off = set.to_str().is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("off"));
        return (!off).then(|| PathBuf::from(set));
    }
    let name = cache.file_name()?.to_str()?;
    if !CONSOLES.iter().any(|c| c.eq_ignore_ascii_case(name)) {
        return None;
    }
    Some(cache.parent()?.join(SHARED_NAME))
}

pub fn other_console(pipelines: &Path) -> Option<PathBuf> {
    let console = pipelines.file_name()?.to_str()?;
    let other = match console {
        "series-x" => "series-s",
        "series-s" => "series-x",
        _ => return None,
    };
    let all = pipelines.parent()?;
    let beside = all.join(other);
    if beside.is_dir() {
        return Some(beside);
    }
    let cache = all.parent()?;
    if !cache.file_name()?.to_str()?.eq_ignore_ascii_case(console) {
        return None;
    }
    let theirs = cache.parent()?.join(other).join("pipelines").join(other);
    theirs.is_dir().then_some(theirs)
}

pub fn file_stamp(path: &Path) -> Option<String> {
    let m = path.metadata().ok()?;
    let time = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(format!("{}-{}", m.len(), time.as_nanos()))
}

pub struct Lock {
    _file: File,
    #[cfg(not(windows))]
    path: PathBuf,
}

impl Lock {
    pub fn take(path: &Path, wait: Duration) -> io::Result<Lock> {
        let began = Instant::now();
        loop {
            match Self::try_take(path) {
                Ok(lock) => return Ok(lock),
                Err(e) if held(&e) && began.elapsed() < wait => std::thread::sleep(Duration::from_millis(20)),
                Err(e) => return Err(e),
            }
        }
    }

    pub fn beside(file: &Path) -> PathBuf {
        let mut name = file.file_name().unwrap_or_default().to_owned();
        name.push(".lock");
        file.with_file_name(name)
    }

    #[cfg(windows)]
    fn try_take(path: &Path) -> io::Result<Lock> {
        use std::os::windows::fs::OpenOptionsExt;
        const NO_SHARING: u32 = 0;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(NO_SHARING)
            .open(path)?;
        Ok(Lock { _file: file })
    }

    #[cfg(not(windows))]
    fn try_take(path: &Path) -> io::Result<Lock> {
        let create = || OpenOptions::new().write(true).create_new(true).open(path);
        let file = match create() {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && abandoned(path) => {
                let _ = fs::remove_file(path);
                create()?
            }
            made => made?,
        };
        Ok(Lock { _file: file, path: path.to_path_buf() })
    }
}

#[cfg(not(windows))]
fn abandoned(path: &Path) -> bool {
    let changed = fs::metadata(path).and_then(|meta| meta.modified());
    changed.is_ok_and(|time| time.elapsed().is_ok_and(|age| age.as_secs() > ABANDONED_AFTER.as_secs()))
}

#[cfg(not(windows))]
impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn held(e: &io::Error) -> bool {
    if cfg!(windows) {
        e.raw_os_error() == Some(32)
    } else {
        e.kind() == io::ErrorKind::AlreadyExists
    }
}

pub fn containers_in(bytes: &[u8], at: u64) -> (Vec<&[u8]>, u64) {
    let mut found = Vec::new();
    let (mut rest, mut whole) = (bytes, at);
    if at == 0 {
        let Some(after) = bytes.strip_prefix(CONTAINERS_TAG.as_slice()) else {
            return (found, 0);
        };
        rest = after;
        whole = CONTAINERS_TAG.len() as u64;
    }
    while let Some((len, after)) = rest.split_first_chunk::<4>() {
        let len = u32::from_le_bytes(*len) as usize;
        let Some((body, after)) = after.split_at_checked(len) else { break };
        found.push(body);
        whole += 4 + len as u64;
        rest = after;
    }
    (found, whole)
}

pub fn read_since(path: &Path, whole: u64) -> io::Result<(u64, Vec<u8>)> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((0, Vec::new())),
        Err(e) => return Err(e),
    };
    let from = if file.metadata()?.len() >= whole { whole } else { 0 };
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok((from, bytes))
}

pub fn append_containers(path: &Path, whole: u64, bodies: &[&[u8]]) -> io::Result<u64> {
    let tag: &[u8] = if whole == 0 { CONTAINERS_TAG } else { &[] };
    let framed: usize = bodies.iter().map(|body| body.len() + 4).sum();
    let mut block = Vec::with_capacity(tag.len() + framed);
    block.extend_from_slice(tag);
    for body in bodies {
        block.extend_from_slice(&(body.len() as u32).to_le_bytes());
        block.extend_from_slice(body);
    }
    let mut file = OpenOptions::new().write(true).create(true).truncate(false).open(path)?;
    file.set_len(whole)?;
    file.seek(SeekFrom::Start(whole))?;
    file.write_all(&block)?;
    file.sync_data()?;
    Ok(whole + block.len() as u64)
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Moves {
    pub moved: u64,
    pub copied: u64,
    pub had: u64,
    pub whole: bool,
}

impl fmt::Display for Moves {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Moves { moved, copied, had, whole } = *self;
        let renamed = if whole { " (the folder renamed whole)" } else { "" };
        write!(f, "{moved} moved{renamed}, {copied} copied, {had} already there")
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Migrated {
    pub translations: Moves,
    pub blobs: Moves,
    pub containers_added: u64,
    pub containers_had: u64,
    pub containers_whole: bool,
    pub restamped: u64,
    pub seconds: f64,
}

impl fmt::Display for Migrated {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Migrated { translations, blobs, containers_added, containers_had, containers_whole, restamped, seconds } = self;
        let renamed = if *containers_whole { " (the file moved whole)" } else { "" };
        write!(
            f,
            "translations {translations}; blobs {blobs}; shader containers {containers_added} added{renamed}, \
             {containers_had} already there; {restamped} journal lines restamped; {seconds:.1} s"
        )
    }
}

fn marker_line() -> String {
    format!("kelvaroq shared store {MARKER_VERSION}")
}

pub fn migrated(pipelines: &Path) -> bool {
    fs::read_to_string(pipelines.join(MARKER)).is_ok_and(|text| text.lines().next() == Some(marker_line().as_str()))
}

pub fn migrate(cache: &Path, pipelines: &Path, shared: &Path) -> io::Result<Option<Migrated>> {
    if migrated(pipelines) {
        return Ok(None);
    }
    let began = Instant::now();
    let mut done = Migrated::default();
    fs::create_dir_all(shared)?;
    done.translations = merge_tree(&cache.join(TRANSLATIONS), &shared.join(TRANSLATIONS), |had| {
        for (mine, _) in had {
            fs::remove_file(mine)?;
        }
        Ok(())
    })?;
    let mut restamped = 0;
    done.blobs = merge_tree(&pipelines.join(BLOBS), &shared.join(BLOBS), |had| {
        restamped = restamp(&pipelines.join(JOURNAL), had)?;
        for (mine, _) in had {
            fs::remove_file(mine)?;
        }
        Ok(())
    })?;
    done.restamped = restamped;
    (done.containers_added, done.containers_had, done.containers_whole) =
        merge_containers(&pipelines.join(CONTAINERS), &shared.join(CONTAINERS))?;
    done.seconds = began.elapsed().as_secs_f64();
    let moved = done.translations != Moves::default()
        || done.blobs != Moves::default()
        || done.containers_added + done.containers_had > 0
        || done.containers_whole;
    if !pipelines.is_dir() {
        return Ok(moved.then_some(done));
    }
    let marker = pipelines.join(MARKER);
    let tmp = pipelines.join(format!("{MARKER}.tmp"));
    fs::write(&tmp, format!("{}\n{done}\n", marker_line()))?;
    fs::rename(&tmp, &marker)?;
    Ok(Some(done))
}

enum Placed {
    Moved,
    Copied,
    Had,
    Gone,
}

fn place(mine: &Path, theirs: &Path) -> io::Result<Placed> {
    if fs::symlink_metadata(theirs).is_ok() {
        return Ok(Placed::Had);
    }
    if let Some(parent) = theirs.parent() {
        fs::create_dir_all(parent)?;
    }
    match fs::rename(mine, theirs) {
        Ok(()) => Ok(Placed::Moved),
        Err(e) if e.kind() == io::ErrorKind::NotFound && !mine.exists() => Ok(Placed::Gone),
        Err(_) => copy_checked(mine, theirs).map(|()| Placed::Copied),
    }
}

fn copy_checked(mine: &Path, theirs: &Path) -> io::Result<()> {
    let mut name = std::ffi::OsString::from(COPYING);
    name.push(theirs.file_name().unwrap_or_default());
    let tmp = theirs.with_file_name(name);
    let source = fs::metadata(mine)?;
    let copied = fs::copy(mine, &tmp).and_then(|n| {
        if n != source.len() || fs::metadata(&tmp)?.len() != source.len() {
            return Err(io::Error::other(format!("{} copied short: {n} of {} bytes", mine.display(), source.len())));
        }
        OpenOptions::new().write(true).open(&tmp)?.set_modified(source.modified()?)?;
        fs::rename(&tmp, theirs)
    });
    if let Err(e) = copied {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    fs::remove_file(mine)
}

fn scratch(name: &OsStr) -> bool {
    let name = name.to_string_lossy();
    name.starts_with(".tmp-") || name.starts_with(COPYING) || name.ends_with(".tmp")
}

fn entries(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    let listed = match fs::read_dir(dir) {
        Ok(listed) => listed,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    for entry in listed {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            entries(&entry.path(), out)?;
        } else if kind.is_file() && !scratch(&entry.file_name()) {
            out.push(entry.path());
        }
    }
    Ok(())
}

fn prune(dir: &Path) {
    if let Ok(listed) = fs::read_dir(dir) {
        for entry in listed.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                prune(&entry.path());
            }
        }
    }
    let _ = fs::remove_dir(dir);
}

fn same(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn merge_tree(
    mine: &Path,
    theirs: &Path,
    had: impl FnOnce(&[(PathBuf, PathBuf)]) -> io::Result<()>,
) -> io::Result<Moves> {
    if !mine.is_dir() || same(mine, theirs) {
        return Ok(Moves::default());
    }
    let mut listed = Vec::new();
    entries(mine, &mut listed)?;
    if !theirs.exists() || fs::remove_dir(theirs).is_ok() {
        if let Some(parent) = theirs.parent() {
            fs::create_dir_all(parent)?;
        }
        if fs::rename(mine, theirs).is_ok() {
            return Ok(Moves { moved: listed.len() as u64, whole: true, ..Moves::default() });
        }
    }
    let mut moves = Moves::default();
    let mut both = Vec::new();
    for entry in &listed {
        let Ok(relative) = entry.strip_prefix(mine) else { continue };
        let to = theirs.join(relative);
        match place(entry, &to)? {
            Placed::Moved => moves.moved += 1,
            Placed::Copied => moves.copied += 1,
            Placed::Had => both.push((entry.clone(), to)),
            Placed::Gone => {}
        }
    }
    moves.had = both.len() as u64;
    if !both.is_empty() {
        had(&both)?;
    }
    prune(mine);
    Ok(moves)
}

fn same_entry(a: &Path, b: &Path) -> bool {
    const HEADER: usize = 32;
    let head = |p: &Path| -> io::Result<(u64, [u8; HEADER])> {
        let mut file = File::open(p)?;
        let len = file.metadata()?.len();
        let mut head = [0u8; HEADER];
        file.read_exact(&mut head)?;
        Ok((len, head))
    };
    matches!((head(a), head(b)), (Ok(a), Ok(b)) if a == b)
}

fn blob_name(entry: &Path) -> Option<String> {
    let folder = entry.parent()?.file_name()?.to_str()?;
    Some(format!("{folder}{}", entry.file_name()?.to_str()?))
}

fn restamp(journal: &Path, both: &[(PathBuf, PathBuf)]) -> io::Result<u64> {
    let text = match fs::read_to_string(journal) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let stamped: HashSet<&str> =
        text.lines().filter_map(|l| l.split_ascii_whitespace().nth(2).filter(|_| l.split_ascii_whitespace().count() == 4)).collect();
    let mut stamps: HashMap<String, (String, String)> = HashMap::new();
    for (mine, theirs) in both {
        let Some(name) = blob_name(mine).filter(|n| stamped.contains(n.as_str())) else { continue };
        if !same_entry(mine, theirs) {
            continue;
        }
        if let (Some(old), Some(new)) = (file_stamp(mine), file_stamp(theirs))
            && old != new
        {
            stamps.insert(name, (old, new));
        }
    }
    if stamps.is_empty() {
        return Ok(0);
    }
    let mut out = String::with_capacity(text.len());
    let mut changed = 0;
    for line in text.split_inclusive('\n') {
        let fields: Vec<&str> = line.split_ascii_whitespace().collect();
        match (fields.as_slice(), stamps.get(fields.get(2).copied().unwrap_or_default())) {
            ([key, context, blob, stamp], Some((old, new))) if *stamp == old.as_str() => {
                for part in [*key, " ", *context, " ", *blob, " ", new.as_str()] {
                    out.push_str(part);
                }
                if line.ends_with('\n') {
                    out.push('\n');
                }
                changed += 1;
            }
            _ => out.push_str(line),
        }
    }
    if changed > 0 {
        let tmp = journal.with_file_name(format!("{JOURNAL}.restamp.tmp"));
        fs::write(&tmp, &out)?;
        fs::rename(&tmp, journal)?;
    }
    Ok(changed)
}

fn merge_containers(mine: &Path, theirs: &Path) -> io::Result<(u64, u64, bool)> {
    if !mine.is_file() || same(mine, theirs) {
        return Ok((0, 0, false));
    }
    let bytes = fs::read(mine)?;
    let (containers, _) = containers_in(&bytes, 0);
    if containers.is_empty() && !bytes.is_empty() && !bytes.starts_with(CONTAINERS_TAG) {
        return Ok((0, 0, false));
    }
    let _lock = Lock::take(&Lock::beside(theirs), MIGRATE_LOCK_WAIT)?;
    if fs::symlink_metadata(theirs).is_err() {
        match place(mine, theirs)? {
            Placed::Moved | Placed::Copied => return Ok((containers.len() as u64, 0, true)),
            Placed::Gone => return Ok((0, 0, false)),
            Placed::Had => {}
        }
    }
    let (_, shared) = read_since(theirs, 0)?;
    let (known, whole) = containers_in(&shared, 0);
    let known: HashSet<&[u8]> = known.into_iter().collect();
    let mut seen = HashSet::new();
    let missing: Vec<&[u8]> = containers.iter().copied().filter(|c| !known.contains(c) && seen.insert(*c)).collect();
    let had = containers.len() as u64 - missing.len() as u64;
    if !missing.is_empty() {
        append_containers(theirs, whole, &missing)?;
    }
    fs::remove_file(mine)?;
    Ok((missing.len() as u64, had, false))
}
