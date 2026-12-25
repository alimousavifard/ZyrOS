// SPDX-License-Identifier: MIT OR Apache-2.0
//! WP06-05 and WP06-06. Standalone host model compiled by rustc --test.
//! No kernel linkage, device access or elapsed-time assumptions.
#![forbid(unsafe_code)]

mod calibration;
mod delivery;
mod delivery_prep;
mod expiry;
mod isr;
mod masked_countdown;
mod masked_restore;
mod periodic;
#[path = "../../pm_clock.rs"]
mod pm_clock;
mod prediction;
#[path = "../../../../process.rs"]
mod process_model;
mod sched;
#[path = "../../../../sched.rs"]
mod sched_model;
mod schedpol;
#[path = "../../../../schedpol.rs"]
mod schedpol_model;
mod tick_budget;
mod timer;
mod unified;
#[path = "../../../../unified.rs"]
mod unified_model;
mod userpreempt;

use isr::InService;

const VECTOR: u8 = 0x40;
const MASKED: u32 = 1 << 16;

#[derive(Clone, Copy, Debug)]
struct Snapshot {
    // LVTT, initial, current, divider, then all eight IRR banks.
    words: [u32; 12],
    isr: [u32; 8],
}

impl Snapshot {
    fn baseline(self) -> Option<u8> {
        match (timer::decode(&self.words), InService::decode(&self.isr)) {
            (timer::State::Idle(d), InService::Idle) => Some(d),
            _ => None,
        }
    }

    // The probe has configured a different masked vector. Check it exactly
    // before reusing the WP06-04 decoder for counts, divider and IRR.
    fn stopped(mut self, divisor: u8) -> Option<bool> {
        if self.words[0] != MASKED | u32::from(VECTOR) {
            return None;
        }
        self.words[0] = MASKED;
        let index = 4 + usize::from(VECTOR) / 32;
        let bit = 1 << (VECTOR % 32);
        let pending = self.words[index] & bit != 0;
        self.words[index] &= !bit;
        (self.baseline() == Some(divisor)).then_some(pending)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Fired,
    Cancelled,
    TimedOut,
    SetupAborted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Setup,
    Waiting,
    Stopping(Outcome),
    Draining(Outcome),
    Restoring(Outcome),
    Retained,
    Released,
}

#[derive(Clone, Copy, Debug)]
enum Event {
    Arm(Snapshot),
    AbortSetup(Snapshot),
    // Independent producer evidence. IRR can still look idle here.
    Queued,
    Poll,
    Cancel,
    Entry(u64, [u32; 8]),
    Readback(Snapshot),
    // Supplied only when the producer cannot deliver another interrupt.
    // A quiet readback by itself can never produce this event.
    DeliveryClosed(Snapshot),
    Restored(Snapshot),
}

#[derive(Debug, PartialEq, Eq)]
enum Action<T> {
    Wait,
    MaskAndStop,
    MockEoiAndStop,
    RestoreMasked,
    VerifyBaseline,
    Retain,
    Release(Outcome, T),
    Finished,
}

// No Clone or Copy. Only the final verified transition can return the token.
struct Attempt<T> {
    token: Option<T>,
    phase: Phase,
    divisor: u8,
    wait: u8,
    drain: u8,
    pending: bool,
    ticks: u8,
    mock_eois: u8,
}

impl<T> Attempt<T> {
    fn new(token: T, initial: Snapshot, wait: u8, drain: u8) -> Self {
        let divisor = initial.baseline();
        let phase = if divisor.is_some() && wait > 0 && drain >= 2 {
            Phase::Setup
        } else {
            Phase::Retained
        };
        Self {
            token: Some(token),
            phase,
            divisor: divisor.unwrap_or(0),
            wait,
            drain,
            pending: false,
            ticks: 0,
            mock_eois: 0,
        }
    }

    fn retain(&mut self) -> Action<T> {
        self.phase = Phase::Retained;
        Action::Retain
    }

    fn step(&mut self, event: Event) -> Action<T> {
        use Phase::*;
        if matches!(self.phase, Stopping(_) | Draining(_)) {
            if self.drain == 0 {
                return self.retain();
            }
            self.drain -= 1;
        }
        match (self.phase, event) {
            (Released, _) => Action::Finished,
            (Setup, Event::Arm(s)) if s.stopped(self.divisor) == Some(false) => {
                self.phase = Waiting;
                Action::Wait
            }
            // No delivery was enabled on this path. Only the original
            // state or the exact masked setup is safe to roll back.
            (Setup, Event::AbortSetup(s)) => {
                let next = if s.baseline() == Some(self.divisor) {
                    Action::VerifyBaseline
                } else if s.stopped(self.divisor) == Some(false) {
                    Action::RestoreMasked
                } else {
                    return self.retain();
                };
                self.phase = Restoring(Outcome::SetupAborted);
                next
            }
            (Waiting | Stopping(_), Event::Queued) if !self.pending && self.mock_eois == 0 => {
                // At most one queued request per attempt. A stop request
                // cannot retract a delivery already in flight.
                self.pending = true;
                if self.drain == 0 {
                    return self.retain();
                }
                Action::Wait
            }
            (Waiting, Event::Poll) => {
                self.wait -= 1;
                if self.wait > 0 {
                    return Action::Wait;
                }
                self.phase = Stopping(Outcome::TimedOut);
                Action::MaskAndStop
            }
            (Waiting, Event::Cancel) => {
                self.phase = Stopping(Outcome::Cancelled);
                Action::MaskAndStop
            }
            (Waiting | Stopping(_) | Draining(_), Event::Entry(vector, words))
                if vector == u64::from(VECTOR)
                    && InService::decode(&words) == InService::Single(VECTOR)
                    && self.mock_eois == 0 =>
            {
                // Timeout and cancellation are sticky. Late delivery requires
                // acknowledgement and a new stop proof, never another tick.
                let result = match self.phase {
                    Stopping(reason) | Draining(reason) => reason,
                    _ => {
                        self.ticks = 1;
                        Outcome::Fired
                    }
                };
                self.pending = false;
                self.mock_eois = 1;
                self.phase = Stopping(result);
                Action::MockEoiAndStop
            }
            (Stopping(reason) | Draining(reason), Event::Readback(s)) => {
                let Some(pending) = s.stopped(self.divisor) else {
                    return self.retain();
                };
                if (pending && self.mock_eois != 0) || self.drain == 0 {
                    return self.retain();
                }
                // IRR can clear as delivery begins. Never erase a previously
                // observed request until its validated entry has arrived.
                self.pending |= pending;
                self.phase = Draining(reason);
                Action::Wait
            }
            (Draining(reason), Event::DeliveryClosed(s))
                if !self.pending && s.stopped(self.divisor) == Some(false) =>
            {
                self.phase = Restoring(reason);
                Action::RestoreMasked
            }
            // One final readback, no retry loop. baseline() is exact for
            // the q35 snapshot and each legal divider encoding is unique.
            (Restoring(reason), Event::Restored(s)) if s.baseline() == Some(self.divisor) => {
                self.phase = Released;
                Action::Release(reason, self.token.take().expect("owned until release"))
            }
            _ => self.retain(),
        }
    }
}

#[cfg(test)]
#[path = "timer_lifecycle_tests.rs"]
mod tests;
