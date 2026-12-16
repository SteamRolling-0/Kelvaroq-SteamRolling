use super::{HOLDING_QUEUES, Releaser, This, lock, queue, release_held};
use std::time::{Duration, Instant};

pub(super) fn ready(this: This) -> bool {
    ready_within(this, Duration::from_secs(10))
}

fn ready_within(this: This, limit: Duration) -> bool {
    if HOLDING_QUEUES.is_empty() {
        return true;
    }
    let start = Instant::now();
    loop {
        release_held(false, Releaser::Present);
        if this.is_null() || lock(&queue(this).held).is_empty() {
            return true;
        }
        if start.elapsed() >= limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}
