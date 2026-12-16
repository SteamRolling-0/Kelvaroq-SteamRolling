use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};

use super::{Shape, make_shape};

type Key = ([u32; 14], u32, bool);
const LIMIT: usize = 8192;

struct Layouts {
    entries: BTreeMap<Key, Option<Arc<Shape>>>,
    order: VecDeque<Key>,
    evicted: u64,
}

impl Layouts {
    const fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            order: VecDeque::new(),
            evicted: 0,
        }
    }

    fn insert(&mut self, key: Key, value: Option<Arc<Shape>>, limit: Option<usize>) {
        if self.entries.insert(key, value).is_some() {
            return;
        }
        if let Some(limit) = limit {
            self.order.push_back(key);
            if self.order.len() > limit
                && let Some(old) = self.order.pop_front()
            {
                self.entries.remove(&old);
                self.evicted += 1;
            }
        }
    }
}

static CACHE: Mutex<Layouts> = Mutex::new(Layouts::new());

pub(super) fn cached_shape(desc: &[u32; 14], first: u32, handle: bool) -> Option<Arc<Shape>> {
    let key = (*desc, first, handle);
    if let Some(s) = CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entries
        .get(&key)
    {
        return s.clone();
    }
    let made = make_shape(desc, first, handle).map(Arc::new);
    let limit = crate::diag::long_session::enabled().then_some(LIMIT);
    CACHE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(key, made.clone(), limit);
    made
}

pub(crate) fn layout_counts() -> Option<(usize, u64)> {
    let cache = CACHE.try_lock().ok()?;
    Some((cache.entries.len(), cache.evicted))
}
