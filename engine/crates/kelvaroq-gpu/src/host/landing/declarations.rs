use super::{Declared, HostList, Step};
use crate::memory::shadow::Shadow;
use crate::submission::record_workers::{self, Ticket};
use std::sync::Arc;

fn visit(runs: &[&HostList], mut add: impl FnMut(&Arc<Shadow>, usize, usize)) {
    for list in runs {
        for step in &list.deferred().copies {
            if let Step::GpuWrite(shadow, address, len) = step {
                add(shadow, *address, *len);
            }
        }
        for (shadow, address, len) in list
            .card_declared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
        {
            add(shadow, *address, *len);
        }
    }
}

type Groups<T> = Vec<(Arc<T>, Vec<(usize, usize)>)>;

fn group<T>(entries: Vec<(Arc<T>, usize, usize)>) -> Groups<T> {
    use crate::host::{FastMap, FastSet};
    let mut owners: FastMap<usize, usize> = FastMap::default();
    let mut seen = FastSet::default();
    let mut groups = Groups::new();
    for (owner, start, len) in entries {
        let key = Arc::as_ptr(&owner) as usize;
        if seen.insert((key, start, len)) {
            let index = *owners.entry(key).or_insert_with(|| {
                groups.push((owner, Vec::new()));
                groups.len() - 1
            });
            groups[index].1.push((start, start + len));
        }
    }
    groups
}

pub(in crate::host) fn prepare(runs: &[&HostList]) -> Option<Ticket<Vec<Declared>>> {
    if !record_workers::enabled() {
        return None;
    }
    let mut entries = Vec::new();
    visit(runs, |owner, start, len| {
        entries.push((owner.clone(), start, len))
    });
    Some(if entries.len() < 2 {
        Ticket::Ready(group(entries))
    } else {
        record_workers::workers().record(move || group(entries))
    })
}

pub(in crate::host) fn collect(
    runs: &[&HostList],
    pending: Option<Ticket<Vec<Declared>>>,
) -> Vec<Declared> {
    if let Some(ticket) = pending {
        return ticket.join_measured();
    }
    let mut groups = Groups::new();
    visit(runs, |owner, start, len| {
        let range = (start, start + len);
        match groups.iter_mut().find(|(s, _)| Arc::ptr_eq(s, owner)) {
            Some((_, ranges)) => {
                if !ranges.contains(&range) {
                    ranges.push(range);
                }
            }
            None => groups.push((owner.clone(), vec![range])),
        }
    });
    groups
}
