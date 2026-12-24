// SPDX-License-Identifier: MIT OR Apache-2.0
//! GATE-02a production runtime state machine (ADR-084).
//!
//! Pure, allocation-free model of the normal-boot live runtime:
//! construction on the committed production root, permanent APIC
//! window publication, calibration and baseline audit with IF
//! clear, permanent timer/spurious gates, scheduler construction,
//! arming, live ticking under the tick-cap watchdog, exactly-once
//! controlled stop, and the clean terminal state. Every illegal
//! transition, double arm, double stop, tick past the cap, or
//! accounting mismatch moves the model to `Fail`, which is
//! terminal and retained: post-commit there is no rollback, no
//! unpublish and no baseline restore. The guest adapter owns all
//! hardware access; this core only decides legality and exact
//! accounting so it is host-testable without pointers.
//!
//! Timing evidence is count-based only (the UM-02b lesson): tick,
//! EOI and ISR-evidence identities, classification sums, floors
//! and sleep lower bounds. No elapsed-time bound exists here.

/// Periodic tick vector installed permanently in production.
pub const TIMER_VECTOR: u64 = 0x40;
/// Spurious vector installed permanently in production.
pub const SPURIOUS_VECTOR: u64 = 0xff;
/// Scheduler quantum in ticks (schedpol policy, Q=4).
pub const QUANTUM_TICKS: u64 = 4;
/// Kernel compute workers in the GATE-02a script.
pub const WORKERS: u64 = 4;
/// Tick-cap watchdog: a wedged workload fails instead of hanging.
pub const TICK_CAP: u64 = 512;
/// Minimum preemptions per compute worker (floor, not exact).
pub const MIN_PREEMPTIONS_PER_WORKER: u64 = 4;
/// Heap arena frames claimed from Buddy and retained (KH-01 size).
pub const ARENA_FRAMES: u64 = 64;
/// Order-2 stack frames per worker (16 KiB).
pub const STACK_FRAMES_PER_WORKER: u64 = 4;
/// New page-table frames retained for the APIC and guarded-stack
/// windows (PDPT, two PDs, two PTs under one PML4 slot).
pub const TABLE_FRAMES: u64 = 5;
/// Exact Buddy frame delta of the whole runtime construction.
pub const BUDDY_DELTA_FRAMES: u64 = ARENA_FRAMES + WORKERS * STACK_FRAMES_PER_WORKER + TABLE_FRAMES;
/// Guard pages in the worker-stack window (one below each stack
/// plus one trailing guard), all non-present.
pub const GUARD_PAGES: u64 = WORKERS + 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeState {
    Constructed,
    Published,
    Calibrated,
    Gated,
    Live,
    Stopping,
    TerminalClean,
    Fail,
}

impl RuntimeState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Constructed => "constructed",
            Self::Published => "published",
            Self::Calibrated => "calibrated",
            Self::Gated => "gated",
            Self::Live => "live",
            Self::Stopping => "stopping",
            Self::TerminalClean => "terminal-clean",
            Self::Fail => "fail",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeError {
    IllegalTransition,
    DoubleArm,
    DoubleStop,
    TickCap,
    Accounting,
    Spurious,
    KernelTick,
}

impl RuntimeError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::IllegalTransition => "state",
            Self::DoubleArm => "double-arm",
            Self::DoubleStop => "double-stop",
            Self::TickCap => "tick-cap",
            Self::Accounting => "accounting",
            Self::Spurious => "spurious",
            Self::KernelTick => "kernel-tick",
        }
    }
}

/// Tick classification for one delivered timer tick. A tick in
/// kernel code outside the handler is never a statistic: it is a
/// classed failure (`kernel_ticks == 0` asserted at audit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickClass {
    WorkerQuantum,
    WorkerSolo,
    WorkerPreempt,
    Idle,
    Kernel,
}

/// Final evidence audited exactly once at controlled stop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RuntimeEvidence {
    pub ticks: u64,
    pub eois: u64,
    pub isr_evidence: u64,
    pub spurious: u64,
    pub quantum_ticks: u64,
    pub solo_ticks: u64,
    pub idle_ticks: u64,
    pub preemptions: u64,
    pub deferred_preemptions: u64,
    pub kernel_ticks: u64,
    pub preempt_min: u64,
    pub yields: u64,
    pub sleeps: u64,
    pub wakes: u64,
    pub exits: u64,
    pub buddy_delta_frames: u64,
}

impl RuntimeEvidence {
    /// Count-based identities and floors. Host stalls add ticks
    /// and preemptions; every identity still holds, so nothing
    /// here bounds elapsed time.
    pub const fn is_clean(self) -> bool {
        self.ticks > 0
            && self.ticks < TICK_CAP
            && self.eois == self.ticks
            && self.isr_evidence == self.ticks
            && self.spurious == 0
            && self.kernel_ticks == 0
            && self.deferred_preemptions <= self.preemptions
            && self.ticks
                == (self.preemptions - self.deferred_preemptions)
                    + self.quantum_ticks
                    + self.solo_ticks
                    + self.idle_ticks
            && self.quantum_ticks > 0
            && self.idle_ticks > 0
            && self.preempt_min >= MIN_PREEMPTIONS_PER_WORKER
            && self.exits == WORKERS
            && self.wakes == self.sleeps
            && self.sleeps > 0
            && self.yields > 0
            && self.buddy_delta_frames == BUDDY_DELTA_FRAMES
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeModel {
    state: RuntimeState,
    ticks: u64,
    stops: u64,
}

impl Default for RuntimeModel {
    fn default() -> Self {
        Self::new()
    }
}

impl RuntimeModel {
    pub const fn new() -> Self {
        Self {
            state: RuntimeState::Constructed,
            ticks: 0,
            stops: 0,
        }
    }

    pub const fn state(self) -> RuntimeState {
        self.state
    }

    pub const fn ticks(self) -> u64 {
        self.ticks
    }

    pub const fn stops(self) -> u64 {
        self.stops
    }

    fn transition(&mut self, from: RuntimeState, to: RuntimeState) -> Result<(), RuntimeError> {
        if self.state != from {
            self.state = RuntimeState::Fail;
            return Err(RuntimeError::IllegalTransition);
        }
        self.state = to;
        Ok(())
    }

    /// Permanent APIC window publication into the production
    /// root, audited exact-UC. Exactly once; never unpublished.
    pub fn publish(&mut self) -> Result<(), RuntimeError> {
        self.transition(RuntimeState::Constructed, RuntimeState::Published)
    }

    /// Calibration plan plus SVR/TPR/LVT baseline audit, IF=0.
    pub fn calibrate(&mut self) -> Result<(), RuntimeError> {
        self.transition(RuntimeState::Published, RuntimeState::Calibrated)
    }

    /// Permanent 0x40/0xFF gates and scheduler construction.
    pub fn gate(&mut self) -> Result<(), RuntimeError> {
        self.transition(RuntimeState::Calibrated, RuntimeState::Gated)
    }

    /// Stage masked periodic, load the plan, unmask, first
    /// dispatch. A second arm is rejected, never repeated.
    pub fn arm(&mut self) -> Result<(), RuntimeError> {
        if matches!(self.state, RuntimeState::Live | RuntimeState::Stopping) {
            self.state = RuntimeState::Fail;
            return Err(RuntimeError::DoubleArm);
        }
        self.transition(RuntimeState::Gated, RuntimeState::Live)
    }

    /// One delivered tick, classified exactly once. Reaching the
    /// cap is the watchdog failure; a kernel-class tick fails.
    pub fn tick(&mut self, class: TickClass) -> Result<(), RuntimeError> {
        if self.state != RuntimeState::Live {
            self.state = RuntimeState::Fail;
            return Err(RuntimeError::IllegalTransition);
        }
        if class == TickClass::Kernel {
            self.state = RuntimeState::Fail;
            return Err(RuntimeError::KernelTick);
        }
        self.ticks += 1;
        if self.ticks >= TICK_CAP {
            self.state = RuntimeState::Fail;
            return Err(RuntimeError::TickCap);
        }
        Ok(())
    }

    /// Spurious entries count and never EOI; any spurious entry
    /// makes the terminal audit a classed failure.
    pub fn spurious(&mut self) -> Result<(), RuntimeError> {
        if self.state != RuntimeState::Live {
            self.state = RuntimeState::Fail;
            return Err(RuntimeError::IllegalTransition);
        }
        self.state = RuntimeState::Fail;
        Err(RuntimeError::Spurious)
    }

    /// Begin the controlled stop (initial count 0, LVTT masked,
    /// IF clear). Exactly once.
    pub fn stop(&mut self) -> Result<(), RuntimeError> {
        if self.stops != 0 {
            self.state = RuntimeState::Fail;
            return Err(RuntimeError::DoubleStop);
        }
        self.transition(RuntimeState::Live, RuntimeState::Stopping)?;
        self.stops = 1;
        Ok(())
    }

    /// Audit final evidence and reach the clean terminal state.
    /// The window, gates, arena and stacks stay retained; only
    /// the tick has stopped.
    pub fn finish(&mut self, evidence: RuntimeEvidence) -> Result<(), RuntimeError> {
        if self.state != RuntimeState::Stopping {
            self.state = RuntimeState::Fail;
            return Err(RuntimeError::IllegalTransition);
        }
        if evidence.ticks != self.ticks || !evidence.is_clean() {
            self.state = RuntimeState::Fail;
            return Err(RuntimeError::Accounting);
        }
        self.state = RuntimeState::TerminalClean;
        Ok(())
    }

    /// Any pre-live or live failure: classed, retained, terminal.
    pub fn fail(&mut self) {
        self.state = RuntimeState::Fail;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean_evidence(ticks: u64) -> RuntimeEvidence {
        // 16 preemptions (4/worker floor), rest quantum + idle.
        RuntimeEvidence {
            ticks,
            eois: ticks,
            isr_evidence: ticks,
            spurious: 0,
            quantum_ticks: ticks - 16 - 8,
            solo_ticks: 0,
            idle_ticks: 8,
            preemptions: 16,
            deferred_preemptions: 0,
            kernel_ticks: 0,
            preempt_min: 4,
            yields: 32,
            sleeps: 8,
            wakes: 8,
            exits: WORKERS,
            buddy_delta_frames: BUDDY_DELTA_FRAMES,
        }
    }

    fn live_model(ticks: u64) -> RuntimeModel {
        let mut model = RuntimeModel::new();
        model.publish().unwrap();
        model.calibrate().unwrap();
        model.gate().unwrap();
        model.arm().unwrap();
        for _ in 0..ticks {
            model.tick(TickClass::WorkerQuantum).unwrap();
        }
        model
    }

    #[test]
    fn constants_match_gate02a_script() {
        assert_eq!(TIMER_VECTOR, 0x40);
        assert_eq!(SPURIOUS_VECTOR, 0xff);
        assert_eq!(QUANTUM_TICKS, 4);
        assert_eq!(WORKERS, 4);
        assert_eq!(TICK_CAP, 512);
        assert_eq!(BUDDY_DELTA_FRAMES, 64 + 16 + 5);
        assert_eq!(GUARD_PAGES, 5);
    }

    #[test]
    fn clean_lifecycle_reaches_terminal_clean() {
        let mut model = live_model(120);
        model.stop().unwrap();
        assert_eq!(model.stops(), 1);
        model.finish(clean_evidence(120)).unwrap();
        assert_eq!(model.state(), RuntimeState::TerminalClean);
    }

    #[test]
    fn out_of_order_transitions_fail_retained() {
        let mut model = RuntimeModel::new();
        assert_eq!(model.arm(), Err(RuntimeError::IllegalTransition));
        assert_eq!(model.state(), RuntimeState::Fail);
        // Fail is terminal: nothing revives it.
        assert!(model.publish().is_err());
        assert_eq!(model.state(), RuntimeState::Fail);

        let mut model = RuntimeModel::new();
        model.publish().unwrap();
        assert_eq!(model.gate(), Err(RuntimeError::IllegalTransition));
        assert_eq!(model.state(), RuntimeState::Fail);
    }

    #[test]
    fn double_arm_and_double_stop_rejected() {
        let mut model = live_model(10);
        assert_eq!(model.arm(), Err(RuntimeError::DoubleArm));
        assert_eq!(model.state(), RuntimeState::Fail);

        let mut model = live_model(10);
        model.stop().unwrap();
        assert_eq!(model.stop(), Err(RuntimeError::DoubleStop));
        assert_eq!(model.state(), RuntimeState::Fail);
    }

    #[test]
    fn tick_cap_is_watchdog_failure() {
        let mut model = live_model(TICK_CAP - 1);
        assert_eq!(model.tick(TickClass::Idle), Err(RuntimeError::TickCap));
        assert_eq!(model.state(), RuntimeState::Fail);
    }

    #[test]
    fn kernel_and_spurious_ticks_fail() {
        let mut model = live_model(3);
        assert_eq!(model.tick(TickClass::Kernel), Err(RuntimeError::KernelTick));
        let mut model = live_model(3);
        assert_eq!(model.spurious(), Err(RuntimeError::Spurious));
        assert_eq!(model.state(), RuntimeState::Fail);
    }

    #[test]
    fn evidence_mutations_rejected() {
        let good = clean_evidence(120);
        assert!(good.is_clean());
        let mutations = [
            RuntimeEvidence { eois: 119, ..good },
            RuntimeEvidence {
                isr_evidence: 121,
                ..good
            },
            RuntimeEvidence {
                spurious: 1,
                ..good
            },
            RuntimeEvidence {
                kernel_ticks: 1,
                ..good
            },
            RuntimeEvidence {
                quantum_ticks: good.quantum_ticks + 1,
                ..good
            },
            RuntimeEvidence {
                idle_ticks: 0,
                quantum_ticks: good.quantum_ticks + 8,
                ..good
            },
            RuntimeEvidence {
                preempt_min: 3,
                ..good
            },
            RuntimeEvidence { exits: 3, ..good },
            RuntimeEvidence { wakes: 7, ..good },
            RuntimeEvidence {
                buddy_delta_frames: BUDDY_DELTA_FRAMES - 1,
                ..good
            },
            RuntimeEvidence {
                ticks: TICK_CAP,
                eois: TICK_CAP,
                isr_evidence: TICK_CAP,
                ..good
            },
            RuntimeEvidence {
                deferred_preemptions: good.preemptions + 1,
                ..good
            },
        ];
        for evidence in mutations {
            assert!(!evidence.is_clean(), "{evidence:?}");
        }
        // Deferred preemption inside the identity still passes:
        // a deferred preemption consumed no tick of its own.
        let deferred = RuntimeEvidence {
            deferred_preemptions: 2,
            quantum_ticks: good.quantum_ticks + 2,
            ..good
        };
        assert!(deferred.is_clean());
    }

    #[test]
    fn finish_requires_stop_and_matching_ticks() {
        let mut model = live_model(120);
        assert_eq!(
            model.finish(clean_evidence(120)),
            Err(RuntimeError::IllegalTransition)
        );
        let mut model = live_model(120);
        model.stop().unwrap();
        assert_eq!(
            model.finish(clean_evidence(119)),
            Err(RuntimeError::Accounting)
        );
        assert_eq!(model.state(), RuntimeState::Fail);
    }
}
