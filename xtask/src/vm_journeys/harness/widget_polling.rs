use std::{
    thread,
    time::{Duration, Instant},
};

const ACCESSIBILITY_TREE_POLL_PAUSE: Duration = Duration::from_millis(300);

pub fn poll_within<Found>(
    timeout: Duration,
    mut attempt: impl FnMut() -> Option<Found>,
) -> Option<Found> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(found) = attempt() {
            return Some(found);
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(ACCESSIBILITY_TREE_POLL_PAUSE);
    }
}

pub fn poll_until<Found>(
    awaited_condition: &str,
    timeout: Duration,
    attempt: impl FnMut() -> Option<Found>,
) -> Found {
    poll_within(timeout, attempt).unwrap_or_else(|| {
        panic!(
            "{awaited_condition} never happened within {}s",
            timeout.as_secs()
        )
    })
}
