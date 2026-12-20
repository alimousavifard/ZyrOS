// SPDX-License-Identifier: MIT OR Apache-2.0
//! Host-only consumer of completed synthetic one-shots. No scheduler or device access.
use super::{Action, Outcome};
use core::num::NonZeroU8;

// The attempt owns this non-copyable budget until its final readback.
// A retained attempt has no way to spend or reissue the budget.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Budget(NonZeroU8);

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Decision {
    Continue(Budget),
    Exhausted,
}

impl Budget {
    pub(super) fn new(ticks: u8) -> Option<Self> {
        NonZeroU8::new(ticks).map(Self)
    }
}

impl Action<Budget> {
    // Consuming the release by value prevents double charging. Pass any
    // intermediate action back unchanged to the owner of the attempt.
    pub(super) fn settle(self) -> Result<Decision, Self> {
        match self {
            Action::Release(Outcome::Fired, Budget(left)) => {
                Ok(match Budget::new(left.get() - 1) {
                    Some(next) => Decision::Continue(next),
                    None => Decision::Exhausted,
                })
            }
            Action::Release(
                Outcome::Cancelled | Outcome::TimedOut | Outcome::SetupAborted,
                budget,
            ) => Ok(Decision::Continue(budget)),
            other => Err(other),
        }
    }
}
