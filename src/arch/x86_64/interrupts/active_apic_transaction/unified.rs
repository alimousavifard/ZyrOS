// SPDX-License-Identifier: MIT OR Apache-2.0
//! NV-01a. Unified kernel+user dispatcher in isolation (ADR-086).
//!
//! Sibling of the KS-01b schedpol and UM-02b user-preempt probes:
//! calibration and audit repeat unchanged, the engine
//! (orchestrator user_process unified_guest) prepares two kernel
//! workers and two user processes with IF clear, this probe
//! stages the periodic LVTT masked, loads the planned
//! one-millisecond count inside a PM bracket and unmasks, and
//! the boot dispatcher runs one FIFO queue. Every tick is
//! classified exactly once (kernel_worker/user_quantum/
//! user_preempt/idle; dispatcher/IRQ ticks asserted zero); EOI
//! precedes any switch; CR3 loads only on root transitions.
//! Closure stops/masks/restores with exact baseline equality
//! except the one named latched IRR bit. Count-based timing
//! acceptance with an early bound only: no late bound, so a host
//! stall coalescing timer periods cannot flake the profile.
#[cfg(test)]
use super::pm_clock::Clock;
#[cfg(test)]
use super::process_model::{TickOwnership, EXPECTED_BLOCKER_MASK};
#[cfg(test)]
use super::unified_model as model;
use super::{calibration, delivery_prep, isr, timer};
#[cfg(not(test))]
use crate::arch::x86_64::pm_clock::Clock;
#[cfg(not(test))]
use crate::process::{TickOwnership, EXPECTED_BLOCKER_MASK};
#[cfg(not(test))]
use crate::unified as model;
use core::cell::RefCell;

const MASKED: u32 = 1 << 16;
const PERIODIC: u32 = 1 << 17;
const STAGED: u32 = MASKED | PERIODIC | 0x40;
const UNMASKED: u32 = PERIODIC | 0x40;
const SVR_ENABLE: u32 = 0x1ff;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub(super) ticks: u32,
    pub(super) eois: u32,
    pub(super) spurious: u32,
    pub(super) isr_evidence: u32,
    pub(super) need_resched: u32,
    pub(super) engine: model::UnifiedSnapshot,
}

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
pub(super) struct UnifiedSched {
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

fn timing_failure(
    ticks: u64,
    _elapsed_min: u64,
    elapsed_max: u64,
    pred_min: u64,
    _pred_max: u64,
) -> Option<Class> {
    // No late bound by design (NV-01a stall-flake rule):
    // the script is fixed-iteration compute, so a host stall
    // coalesces timer periods and stretches elapsed time without
    // adding ticks; a class=late ceiling would flake on host
    // scheduling, not on guest behaviour. Count identities are
    // the stall-immune evidence. The early bound stays: ticks
    // cannot have fired faster than the predicted period.
    if elapsed_max < ticks * pred_min {
        Some(Class::Early)
    } else {
        None
    }
}

fn accounting_ok(snapshot: &Snapshot) -> bool {
    let e = &snapshot.engine;
    let ticks = u64::from(snapshot.ticks);
    let transitions_sum: u64 = e.transitions.iter().flatten().sum();
    let diagonal = e.transitions[0][0] + e.transitions[1][1] + e.transitions[2][2];
    e.abort == 0
        && e.dispatcher_ticks == 0
        && e.irq_ticks == 0
        && ticks
            == e.kernel_worker_ticks + e.user_quantum_ticks + e.user_preempt_ticks + e.idle_ticks
        && e.user_preempt_ticks == e.preempts[2] + e.preempts[3]
        && e.kernel_worker_ticks >= 4 * (e.preempts[0] + e.preempts[1] - e.deferred_preemptions)
        && e.preempts.iter().sum::<u64>() == e.preemptions
        && e.preempts
            .iter()
            .all(|&count| count >= model::MIN_PREEMPTIONS)
        && e.preempt_min == e.preempts.into_iter().min().unwrap_or(0)
        && e.exits == 4
        && e.exit_code1 == model::USER_EXIT_CODES[0]
        && e.exit_code2 == model::USER_EXIT_CODES[1]
        && e.first_runs == 4
        && e.yields == model::YIELDS_TOTAL
        && e.sleeps == model::SLEEPS_TOTAL
        && e.wakes == model::SLEEPS_TOTAL
        && e.sleep_requested == model::SLEEP_REQUESTED_TOTAL
        && e.sleep_observed >= e.sleep_requested
        && e.idle_ticks >= 1
        && e.idle_entries >= 1
        && e.idle_dispatches >= 1
        && e.dispatches == e.preemptions + e.yields + e.sleeps + e.resumes + e.exits
        && e.switches == 2 * e.dispatches
        && e.resumes == model::GETPID_TOTAL
        && e.getpid == model::GETPID_TOTAL
        && e.syscalls == model::USER_SYSCALLS_TOTAL
        && transitions_sum == e.dispatches
        && e.cr3_loads == transitions_sum - diagonal
        && e.cr3_setup_loads == 2
        && e.cr3_total_loads == e.cr3_loads + e.idle_cr3_loads + e.cr3_setup_loads
        && e.worker_heap_allocs == model::WORKERS * model::WORKER_HEAP_BLOCKS
        && e.worker_heap_frees == model::WORKERS * model::WORKER_HEAP_BLOCKS
        && e.heap_allocs == model::WORKERS * model::WORKER_HEAP_BLOCKS
        && e.heap_frees == model::WORKERS * model::WORKER_HEAP_BLOCKS
        && e.heap_live_blocks == 0
        && e.heap_live_bytes == 0
        && e.lock_acquisitions == 2 * model::WORKERS * model::WORKER_HEAP_BLOCKS
        && e.lock_releases == e.lock_acquisitions
        && e.lock_max_depth == 1
        && e.lock_final_depth == 0
        && e.buddy_free_before == 32
        && e.buddy_free_after == 32
        && e.buddy_alloc_after == 0
        && e.frames_claimed == 20
        && e.frames_returned == 20
        && e.blocker_mask == u64::from(EXPECTED_BLOCKER_MASK)
        && e.mappings_after == e.mappings_before + 9
        && e.guards_after == e.guards_before + 3
        && e.mappings_final == e.mappings_before
        && e.guards_final == e.guards_before
        && e.used_final == e.used_before
        && e.candidate_capacity == 512
        && e.apic_aliases >= 2
        && e.additions_removed == 1
        && e.switch_back_verified == 1
        && e.entry_watermark > 0
        && e.worker_watermark_max > 0
        && e.worker_headroom_min >= 2304
        && e.work_total == model::WORKERS * model::WORKER_WORK_UNITS
        && e.results_sum
            == ((1u64 << 32) | model::WORKER_WORK_UNITS) + ((2u64 << 32) | model::WORKER_WORK_UNITS)
        && e.queue_final_len == 0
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
) -> Result<UnifiedSched, Failure> {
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
    } else if snapshot.engine.abort != 0 || u64::from(snapshot.ticks) >= model::TICK_CAP {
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
    let mut owner = TickOwnership::new();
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
    Ok(UnifiedSched {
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
impl UnifiedSched {
    pub(super) fn report(&self) {
        use crate::arch::x86_64::{debugcon, serial};
        self.calibration.report();
        let snap = &self.snapshot;
        let e = &snap.engine;
        serial::write_str("[USCHED-RESULT] masked=0 periodic=1 vector=64 ticks=");
        serial::write_dec_u64(u64::from(snap.ticks));
        for (key, value) in [
            (" hardware_eoi=", u64::from(snap.eois)),
            (" spurious=", u64::from(snap.spurious)),
            (" isr_evidence=", u64::from(snap.isr_evidence)),
            (" need_resched=", u64::from(snap.need_resched)),
            (" workers=", model::WORKERS),
            (" users=", model::USERS),
            (" quantum=", model::QUANTUM_TICKS),
            (" dispatches=", e.dispatches),
            (" switches=", e.switches),
            (" preemptions=", e.preemptions),
            (" deferred_preemptions=", e.deferred_preemptions),
            (" preempt1=", e.preempts[0]),
            (" preempt2=", e.preempts[1]),
            (" preempt3=", e.preempts[2]),
            (" preempt4=", e.preempts[3]),
            (" preempt_min=", e.preempt_min),
            (" yields=", e.yields),
            (" sleeps=", e.sleeps),
            (" wakes=", e.wakes),
            (" sleep_requested=", e.sleep_requested),
            (" sleep_observed=", e.sleep_observed),
            (" sleep_slack_max=", e.sleep_slack_max),
            (" exits=", e.exits),
            (" exit_code1=", e.exit_code1),
            (" exit_code2=", e.exit_code2),
            (" syscalls=", e.syscalls),
            (" resumes=", e.resumes),
            (" getpid=", e.getpid),
            (" kernel_worker_ticks=", e.kernel_worker_ticks),
            (" user_quantum_ticks=", e.user_quantum_ticks),
            (" user_preempt_ticks=", e.user_preempt_ticks),
            (" idle_ticks=", e.idle_ticks),
            (" dispatcher_ticks=", e.dispatcher_ticks),
            (" irq_ticks=", e.irq_ticks),
            (" idle_entries=", e.idle_entries),
            (" idle_dispatches=", e.idle_dispatches),
            (" first_runs=", e.first_runs),
            (" queue_max_len=", e.queue_max_len),
            (" queue_final_len=", e.queue_final_len),
            (" t00=", e.transitions[0][0]),
            (" t01=", e.transitions[0][1]),
            (" t02=", e.transitions[0][2]),
            (" t10=", e.transitions[1][0]),
            (" t11=", e.transitions[1][1]),
            (" t12=", e.transitions[1][2]),
            (" t20=", e.transitions[2][0]),
            (" t21=", e.transitions[2][1]),
            (" t22=", e.transitions[2][2]),
            (" cr3_loads=", e.cr3_loads),
            (" idle_cr3_loads=", e.idle_cr3_loads),
            (" cr3_setup_loads=", e.cr3_setup_loads),
            (" cr3_total_loads=", e.cr3_total_loads),
            (" worker_heap_allocs=", e.worker_heap_allocs),
            (" worker_heap_frees=", e.worker_heap_frees),
            (" heap_allocs=", e.heap_allocs),
            (" heap_frees=", e.heap_frees),
            (" heap_live_blocks=", e.heap_live_blocks),
            (" heap_live_bytes=", e.heap_live_bytes),
            (" lock_acquisitions=", e.lock_acquisitions),
            (" lock_releases=", e.lock_releases),
            (" lock_max_depth=", e.lock_max_depth),
            (" lock_final_depth=", e.lock_final_depth),
            (" buddy_free_before=", e.buddy_free_before),
            (" buddy_free_after=", e.buddy_free_after),
            (" buddy_alloc_after=", e.buddy_alloc_after),
            (" frames_claimed=", e.frames_claimed),
            (" frames_returned=", e.frames_returned),
            (" blocker_mask=", e.blocker_mask),
            (" candidate_capacity=", e.candidate_capacity),
            (" mappings_before=", e.mappings_before),
            (" mappings_after=", e.mappings_after),
            (" mappings_final=", e.mappings_final),
            (" guards_before=", e.guards_before),
            (" guards_after=", e.guards_after),
            (" guards_final=", e.guards_final),
            (" used_before=", e.used_before),
            (" used_after=", e.used_after),
            (" used_final=", e.used_final),
            (" apic_aliases=", e.apic_aliases),
            (" smep_advertised=", e.smep_advertised),
            (" smap_advertised=", e.smap_advertised),
            (" smep_enabled=", e.smep_enabled),
            (" smap_enabled=", e.smap_enabled),
            (" additions_removed=", e.additions_removed),
            (" switch_back_verified=", e.switch_back_verified),
            (" entry_watermark=", e.entry_watermark),
            (" worker_watermark_max=", e.worker_watermark_max),
            (" worker_headroom_min=", e.worker_headroom_min),
            (" work_total=", e.work_total),
            (" results_sum=", e.results_sum),
            (" closure_latched=", u64::from(self.closure_latched)),
            (" irr_pending=", u64::from(self.closure_latched)),
            (" initial=", u64::from(self.initial)),
            (" load_before=", u64::from(self.load_before)),
            (" load_after=", u64::from(self.load_after)),
            (" elapsed_min_pm=", self.elapsed_min),
            (" elapsed_max_pm=", self.elapsed_max),
            (" pred_min_pm=", self.pred_min),
            (" pred_max_pm=", self.pred_max),
            (" masked_lvt=", u64::from(self.masked_lvt)),
            (" svr_writes=", u64::from(self.svr_writes)),
        ] {
            serial::write_str(key);
            serial::write_dec_u64(value);
        }
        serial::write_str(" kernel_cr3=");
        serial::write_hex_u64(e.kernel_cr3);
        serial::write_str(" user_root1=");
        serial::write_hex_u64(e.user_root1);
        serial::write_str(" user_root2=");
        serial::write_hex_u64(e.user_root2);
        serial::write_str(" old_cr3=");
        serial::write_hex_u64(e.old_cr3);
        serial::write_str(" apic_phys=");
        serial::write_hex_u64(e.apic_phys);
        serial::write_str(
            " isr_active=0 if=0 gates_restored=1 production_no_go=1 \
             count_writes=4 lvtt_writes=3 stopped=1 restored=1 retained=0\r\n",
        );
        serial::write_str("[ OK ] Unified kernel+user dispatcher passed\r\n");
        debugcon::write_str("[DEBUG] ZYROS_UNIFIED_SCHED_PASSED\r\n");
    }
}

#[cfg(not(test))]
impl Failure {
    pub(super) fn report(&self) {
        use crate::arch::x86_64::serial;
        serial::write_str("[USCHED-FAIL] class=");
        serial::write_str(self.class.name());
        for (key, value) in [
            (" svr=", self.audit[0]),
            (" tpr=", self.audit[1]),
            (" lvtt=", self.timer[0]),
            (" initial=", self.timer[1]),
            (" current=", self.timer[2]),
            (" irr2=", self.timer[6]),
            (" isr2=", self.isr[2]),
        ] {
            serial::write_str(key);
            serial::write_hex_u64(u64::from(value));
        }
        let e = &self.snapshot.engine;
        for (key, value) in [
            (" ticks=", u64::from(self.snapshot.ticks)),
            (" eois=", u64::from(self.snapshot.eois)),
            (" spurious=", u64::from(self.snapshot.spurious)),
            (" isr_evidence=", u64::from(self.snapshot.isr_evidence)),
            (" dispatches=", e.dispatches),
            (" switches=", e.switches),
            (" preemptions=", e.preemptions),
            (" preempt1=", e.preempts[0]),
            (" preempt2=", e.preempts[1]),
            (" preempt3=", e.preempts[2]),
            (" preempt4=", e.preempts[3]),
            (" yields=", e.yields),
            (" sleeps=", e.sleeps),
            (" wakes=", e.wakes),
            (" exits=", e.exits),
            (" kernel_worker_ticks=", e.kernel_worker_ticks),
            (" user_quantum_ticks=", e.user_quantum_ticks),
            (" user_preempt_ticks=", e.user_preempt_ticks),
            (" idle_ticks=", e.idle_ticks),
            (" dispatcher_ticks=", e.dispatcher_ticks),
            (" irq_ticks=", e.irq_ticks),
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
    const CAL_PM: [u32; 6] = [0, 2, 14322, 14324, 28644, 28646];
    const CAL_COUNTS: [u32; 3] = [
        calibration::LOAD,
        calibration::LOAD - 4_001_000,
        calibration::LOAD - 8_002_000,
    ];
    const AUDIT: [u32; 7] = [0x1ff, 0, 0x10000, 0x10000, 0x10000, 0x10000, 0x10000];
    #[allow(dead_code)]
    const INITIAL: u32 = 999_900;
    const LOAD_PM: u32 = 28648;

    fn good_snapshot() -> Snapshot {
        // 120 ticks = 50 kernel_worker + 35 user_quantum + 10
        // user_preempt + 25 idle; dispatches 44 = 20 preemptions
        // + 12 yields + 6 sleeps + 2 resumes + 4 exits.
        Snapshot {
            ticks: 120,
            eois: 120,
            spurious: 0,
            isr_evidence: 120,
            need_resched: 0,
            engine: model::UnifiedSnapshot {
                dispatches: 44,
                switches: 88,
                preemptions: 20,
                deferred_preemptions: 0,
                preempts: [5, 5, 5, 5],
                preempt_min: 5,
                yields: model::YIELDS_TOTAL,
                sleeps: model::SLEEPS_TOTAL,
                wakes: model::SLEEPS_TOTAL,
                sleep_requested: model::SLEEP_REQUESTED_TOTAL,
                sleep_observed: 400,
                sleep_slack_max: 8,
                exits: 4,
                exit_code1: 42,
                exit_code2: 7,
                syscalls: model::USER_SYSCALLS_TOTAL,
                resumes: 2,
                getpid: 2,
                kernel_worker_ticks: 50,
                user_quantum_ticks: 35,
                user_preempt_ticks: 10,
                idle_ticks: 25,
                dispatcher_ticks: 0,
                irq_ticks: 0,
                idle_entries: 2,
                idle_dispatches: 2,
                first_runs: 4,
                queue_max_len: 4,
                queue_final_len: 0,
                transitions: [[10, 8, 6], [7, 5, 4], [2, 1, 1]],
                cr3_loads: 28,
                idle_cr3_loads: 2,
                cr3_setup_loads: 2,
                cr3_total_loads: 32,
                worker_heap_allocs: 16,
                worker_heap_frees: 16,
                heap_allocs: 16,
                heap_frees: 16,
                heap_live_blocks: 0,
                heap_live_bytes: 0,
                lock_acquisitions: 32,
                lock_releases: 32,
                lock_max_depth: 1,
                lock_final_depth: 0,
                buddy_free_before: 32,
                buddy_free_after: 32,
                buddy_alloc_after: 0,
                frames_claimed: 20,
                frames_returned: 20,
                blocker_mask: u64::from(EXPECTED_BLOCKER_MASK),
                mappings_before: 1500,
                mappings_after: 1509,
                mappings_final: 1500,
                guards_before: 0,
                guards_after: 3,
                guards_final: 0,
                used_before: 10,
                used_after: 12,
                used_final: 10,
                candidate_capacity: 512,
                apic_aliases: 2,
                additions_removed: 1,
                switch_back_verified: 1,
                entry_watermark: 272,
                worker_watermark_max: 4096,
                worker_headroom_min: 8192,
                work_total: model::WORKERS * model::WORKER_WORK_UNITS,
                results_sum: ((1u64 << 32) | model::WORKER_WORK_UNITS)
                    + ((2u64 << 32) | model::WORKER_WORK_UNITS),
                ..model::UnifiedSnapshot::default()
            },
        }
    }

    #[derive(Default)]
    struct Mock {
        snapshot: Snapshot,
        install: bool,
        remove: bool,
        retained: bool,
        closed: bool,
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
    ) -> (Result<UnifiedSched, Failure>, Mock, Vec<(usize, u32)>) {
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
            ..Mock::default()
        }
    }

    #[test]
    fn good_run_passes() {
        // 120 ticks at ~14322 PM each: end after load bracket.
        let end = LOAD_PM + 120 * 3579 + 100;
        let (result, mock, _writes) = exercise(AUDIT, good_mock(), end);
        assert!(result.is_ok(), "{result:?}");
        assert!(mock.closed && !mock.retained);
    }

    #[test]
    fn accounting_rejects_dispatcher_tick_and_floor() {
        let mut snap = good_snapshot();
        snap.engine.dispatcher_ticks = 1;
        assert!(!accounting_ok(&snap));
        let mut snap = good_snapshot();
        snap.engine.preempts[0] = 3;
        snap.engine.preempt_min = 3;
        assert!(!accounting_ok(&snap));
        let mut snap = good_snapshot();
        snap.engine.transitions[0][0] += 1;
        assert!(!accounting_ok(&snap));
    }

    #[test]
    fn spurious_snapshot_retained() {
        let mut mock = good_mock();
        mock.snapshot.spurious = 1;
        let end = LOAD_PM + 120 * 3579 + 100;
        let (result, mock, _w) = exercise(AUDIT, mock, end);
        assert_eq!(result.unwrap_err().class, Class::Spurious);
        assert!(mock.retained);
    }
}
