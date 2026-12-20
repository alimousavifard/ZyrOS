// SPDX-License-Identifier: MIT OR Apache-2.0
use super::*;
use Action::*;
use Event::*;
use Outcome::*;

#[derive(Debug, PartialEq, Eq)]
struct Token(u32);

const BASE: Snapshot = Snapshot {
    words: [0x10000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    isr: [0; 8],
};
const STOP: Snapshot = Snapshot {
    words: [0x10040, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    ..BASE
};
const PENDING: Snapshot = Snapshot {
    words: [0x10040, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0],
    ..BASE
};
const TIMER_ISR: [u32; 8] = [0, 0, 1, 0, 0, 0, 0, 0];
const HIT: Event = Entry(64, TIMER_ISR);
const CLOSED: Event = DeliveryClosed(STOP);

fn armed(wait: u8, drain: u8) -> Attempt<Token> {
    let mut attempt = Attempt::new(Token(37), BASE, wait, drain);
    assert_eq!(attempt.step(Arm(STOP)), Wait);
    attempt
}

fn finish(mut a: Attempt<Token>, result: Outcome) {
    assert_eq!(a.step(Readback(STOP)), Wait);
    assert_eq!(a.step(CLOSED), RestoreMasked);
    assert_eq!(a.token, Some(Token(37)));
    assert_eq!(a.step(Restored(BASE)), Release(result, Token(37)));
    assert!(a.token.is_none());
    for event in [HIT, CLOSED, Arm(STOP), Cancel] {
        assert_eq!(a.step(event), Finished);
    }
}

fn retained(mut a: Attempt<Token>, bad: Event) {
    assert_eq!(a.step(bad), Retain);
    for event in [HIT, Readback(STOP), CLOSED, Arm(STOP)] {
        assert_eq!(a.step(event), Retain);
    }
    assert_eq!(a.token, Some(Token(37)));
}

#[test]
fn reject_invalid_setup_and_budgets() {
    for (wait, drain) in [(0, 4), (1, 0), (2, 1)] {
        retained(Attempt::new(Token(37), BASE, wait, drain), Arm(STOP));
    }
    for bad in [
        STOP,
        Snapshot {
            isr: TIMER_ISR,
            ..BASE
        },
    ] {
        retained(Attempt::new(Token(37), bad, 1, 2), Arm(STOP));
    }
    for bad in [
        BASE,
        PENDING,
        Snapshot {
            isr: TIMER_ISR,
            ..STOP
        },
    ] {
        retained(Attempt::new(Token(37), BASE, 1, 2), Arm(bad));
    }
}

#[test]
fn deadline_and_last_chance_delivery_do_not_wrap() {
    for limit in 1..=u8::MAX {
        let mut before = armed(limit, 2);
        let mut after = armed(limit, 2);
        for _ in 1..limit {
            assert_eq!(before.step(Poll), Wait);
            assert_eq!(after.step(Poll), Wait);
        }
        assert_eq!(before.step(HIT), MockEoiAndStop);
        assert_eq!((before.ticks, before.mock_eois), (1, 1));
        finish(before, Fired);
        assert_eq!(after.step(Poll), MaskAndStop);
        assert_eq!((after.ticks, after.mock_eois), (0, 0));
        finish(after, TimedOut);
    }
}

#[test]
fn cancellation_and_late_delivery_preserve_the_original_result() {
    let mut cancelled = armed(3, 2);
    assert_eq!(cancelled.step(Cancel), MaskAndStop);
    finish(cancelled, Cancelled);
    for (event, outcome) in [(Cancel, Cancelled), (Poll, TimedOut)] {
        for prior in [None, Some(STOP), Some(PENDING)] {
            let mut a = armed(1, 4);
            assert_eq!(a.step(event), MaskAndStop);
            if let Some(sample) = prior {
                assert_eq!(a.step(Readback(sample)), Wait);
            }
            assert_eq!(a.step(HIT), MockEoiAndStop);
            assert_eq!((a.ticks, a.mock_eois), (0, 1));
            finish(a, outcome);
        }
    }
}

#[test]
fn no_early_release_or_silent_loss_of_pending_work() {
    let mut a = armed(1, 4);
    a.step(Cancel);
    retained(a, CLOSED);

    let mut a = armed(1, 4);
    a.step(Poll);
    assert_eq!(a.step(Readback(PENDING)), Wait);
    assert_eq!(a.step(Readback(STOP)), Wait);
    retained(a, CLOSED);

    let mut a = armed(1, 4);
    a.step(Cancel);
    a.step(Readback(STOP));
    a.step(HIT);
    retained(a, CLOSED);
}

#[test]
fn repeated_idle_or_pending_reads_cannot_extend_shutdown() {
    for limit in 2..=u8::MAX {
        for sample in [STOP, PENDING] {
            let mut a = armed(1, limit);
            a.step(Cancel);
            for _ in 1..limit {
                assert_eq!(a.step(Readback(sample)), Wait);
            }
            retained(a, Readback(sample));
        }
    }
}

#[test]
fn reject_unowned_entries_and_second_acknowledgement() {
    for vector in (0..512).chain([u64::MAX]) {
        if vector != 64 {
            retained(armed(1, 3), Entry(vector, TIMER_ISR));
        }
    }
    for vector in 0..256 {
        let mut words = [0; 8];
        words[vector / 32] = 1 << (vector % 32);
        if vector != 64 {
            retained(armed(1, 3), Entry(64, words));
            words[2] |= 1;
            retained(armed(1, 3), Entry(64, words));
        }
    }
    retained(armed(1, 3), Entry(64, [0; 8]));
    for bad in [HIT, Readback(PENDING)] {
        let mut a = armed(1, 3);
        assert_eq!(a.step(HIT), MockEoiAndStop);
        retained(a, bad);
    }
}

#[test]
fn reject_each_bit_of_setup_or_final_readback_drift() {
    for i in 0..12 {
        for bit in 0..32 {
            let mut bad = STOP;
            bad.words[i] ^= 1 << bit;
            retained(Attempt::new(Token(37), BASE, 1, 3), Arm(bad));
            let mut a = armed(1, 3);
            a.step(Cancel);
            a.step(Readback(STOP));
            retained(a, DeliveryClosed(bad));
        }
    }
    let mut a = armed(1, 3);
    a.step(Cancel);
    a.step(Readback(STOP));
    retained(
        a,
        DeliveryClosed(Snapshot {
            isr: TIMER_ISR,
            ..STOP
        }),
    );
}

// Enumerate all prefixes to a terminal state for this finite alphabet.
// Replay each prefix with a fresh non-Copy token instead of cloning a lease.
#[test]
fn bounded_event_sequences_preserve_ownership() {
    const EVENTS: [Event; 13] = [
        Queued,
        AbortSetup(STOP),
        Restored(BASE),
        Restored(STOP),
        Arm(STOP),
        Poll,
        Cancel,
        HIT,
        Entry(0x140, TIMER_ISR),
        Readback(STOP),
        Readback(PENDING),
        CLOSED,
        DeliveryClosed(PENDING),
    ];
    fn visit(path: &mut Vec<Event>, totals: &mut [usize; 4]) {
        let mut a = armed(2, 4);
        let mut acks = 0;
        let mut result = None;
        let mut polls = 0;
        let mut needs_entry = false;
        for (i, &event) in path.iter().enumerate() {
            let action = a.step(event);
            if action != Retain {
                match event {
                    Poll => {
                        polls += 1;
                        if polls == 2 {
                            result = Some(TimedOut);
                        }
                    }
                    Cancel => result = Some(Cancelled),
                    Entry(64, TIMER_ISR) => {
                        result.get_or_insert(Fired);
                        needs_entry = false;
                    }
                    Queued => needs_entry = true,
                    Readback(s) => needs_entry |= s.words[6] != 0,
                    _ => {}
                }
            }
            acks += u8::from(action == MockEoiAndStop);
            assert!(acks <= 1);
            assert_eq!(a.mock_eois, acks);
            assert_eq!(a.ticks, u8::from(result == Some(Fired)));
            assert_eq!(a.token.is_none(), matches!(action, Release(..)));
            match action {
                Retain => {
                    totals[3] += 1;
                    return;
                }
                Release(outcome, Token(37)) => {
                    assert_eq!(result, Some(outcome));
                    assert!(!needs_entry);
                    assert!(matches!(event, Restored(s) if s.words == BASE.words));
                    assert!(
                        i >= 2 && matches!(path[i - 1], DeliveryClosed(s) if s.words == STOP.words)
                    );
                    assert!(matches!(path[i - 2], Readback(_)));
                    totals[match outcome {
                        Fired => 0,
                        Cancelled => 1,
                        TimedOut => 2,
                        SetupAborted => panic!("abort after arming"),
                    }] += 1;
                    return;
                }
                Finished | Release(..) => panic!("invalid token or premature completion"),
                _ => {}
            }
        }
        assert!(path.len() <= 8, "unbounded transition sequence");
        for event in EVENTS {
            path.push(event);
            visit(path, totals);
            path.pop();
        }
    }
    let mut totals = [0; 4];
    visit(&mut Vec::new(), &mut totals);
    assert!(totals.iter().all(|&n| n > 0));
    println!("Terminal traces [fired, cancelled, timed out, retained] = {totals:?}");
}

#[test]
fn masked_abort_restores_every_original_divider() {
    for code in [0, 1, 2, 3, 8, 9, 10, 11] {
        let mut initial = BASE;
        let mut configured = STOP;
        initial.words[3] = code;
        configured.words[3] = code;
        for (sample, request) in [(initial, VerifyBaseline), (configured, RestoreMasked)] {
            let mut a = Attempt::new(Token(37), initial, 1, 2);
            assert_eq!(a.step(AbortSetup(sample)), request);
            assert_eq!(a.token, Some(Token(37)));
            assert_eq!(a.step(Restored(initial)), Release(SetupAborted, Token(37)));
            assert_eq!((a.ticks, a.mock_eois), (0, 0));
            assert_eq!(a.step(Restored(initial)), Finished);
        }
        let mut a = Attempt::new(Token(37), initial, 1, 2);
        assert_eq!(a.step(Arm(configured)), Wait);
        assert_eq!(a.step(Cancel), MaskAndStop);
        assert_eq!(a.step(Readback(configured)), Wait);
        assert_eq!(a.step(DeliveryClosed(configured)), RestoreMasked);
        assert_eq!(a.step(Restored(initial)), Release(Cancelled, Token(37)));
    }
}

#[test]
fn unknown_setup_and_premature_restore_keep_the_token() {
    for bad in [
        PENDING,
        Snapshot {
            isr: TIMER_ISR,
            ..STOP
        },
    ] {
        retained(Attempt::new(Token(37), BASE, 1, 3), AbortSetup(bad));
    }
    let mut unmasked = STOP;
    unmasked.words[0] = 64;
    retained(Attempt::new(Token(37), BASE, 1, 3), AbortSetup(unmasked));
    retained(armed(1, 3), AbortSetup(BASE));
    let mut a = armed(1, 3);
    a.step(Cancel);
    a.step(Readback(STOP));
    retained(a, Restored(BASE));
}

#[test]
fn any_drift_during_restore_is_terminal() {
    for index in 0..20 {
        for bit in 0..32 {
            let mut s = BASE;
            if index < 12 {
                s.words[index] ^= 1 << bit;
            } else {
                s.isr[index - 12] ^= 1 << bit;
            }
            let mut a = armed(1, 2);
            a.step(HIT);
            a.step(Readback(STOP));
            assert_eq!(a.step(CLOSED), RestoreMasked);
            retained(a, Restored(s));
        }
    }
    for bad in [HIT, Queued, CLOSED, Cancel, Readback(BASE)] {
        let mut a = Attempt::new(Token(37), BASE, 1, 2);
        assert_eq!(a.step(AbortSetup(STOP)), RestoreMasked);
        retained(a, bad);
    }
}

#[test]
fn in_flight_request_survives_empty_irr_and_stop() {
    for cancel_first in [false, true] {
        for deliver in [false, true] {
            let mut a = armed(1, 6);
            if cancel_first {
                assert_eq!(a.step(Cancel), MaskAndStop);
            }
            assert_eq!(a.step(Queued), Wait);
            if !cancel_first {
                assert_eq!(a.step(Cancel), MaskAndStop);
            }
            assert_eq!(a.step(Readback(STOP)), Wait);
            if deliver {
                assert_eq!(a.step(HIT), MockEoiAndStop);
                assert_eq!((a.ticks, a.mock_eois), (0, 1));
                finish(a, Cancelled);
            } else {
                retained(a, CLOSED);
            }
        }
    }
    let mut a = armed(1, 3);
    assert_eq!(a.step(Queued), Wait);
    retained(a, Queued);
}

#[test]
fn only_released_firings_can_consume_a_tick_budget() {
    use tick_budget::{Budget, Decision};
    assert!(Budget::new(0).is_none());
    let mut remaining = Budget::new(255).unwrap();
    for left in (1..=255).rev() {
        let mut attempt = Attempt::new(remaining, BASE, 1, 2);
        for event in [Arm(STOP), HIT, Readback(STOP), CLOSED] {
            assert!(attempt.step(event).settle().is_err());
        }
        let decision = attempt.step(Restored(BASE)).settle().unwrap();
        assert_eq!(attempt.step(Restored(BASE)).settle(), Err(Finished));
        if left == 1 {
            assert_eq!(decision, Decision::Exhausted);
            return;
        }
        let Decision::Continue(next) = decision else {
            panic!("early exhaustion")
        };
        assert_eq!(next, Budget::new(left - 1).unwrap());
        remaining = next;
    }
    panic!("missing exhaustion");
}

#[test]
fn late_entry_or_abort_does_not_spend_a_tick() {
    use tick_budget::{Budget, Decision};
    for start in [Cancel, Poll, AbortSetup(STOP)] {
        let mut attempt = Attempt::new(Budget::new(1).unwrap(), BASE, 1, 4);
        if matches!(start, AbortSetup(_)) {
            assert_eq!(attempt.step(start), RestoreMasked);
        } else {
            for event in [Arm(STOP), start, HIT, Readback(STOP), CLOSED] {
                assert!(attempt.step(event).settle().is_err());
            }
        }
        assert_eq!(
            attempt.step(Restored(BASE)).settle(),
            Ok(Decision::Continue(Budget::new(1).unwrap()))
        );
    }
}

#[test]
fn retained_attempt_cannot_reissue_its_budget() {
    use tick_budget::Budget;
    let mut attempt = Attempt::new(Budget::new(2).unwrap(), BASE, 1, 2);
    for event in [
        Arm(STOP),
        HIT,
        Readback(STOP),
        CLOSED,
        Restored(STOP),
        Restored(BASE),
    ] {
        assert!(attempt.step(event).settle().is_err());
    }
    assert_eq!(attempt.phase, Phase::Retained);
    assert_eq!(attempt.token, Budget::new(2));
}
