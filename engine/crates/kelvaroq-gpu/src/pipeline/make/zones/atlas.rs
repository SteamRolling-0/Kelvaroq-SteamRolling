use super::map::{Cell, Ring, View};
use std::collections::{BTreeMap, HashSet};
use std::io::{self, Read, Write};
use std::path::Path;

pub(super) type Key = [u8; 16];
pub(super) const LIMIT: usize = 16_384;
const CELLS: usize = 8;
const MAGIC: &[u8; 8] = b"KVZONE01";
const HEADER: usize = MAGIC.len() + 32;
pub(super) const MAX_BYTES: usize = HEADER + LIMIT * (16 + 1 + 16 + 1 + 6 * CELLS);
pub(super) const FILE: &str = "pipeline-zones.bin";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Entry {
    pub general: bool,
    pub compute: bool,
    pub base: Option<Key>,
    pub cells: Vec<Cell>,
}

impl Entry {
    pub fn rank(&self, view: View) -> Option<(Ring, u64)> {
        if self.general || self.compute {
            return None;
        }
        self.cells.iter().filter_map(|&c| view.rank(c)).min()
    }

    pub fn may_release(&self, view: View, idle_ms: u64) -> bool {
        !self.general
            && !self.compute
            && idle_ms >= super::IDLE_MS
            && !self.cells.is_empty()
            && self.cells.iter().all(|&c| view.distant(c))
    }
}

#[derive(Clone, Copy)]
pub(super) enum Seen {
    Dispatch,
    Common,
    Draw(Cell),
}

#[derive(Clone, Copy)]
pub(super) struct Observation {
    pub key: Key,
    pub base: Option<Key>,
    pub seen: Seen,
}

#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub(super) struct Atlas {
    pub entries: BTreeMap<Key, Entry>,
    pub variants: HashSet<Key>,
}

fn take<const N: usize>(body: &mut &[u8]) -> Option<[u8; N]> {
    let (piece, rest) = body.split_first_chunk::<N>()?;
    *body = rest;
    Some(*piece)
}

impl Atlas {
    pub fn learn(&mut self, o: Observation) {
        if self.entries.len() >= LIMIT && !self.entries.contains_key(&o.key) {
            return;
        }
        let entry = self.entries.entry(o.key).or_default();
        entry.base = o.base;
        if let Some(base) = o.base {
            self.variants.insert(base);
        }
        match o.seen {
            Seen::Dispatch => entry.compute = true,
            Seen::Common => entry.general = true,
            Seen::Draw(c) if !entry.general && !entry.cells.contains(&c) => {
                if entry.cells.len() == CELLS {
                    entry.general = true;
                } else {
                    entry.cells.push(c);
                }
            }
            Seen::Draw(_) => {}
        }
        if entry.general {
            entry.cells.clear();
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = vec![0; HEADER];
        bytes[..MAGIC.len()].copy_from_slice(MAGIC);
        for (key, entry) in &self.entries {
            bytes.extend(key);
            bytes.push(
                u8::from(entry.general)
                    | u8::from(entry.compute) << 1
                    | u8::from(entry.base.is_some()) << 2,
            );
            if let Some(base) = entry.base {
                bytes.extend(base);
            }
            bytes.push(entry.cells.len() as u8);
            for c in &entry.cells {
                for n in c.0 {
                    bytes.extend(n.to_le_bytes());
                }
            }
        }
        let hash = blake3::hash(&bytes[HEADER..]);
        bytes[MAGIC.len()..HEADER].copy_from_slice(hash.as_bytes());
        bytes
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > MAX_BYTES || !bytes.starts_with(MAGIC) {
            return None;
        }
        let mut body = bytes.get(HEADER..)?;
        if blake3::hash(body).as_bytes() != &bytes[MAGIC.len()..HEADER] {
            return None;
        }
        let mut atlas = Self::default();
        while !body.is_empty() {
            if atlas.entries.len() == LIMIT {
                return None;
            }
            let key = take::<16>(&mut body)?;
            let flags = take::<1>(&mut body)?[0];
            if flags & !7 != 0 {
                return None;
            }
            let base = if flags & 4 != 0 {
                let b = take::<16>(&mut body)?;
                atlas.variants.insert(b);
                Some(b)
            } else {
                None
            };
            let n = usize::from(take::<1>(&mut body)?[0]);
            if n > CELLS || (flags & 3 == 0) != (n > 0) || flags & 3 == 3 || flags & 6 == 6 {
                return None;
            }
            let mut cells = Vec::with_capacity(n);
            for _ in 0..n {
                let mut xyz = [0; 3];
                for v in &mut xyz {
                    *v = i16::from_le_bytes(take::<2>(&mut body)?);
                }
                cells.push(Cell(xyz));
            }
            let entry = Entry {
                general: flags & 1 != 0,
                compute: flags & 2 != 0,
                base,
                cells,
            };
            if atlas.entries.insert(key, entry).is_some() {
                return None;
            }
        }
        Some(atlas)
    }

    pub fn read(dir: &Path) -> Option<Self> {
        let mut data = Vec::new();
        std::fs::File::open(dir.join(FILE))
            .ok()?
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut data)
            .ok()?;
        Self::decode(&data)
    }

    pub fn write(&self, dir: &Path) -> io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!("{FILE}.{}.tmp", std::process::id()));
        let result = (|| {
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(&self.encode())?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&tmp, dir.join(FILE))
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(tmp);
        }
        result
    }
}
