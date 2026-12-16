use super::atlas::{Atlas, Key};
use super::map::{Ring, View};
use std::collections::VecDeque;

pub(super) const CREDIT: u64 = 512 * 1024;
const RATE: usize = 32;

#[derive(Default)]
pub(super) struct Plan {
    pub view: Option<View>,
    pub jobs: VecDeque<(Ring, Key)>,
    pub refresh: u64,
    starts: VecDeque<u64>,
}

impl Plan {
    pub fn rebuild(&mut self, now: u64, view: Option<View>, atlas: &Atlas) {
        self.view = view;
        self.refresh = now + 2000;
        self.jobs.clear();
        let Some(view) = view else { return };
        let mut ordered: Vec<_> = atlas
            .entries
            .iter()
            .filter_map(|(&key, entry)| {
                let (ring, distance) = entry.rank(view)?;
                Some((ring, distance, key))
            })
            .collect();
        ordered.sort_unstable();
        self.jobs
            .extend(ordered.into_iter().map(|(ring, _, key)| (ring, key)));
    }

    pub fn next(&mut self, now: u64, busy: usize, margin_mb: u64) -> Option<(Ring, Key)> {
        while self
            .starts
            .front()
            .is_some_and(|&start| now.saturating_sub(start) >= 1000)
        {
            self.starts.pop_front();
        }
        let ring = self.jobs.front()?.0;
        let width = match ring {
            Ring::Near => 2,
            Ring::Far => 1,
        };
        if busy >= width || self.starts.len() >= RATE || margin_mb < 2048 {
            return None;
        }
        self.jobs.pop_front()
    }

    pub fn admitted(&mut self, now: u64) {
        self.starts.push_back(now);
    }
}

pub(super) fn pressure(held: bool, margin_mb: u64) -> bool {
    if held {
        margin_mb <= 6144
    } else {
        margin_mb < 4096
    }
}

#[derive(Default, Debug)]
pub(super) struct Budget {
    pub count: usize,
    pub bytes: u64,
    pub fallback: usize,
}

impl Budget {
    pub fn admit(&mut self, cap: usize, unknown_limit: Option<usize>, cost: u64) -> bool {
        if self.count >= cap
            || self.bytes.saturating_add(cost) > cap as u64 * CREDIT
            || unknown_limit.is_some_and(|limit| self.fallback >= limit)
        {
            return false;
        }
        self.bytes += cost;
        self.count += 1;
        self.fallback += usize::from(unknown_limit.is_some());
        true
    }

    pub fn refund(&mut self, cost: u64, fallback: bool) {
        self.count -= 1;
        self.bytes -= cost;
        self.fallback -= usize::from(fallback);
    }
}
