use super::{CATEGORIES, PAGE, Title};
use std::sync::OnceLock;

pub(crate) mod live;

pub const WORDS: [&str; 3] = ["game", "reduced", "auto"];
pub const ENV: &str = "KELVAROQ_TEXTURE_BUDGET";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Game,
    Reduced,
    Auto,
}

impl Mode {
    pub fn parse(value: &str) -> Self {
        match WORDS
            .iter()
            .position(|word| value.trim().eq_ignore_ascii_case(word))
        {
            Some(1) => Self::Reduced,
            Some(2) => Self::Auto,
            _ => Self::Game,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Game => WORDS[0],
            Self::Reduced => WORDS[1],
            Self::Auto => WORDS[2],
        }
    }

    fn target(self, dedicated: u64, process: u64, automatic: bool, third: bool) -> u64 {
        if self == Self::Game || (self == Self::Auto && !recommended(dedicated)) {
            return 0;
        }
        let available = dedicated.min(process);
        if self == Self::Auto && automatic && !third && available != 0 {
            pages(available.saturating_sub(2560 << 20).max(2500 << 20))
        } else {
            pages(available / 3)
        }
    }
}

static SETTING: OnceLock<Mode> = OnceLock::new();

pub fn set_startup(mode: Mode) {
    let _ = SETTING.set(mode);
}

pub fn forced() -> Option<Mode> {
    std::env::var_os(ENV).map(|s| Mode::parse(&s.to_string_lossy()))
}

fn recommended(bytes: u64) -> bool {
    (1..crate::memory::card_budget::CAP_UNDER).contains(&bytes)
}

fn pages(bytes: u64) -> u64 {
    bytes / PAGE as u64 * PAGE as u64
}

pub(super) fn scaled(category: u64, target: u64, pool: u64) -> u64 {
    if target >= pool {
        return category;
    }
    pages((u128::from(category) * u128::from(target) / u128::from(pool)) as u64)
}

fn third_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| third_asked(std::env::var("KELVAROQ_STREAM_THIRD").ok().as_deref()))
}

fn third_asked(value: Option<&str>) -> bool {
    value.is_none_or(|v| v.trim() != "0")
}

fn card_size(dedicated: u64, limit: u64, third: bool) -> u64 {
    if third && limit != 0 && dedicated != 0 { dedicated.min(limit) } else { dedicated }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Parts {
    mode: Mode,
    rule: u64,
    launch: u64,
    cap: u64,
}

fn parts(
    mode: Option<Mode>,
    automatic: bool,
    third: bool,
    dedicated: u64,
    process: u64,
    asked: u64,
) -> Parts {
    let mode = mode.unwrap_or(if automatic { Mode::Auto } else { Mode::Game });
    let rule = mode.target(dedicated, process, automatic, third);
    if asked != 0 && (third || (automatic && recommended(dedicated))) {
        Parts {
            mode,
            rule,
            launch: asked,
            cap: 0,
        }
    } else {
        Parts {
            mode,
            rule,
            launch: 0,
            cap: asked,
        }
    }
}

fn lower(a: u64, b: u64) -> u64 {
    match (a, b) {
        (0, x) | (x, 0) => x,
        (a, b) => a.min(b),
    }
}

#[cfg(test)]
fn limits(
    mode: Option<Mode>,
    automatic: bool,
    third: bool,
    dedicated: u64,
    process: u64,
    asked: u64,
) -> (Mode, u64, u64) {
    let p = parts(mode, automatic, third, dedicated, process, asked);
    (p.mode, lower(p.launch, p.rule), p.cap)
}

fn effective(target: u64, pool: u64) -> u64 {
    if target > 0 && target < pool {
        target
    } else {
        pool
    }
}

fn live_split(p: Parts, pool: u64, live: bool) -> (u64, Option<u64>) {
    let all = lower(p.launch, p.rule);
    if !live || p.rule == 0 {
        return (all, None);
    }
    let start = effective(p.launch, pool);
    let held = effective(all, pool);
    if held >= start {
        (all, None)
    } else {
        (p.launch, Some(held))
    }
}

fn held_fit(held: u64, start: u64, pool: u64) -> u64 {
    let start = effective(start, pool);
    if start == 0 {
        return 0;
    }
    ((u128::from(held) * u128::from(pool) / u128::from(start)) as u64).min(pool) & !0xFFFF
}

fn refill(start: &[u64; CATEGORIES], fit: u64, pool: u64) -> u64 {
    let under: u64 = start.iter().map(|&c| scaled(c, fit, pool)).sum();
    start.iter().sum::<u64>().saturating_sub(under)
}

pub(super) fn apply(title: &Title, asked: u64) {
    let automatic = std::env::var("KELVAROQ_SMALL_CARD_STREAM")
        .ok()
        .is_none_or(|s| s.trim() != "0");
    let third = third_on();
    let choice = forced().or(SETTING.get().copied());
    let (dedicated, process) = if !automatic && choice.unwrap_or_default() == Mode::Game {
        (0, 0)
    } else {
        let process = crate::memory::card_budget::figures().map_or(0, |f| f.system);
        let limit = crate::memory::card_budget::requested();
        (card_size(crate::memory::ballast::effective_size(), limit, third), process)
    };
    let p = parts(choice, automatic, third, dedicated, process, asked);
    let mode = p.mode;
    super::lower_budget(p.cap);
    let pool_now = unsafe { (title.budget as *const u64).read_volatile() };
    let live = live::on() && choice.is_none();
    let (target, held) = live_split(p, pool_now, live);
    let (pool, before, after) = unsafe {
        apply_categories(
            title.budget as *const u64,
            title.categories as *mut u64,
            target,
        )
    };
    if let Some(fit) = held.map(|h| held_fit(h, target, pool)) {
        live::hold(fit, refill(&after, fit, pool));
    }
    tracing::info!(
        mode = mode.word(),
        third,
        live,
        pool,
        target,
        held = held.unwrap_or(0),
        dedicated,
        process,
        ?before,
        ?after,
        "texture streaming budgets (bytes; KELVAROQ_STREAM_THIRD: a third of the card under 10 GiB, the \
         launch's target on the categories alone, on unless 0; KELVAROQ_STREAM_THIRD_LIVE: the \
         small card's target held until the card's use stays past the system's budget, on unless 0)"
    );
}

unsafe fn apply_categories(
    reserve: *const u64,
    categories: *mut u64,
    target: u64,
) -> (u64, [u64; CATEGORIES], [u64; CATEGORIES]) {
    let pool = unsafe { reserve.read_volatile() };
    let before = std::array::from_fn(|i| unsafe { categories.add(i).read_volatile() });
    let mut after = before;
    if target > 0 && target < pool {
        after = before.map(|category| scaled(category, target, pool));
        for (i, &value) in after.iter().enumerate() {
            unsafe { categories.add(i).write_volatile(value) };
        }
    }
    (pool, before, after)
}
