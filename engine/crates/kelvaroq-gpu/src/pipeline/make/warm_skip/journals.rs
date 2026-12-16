// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

const LIMIT: usize = 8;
const LEGACY: &str = "warm-keys.txt";
const DIRECTORY: &str = "warm-contexts";

struct Journal {
    path: PathBuf,
    _lease: File,
}

pub(super) fn path(dir: &Path, context: impl FnOnce() -> Option<&'static str>) -> PathBuf {
    static JOURNAL: OnceLock<Option<Journal>> = OnceLock::new();
    let selected = JOURNAL.get_or_init(|| {
        if std::env::var_os("KELVAROQ_WARM_CONTEXTS").is_none_or(|v| v != "1") {
            return None;
        }
        let host = context()?;
        match select(dir, host) {
            Ok(journal) => Some(journal),
            Err(error) => {
                tracing::debug!(%error, "using shared pipeline journal");
                None
            }
        }
    });
    selected
        .as_ref()
        .map_or_else(|| dir.join(LEGACY), |j| j.path.clone())
}

pub(super) fn present(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| {
        m.is_file() && (m.len() != 0 || path.file_name().is_some_and(|name| name == LEGACY))
    })
}

fn digest(name: &str) -> bool {
    name.len() == 32
        && name
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn regular(meta: &fs::Metadata) -> bool {
    const REPARSE: u32 = 0x400;
    meta.file_attributes() & REPARSE == 0
}

fn select(dir: &Path, host: &str) -> io::Result<Journal> {
    if !digest(host) {
        return Err(io::Error::other("invalid context"));
    }
    let folder = dir.join(DIRECTORY);
    fs::create_dir_all(&folder)?;
    if !regular(&fs::symlink_metadata(&folder)?) {
        return Err(io::Error::other("redirected journal directory"));
    }
    let _selection = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(folder.join("select.lock"))?;
    let path = folder.join(format!("{host}.keys"));
    let mut others = Vec::new();
    let mut existing = false;
    for entry in fs::read_dir(&folder)? {
        let candidate = entry?.path();
        if candidate.extension().is_none_or(|v| v != "keys")
            || !candidate
                .file_stem()
                .and_then(|v| v.to_str())
                .is_some_and(digest)
        {
            continue;
        }
        let meta = fs::symlink_metadata(&candidate)?;
        if !regular(&meta) || !meta.is_file() {
            return Err(io::Error::other("unexpected journal entry"));
        }
        if candidate == path {
            existing = true;
        } else {
            others.push((meta.modified()?, candidate));
        }
    }
    if !existing {
        seed(dir, &path, host)?;
    }
    let lease = OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(3)
        .open(&path)?;
    lease.set_modified(SystemTime::now())?;
    others.sort_unstable();
    let mut excess = (others.len() + 1).saturating_sub(LIMIT);
    for (_, old) in others {
        if excess == 0 {
            break;
        }
        if fs::remove_file(old).is_ok() {
            excess -= 1;
        }
    }
    if excess != 0 {
        drop(lease);
        if !existing {
            let _ = fs::remove_file(path);
        }
        return Err(io::Error::other("all warm journals are busy"));
    }
    Ok(Journal {
        path,
        _lease: lease,
    })
}

fn seed(dir: &Path, target: &Path, host: &str) -> io::Result<()> {
    let source = match File::open(dir.join(LEGACY)) {
        Ok(file) => Some(file),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let tmp = target.with_extension("pending");
    let file = File::create_new(&tmp)?;
    let result = (|| {
        let mut out = BufWriter::new(file);
        if let Some(source) = source {
            let mut reader = BufReader::new(source);
            let mut line = String::new();
            while reader.read_line(&mut line)? != 0 {
                if line.ends_with('\n') && line.split_ascii_whitespace().nth(1) == Some(host) {
                    out.write_all(line.as_bytes())?;
                }
                line.clear();
            }
        }
        out.flush()?;
        out.get_ref().sync_all()?;
        drop(out);
        fs::rename(&tmp, target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
