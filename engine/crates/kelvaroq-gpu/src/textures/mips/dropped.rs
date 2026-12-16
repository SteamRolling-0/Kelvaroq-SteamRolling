use super::{GOING_FRAMES, VecDeque};

pub(super) fn record(
    going: &mut VecDeque<(u64, u64, u64)>,
    started: u64,
    frame: u64,
    bytes: u64,
    finished: Option<u64>,
) {
    if let Some(finished) = finished {
        while going.front().is_some_and(|&(submission, at, _)| {
            submission <= finished && frame.saturating_sub(at) >= GOING_FRAMES
        }) {
            going.pop_front();
        }
        if let Some((submission, at, total)) = going.back_mut()
            && (*submission, *at) == (started, frame)
        {
            *total += bytes;
            return;
        }
    }
    going.push_back((started, frame, bytes));
}
