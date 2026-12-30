// SPDX-License-Identifier: MIT OR Apache-2.0
//! KS-01b. Scheduler policy and KH-02 lock discipline in isolation.
//!
//! The calibration phase repeats WP06-10 unchanged and the audit
//! phase repeats the WP06-12 read-only register audit in this
//! boot; no baseline value is hardcoded. The policy engine
//! (crate `schedpol`) prepares its Buddy zone, heap TCBs and
//! worker stacks with IF clear, this probe then stages the
//! periodic LVTT masked (`0x30040`), loads the planned
//! one-millisecond count inside a PM bracket and unmasks
//! (`0x20040`), and boot dispatches the run-queue head. Workers
//! run a quantum phase (quantum four ticks, FIFO queue) with
//! locked heap blocks interleaved, exactly eight yields each,
//! and two staggered sleeps each; boot is the idle context and
//! waits with `sti; hlt` while every live worker is blocked.
//! The handler claims each tick by CAS, ticks exactly once,
//! records ISR bank-2 evidence, writes exactly one EOI and only
//! then schedules on the IRQ exit path; at the tick cap it stops
//! the timer itself before its EOI and aborts to boot as a
//! classed retained failure. Spurious entries count and never
//! acknowledge or switch.
//!
//! Timing acceptance is count-based, not elapsed-tight (the
//! TM-01 lesson): ticks are bounded by the cap, sleep duration
//! is lower-bounded only (level-triggered wake can only
//! lengthen), the PM elapsed early bound is stall-immune, and
//! the late bound carries a deliberate multi-period stall
//! slack. Coalesced expiries during a host stall deliver as one
//! tick and wake every due sleeper; no identity assumes one
//! delivery per period.
//!
//! Closure stops and masks the timer from boot with IF clear,
//! restores every register written and requires exact baseline
//! equality with the one named KS-01a exception: a latched
//! vector-0x40 IRR bit counted as `closure_latched`. Any other
//! ambiguity retains the mapping, frames and gates in the
//! caller: no drain, re-EOI or retry.
#[cfg(test)]
use super::pm_clock::Clock;
#[cfg(test)]
use super::schedpol_model as model;
use super::{calibration, delivery_prep, isr, timer};
#[cfg(not(test))]
use crate::arch::x86_64::pm_clock::Clock;
#[cfg(not(test))]
use crate::schedpol as model;
use core::cell::RefCell;

const MASKED: u32 = 1 << 16;
const PERIODIC: u32 = 1 << 17;
const STAGED: u32 = MASKED | PERIODIC | 0x40;
const UNMASKED: u32 = PERIODIC | 0x40;
const SVR_ENABLE: u32 = 0x1ff;
/// Stall slack for the loose elapsed late bound, in predicted
/// periods beyond the tick count and the one-period exit tail.
const STALL_SLACK_PERIODS: u64 = 16;
const STACK_BYTES: u64 = 16 * 1024;
const STACK_CANARY_BYTES: u64 = 256;
const MIN_STACK_HEADROOM_BYTES: u64 = 2048;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub(super) ticks: u32,
    pub(super) eois: u32,
    pub(super) spurious: u32,
    pub(super) isr_evidence: u32,
    pub(super) need_resched: u32,
    pub(super) switches: u64,
    pub(super) preemptions: u64,
    pub(super) deferred_preemptions: u64,
    pub(super) quantum_ticks: u64,
    pub(super) solo_ticks: u64,
    pub(super) idle_ticks: u64,
    pub(super) stop_ticks: u64,
    pub(super) yields: u64,
    pub(super) yield_to_boot: u64,
    pub(super) sleep_switches: u64,
    pub(super) sleep_to_boot: u64,
    pub(super) exits: u64,
    pub(super) boot_dispatches: u64,
    pub(super) idle_dispatches: u64,
    pub(super) idle_entries: u64,
    pub(super) first_runs: u64,
    pub(super) current: u64,
    pub(super) work_total: u64,
    pub(super) preempt_min: u64,
    pub(super) preempt_max: u64,
    pub(super) preempts: [u64; model::WORKERS as usize],
    pub(super) preempt_sum: u64,
    pub(super) runs: [u64; model::WORKERS as usize],
    pub(super) run_sum: u64,
    pub(super) yield_sum: u64,
    pub(super) sleep_sum: u64,
    pub(super) wake_sum: u64,
    pub(super) wake_sequence: u64,
    pub(super) sleep_min_slack: u64,
    pub(super) sleep_max_slack: u64,
    pub(super) queue_max_len: u64,
    pub(super) queue_final_len: u64,
    pub(super) lock_acquisitions: u64,
    pub(super) lock_releases: u64,
    pub(super) lock_max_depth: u64,
    pub(super) lock_final_depth: u64,
    pub(super) worker_heap_allocs: u64,
    pub(super) worker_heap_frees: u64,
    pub(super) results_sum: u64,
    pub(super) pattern_errors: u64,
    pub(super) capacity_rejected: u64,
    pub(super) misuse_rejected: u64,
    pub(super) heap_allocs: u64,
    pub(super) heap_frees: u64,
    pub(super) heap_live_blocks: u64,
    pub(super) heap_live_bytes: u64,
    pub(super) buddy_free_before: u64,
    pub(super) buddy_free_after: u64,
    pub(super) buddy_alloc_after: u64,
    pub(super) max_watermark: u64,
    pub(super) min_headroom: u64,
    pub(super) abort: u64,
    pub(super) kills: u64,
    pub(super) victim_preemptions: u64,
    pub(super) victim_runs: u64,
    pub(super) victim_watermark: u64,
    pub(super) victim_headroom: u64,
    pub(super) blocker_mask: u64,
    pub(super) old_cr3: u64,
    pub(super) candidate_cr3: u64,
    pub(super) mappings_before: u64,
    pub(super) mappings_after: u64,
    pub(super) mappings_final: u64,
    pub(super) guards_before: u64,
    pub(super) guards_after: u64,
    pub(super) guards_final: u64,
    pub(super) used_before: u64,
    pub(super) used_after: u64,
    pub(super) used_final: u64,
    pub(super) candidate_capacity: u64,
    pub(super) apic_phys: u64,
    pub(super) apic_aliases: u64,
    pub(super) kill_cr2: u64,
    pub(super) kill_tick: u64,
    pub(super) smep_advertised: u64,
    pub(super) smap_advertised: u64,
    pub(super) smep_enabled: u64,
    pub(super) smap_enabled: u64,
    pub(super) additions_removed: u64,
    pub(super) switch_back_verified: u64,
}

/// The gate, handler and engine lifetime, implemented by the
/// exceptions/sched modules in the guest and by a scripted mock in
/// host tests. `execute` prepares workers with IF clear, calls
/// `arm_timer` to stage/load/unmask, dispatches until all workers
/// exit or the cap aborts, calls `close_timer` to stop/mask/
/// restore and check baseline, then tears down. A false callback
/// retains every claim. `close` closes tick ownership after the
/// timer is stopped; `remove` restores the IDT slots.
pub(super) trait Gates {
    fn install(&mut self) -> bool;
    fn arm(&mut self) -> bool;
    fn execute(
        &mut self,
        arm_timer: &mut dyn FnMut() -> bool,
        close_timer: &mut dyn FnMut() -> bool,
    ) -> Snapshot;
    fn snapshot(&mut self) -> Snapshot;
    fn close(&mut self) -> bool;
    fn remove(&mut self) -> bool;
    fn retain(&mut self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Class {
    Calibration,
    Audit,
    TprBlocks,
    SvrVector,
    Plan,
    Gates,
    Arm,
    MaskLvt,
    SvrEnable,
    Stage,
    Load,
    Unmask,
    TickCap,
    Spurious,
    Duplicate,
    IsrEvidence,
    Eoi,
    Accounting,
    Early,
    Late,
    Baseline,
    Remove,
}

impl Class {
    #[cfg(not(test))]
    fn name(self) -> &'static str {
        match self {
            Class::Calibration => "calibration",
            Class::Audit => "audit",
            Class::TprBlocks => "tpr-blocks",
            Class::SvrVector => "svr-vector",
            Class::Plan => "plan",
            Class::Gates => "gates",
            Class::Arm => "arm",
            Class::MaskLvt => "mask-lvt",
            Class::SvrEnable => "svr-enable",
            Class::Stage => "stage",
            Class::Load => "load",
            Class::Unmask => "unmask",
            Class::TickCap => "tick-cap",
            Class::Spurious => "spurious",
            Class::Duplicate => "duplicate",
            Class::IsrEvidence => "isr-evidence",
            Class::Eoi => "eoi",
            Class::Accounting => "accounting",
            Class::Early => "early",
            Class::Late => "late",
            Class::Baseline => "baseline",
            Class::Remove => "remove",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Failure {
    class: Class,
    audit: [u32; 7],
    timer: [u32; 12],
    isr: [u32; 8],
    snapshot: Snapshot,
    timing: [u64; 4],
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Schedpol {
    calibration: calibration::Measurement,
    audit: delivery_prep::Audit,
    initial: u32,
    load_before: u32,
    load_after: u32,
    pred_min: u64,
    pred_max: u64,
    elapsed_min: u64,
    elapsed_max: u64,
    snapshot: Snapshot,
    closure_latched: u32,
    masked_lvt: u8,
    svr_writes: u32,
}

// Count-based timing acceptance. The early bound is stall-immune
// (ticks cannot deliver faster than periods); the late bound is
// deliberately loose and only catches a wedged guest.
fn timing_failure(
    ticks: u64,
    elapsed_min: u64,
    elapsed_max: u64,
    pred_min: u64,
    pred_max: u64,
) -> Option<Class> {
    if elapsed_max < ticks * pred_min {
        Some(Class::Early)
    } else if elapsed_min > ticks * pred_max + (STALL_SLACK_PERIODS + 1) * pred_max {
        Some(Class::Late)
    } else {
        None
    }
}

// Exact accounting identities, recomputed from script constants.
fn accounting_ok(snapshot: &Snapshot) -> bool {
    let workers = model::WORKERS as u64;
    // Wake sequence is the eight wake ids in order; each worker
    // wakes exactly SLEEPS_PER_WORKER times.
    let mut wake_counts = [0u64; model::WORKERS as usize];
    let mut sequence = snapshot.wake_sequence;
    let mut digits = 0u64;
    while sequence > 0 {
        let id = sequence % 10;
        if id == 0 || id > workers {
            return false;
        }
        wake_counts[(id - 1) as usize] += 1;
        sequence /= 10;
        digits += 1;
    }
    // CR3-02 adds exactly one killed victim; KS-01b has none.
    let kills = snapshot.kills;
    model::QUANTUM_TICKS == 4
        && kills <= 1
        && snapshot.stop_ticks == 0
        && snapshot.abort == 0
        && snapshot.exits == workers
        && snapshot.first_runs == workers + kills
        && snapshot.boot_dispatches >= 1
        && snapshot.idle_dispatches >= 1
        && snapshot.idle_entries >= 1
        && snapshot.idle_ticks >= 1
        && snapshot.switches
            == snapshot.preemptions
                + snapshot.yields
                + snapshot.sleep_switches
                + snapshot.exits
                + kills
                + snapshot.boot_dispatches
                + snapshot.idle_dispatches
        && u64::from(snapshot.ticks)
            == (snapshot.preemptions - snapshot.deferred_preemptions)
                + snapshot.quantum_ticks
                + snapshot.solo_ticks
                + snapshot.idle_ticks
                + snapshot.stop_ticks
        && snapshot.deferred_preemptions <= snapshot.preemptions
        && snapshot.quantum_ticks > 0
        && snapshot.yields == workers * model::YIELDS_PER_WORKER
        && snapshot.yield_sum == snapshot.yields
        && snapshot.yield_to_boot <= snapshot.yields
        && snapshot.sleep_switches == workers * model::SLEEPS_PER_WORKER
        && snapshot.sleep_sum == snapshot.sleep_switches
        && snapshot.wake_sum == snapshot.sleep_switches
        && snapshot.sleep_to_boot <= snapshot.sleep_switches
        && digits == snapshot.sleep_switches
        && wake_counts
            .iter()
            .all(|count| *count == model::SLEEPS_PER_WORKER)
        && snapshot.sleep_min_slack != u64::MAX
        && snapshot.sleep_max_slack >= snapshot.sleep_min_slack
        && snapshot.queue_final_len == 0
        && snapshot.queue_max_len == workers - 1 + kills
        && snapshot.lock_acquisitions == snapshot.lock_releases
        && snapshot.lock_acquisitions
            == 2 * model::CAPACITY as u64 + 2 * workers * model::HEAP_BLOCKS_PER_WORKER
        && snapshot.lock_max_depth >= 1
        && snapshot.lock_final_depth == 0
        && snapshot.worker_heap_allocs == workers * model::HEAP_BLOCKS_PER_WORKER
        && snapshot.worker_heap_frees == snapshot.worker_heap_allocs
        && snapshot.preempt_sum + snapshot.victim_preemptions == snapshot.preemptions
        && (kills == 0
            || (snapshot.victim_runs == snapshot.victim_preemptions + 1
                && snapshot.blocker_mask == 1 << 19
                && snapshot.mappings_after == snapshot.mappings_before + 21
                && snapshot.guards_after == snapshot.guards_before + 6
                && snapshot.mappings_final == snapshot.mappings_before
                && snapshot.guards_final == snapshot.guards_before
                && snapshot.used_final == snapshot.used_before
                && snapshot.used_after >= snapshot.used_before
                && snapshot.candidate_capacity > 0
                && snapshot.apic_aliases >= 2
                && snapshot.kill_cr2 != 0
                && snapshot.additions_removed == 1
                && snapshot.switch_back_verified == 1
                && snapshot.victim_watermark > 0
                && snapshot.victim_watermark < STACK_BYTES - STACK_CANARY_BYTES
                && snapshot.victim_headroom >= STACK_CANARY_BYTES + MIN_STACK_HEADROOM_BYTES))
        && snapshot.preempt_min >= model::MIN_PREEMPTIONS
        && snapshot.preempt_max >= snapshot.preempt_min
        && snapshot
            .preempts
            .iter()
            .all(|count| *count >= model::MIN_PREEMPTIONS)
        && snapshot.preempts.iter().sum::<u64>() == snapshot.preempt_sum
        && snapshot.preempts.iter().min() == Some(&snapshot.preempt_min)
        && snapshot.preempts.iter().max() == Some(&snapshot.preempt_max)
        && snapshot.runs.iter().sum::<u64>() == snapshot.run_sum
        && snapshot
            .runs
            .iter()
            .zip(snapshot.preempts.iter())
            .all(|(runs, preempts)| {
                *runs == *preempts + model::YIELDS_PER_WORKER + model::SLEEPS_PER_WORKER + 1
            })
        && snapshot.run_sum
            == snapshot.preempt_sum
                + workers * (model::YIELDS_PER_WORKER + model::SLEEPS_PER_WORKER + 1)
        && snapshot.work_total == workers * model::WORK_UNITS
        && snapshot.results_sum
            == (1..=workers)
                .map(|id| (id << 32) | model::WORK_UNITS)
                .sum::<u64>()
        && snapshot.pattern_errors == 0
        && snapshot.capacity_rejected == 1
        && snapshot.misuse_rejected == 1
        && snapshot.heap_allocs == model::CAPACITY as u64 + workers * model::HEAP_BLOCKS_PER_WORKER
        && snapshot.heap_frees == snapshot.heap_allocs
        && snapshot.heap_live_blocks == 0
        && snapshot.heap_live_bytes == 0
        && snapshot.buddy_free_before > 0
        && snapshot.buddy_free_after == snapshot.buddy_free_before
        && snapshot.buddy_alloc_after == 0
        && snapshot.max_watermark > 0
        && snapshot.max_watermark < STACK_BYTES - STACK_CANARY_BYTES
        && snapshot.min_headroom >= STACK_CANARY_BYTES + MIN_STACK_HEADROOM_BYTES
        && snapshot.current == 0
}

struct State<'a, R, W> {
    read: &'a mut R,
    write: &'a mut W,
    audit: [u32; 7],
    initial: [u32; 12],
    banks: [u32; 8],
    masked_lvt: [bool; 5],
    svr_written: bool,
    svr_writes: u32,
    timing: [u64; 4],
    load_before: u32,
    load_after: u32,
    end_pm: u32,
    closure_latched: u32,
    baseline_equal: bool,
    arm_failure: Option<Class>,
}

impl<R: FnMut(usize) -> u32, W: FnMut(usize, u32)> State<'_, R, W> {
    fn failure(&mut self, class: Class, snapshot: Snapshot) -> Failure {
        Failure {
            class,
            audit: delivery_prep::OFFSETS.map(&mut *self.read),
            timer: timer::OFFSETS.map(&mut *self.read),
            isr: isr::OFFSETS.map(&mut *self.read),
            snapshot,
            timing: self.timing,
        }
    }

    // Best-effort stop, mask and restore. Always safe with IF
    // clear; ownership is retained by the caller on any failure
    // and no EOI is ever attempted here.
    fn cleanup(&mut self) {
        (self.write)(0x380, 0);
        (self.write)(0x320, MASKED);
        for (index, &masked) in self.masked_lvt.iter().enumerate() {
            if masked {
                (self.write)(delivery_prep::OFFSETS[2 + index], self.audit[2 + index]);
            }
        }
        if self.svr_written {
            (self.write)(0xf0, self.audit[0]);
            self.svr_writes += 1;
        }
    }

    // Exact baseline equality except the one named closure IRR
    // bit (vector 0x40, IRR bank 2 bit 0), which may stay latched
    // from an expiry between the last EOI and the final exit.
    fn baseline(&mut self) -> bool {
        let timer_now = timer::OFFSETS.map(&mut *self.read);
        let latched = timer_now[6] & 1;
        self.closure_latched = latched;
        let mut expected = self.initial;
        expected[6] |= latched;
        delivery_prep::OFFSETS.map(&mut *self.read) == self.audit
            && timer_now == expected
            && self.initial[6] & 1 == 0
            && isr::OFFSETS.map(&mut *self.read) == self.banks
    }
}

#[inline(never)]
pub(super) fn probe(
    clock: Clock,
    mut pm: impl FnMut(Clock) -> u32,
    initial: &[u32; 12],
    banks: &[u32; 8],
    mut read: impl FnMut(usize) -> u32,
    mut write: impl FnMut(usize, u32),
    gates: &mut dyn Gates,
) -> Result<Schedpol, Failure> {
    let mut state = State {
        read: &mut read,
        write: &mut write,
        audit: [0; 7],
        initial: *initial,
        banks: *banks,
        masked_lvt: [false; 5],
        svr_written: false,
        svr_writes: 0,
        timing: [0; 4],
        load_before: 0,
        load_after: 0,
        end_pm: 0,
        closure_latched: 0,
        baseline_equal: false,
        arm_failure: None,
    };
    let zero = Snapshot::default();
    // A failed calibration must not audit, arm or touch the IDT.
    let calibration = {
        match calibration::probe(clock, &mut pm, initial, banks, &mut *state.read, |value| {
            (state.write)(0x380, value)
        }) {
            Some(measurement) => measurement,
            None => return Err(state.failure(Class::Calibration, zero)),
        }
    };
    let (audit, count, pred_min, pred_max, svr_enabled) = {
        if !matches!(timer::decode(initial), timer::State::Idle(_))
            || isr::InService::decode(banks) != isr::InService::Idle
            || (state.read)(0x320) != initial[0]
        {
            return Err(state.failure(Class::Audit, zero));
        }
        state.audit = delivery_prep::OFFSETS.map(&mut *state.read);
        let audit = match delivery_prep::decode(state.audit) {
            Some(audit) => audit,
            None => return Err(state.failure(Class::Audit, zero)),
        };
        if state.audit[1] >= 0x40 {
            return Err(state.failure(Class::TprBlocks, zero));
        }
        let svr_enabled = state.audit[0] & 0x100 != 0;
        if svr_enabled && state.audit[0] & 0xff != 0xff {
            return Err(state.failure(Class::SvrVector, zero));
        }
        let (count, pred_min, pred_max) =
            match calibration::plan_one_ms(calibration.lower, calibration.upper) {
                Some(plan) => plan,
                None => return Err(state.failure(Class::Plan, zero)),
            };
        state.timing = [0, 0, pred_min, pred_max];
        (audit, count, pred_min, pred_max, svr_enabled)
    };

    // Gates first, so any delivery from the SVR-enable or unmask
    // writes already has a handler; workers are prepared inside
    // execute before the arm callback unmasks the timer.
    if !gates.install() {
        gates.retain();
        return Err(state.failure(Class::Gates, gates.snapshot()));
    }
    if !gates.arm() {
        gates.retain();
        return Err(state.failure(Class::Arm, gates.snapshot()));
    }
    // The engine drives arm/close callbacks from inside execute,
    // including from worker-exit paths, so shared probe state moves
    // behind a RefCell for that window only. IF is clear whenever a
    // callback runs, so no handler can re-enter a borrow.
    let state = RefCell::new(state);

    let pm_cell = RefCell::new(&mut pm);
    let mut arm_timer = || -> bool {
        let mut state = state.borrow_mut();
        // Mask any unmasked non-timer LVT entry for the armed
        // window and restore it at closure, as in TM-01.
        for index in 0..5 {
            let entry = state.audit[2 + index];
            if entry & MASKED == 0 {
                let offset = delivery_prep::OFFSETS[2 + index];
                (state.write)(offset, entry | MASKED);
                state.masked_lvt[index] = true;
                if (state.read)(offset) != entry | MASKED {
                    state.arm_failure = Some(Class::MaskLvt);
                    return false;
                }
            }
        }
        if !svr_enabled {
            (state.write)(0xf0, SVR_ENABLE);
            state.svr_written = true;
            state.svr_writes += 1;
            if (state.read)(0xf0) != SVR_ENABLE {
                state.arm_failure = Some(Class::SvrEnable);
                return false;
            }
        }
        // Stage periodic masked, load inside a PM bracket with
        // exact readback, then unmask. IF is still clear in boot;
        // the first expiry can only latch IRR until the first
        // worker's trampoline sti, and the load bracket anchors
        // elapsed time either way.
        (state.write)(0x320, STAGED);
        if (state.read)(0x320) != STAGED {
            state.arm_failure = Some(Class::Stage);
            return false;
        }
        state.load_before = clock.read(&mut **pm_cell.borrow_mut());
        (state.write)(0x380, count);
        let readback = (state.read)(0x380);
        state.load_after = clock.read(&mut **pm_cell.borrow_mut());
        if readback != count {
            state.arm_failure = Some(Class::Load);
            return false;
        }
        (state.write)(0x320, UNMASKED);
        if (state.read)(0x320) != UNMASKED {
            state.arm_failure = Some(Class::Unmask);
            return false;
        }
        true
    };
    let mut close_timer = || -> bool {
        let mut state = state.borrow_mut();
        state.end_pm = clock.read(&mut **pm_cell.borrow_mut());
        state.cleanup();
        state.baseline_equal = state.baseline();
        state.baseline_equal
    };
    let snapshot = gates.execute(&mut arm_timer, &mut close_timer);

    let mut state = state.borrow_mut();
    let mask = clock.mask();
    let delta = |a: u32, b: u32| u64::from(b.wrapping_sub(a) & mask);
    let elapsed_min = delta(state.load_after, state.end_pm).saturating_sub(1);
    let elapsed_max = delta(state.load_before, state.end_pm) + 1;
    state.timing = [elapsed_min, elapsed_max, pred_min, pred_max];

    if let Some(class) = state.arm_failure {
        state.cleanup();
        gates.retain();
        return Err(state.failure(class, snapshot));
    }
    let class = if snapshot.spurious != 0 {
        Some(Class::Spurious)
    } else if u64::from(snapshot.ticks) > model::TICK_CAP
        || u64::from(snapshot.eois) > model::TICK_CAP
    {
        Some(Class::Duplicate)
    } else if snapshot.eois != snapshot.ticks {
        Some(Class::Eoi)
    } else if snapshot.isr_evidence != snapshot.ticks || snapshot.need_resched != 0 {
        Some(Class::IsrEvidence)
    } else if snapshot.abort != 0 || u64::from(snapshot.ticks) >= model::TICK_CAP {
        Some(Class::TickCap)
    } else if !accounting_ok(&snapshot) {
        Some(Class::Accounting)
    } else if let Some(class) = timing_failure(
        u64::from(snapshot.ticks),
        elapsed_min,
        elapsed_max,
        pred_min,
        pred_max,
    ) {
        Some(class)
    } else if !state.baseline_equal {
        Some(Class::Baseline)
    } else {
        None
    };
    if let Some(class) = class {
        gates.retain();
        return Err(state.failure(class, snapshot));
    }
    // The host ownership model must accept exactly this history:
    // one arm, ticks entry/EOI cycles, no spurious, then closure.
    let mut owner = model::TickOwnership::new();
    let mut owned = owner.arm().is_some();
    for _ in 0..snapshot.ticks {
        owned = owned
            && owner.entry(0x40).is_some()
            && owner.eoi().is_some()
            && owner.cycle().is_some();
    }
    owned = owned && owner.close().is_some();
    if !owned || !gates.close() || !gates.remove() {
        gates.retain();
        return Err(state.failure(Class::Remove, snapshot));
    }
    Ok(Schedpol {
        calibration,
        audit,
        initial: count,
        load_before: state.load_before,
        load_after: state.load_after,
        pred_min,
        pred_max,
        elapsed_min,
        elapsed_max,
        snapshot,
        closure_latched: state.closure_latched,
        masked_lvt: state.masked_lvt.iter().filter(|&&m| m).count() as u8,
        svr_writes: state.svr_writes,
    })
}

#[cfg(not(test))]
impl Schedpol {
    pub(super) fn report(&self) {
        use crate::arch::x86_64::{debugcon, serial};
        self.calibration.report();
        // KS-01b BASE/LOAD records; CR3-02 prints [CR3G-BASE] and
        // [CR3G-LOAD] from the engine, in run order, instead.
        #[cfg(not(feature = "qemu-cr3-scheduler-test"))]
        {
            serial::write_str("[SCHEDPOL-BASE]");
            for (key, value) in [
                (" svr=", self.audit.words[0]),
                (" tpr=", self.audit.words[1]),
                (" lvt_thermal=", self.audit.words[2]),
                (" lvt_perf=", self.audit.words[3]),
                (" lvt_lint0=", self.audit.words[4]),
                (" lvt_lint1=", self.audit.words[5]),
                (" lvt_error=", self.audit.words[6]),
            ] {
                serial::write_str(key);
                serial::write_hex_u64(u64::from(value));
            }
            serial::write_str(" lvtt=65536 unmasked_lvt=");
            serial::write_dec_u64(u64::from(self.audit.unmasked_lvt));
            serial::write_str(" irr_idle=1 isr_idle=1 workers=");
            serial::write_dec_u64(model::WORKERS as u64);
            serial::write_str(" capacity=");
            serial::write_dec_u64(model::CAPACITY as u64);
            serial::write_str(" quantum=");
            serial::write_dec_u64(model::QUANTUM_TICKS);
            serial::write_str(" min_preemptions=");
            serial::write_dec_u64(model::MIN_PREEMPTIONS);
            serial::write_str(" work_units=");
            serial::write_dec_u64(model::WORK_UNITS);
            serial::write_str(" yields_per_worker=");
            serial::write_dec_u64(model::YIELDS_PER_WORKER);
            serial::write_str(" sleeps_per_worker=");
            serial::write_dec_u64(model::SLEEPS_PER_WORKER);
            serial::write_str(" heap_blocks_per_worker=");
            serial::write_dec_u64(model::HEAP_BLOCKS_PER_WORKER);
            serial::write_str(" tick_cap=");
            serial::write_dec_u64(model::TICK_CAP);
            serial::write_str(" stack_bytes=");
            serial::write_dec_u64(STACK_BYTES);
            serial::write_str(" buddy_free_before=");
            serial::write_dec_u64(self.snapshot.buddy_free_before);
            serial::write_str(" buddy_alloc_before=0\r\n");
            serial::write_str("[SCHEDPOL-LOAD] lvtt=131136 staged_lvtt=196672 initial=");
            serial::write_dec_u64(u64::from(self.initial));
            for (key, value) in [(" before=", self.load_before), (" after=", self.load_after)] {
                serial::write_str(key);
                serial::write_dec_u64(u64::from(value));
            }
            serial::write_str(" pred_min_pm=");
            serial::write_dec_u64(self.pred_min);
            serial::write_str(" pred_max_pm=");
            serial::write_dec_u64(self.pred_max);
            serial::write_str("\r\n");
        }
        let snap = &self.snapshot;
        #[cfg(feature = "qemu-cr3-scheduler-test")]
        serial::write_str("[CR3G-RESULT] masked=0 periodic=1 vector=64 ticks=");
        #[cfg(not(feature = "qemu-cr3-scheduler-test"))]
        serial::write_str("[SCHEDPOL-RESULT] masked=0 periodic=1 vector=64 ticks=");
        serial::write_dec_u64(u64::from(snap.ticks));
        serial::write_str(" hardware_eoi=");
        serial::write_dec_u64(u64::from(snap.eois));
        serial::write_str(" spurious=");
        serial::write_dec_u64(u64::from(snap.spurious));
        serial::write_str(" isr_evidence=");
        serial::write_dec_u64(u64::from(snap.isr_evidence));
        serial::write_str(" need_resched=0 switches=");
        serial::write_dec_u64(snap.switches);
        for (key, value) in [
            (" preemptions=", snap.preemptions),
            (" deferred_preemptions=", snap.deferred_preemptions),
            (" quantum_ticks=", snap.quantum_ticks),
            (" solo_ticks=", snap.solo_ticks),
            (" idle_ticks=", snap.idle_ticks),
            (" stop_ticks=", snap.stop_ticks),
            (" yields=", snap.yields),
            (" yield_to_boot=", snap.yield_to_boot),
            (" sleep_switches=", snap.sleep_switches),
            (" sleep_to_boot=", snap.sleep_to_boot),
            (" exits=", snap.exits),
            (" boot_dispatches=", snap.boot_dispatches),
            (" idle_dispatches=", snap.idle_dispatches),
            (" idle_entries=", snap.idle_entries),
            (" first_runs=", snap.first_runs),
        ] {
            serial::write_str(key);
            serial::write_dec_u64(value);
        }
        serial::write_str(" work_total=");
        serial::write_dec_u64(snap.work_total);
        serial::write_str(" preempt_min=");
        serial::write_dec_u64(snap.preempt_min);
        serial::write_str(" preempt_max=");
        serial::write_dec_u64(snap.preempt_max);
        for (index, count) in snap.preempts.iter().enumerate() {
            serial::write_str(match index {
                0 => " preempt1=",
                1 => " preempt2=",
                2 => " preempt3=",
                _ => " preempt4=",
            });
            serial::write_dec_u64(*count);
        }
        for (index, count) in snap.runs.iter().enumerate() {
            serial::write_str(match index {
                0 => " runs1=",
                1 => " runs2=",
                2 => " runs3=",
                _ => " runs4=",
            });
            serial::write_dec_u64(*count);
        }
        for (key, value) in [
            (" run_sum=", snap.run_sum),
            (" yield_sum=", snap.yield_sum),
            (" sleep_sum=", snap.sleep_sum),
            (" wake_sum=", snap.wake_sum),
            (" wake_sequence=", snap.wake_sequence),
            (" sleep_min_slack=", snap.sleep_min_slack),
            (" sleep_max_slack=", snap.sleep_max_slack),
            (" queue_max_len=", snap.queue_max_len),
            (" queue_final_len=", snap.queue_final_len),
            (" lock_acquisitions=", snap.lock_acquisitions),
            (" lock_releases=", snap.lock_releases),
            (" lock_max_depth=", snap.lock_max_depth),
            (" lock_final_depth=", snap.lock_final_depth),
            (" worker_heap_allocs=", snap.worker_heap_allocs),
            (" worker_heap_frees=", snap.worker_heap_frees),
        ] {
            serial::write_str(key);
            serial::write_dec_u64(value);
        }
        serial::write_str(" results_sum=");
        serial::write_dec_u64(snap.results_sum);
        serial::write_str(" capacity_rejected=1 misuse_rejected=1 heap_allocs=");
        serial::write_dec_u64(snap.heap_allocs);
        serial::write_str(" heap_frees=");
        serial::write_dec_u64(snap.heap_frees);
        serial::write_str(" heap_live=0 buddy_free_after=");
        serial::write_dec_u64(snap.buddy_free_after);
        serial::write_str(" max_watermark=");
        serial::write_dec_u64(snap.max_watermark);
        serial::write_str(" min_headroom=");
        serial::write_dec_u64(snap.min_headroom);
        serial::write_str(" closure_latched=");
        serial::write_dec_u64(u64::from(self.closure_latched));
        serial::write_str(" irr_pending=");
        serial::write_dec_u64(u64::from(self.closure_latched));
        serial::write_str(" isr_active=0 if=0 gates_restored=1 initial=");
        serial::write_dec_u64(u64::from(self.initial));
        for (key, value) in [
            (" elapsed_min_pm=", self.elapsed_min),
            (" elapsed_max_pm=", self.elapsed_max),
            (" pred_min_pm=", self.pred_min),
            (" pred_max_pm=", self.pred_max),
        ] {
            serial::write_str(key);
            serial::write_dec_u64(value);
        }
        serial::write_str(" masked_lvt=");
        serial::write_dec_u64(u64::from(self.masked_lvt));
        serial::write_str(" svr_writes=");
        serial::write_dec_u64(u64::from(self.svr_writes));
        #[cfg(feature = "qemu-cr3-scheduler-test")]
        {
            for (key, value) in [
                (" kills=", snap.kills),
                (" victim_preemptions=", snap.victim_preemptions),
                (" victim_runs=", snap.victim_runs),
                (" victim_watermark=", snap.victim_watermark),
                (" victim_headroom=", snap.victim_headroom),
                (" blocker_mask=", snap.blocker_mask),
                (" candidate_capacity=", snap.candidate_capacity),
                (" mappings_before=", snap.mappings_before),
                (" mappings_after=", snap.mappings_after),
                (" mappings_final=", snap.mappings_final),
                (" guards_before=", snap.guards_before),
                (" guards_after=", snap.guards_after),
                (" guards_final=", snap.guards_final),
                (" used_before=", snap.used_before),
                (" used_after=", snap.used_after),
                (" used_final=", snap.used_final),
                (" apic_aliases=", snap.apic_aliases),
                (" kill_tick=", snap.kill_tick),
                (" smep_advertised=", snap.smep_advertised),
                (" smap_advertised=", snap.smap_advertised),
                (" smep_enabled=", snap.smep_enabled),
                (" smap_enabled=", snap.smap_enabled),
                (" additions_removed=", snap.additions_removed),
                (" switch_back_verified=", snap.switch_back_verified),
            ] {
                serial::write_str(key);
                serial::write_dec_u64(value);
            }
            serial::write_str(" kill_cr2=");
            serial::write_hex_u64(snap.kill_cr2);
            serial::write_str(" candidate_cr3=");
            serial::write_hex_u64(snap.candidate_cr3);
            serial::write_str(" old_cr3=");
            serial::write_hex_u64(snap.old_cr3);
            serial::write_str(" apic_phys=");
            serial::write_hex_u64(snap.apic_phys);
            serial::write_str(" production_no_go=1");
        }
        // Count writes: calibration load/stop, scheduler load,
        // closure stop. LVTT writes: stage, unmask, closure mask.
        serial::write_str(" count_writes=4 lvtt_writes=3 stopped=1 restored=1\r\n");
        #[cfg(feature = "qemu-cr3-scheduler-test")]
        {
            serial::write_str("[ OK ] Scheduler under candidate root with guard kill passed\r\n");
            debugcon::write_str("[DEBUG] ZYROS_CR3_SCHEDULER_PASSED\r\n");
        }
        #[cfg(not(feature = "qemu-cr3-scheduler-test"))]
        {
            serial::write_str(
                "[ OK ] Scheduler policy, yield, sleep, idle and locked heap passed\r\n",
            );
            debugcon::write_str("[DEBUG] ZYROS_KERNEL_SCHEDPOL_PASSED\r\n");
        }
    }
}

#[cfg(not(test))]
impl Failure {
    pub(super) fn report(&self) {
        use crate::arch::x86_64::serial;
        #[cfg(feature = "qemu-cr3-scheduler-test")]
        serial::write_str("[CR3G-FAIL] class=");
        #[cfg(not(feature = "qemu-cr3-scheduler-test"))]
        serial::write_str("[SCHEDPOL-FAIL] class=");
        serial::write_str(self.class.name());
        for (key, value) in [
            (" svr=", self.audit[0]),
            (" tpr=", self.audit[1]),
            (" lvt_thermal=", self.audit[2]),
            (" lvt_perf=", self.audit[3]),
            (" lvt_lint0=", self.audit[4]),
            (" lvt_lint1=", self.audit[5]),
            (" lvt_error=", self.audit[6]),
            (" lvtt=", self.timer[0]),
            (" initial=", self.timer[1]),
            (" current=", self.timer[2]),
            (" irr2=", self.timer[6]),
            (" isr2=", self.isr[2]),
        ] {
            serial::write_str(key);
            serial::write_hex_u64(u64::from(value));
        }
        for (key, value) in [
            (" ticks=", u64::from(self.snapshot.ticks)),
            (" eois=", u64::from(self.snapshot.eois)),
            (" spurious=", u64::from(self.snapshot.spurious)),
            (" isr_evidence=", u64::from(self.snapshot.isr_evidence)),
            (" switches=", self.snapshot.switches),
            (" preemptions=", self.snapshot.preemptions),
            (" deferred_preemptions=", self.snapshot.deferred_preemptions),
            (" quantum_ticks=", self.snapshot.quantum_ticks),
            (" solo_ticks=", self.snapshot.solo_ticks),
            (" idle_ticks=", self.snapshot.idle_ticks),
            (" yields=", self.snapshot.yields),
            (" sleep_switches=", self.snapshot.sleep_switches),
            (" wake_sum=", self.snapshot.wake_sum),
            (" idle_entries=", self.snapshot.idle_entries),
            (" idle_dispatches=", self.snapshot.idle_dispatches),
            (" queue_final_len=", self.snapshot.queue_final_len),
            (" queue_max_len=", self.snapshot.queue_max_len),
            (" lock_final_depth=", self.snapshot.lock_final_depth),
            (" lock_acquisitions=", self.snapshot.lock_acquisitions),
            (" lock_releases=", self.snapshot.lock_releases),
            (" lock_max_depth=", self.snapshot.lock_max_depth),
            (" boot_dispatches=", self.snapshot.boot_dispatches),
            (" wake_sequence=", self.snapshot.wake_sequence),
            (" sleep_min_slack=", self.snapshot.sleep_min_slack),
            (" sleep_max_slack=", self.snapshot.sleep_max_slack),
            (" worker_heap_allocs=", self.snapshot.worker_heap_allocs),
            (" worker_heap_frees=", self.snapshot.worker_heap_frees),
            (" yield_sum=", self.snapshot.yield_sum),
            (" sleep_sum=", self.snapshot.sleep_sum),
            (" exits=", self.snapshot.exits),
            (" kills=", self.snapshot.kills),
            (" current_id=", self.snapshot.current),
            (" preempt_min=", self.snapshot.preempt_min),
            (" preempt_max=", self.snapshot.preempt_max),
            (" preempt1=", self.snapshot.preempts[0]),
            (" preempt2=", self.snapshot.preempts[1]),
            (" preempt3=", self.snapshot.preempts[2]),
            (" preempt4=", self.snapshot.preempts[3]),
            (" work_total=", self.snapshot.work_total),
            (" run_sum=", self.snapshot.run_sum),
            (" pattern_errors=", self.snapshot.pattern_errors),
            (" capacity_rejected=", self.snapshot.capacity_rejected),
            (" misuse_rejected=", self.snapshot.misuse_rejected),
            (" heap_allocs=", self.snapshot.heap_allocs),
            (" heap_live_blocks=", self.snapshot.heap_live_blocks),
            (" buddy_free_before=", self.snapshot.buddy_free_before),
            (" buddy_free_after=", self.snapshot.buddy_free_after),
            (" max_watermark=", self.snapshot.max_watermark),
            (" min_headroom=", self.snapshot.min_headroom),
            (" elapsed_min_pm=", self.timing[0]),
            (" elapsed_max_pm=", self.timing[1]),
            (" pred_min_pm=", self.timing[2]),
            (" pred_max_pm=", self.timing[3]),
        ] {
            serial::write_str(key);
            serial::write_dec_u64(value);
        }
        serial::write_str(" retained=1\r\n");
    }
}

#[cfg(test)]
mod tests {
    use super::super::pm_clock::tests::clock;
    use super::*;
    const IDLE: [u32; 12] = [0x10000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    const CAL_PM: [u32; 7] = [0, 57282, 57284, 114564, 114566, 171846, 171848];
    const CAL_COUNTS: [u32; 3] = [
        calibration::LOAD,
        calibration::LOAD - 16_002_000,
        calibration::LOAD - 32_004_000,
    ];
    const AUDIT: [u32; 7] = [0x1ff, 0, 0x10000, 0x10000, 0x10000, 0x10000, 0x10000];
    const INITIAL: u32 = 1_000_037;
    // Load bracket at 28648..28650, as in the periodic tests.
    const LOAD_PM: u32 = 28648;

    fn good_snapshot() -> Snapshot {
        // 120 ticks: 24 preemptions (6 per worker), 72 quantum,
        // 4 solo and 20 idle. Switches decompose into 24
        // preemptions, 32 yields, 8 sleeps, 4 exits, 5 boot
        // dispatches and 4 idle dispatches.
        Snapshot {
            ticks: 120,
            eois: 120,
            spurious: 0,
            isr_evidence: 120,
            need_resched: 0,
            switches: 77,
            preemptions: 24,
            deferred_preemptions: 0,
            quantum_ticks: 72,
            solo_ticks: 4,
            idle_ticks: 20,
            stop_ticks: 0,
            yields: 32,
            yield_to_boot: 0,
            sleep_switches: 8,
            sleep_to_boot: 2,
            exits: 4,
            boot_dispatches: 5,
            idle_dispatches: 4,
            idle_entries: 3,
            first_runs: 4,
            current: 0,
            work_total: 4 * model::WORK_UNITS,
            preempt_min: 6,
            preempt_max: 6,
            preempts: [6, 6, 6, 6],
            preempt_sum: 24,
            runs: [17, 17, 17, 17],
            run_sum: 68,
            yield_sum: 32,
            sleep_sum: 8,
            wake_sum: 8,
            wake_sequence: 12341234,
            sleep_min_slack: 0,
            sleep_max_slack: 2,
            queue_max_len: 3,
            queue_final_len: 0,
            lock_acquisitions: 144,
            lock_releases: 144,
            lock_max_depth: 1,
            lock_final_depth: 0,
            worker_heap_allocs: 64,
            worker_heap_frees: 64,
            results_sum: (1..=4u64).map(|id| (id << 32) | model::WORK_UNITS).sum(),
            pattern_errors: 0,
            capacity_rejected: 1,
            misuse_rejected: 1,
            heap_allocs: 72,
            heap_frees: 72,
            heap_live_blocks: 0,
            heap_live_bytes: 0,
            buddy_free_before: 32,
            buddy_free_after: 32,
            buddy_alloc_after: 0,
            max_watermark: 1024,
            min_headroom: 15360,
            abort: 0,
            ..Snapshot::default()
        }
    }

    #[derive(Default)]
    struct Mock {
        snapshot: Snapshot,
        install: bool,
        remove: bool,
        retained: bool,
        closed: bool,
        // Device side effect applied inside execute, after arm:
        // (offset, value) written to the scripted register file.
        poke: Option<(usize, u32)>,
        regs: std::rc::Rc<std::cell::RefCell<std::collections::HashMap<usize, u32>>>,
    }

    impl Gates for Mock {
        fn install(&mut self) -> bool {
            self.install
        }
        fn arm(&mut self) -> bool {
            true
        }
        fn execute(
            &mut self,
            arm_timer: &mut dyn FnMut() -> bool,
            close_timer: &mut dyn FnMut() -> bool,
        ) -> Snapshot {
            if !arm_timer() {
                return self.snapshot;
            }
            if let Some((offset, value)) = self.poke {
                self.regs.borrow_mut().insert(offset, value);
            }
            close_timer();
            self.snapshot
        }
        fn snapshot(&mut self) -> Snapshot {
            self.snapshot
        }
        fn close(&mut self) -> bool {
            self.closed = true;
            true
        }
        fn remove(&mut self) -> bool {
            self.remove
        }
        fn retain(&mut self) {
            self.retained = true;
        }
    }

    fn exercise(
        audit: [u32; 7],
        mut mock: Mock,
        end_pm: u32,
    ) -> (Result<Schedpol, Failure>, Mock, Vec<(usize, u32)>) {
        let regs = std::rc::Rc::new(std::cell::RefCell::new(std::collections::HashMap::<
            usize,
            u32,
        >::new()));
        for (off, v) in timer::OFFSETS.into_iter().zip(IDLE) {
            regs.borrow_mut().insert(off, v);
        }
        for off in isr::OFFSETS {
            regs.borrow_mut().insert(off, 0);
        }
        for (off, v) in delivery_prep::OFFSETS.into_iter().zip(audit) {
            regs.borrow_mut().insert(off, v);
        }
        mock.regs = regs.clone();
        let mut counts = CAL_COUNTS.into_iter();
        let writes = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let mut stream = CAL_PM.iter().copied().chain([LOAD_PM, LOAD_PM + 2, end_pm]);
        let read_regs = regs.clone();
        let write_regs = regs.clone();
        let write_log = writes.clone();
        let value = probe(
            clock(24),
            |_| stream.next().unwrap(),
            &IDLE,
            &[0; 8],
            |off| {
                if off == 0x390 {
                    if let Some(count) = counts.next() {
                        return count;
                    }
                }
                read_regs.borrow()[&off]
            },
            |off, v| {
                write_log.borrow_mut().push((off, v));
                write_regs.borrow_mut().insert(off, v);
            },
            &mut mock,
        );
        let writes = writes.borrow().clone();
        (value, mock, writes)
    }

    fn good_mock() -> Mock {
        Mock {
            snapshot: good_snapshot(),
            install: true,
            remove: true,
            ..Default::default()
        }
    }

    // 120 ticks at the predicted period, plus a short exit tail.
    fn good_end() -> u32 {
        LOAD_PM + 120 * 3579 + 100
    }

    #[test]
    fn schedpol_exact_accounting_and_baseline_restored() {
        let (value, mock, writes) = exercise(AUDIT, good_mock(), good_end());
        let sched = value.unwrap();
        assert_eq!(sched.initial, INITIAL);
        assert_eq!((sched.pred_min, sched.pred_max), (3579, 3580));
        assert_eq!(sched.closure_latched, 0);
        assert!(mock.closed && !mock.retained);
        // Calibration load/stop, stage periodic masked, load,
        // unmask periodic, closure stop and mask.
        assert_eq!(
            writes,
            [
                (0x380, calibration::LOAD),
                (0x380, 0),
                (0x320, STAGED),
                (0x380, INITIAL),
                (0x320, UNMASKED),
                (0x380, 0),
                (0x320, MASKED),
            ]
        );
        assert_eq!(STAGED, 0x30040);
        assert_eq!(UNMASKED, 0x20040);
        assert_eq!(sched.svr_writes, 0, "SVR already enabled");
    }

    #[test]
    fn closure_latched_irr_bit_allowed_other_bits_reject() {
        // The one named IRR bit latched at closure passes and is
        // counted; any other IRR bit is a baseline failure.
        let mut mock = good_mock();
        mock.poke = Some((0x220, 1));
        let (value, mock, _) = exercise(AUDIT, mock, good_end());
        let sched = value.unwrap();
        assert_eq!(sched.closure_latched, 1);
        assert!(!mock.retained);

        let mut mock = good_mock();
        mock.poke = Some((0x220, 2));
        let (value, mock, _) = exercise(AUDIT, mock, good_end());
        assert_eq!(value.unwrap_err().class, Class::Baseline);
        assert!(mock.retained);

        let mut mock = good_mock();
        mock.poke = Some((0x230, 1));
        let (value, _, _) = exercise(AUDIT, mock, good_end());
        assert_eq!(value.unwrap_err().class, Class::Baseline);
    }

    #[test]
    fn svr_disabled_and_unmasked_lvt_restored() {
        let mut audit = AUDIT;
        audit[0] = 0xff;
        audit[4] = 0x40;
        let (value, _, writes) = exercise(audit, good_mock(), good_end());
        let sched = value.unwrap();
        assert_eq!(sched.svr_writes, 2);
        assert_eq!(sched.masked_lvt, 1);
        assert!(writes.contains(&(0xf0, SVR_ENABLE)));
        assert!(writes.contains(&(0x350, 0x10040)));
        assert_eq!(writes.last(), Some(&(0xf0, 0xff)));
    }

    #[test]
    fn cap_spurious_eoi_evidence_and_accounting_retain() {
        let mut mock = good_mock();
        mock.snapshot.ticks = model::TICK_CAP as u32;
        mock.snapshot.eois = model::TICK_CAP as u32;
        mock.snapshot.isr_evidence = model::TICK_CAP as u32;
        mock.snapshot.abort = 1;
        mock.snapshot.stop_ticks = 1;
        let (value, mock, _) = exercise(AUDIT, mock, LOAD_PM + 512 * 3579);
        assert_eq!(value.unwrap_err().class, Class::TickCap);
        assert!(mock.retained);

        let mut mock = good_mock();
        mock.snapshot.spurious = 1;
        let (value, mock, _) = exercise(AUDIT, mock, good_end());
        assert_eq!(value.unwrap_err().class, Class::Spurious);
        assert!(mock.retained);

        let mut mock = good_mock();
        mock.snapshot.eois -= 1;
        let (value, _, _) = exercise(AUDIT, mock, good_end());
        assert_eq!(value.unwrap_err().class, Class::Eoi);

        let mut mock = good_mock();
        mock.snapshot.isr_evidence -= 1;
        let (value, _, _) = exercise(AUDIT, mock, good_end());
        assert_eq!(value.unwrap_err().class, Class::IsrEvidence);

        let mut mock = good_mock();
        mock.snapshot.need_resched = 1;
        let (value, _, _) = exercise(AUDIT, mock, good_end());
        assert_eq!(value.unwrap_err().class, Class::IsrEvidence);

        // One switch too many breaks the identity.
        let mut mock = good_mock();
        mock.snapshot.switches += 1;
        let (value, _, _) = exercise(AUDIT, mock, good_end());
        assert_eq!(value.unwrap_err().class, Class::Accounting);

        // A worker short of the preemption minimum.
        let mut mock = good_mock();
        mock.snapshot.preempt_min = model::MIN_PREEMPTIONS - 1;
        let (value, _, _) = exercise(AUDIT, mock, good_end());
        assert_eq!(value.unwrap_err().class, Class::Accounting);

        // Heap or Buddy not restored to zero/equality.
        let mut mock = good_mock();
        mock.snapshot.heap_live_blocks = 1;
        let (value, _, _) = exercise(AUDIT, mock, good_end());
        assert_eq!(value.unwrap_err().class, Class::Accounting);
        let mut mock = good_mock();
        mock.snapshot.buddy_free_after -= 1;
        let (value, _, _) = exercise(AUDIT, mock, good_end());
        assert_eq!(value.unwrap_err().class, Class::Accounting);
    }

    #[test]
    fn timing_bounds_at_bound_passes_one_past_rejects() {
        let (pred_min, pred_max) = (3578, 3580);
        let ticks = 120;
        let early_bound = ticks * pred_min;
        let late_bound = ticks * pred_max + (STALL_SLACK_PERIODS + 1) * pred_max;
        assert_eq!(
            timing_failure(ticks, 0, early_bound, pred_min, pred_max),
            None
        );
        assert_eq!(
            timing_failure(ticks, 0, early_bound - 1, pred_min, pred_max),
            Some(Class::Early)
        );
        assert_eq!(
            timing_failure(ticks, late_bound, late_bound, pred_min, pred_max),
            None
        );
        assert_eq!(
            timing_failure(ticks, late_bound + 1, late_bound + 1, pred_min, pred_max),
            Some(Class::Late)
        );
        // A multi-period host stall inside the slack still passes:
        // counts, not elapsed time, carry the proof.
        assert_eq!(
            timing_failure(
                ticks,
                ticks * pred_max + 8 * pred_max,
                ticks * pred_max + 8 * pred_max,
                pred_min,
                pred_max
            ),
            None
        );
    }

    #[test]
    fn early_and_late_elapsed_reject() {
        // End sample far too soon for 40 periods.
        let (value, mock, _) = exercise(AUDIT, good_mock(), LOAD_PM + 1000);
        assert_eq!(value.unwrap_err().class, Class::Early);
        assert!(mock.retained);
        // End sample beyond ticks plus stall slack.
        let late_end = LOAD_PM + 120 * 3580 + 20 * 3580;
        let (value, mock, _) = exercise(AUDIT, good_mock(), late_end);
        assert_eq!(value.unwrap_err().class, Class::Late);
        assert!(mock.retained);
    }
}
