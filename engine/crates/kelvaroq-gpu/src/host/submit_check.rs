use super::flights::Late;
use std::collections::VecDeque;
use std::fmt::Write;
use std::sync::{Mutex, OnceLock};

const HISTORY: usize = 24;
const SWITCH: &str = "KELVAROQ_RDNA2_SUBMIT_CHECK";
static CHECK: OnceLock<Mutex<Check>> = OnceLock::new();

pub(super) fn start(vendor: u32, device: u32) {
    if selected(std::env::var_os(SWITCH).as_deref(), vendor, device) {
        CHECK.get_or_init(|| Mutex::new(Check::default()));
        tracing::info!(target: "kelvaroq_gpu::host", "RDNA2 submission check enabled");
    }
}

fn selected(value: Option<&std::ffi::OsStr>, vendor: u32, device: u32) -> bool {
    value.is_some_and(|v| v == "1") && matches!((vendor, device), (0x1002, 0x73a0..=0x743f))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Batch {
    number: u64,
    queue: usize,
    fence: u64,
}

#[derive(Clone, Copy)]
enum Event {
    Sent(Batch, usize),
    Prefix {
        completed: [u64; 2],
        taken: usize,
        eligible: usize,
    },
    Lost([Option<u64>; 2]),
    EarlySlot {
        stamp: u64,
        started: u64,
        finished: u64,
    },
    Landed(u64, usize),
    Dropping {
        finished: u64,
        newest: u64,
        count: usize,
    },
}

#[derive(Clone, Copy)]
struct Sample {
    at: u64,
    event: Event,
    held: Option<Batch>,
}

#[derive(Clone, Default)]
struct Check {
    held: Option<Batch>,
    first_mismatch: Option<Sample>,
    first_early_slot: Option<Sample>,
    recent: VecDeque<Sample>,
}

impl Check {
    fn record(&mut self, event: Event, mismatch: bool) {
        let sample = Sample {
            at: super::now_us(),
            event,
            held: self.held,
        };
        if mismatch {
            self.first_mismatch.get_or_insert(sample);
        }
        if matches!(event, Event::EarlySlot { .. }) {
            self.first_early_slot.get_or_insert(sample);
        }
        if self.recent.len() == HISTORY {
            self.recent.pop_front();
        }
        self.recent.push_back(sample);
    }

    fn sent(&mut self, batch: Batch, lists: usize) {
        self.held.get_or_insert(batch);
        self.record(Event::Sent(batch, lists), false);
    }

    fn sample(
        &mut self,
        line: impl Iterator<Item = Option<Batch>>,
        values: [Option<u64>; 2],
        taken: usize,
    ) {
        let [Some(graphics), Some(compute)] = values else {
            self.record(Event::Lost(values), false);
            return;
        };
        let completed = [graphics, compute];
        if completed.contains(&u64::MAX) {
            self.record(Event::Lost(values), false);
            return;
        }
        self.held = None;
        let mut eligible = 0;
        for entry in line {
            if let Some(batch) = entry
                && batch.fence > completed[batch.queue]
            {
                self.held = Some(batch);
                break;
            }
            eligible += 1;
        }
        self.record(
            Event::Prefix {
                completed,
                taken,
                eligible,
            },
            taken != eligible,
        );
    }

    fn landed(&mut self, last: u64, batches: usize) {
        let early = self.held.is_some_and(|b| last >= b.number);
        self.record(Event::Landed(last, batches), early);
    }

    fn dropping(&mut self, finished: u64, newest: u64, count: usize) {
        if finished == u64::MAX {
            return;
        }
        let early = newest > finished || self.held.is_some_and(|b| newest >= b.number);
        self.record(
            Event::Dropping {
                finished,
                newest,
                count,
            },
            early,
        );
    }
}

fn observe(f: impl FnOnce(&mut Check)) {
    if let Some(check) = CHECK.get() {
        f(&mut check.lock().unwrap_or_else(|e| e.into_inner()));
    }
}

pub(super) fn sent(number: u64, queue: usize, fence: u64, lists: usize) {
    observe(|check| {
        check.sent(
            Batch {
                number,
                queue,
                fence,
            },
            lists,
        )
    });
}

pub(super) fn sample(line: &[Late], values: [Option<u64>; 2], taken: usize) {
    observe(|check| {
        let batches = line.iter().map(|item| match item {
            Late::Run(flight) => Some(Batch {
                number: flight.number,
                queue: flight.queue,
                fence: flight.fence,
            }),
            _ => None,
        });
        check.sample(batches, values, taken);
    });
}

pub(super) fn landed(last: u64, batches: usize) {
    observe(|check| check.landed(last, batches));
}

pub(crate) fn early_slot(stamp: u64, started: u64, finished: u64) {
    observe(|check| {
        check.record(
            Event::EarlySlot {
                stamp,
                started,
                finished,
            },
            false,
        )
    });
}

pub(super) fn dropping(finished: u64, count: usize, newest: impl FnOnce() -> Option<u64>) {
    if CHECK.get().is_some()
        && finished != u64::MAX
        && let Some(number) = newest()
    {
        observe(|check| check.dropping(finished, number, count));
    }
}

impl Sample {
    fn append(self, text: &mut String) -> std::fmt::Result {
        write!(text, "\n  {} us ", self.at)?;
        match self.event {
            Event::Sent(batch, lists) => write!(text, "sent {batch:?} detached={lists}")?,
            Event::Prefix {
                completed,
                taken,
                eligible,
            } => {
                write!(
                    text,
                    "completed={completed:?} taken={taken} eligible={eligible}"
                )?;
            }
            Event::Lost(values) => write!(text, "lost fences={values:?}")?,
            Event::EarlySlot {
                stamp,
                started,
                finished,
            } => {
                write!(
                    text,
                    "forced slot stamp={stamp} started={started} finished={finished}"
                )?;
            }
            Event::Landed(last, batches) => write!(text, "landed={last} batches={batches}")?,
            Event::Dropping {
                finished,
                newest,
                count,
            } => {
                write!(text, "dropping={count} newest={newest} finished={finished}")?;
            }
        }
        write!(text, " held={:?}", self.held)
    }
}

pub(super) fn append_to(text: &mut String) {
    let Some(check) = CHECK.get() else { return };
    text.push_str("; RDNA2 submission check [graphics, compute]");
    let Ok(snapshot) = check.try_lock().map(|check| check.clone()) else {
        text.push_str(" unavailable");
        return;
    };
    if snapshot.recent.is_empty() {
        text.push_str(" no submission sample");
        return;
    }
    if let Some(first) = snapshot.first_mismatch {
        text.push_str(" first mismatch");
        let _ = first.append(text);
    }
    if let Some(first) = snapshot.first_early_slot {
        text.push_str(" first early return");
        let _ = first.append(text);
    }
    text.push_str(" recent:");
    for sample in snapshot.recent {
        let _ = sample.append(text);
    }
}
