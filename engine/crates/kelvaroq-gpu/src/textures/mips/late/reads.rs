use super::{Hold, Instant, Key, Window, with_window};

pub(super) const CAPACITY: usize = 16384;

#[derive(Clone, Copy)]
struct Ticket {
    id: u64,
    key: Key,
    submitted: Option<(Instant, bool)>,
}

pub(super) struct Reads {
    slots: Vec<Option<Ticket>>,
    next: u64,
    pub(super) live: usize,
}

impl Reads {
    pub(super) fn new() -> Self {
        Self {
            slots: vec![None; CAPACITY],
            next: 1,
            live: 0,
        }
    }

    pub(super) fn submit(&mut self, id: u64, at: Instant, lower: bool) {
        if let Some(t) = self.slots[id as usize % CAPACITY]
            .as_mut()
            .filter(|t| t.id == id)
        {
            t.submitted = Some((at, lower));
        }
    }
}

impl Window {
    pub(super) fn enqueue(&mut self, key: Key) -> u64 {
        let id = self.reads.next;
        self.reads.next = id.wrapping_add(1).max(1);
        let slot = &mut self.reads.slots[id as usize % CAPACITY];
        if let Some(old) = slot.replace(Ticket {
            id,
            key,
            submitted: None,
        }) {
            self.report.counts.lost_reads += 1;
            self.discard(old.key);
        } else {
            self.reads.live += 1;
        }
        id
    }

    pub(super) fn dequeue(&mut self, id: u64, start: Option<Instant>) {
        let slot = &mut self.reads.slots[id as usize % CAPACITY];
        let Some(t) = slot.take_if(|t| t.id == id) else {
            return;
        };
        self.reads.live -= 1;
        let Some(start) = start else {
            self.report.counts.cancelled += 1;
            self.discard(t.key);
            return;
        };
        if let Some((at, lower)) = t.submitted
            && let Some(s) = self.sample(t.key)
        {
            let us = start
                .saturating_duration_since(at)
                .as_micros()
                .min(u128::from(u64::MAX)) as u64;
            let peak = &mut s.queue[usize::from(lower)];
            *peak = Some(peak.unwrap_or(0).max(us));
        }
    }
}

pub(in crate::textures::mips) struct Read(u64);

impl Read {
    pub(in crate::textures::mips) fn new(handle: u64, change: Option<u64>) -> Self {
        let id = change.and_then(|change| with_window(|w| w.enqueue(Key { handle, change })));
        Self(id.unwrap_or(0))
    }
}

impl Drop for Read {
    fn drop(&mut self) {
        if self.0 != 0 {
            with_window(|w| w.dequeue(self.0, None));
        }
    }
}

impl Hold {
    pub fn submitted(&mut self, at: Instant, lower_running: bool) {
        if self.read.0 != 0 {
            with_window(|w| w.reads.submit(self.read.0, at, lower_running));
        }
    }

    pub fn started(&mut self) {
        if self.read.0 != 0 {
            let at = Instant::now();
            let id = std::mem::take(&mut self.read.0);
            with_window(|w| w.dequeue(id, Some(at)));
        }
    }
}
