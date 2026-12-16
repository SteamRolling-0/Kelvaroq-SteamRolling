// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::VecDeque;

use super::*;
use crate::submission::retire::{self, Origin};

pub(crate) const MOST: usize = 128;

struct Waiting {
    pooled: Arc<PooledAllocator>,
    origin: Origin,
}

static DUE: Mutex<[VecDeque<Waiting>; 2]> = Mutex::new([VecDeque::new(), VecDeque::new()]);

fn due() -> std::sync::MutexGuard<'static, [VecDeque<Waiting>; 2]> {
    DUE.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug, PartialEq, Eq)]
enum Refused {
    Full,
    Twice,
}

fn enter(
    due: &mut [VecDeque<Waiting>; 2],
    waiting: Waiting,
) -> Result<(), (Refused, Arc<PooledAllocator>)> {
    if due.iter().map(VecDeque::len).sum::<usize>() >= MOST {
        return Err((Refused::Full, waiting.pooled));
    }
    {
        let mut state = lock_state(&waiting.pooled);
        if state.due {
            drop(state);
            return Err((Refused::Twice, waiting.pooled));
        }
        state.due = true;
    }
    due[waiting.pooled.kind].push_back(waiting);
    retire::entered();
    Ok(())
}

pub(super) fn hand_over(pooled: Arc<PooledAllocator>) -> Result<(), Arc<PooledAllocator>> {
    let waiting = Waiting {
        pooled,
        origin: retire::origin(),
    };
    match enter(&mut due(), waiting) {
        Ok(()) => {
            retire::wake();
            Ok(())
        }
        Err((Refused::Full, pooled)) => Err(pooled),
        Err((Refused::Twice, _)) => crate::host::fail(format_args!(
            "a command allocator was handed over twice for one reset"
        )),
    }
}

pub(super) fn take_back(kind: usize, home: Option<&Arc<Home>>) -> Option<Arc<PooledAllocator>> {
    let mut due = due();
    let whose = |w: &Waiting| lock_state(&w.pooled).home.as_ref().map(Weak::as_ptr);
    let own = home.and_then(|h| {
        due[kind]
            .iter()
            .position(|w| whose(w) == Some(Arc::as_ptr(h)))
    });
    let at = own.or_else(|| due[kind].iter().position(|w| whose(w).is_none()))?;
    let waiting = due[kind].remove(at)?;
    lock_state(&waiting.pooled).due = false;
    drop(due);
    retire::left();
    retire::taken_back();
    Some(waiting.pooled)
}

pub(crate) fn reset_due() {
    loop {
        let next = {
            let mut due = due();
            let next = due[DIRECT].pop_front().or_else(|| due[COPY].pop_front());
            if let Some(w) = &next {
                lock_state(&w.pooled).due = false;
            }
            next
        };
        let Some(Waiting { pooled, origin }) = next else {
            return;
        };
        retire::run_for(origin, || super::recycle(pooled));
        retire::left();
    }
}

#[cfg(test)]
pub(super) fn waiting(kind: usize) -> usize {
    due()[kind].len()
}
