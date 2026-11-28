//! Bounded Windows secret-clear retry policy, testable without a desktop.
use std::time::Duration;

// Each native attempt may spend 250 ms opening the clipboard. Together with
// capped backoff this bounds the entire operation to less than 40 seconds.
const ATTEMPTS: usize = 32;

/// `attempt` returns true on success or lost ownership, false on a transient
/// open/read/clear failure. It must recheck sequence and the install ticket
/// under the clipboard lock before clearing.
pub(super) fn retry_clear(
    mut sequence: impl FnMut() -> u32,
    mut attempt: impl FnMut(u32) -> bool,
    mut sleep: impl FnMut(Duration),
) -> bool {
    let original = sequence();
    let mut delay = Duration::from_millis(25);
    for index in 0..ATTEMPTS {
        if sequence() != original || attempt(original) {
            return true;
        }
        if index + 1 < ATTEMPTS {
            sleep(delay);
            delay = (delay * 2).min(Duration::from_secs(1));
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn busy_clipboard_and_failed_empty_retry_until_success() {
        let mut attempts = 0;
        let mut delays = Vec::new();
        assert!(retry_clear(
            || 42,
            |sequence| {
                assert_eq!(sequence, 42);
                attempts += 1;
                // Simulate two open failures, then an EmptyClipboard failure.
                attempts == 4
            },
            |delay| delays.push(delay),
        ));
        assert_eq!(attempts, 4);
        assert_eq!(delays, [25, 50, 100].map(Duration::from_millis));
    }

    #[test]
    fn newer_copy_during_backoff_stops_without_another_attempt() {
        let sequence = Cell::new(42);
        let mut attempts = 0;
        assert!(retry_clear(
            || sequence.get(),
            |_| {
                attempts += 1;
                false
            },
            |_| sequence.set(43),
        ));
        assert_eq!(attempts, 1);
    }

    #[test]
    fn lost_ticket_or_sequence_during_open_finishes_without_retry() {
        let mut attempts = 0;
        assert!(retry_clear(
            || 42,
            |_| {
                attempts += 1;
                true
            },
            |_| panic!("must stop when the locked ownership check fails"),
        ));
        assert_eq!(attempts, 1);
    }

    #[test]
    fn persistent_failure_is_bounded_and_backoff_is_capped() {
        let mut attempts = 0;
        let mut delays = Vec::new();
        assert!(!retry_clear(
            || 42,
            |_| {
                attempts += 1;
                false
            },
            |delay| delays.push(delay),
        ));
        assert_eq!(attempts, ATTEMPTS);
        assert_eq!(delays.len(), ATTEMPTS - 1);
        assert!(delays.iter().all(|delay| *delay <= Duration::from_secs(1)));
        let bound = delays.iter().sum::<Duration>() + Duration::from_millis(250) * attempts as u32;
        assert!(bound < Duration::from_secs(40));
    }
}
