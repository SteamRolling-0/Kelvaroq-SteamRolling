use crate::submission::queue::host_queues::{COMPUTE, GRAPHICS};
use std::collections::BTreeMap;

#[derive(Default)]
struct Frame {
    native: Vec<bool>,
    stamps: [Vec<u64>; 2],
}

#[derive(Default, Debug, PartialEq)]
struct Totals {
    frames: u64,
    rejected: u64,
    groups: [u64; 2],
    ticks: [u64; 2],
    overlap: u64,
}

#[derive(Default)]
pub(super) struct Meter {
    pending: BTreeMap<u64, Frame>,
    totals: Totals,
}

impl Meter {
    pub(super) fn group(&mut self, frame: u64, native: bool) {
        self.pending.entry(frame).or_default().native.push(native);
    }

    pub(super) fn read(&mut self, frame: u64, queue: usize, stamps: &[u64]) {
        if let Some(row) = self.pending.get_mut(&frame) {
            row.stamps[queue].extend_from_slice(stamps);
        }
    }

    pub(super) fn finish(&mut self, frame: u64, measured: bool) {
        let row = self.pending.remove(&frame);
        if !measured
            || row.as_ref().is_some_and(|r| {
                r.native.len() * 2 != r.stamps[COMPUTE].len()
                    || r.stamps
                        .iter()
                        .any(|s| !s.is_sorted() || !s.len().is_multiple_of(2))
            })
        {
            self.totals.rejected += 1;
            return;
        }
        self.totals.frames += 1;
        let Some(row) = row else { return };
        let mut graphics = row.stamps[GRAPHICS].chunks_exact(2).peekable();
        for (c, native) in row.stamps[COMPUTE].chunks_exact(2).zip(row.native) {
            self.totals.groups[usize::from(native)] += 1;
            self.totals.ticks[usize::from(native)] += c[1] - c[0];
            if !native {
                continue;
            }
            while let Some(g) = graphics.peek() {
                self.totals.overlap += c[1].min(g[1]).saturating_sub(c[0].max(g[0]));
                if g[1] > c[1] {
                    break;
                }
                graphics.next();
            }
        }
    }

    pub(super) fn line(&mut self, frequency: u64) -> String {
        let t = std::mem::take(&mut self.totals);
        let ms = |ticks: u64| ticks as f64 * 1000.0 / frequency as f64;
        format!(
            "guest compute totals: {} frames, {} rejected, {} native ({:.3} ms), {} fallback ({:.3} ms), {:.3} ms native overlapping graphics",
            t.frames,
            t.rejected,
            t.groups[1],
            ms(t.ticks[1]),
            t.groups[0],
            ms(t.ticks[0]),
            ms(t.overlap)
        )
    }
}
