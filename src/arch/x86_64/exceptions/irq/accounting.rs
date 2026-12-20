// SPDX-License-Identifier: MIT OR Apache-2.0
//! Synchronous BSP test only. No LAPIC access or cross-CPU publication.

use super::TIMER;
use core::sync::atomic::{AtomicU8, Ordering::Relaxed};

pub(super) struct OneShot {
    ticks: AtomicU8,
    mock_eois: AtomicU8,
}

impl OneShot {
    pub(super) const fn new() -> Self {
        Self {
            ticks: AtomicU8::new(0),
            mock_eois: AtomicU8::new(0),
        }
    }

    // A second entry must fail before touching the sink. Both counters
    // saturate at one. Relaxed suffices on the synchronous, IF-clear BSP.
    pub(super) fn record(&self, vector: u64) -> bool {
        vector == TIMER
            && self.ticks.compare_exchange(0, 1, Relaxed, Relaxed).is_ok()
            && self.mock_eoi()
    }

    fn mock_eoi(&self) -> bool {
        self.mock_eois
            .compare_exchange(0, 1, Relaxed, Relaxed)
            .is_ok()
    }

    pub(super) fn counts(&self) -> (u8, u8) {
        (self.ticks.load(Relaxed), self.mock_eois.load(Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_timer_can_consume_the_probe() {
        let probe = OneShot::new();
        for vector in (0..=511).chain([u64::MAX]) {
            if vector != TIMER {
                assert!(!probe.record(vector));
                assert_eq!(probe.counts(), (0, 0));
            }
        }
        assert!(probe.record(TIMER));
        assert_eq!(probe.counts(), (1, 1));
        for _ in 0..512 {
            assert!(!probe.record(TIMER));
            assert!(!probe.mock_eoi());
        }
        assert_eq!(probe.counts(), (1, 1));
    }

    #[test]
    fn never_ack_a_duplicate_or_accept_an_occupied_sink() {
        let partial = OneShot::new();
        partial.ticks.store(1, Relaxed);
        assert!(!partial.record(TIMER));
        assert_eq!(partial.counts(), (1, 0));

        let inconsistent = OneShot::new();
        inconsistent.mock_eois.store(1, Relaxed);
        assert!(!inconsistent.record(TIMER));
        assert_eq!(inconsistent.counts(), (1, 1));
    }
}
