use super::{
    CLEAN_IN_A_ROW, FADE_IN, FADE_OUT, LEAST, PIPELINES_LEFT, Phase, QUIET_SECONDS, State,
    WORLD_DRAWS, settled,
};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::time::{Duration, Instant};

static FULLSCREEN: AtomicBool = AtomicBool::new(false);

pub fn set_prep_fullscreen(fullscreen: bool) {
    FULLSCREEN.store(fullscreen, Ordering::Relaxed);
}

fn parse(value: &str) -> Option<bool> {
    match value.trim() {
        "fullscreen" => Some(true),
        "badge" => Some(false),
        _ => None,
    }
}

pub fn prep_override() -> Option<bool> {
    static MODE: OnceLock<Option<bool>> = OnceLock::new();
    *MODE.get_or_init(|| {
        std::env::var("KELVAROQ_PREP_OVERLAY")
            .ok()
            .as_deref()
            .and_then(parse)
    })
}

pub(super) fn fullscreen() -> bool {
    prep_override().unwrap_or_else(|| FULLSCREEN.load(Ordering::Relaxed))
}

#[derive(Default)]
pub(super) struct Progress {
    peak: u64,
    percent: Option<u8>,
}

impl State {
    pub(super) fn ready(&self, elapsed: Duration, pending: u64, without_tiles: bool) -> bool {
        elapsed >= LEAST
            && self.quiet >= QUIET_SECONDS
            && without_tiles
            && pending <= PIPELINES_LEFT
    }

    pub(super) fn update_progress(&mut self, now: Instant, draws: u64, pending: u64) {
        let left = pending.saturating_sub(PIPELINES_LEFT);
        self.progress.peak = self.progress.peak.max(left);
        if draws >= WORLD_DRAWS && self.progress.percent.is_none() {
            self.progress.percent = Some(0);
        }
        let (Some(percent), Some(start)) = (self.progress.percent, self.game_at) else {
            return;
        };
        let elapsed = now.duration_since(start);
        let clean = self.clean >= CLEAN_IN_A_ROW || settled(&self.medians);
        if self.ready(elapsed, pending, clean) {
            self.progress.percent = Some(100);
        } else {
            let time = (elapsed.as_secs_f32() / LEAST.as_secs_f32()).min(1.0);
            let quiet = self.quiet.min(QUIET_SECONDS) as f32 / QUIET_SECONDS as f32;
            let picture = if clean {
                1.0
            } else {
                self.clean as f32 / CLEAN_IN_A_ROW as f32
            };
            let pipelines = 1.0 - left as f32 / self.progress.peak.max(1) as f32;
            let estimate = (25.0 * (time + quiet + picture + pipelines)) as u8;
            self.progress.percent = Some(percent.max(estimate.min(99)));
        }
    }

    pub(super) fn view(&self, now: Instant, fullscreen: bool) -> View {
        let alpha = match self.phase {
            Phase::Up => self.up_at.map_or(1.0, |at| {
                now.duration_since(at).as_secs_f32() / FADE_IN.as_secs_f32()
            }),
            Phase::Down => {
                1.0 - self.down_at.map_or(1.0, |at| {
                    now.duration_since(at).as_secs_f32() / FADE_OUT.as_secs_f32()
                })
            }
            _ => 0.0,
        };
        let badge = !fullscreen && matches!(self.phase, Phase::Up | Phase::Down);
        View {
            opacity: (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
            percent: if badge { self.progress.percent } else { None },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::overlay) struct View {
    pub(super) opacity: u8,
    pub(super) percent: Option<u8>,
}

impl View {
    pub(super) fn opaque(self) -> bool {
        self.opacity == 255 && self.percent.is_none()
    }

    fn pack(self) -> u16 {
        u16::from_le_bytes([self.opacity, self.percent.unwrap_or(u8::MAX)])
    }

    fn unpack(bits: u16) -> Self {
        let [opacity, value] = bits.to_le_bytes();
        Self {
            opacity,
            percent: (value != u8::MAX).then_some(value),
        }
    }
}

static VIEW: AtomicU16 = AtomicU16::new(u16::from_le_bytes([0, u8::MAX]));

pub(super) fn publish(view: View) {
    VIEW.store(view.pack(), Ordering::Release);
}

pub(super) fn current() -> View {
    View::unpack(VIEW.load(Ordering::Acquire))
}

#[cfg(feature = "menu-captures")]
pub(in crate::overlay) fn capture_view() -> View {
    use super::{DARK_FRAMES, advance, initial};
    let start = Instant::now();
    let mut state = initial(start, 0);
    advance(&mut state, start, WORLD_DRAWS, 0, 0, false);
    for _ in 0..DARK_FRAMES {
        advance(&mut state, start, 0, 0, 0, false);
    }
    let entry = start + FADE_IN;
    advance(&mut state, entry, WORLD_DRAWS, 112, 0, false);
    let at = entry + Duration::from_secs(1);
    state.clean = CLEAN_IN_A_ROW;
    advance(&mut state, at, WORLD_DRAWS, 40, 0, false);
    state.view(at, fullscreen())
}
