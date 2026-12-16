// Copyright (C) 2026 the Kelvaroq contributors.
// SPDX-License-Identifier: GPL-3.0-or-later

pub(crate) const SMALL_PC_MB: u64 = 16 * 1024 + 512;
pub(crate) const SMALL_MARGIN_MB: u64 = 4096;
pub(crate) const SMALL_JOB_MB: u64 = 24 * 1024;
pub(crate) const PRESSED_AVAILABLE_MB: u64 = 2048;
pub(crate) const PRESSED_PERCENT: u64 = 90;
pub(crate) const THRESHOLD_LEAST_MB: u64 = 1536;
pub(crate) const THRESHOLD_HYSTERESIS_MB: u64 = 512;
pub(crate) const MB_PER_WORKER: u64 = 512;
pub(crate) const EMULATED_OTHERS_MB: u64 = 3584;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Job {
    pub(crate) process_limit_mb: u64,
    pub(crate) job_limit_mb: u64,
}

impl Job {
    pub(crate) fn limit_mb(&self) -> u64 {
        match (self.process_limit_mb, self.job_limit_mb) {
            (0, j) => j,
            (p, 0) => p,
            (p, j) => p.min(j),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Room {
    pub(crate) margin_mb: u64,
    pub(crate) available_mb: u64,
    pub(crate) total_mb: u64,
    pub(crate) committed_mb: u64,
    pub(crate) limit_mb: u64,
    pub(crate) job_limit_mb: u64,
}

impl Room {
    pub(crate) const UNKNOWN: Room = Room {
        margin_mb: u64::MAX >> 20,
        available_mb: u64::MAX >> 20,
        total_mb: 0,
        committed_mb: 0,
        limit_mb: 0,
        job_limit_mb: 0,
    };

    pub(crate) fn budget_mb(&self, physical: bool, keep_mb: u64) -> u64 {
        if physical {
            self.available_mb
                .saturating_sub(keep_mb)
                .min(self.margin_mb)
        } else {
            self.margin_mb
        }
    }

    pub(crate) fn pool_recovery_mb(&self, current: u64, used: u64, next: u64) -> u64 {
        let spare = self.available_mb.saturating_sub(PRESSED_AVAILABLE_MB);
        next.min(current.max(used.saturating_add(spare)))
    }

    pub(crate) fn small(&self, physical: bool) -> bool {
        (self.total_mb > 0 && self.total_mb <= SMALL_PC_MB)
            || self.budget_mb(physical, 0) < SMALL_MARGIN_MB
            || (self.job_limit_mb > 0 && self.job_limit_mb <= SMALL_JOB_MB)
    }

    pub(crate) fn pressed(&self) -> bool {
        self.available_mb < PRESSED_AVAILABLE_MB
            || (self.limit_mb > 0
                && self.committed_mb.saturating_mul(100)
                    >= self.limit_mb.saturating_mul(PRESSED_PERCENT))
    }

    pub(crate) fn eighth(&self, least: u64, most: u64) -> u64 {
        ((self.available_mb.min(self.margin_mb) << 20) / 8).clamp(least, most)
    }

    pub(crate) fn pc_block(&self, wanted: u64, least: u64) -> Option<u64> {
        let margin_floor = threshold_mb(self.limit_mb).max(THRESHOLD_LEAST_MB);
        let fits = |bytes: u64| {
            let mb = bytes.div_ceil(1 << 20);
            self.available_mb >= mb + PRESSED_AVAILABLE_MB && self.margin_mb >= mb + margin_floor
        };
        let mut block = wanted;
        while block >= least.max(1) {
            if fits(block) {
                return Some(block);
            }
            block /= 2;
        }
        None
    }
}

pub(crate) fn room_of(
    [total, available, limit, margin]: [u64; 4],
    emulated: Option<u64>,
    job: Job,
    private_mb: u64,
) -> Room {
    let (total, available) = match emulated {
        Some(e) => (
            e,
            available.min(
                e.saturating_sub(EMULATED_OTHERS_MB)
                    .saturating_sub(private_mb),
            ),
        ),
        None => (total, available),
    };
    let mut tightest = (margin, limit.saturating_sub(margin), limit);
    for job_limit in [job.process_limit_mb, job.job_limit_mb] {
        let left = job_limit.saturating_sub(private_mb);
        if job_limit > 0 && left < tightest.0 {
            tightest = (left, private_mb.min(job_limit), job_limit);
        }
    }
    Room {
        margin_mb: tightest.0,
        available_mb: available,
        total_mb: total,
        committed_mb: tightest.1,
        limit_mb: tightest.2,
        job_limit_mb: job.limit_mb(),
    }
}

pub(crate) fn threshold_mb(limit_mb: u64) -> u64 {
    if limit_mb == 0 {
        0
    } else {
        THRESHOLD_LEAST_MB.max(limit_mb / 10)
    }
}

pub(crate) fn margin_pressed(margin_mb: u64, limit_mb: u64, was: bool) -> bool {
    let threshold = threshold_mb(limit_mb);
    if threshold == 0 {
        return false;
    }
    if was {
        margin_mb < threshold + THRESHOLD_HYSTERESIS_MB
    } else {
        margin_mb < threshold
    }
}

pub(crate) fn arena_emergency(margin_mb: u64, limit_mb: u64, bytes: u64) -> bool {
    let threshold = threshold_mb(limit_mb);
    threshold != 0 && margin_mb.saturating_sub(bytes.div_ceil(1 << 20)) < threshold / 4
}

pub(crate) const COMFORT_MB: u64 = 1024;
pub(crate) const POOL_DOWN_MB: u64 = 256;
pub(crate) const POOL_UP_MB: u64 = 128;
pub(crate) const CARD_DOWN_MB: u64 = 512;
pub(crate) const CARD_UP_MB: u64 = 128;

pub(crate) fn pool_budget_step(
    own_mb: u64,
    current_mb: u64,
    used_mb: u64,
    margin_mb: u64,
    limit_mb: u64,
) -> u64 {
    pool_budget_step_over(own_mb, current_mb, used_mb, margin_mb, limit_mb, 0)
}

fn pool_budget_step_over(
    own_mb: u64,
    current_mb: u64,
    used_mb: u64,
    margin_mb: u64,
    limit_mb: u64,
    floor_mb: u64,
) -> u64 {
    let threshold = threshold_mb(limit_mb);
    if threshold == 0 || own_mb == 0 {
        return current_mb;
    }
    let floor = (own_mb / 2).max(floor_mb).min(own_mb);
    if margin_mb < threshold {
        let goal = used_mb
            .saturating_sub(threshold - margin_mb)
            .max(floor)
            .min(current_mb);
        goal.max(current_mb.saturating_sub(POOL_DOWN_MB))
    } else if margin_mb >= threshold + COMFORT_MB {
        (current_mb + POOL_UP_MB).min(own_mb)
    } else {
        current_mb
    }
}

pub(crate) const STARVED_REFUSALS: u64 = 1000;
pub(crate) const STARVED_SECONDS: u32 = 2;
pub(crate) const POOL_YIELD_MB: u64 = 256;
pub(crate) const OWN_SPENT_MB: u64 = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PoolWatch {
    pub(crate) starved_s: u32,
    pub(crate) floor_mb: u64,
    pub(crate) fit_mb: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Watched {
    Rule,
    Yielded,
    Held,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PoolStep {
    pub(crate) pool_mb: u64,
    pub(crate) fit_mb: u64,
    pub(crate) watched: Watched,
}

impl PoolWatch {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        &mut self,
        own_mb: u64,
        pool_mb: u64,
        used_mb: u64,
        margin_mb: u64,
        limit_mb: u64,
        refused: u64,
        own_spent: bool,
    ) -> PoolStep {
        let fit_now = if self.fit_mb == 0 {
            pool_mb
        } else {
            self.fit_mb.min(own_mb)
        };
        let starved = refused >= STARVED_REFUSALS && pool_mb < own_mb;
        self.starved_s = if starved {
            self.starved_s.saturating_add(1)
        } else {
            0
        };
        if self.starved_s >= STARVED_SECONDS && threshold_mb(limit_mb) != 0 {
            let (next, watched) = if arena_emergency(margin_mb, limit_mb, POOL_YIELD_MB << 20) {
                (pool_mb, Watched::Held)
            } else {
                ((pool_mb + POOL_YIELD_MB).min(own_mb), Watched::Yielded)
            };
            self.floor_mb = self.floor_mb.max(next);
            self.fit_mb = if watched == Watched::Yielded {
                fit_now.max(next)
            } else {
                fit_now
            };
            return PoolStep {
                pool_mb: next,
                fit_mb: self.fit_mb,
                watched,
            };
        }
        let fit =
            pool_budget_step_over(own_mb, fit_now, used_mb, margin_mb, limit_mb, self.floor_mb);
        let fit = if own_spent { fit } else { fit.max(fit_now) };
        self.fit_mb = fit;
        PoolStep {
            pool_mb: fit.max(used_mb.min(pool_mb)),
            fit_mb: fit,
            watched: Watched::Rule,
        }
    }
}

pub(crate) fn card_cut_step(cut_mb: u64, margin_mb: u64, limit_mb: u64, budget_mb: u64) -> u64 {
    let threshold = threshold_mb(limit_mb);
    if threshold == 0 {
        return 0;
    }
    if margin_mb < threshold {
        (cut_mb + (threshold - margin_mb).min(CARD_DOWN_MB)).min(budget_mb / 2)
    } else if margin_mb >= threshold + COMFORT_MB {
        cut_mb.saturating_sub(CARD_UP_MB)
    } else {
        cut_mb
    }
}

pub(crate) fn card_cap(budget_mb: u64, used_mb: u64, margin_mb: u64, limit_mb: u64) -> Option<u64> {
    let threshold = threshold_mb(limit_mb);
    if threshold == 0 || margin_mb >= threshold {
        return None;
    }
    Some(used_mb.saturating_sub(threshold - margin_mb).clamp(budget_mb / 2, budget_mb))
}

pub(crate) const CARD_GIVE_LEAST_MB: u64 = 64;

pub(crate) fn card_cap_given(
    budget_mb: u64,
    used_mb: u64,
    margin_mb: u64,
    limit_mb: u64,
    givable_mb: u64,
) -> Option<u64> {
    card_cap_given_by(budget_mb, used_mb, margin_mb, limit_mb, givable_mb, budget_for_target_mb)
}

pub(crate) fn budget_for_target_mb(target_mb: u64) -> u64 {
    crate::memory::card_budget::physical::budget_for(target_mb << 20).div_ceil(1 << 20)
}

pub(crate) fn card_cap_given_by(
    budget_mb: u64,
    used_mb: u64,
    margin_mb: u64,
    limit_mb: u64,
    givable_mb: u64,
    budget_for_target_mb: impl FnOnce(u64) -> u64,
) -> Option<u64> {
    let threshold = threshold_mb(limit_mb);
    if threshold == 0 || margin_mb >= threshold {
        return None;
    }
    let give = (threshold - margin_mb).min(givable_mb);
    if give < CARD_GIVE_LEAST_MB {
        return None;
    }
    Some(budget_for_target_mb(used_mb.saturating_sub(give)).clamp(budget_mb / 2, budget_mb))
}

pub(crate) const CAP_LARGE_PC_MB: u64 = 24 * 1024;

pub(crate) fn card_cap_binds(
    large_pc_rule: bool,
    total_mb: u64,
    job_limit_mb: u64,
    margin_mb: u64,
    limit_mb: u64,
) -> bool {
    let large = total_mb > CAP_LARGE_PC_MB && (job_limit_mb == 0 || job_limit_mb > CAP_LARGE_PC_MB);
    !large_pc_rule || !large || arena_emergency(margin_mb, limit_mb, 0)
}

pub(crate) const CAP_STILL_S: u64 = 20;
pub(crate) const CAP_REST_S: u64 = 60;
pub(crate) const CAP_FALL_MB: u64 = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct CapWatch {
    since_s: Option<u64>,
    used_at_mb: u64,
    lifted_until_s: u64,
}

impl CapWatch {
    pub(crate) fn step(&mut self, now_s: u64, used_mb: u64, cap: Option<u64>) -> (Option<u64>, bool) {
        if now_s < self.lifted_until_s {
            return (None, false);
        }
        let Some(cap) = cap else {
            self.since_s = None;
            return (None, false);
        };
        match self.since_s {
            Some(since) if used_mb + CAP_FALL_MB > self.used_at_mb => {
                if now_s.saturating_sub(since) >= CAP_STILL_S {
                    self.since_s = None;
                    self.lifted_until_s = now_s + CAP_REST_S;
                    return (None, true);
                }
                (Some(cap), false)
            }
            _ => {
                self.since_s = Some(now_s);
                self.used_at_mb = used_mb;
                (Some(cap), false)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Caps {
    pub(crate) room: Room,
    physical: bool,
    pub(crate) snapshot_pool: u64,
    pub(crate) read_ahead: u64,
    pub(crate) pieces_waiting: u64,
    pub(crate) idle_scratch: u64,
}

impl Caps {
    pub(crate) fn of(room: Room, physical: bool) -> Caps {
        Caps {
            room,
            physical,
            snapshot_pool: room.eighth(32 << 20, 256 << 20),
            read_ahead: room.eighth(16 << 20, 256 << 20),
            pieces_waiting: if room.small(physical) {
                96 << 20
            } else {
                256 << 20
            },
            idle_scratch: if room.pressed() { 64 << 20 } else { 128 << 20 },
        }
    }

    pub(crate) fn worker_bound(&self, keep_mb: u64) -> (usize, u64) {
        let mb = self.room.budget_mb(self.physical, keep_mb);
        ((mb / MB_PER_WORKER).clamp(1, 64) as usize, mb)
    }
}
