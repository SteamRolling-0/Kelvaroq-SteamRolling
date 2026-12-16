use std::sync::LazyLock;
use std::time::{Duration, Instant};

const DEFAULT_MARGIN_US: u64 = 1500;
const MAX_MARGIN_US: u64 = 4000;

static MARGIN: LazyLock<Duration> = LazyLock::new(|| {
    let value = std::env::var("KELVAROQ_FRAME_SPIN_MARGIN").ok();
    let spin = margin(value.as_deref());
    if let Some(value) = value {
        tracing::info!(
            "frame pacing: KELVAROQ_FRAME_SPIN_MARGIN={value:?}, the end of a tick wait spun for \
             {} us",
            spin.as_micros()
        );
    }
    spin
});

fn margin(value: Option<&str>) -> Duration {
    let micros = value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(DEFAULT_MARGIN_US, |us| us.min(MAX_MARGIN_US));
    Duration::from_micros(micros)
}

pub(super) fn wait_until(deadline: Instant, wait: Duration) {
    if MARGIN.is_zero() {
        std::thread::sleep(wait);
        return;
    }
    if wait.is_zero() {
        return;
    }
    let sleep = coarse_wait(deadline.saturating_duration_since(Instant::now()), *MARGIN);
    if !sleep.is_zero() {
        std::thread::sleep(sleep);
    }
    let spin = crate::diag::frame_file::spin_starts();
    while Instant::now() < deadline {
        std::hint::spin_loop();
    }
    crate::diag::frame_file::spin_ended(spin);
}

fn coarse_wait(left: Duration, margin: Duration) -> Duration {
    left.saturating_sub(margin)
}

#[test]
fn capped_ticks_reserve_the_final_windows_timer_interval() {
    let default = margin(None);
    for hz in [30, 40, 60] {
        let period = Duration::from_secs(1) / hz;
        assert_eq!(
            period - coarse_wait(period, default),
            Duration::from_micros(1500)
        );
        assert_eq!(coarse_wait(period, Duration::ZERO), period);
    }
    assert_eq!(
        coarse_wait(Duration::from_micros(200), default),
        Duration::ZERO
    );
}

#[test]
fn the_spin_margin_is_read_in_microseconds_and_capped() {
    let us = Duration::from_micros;
    assert_eq!(margin(None), us(1500), "unset: the default");
    assert_eq!(
        margin(Some("0")),
        Duration::ZERO,
        "zero: the whole wait slept"
    );
    assert_eq!(margin(Some(" 0 ")), Duration::ZERO);
    assert_eq!(margin(Some("1")), us(1));
    assert_eq!(margin(Some("750")), us(750));
    assert_eq!(margin(Some(" 2500\n")), us(2500));
    assert_eq!(margin(Some("4000")), us(4000));
    assert_eq!(margin(Some("4001")), us(4000), "capped");
    assert_eq!(margin(Some("18446744073709551615")), us(4000));
    for unread in ["", "on", "-5", "1.5", "1500us", "99999999999999999999"] {
        assert_eq!(margin(Some(unread)), us(1500), "{unread:?}: the default");
    }
}
