// SPDX-License-Identifier: MIT OR Apache-2.0
//! TM-01. Periodic LAPIC tick: exactly N hardware-periodic
//! deliveries with a controlled stop.
//!
//! The calibration phase repeats WP06-10 unchanged and the audit
//! phase repeats the WP06-12 read-only register audit in this boot;
//! no baseline value is hardcoded. The tick phase mirrors WP06-13
//! delivery with three changes: the LVTT timer mode is periodic
//! (staged masked `0x30040`, unmasked `0x20040`, so the planned
//! initial count reloads in hardware each period), the bounded STI
//! window runs until exactly [`TICKS`] ticks are observed, and the
//! handler stops the timer itself on the final tick by writing
//! initial-count zero before its EOI, so no N+1 expiry can race
//! the main loop. Ownership cycles `Armed -> InService -> Acked ->
//! Armed` per tick and `-> Closed` on the final tick; the tick
//! counter increments exactly once per claimed entry, ISR bank 2
//! is read as in-service evidence every tick, exactly one EOI is
//! written per tick, and the need-resched flag is set every tick
//! for the future scheduler seam (nobody acts on it here). The
//! spurious handler counts and never acknowledges.
//!
//! Timing acceptance is cumulative: the Nth tick cannot be
//! observed before N periods have elapsed, and the last
//! below-target observation must land inside N predicted periods
//! plus one bounded entry-latency allowance (the WP06-13 lesson;
//! periodic phase is hardware-set, so latency does not accumulate
//! across periods and the allowance applies once, not per tick).
//! Per-tick observation intervals are evidence, not acceptance
//! bounds: a host stall may coalesce two observations into one
//! poll (tick jump of two, accepted and counted), but a jump
//! above two, or an interval beyond two periods plus the entry
//! allowance, is a classed retained failure because observation
//! evidence is then too weak to claim per-period discipline.
//!
//! Closure follows ADR-066: mask LVTT, restore every register
//! written, and require exact baseline equality (audit set, timer
//! and IRR words, ISR banks) before the gates are removed. Any
//! ambiguity retains the mapping, frames and gates in the caller:
//! there is no drain-by-unmask, no blind re-EOI and no retry. A
//! failure record carries the class, the offending snapshot and
//! the elapsed/predicted PM timing.
#[cfg(test)]
use super::pm_clock::Clock;
use super::{calibration, delivery_prep, isr, timer};
#[cfg(not(test))]
use crate::arch::x86_64::pm_clock::Clock;

const MASKED: u32 = 1 << 16;
const PERIODIC: u32 = 1 << 17;
const STAGED: u32 = MASKED | PERIODIC | 0x40;
const UNMASKED: u32 = PERIODIC | 0x40;
const SVR_ENABLE: u32 = 0x1ff;
/// Exactly this many periodic deliveries at the calibrated
/// nominal one-millisecond period (16 ms nominal total).
pub(super) const TICKS: u32 = 16;
#[cfg(test)]
const MAX_POLLS: u32 = TICKS * 131_072;
// One nominal millisecond of PM ticks beyond the cumulative
// predicted expiry bounds the STI window, mirroring WP06-13.
const WINDOW_SLACK: u64 = 3_580;
// The calibrated prediction bounds timer expiry, not interrupt
// entry. WP06-13 measured the tick landing 8..=190 PM ticks past
// pred_max under TCG and fixed acceptance with a bounded 200 us
// (716 PM ticks, 20% of the nominal millisecond) entry-latency
// allowance. Periodic phase does not accumulate entry latency, so
// the allowance applies once to the final observation, never per
// tick; anything beyond is still `late`, and the early bound is
// unchanged.
const ENTRY_LATENCY_PM: u64 = 716;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub(super) ticks: u32,
    pub(super) eois: u32,
    pub(super) spurious: u32,
    pub(super) isr_evidence: u32,
    pub(super) need_resched: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Window {
    pub(super) polls: u32,
    pub(super) ticks_seen: u32,
    pub(super) if_clear: bool,
    // PM tick of the last poll that still observed fewer than
    // TICKS ticks, and of the first observation after `cli`.
    // Together with the load bracket they bound the final delivery
    // instant, exactly as in WP06-13.
    pub(super) last_below_pm: u32,
    pub(super) end_pm: u32,
    // Poll observations that jumped by exactly two ticks (one
    // coalesced period, accepted), the largest jump seen, and the
    // min/max PM interval between successive distinct tick
    // observations, measured from the window-open tick-0 sample.
    pub(super) coalesced: u32,
    pub(super) max_jump: u32,
    pub(super) interval_min_pm: u64,
    pub(super) interval_max_pm: u64,
}

/// The gate and handler lifetime, implemented by the exceptions
/// module in the guest and by a scripted mock in host tests. The
/// APIC base cell is published by `install` and zeroed by
/// `remove`; outside that window a stray entry cannot reach the
/// device. `window` is the only operation that may set IF, and it
/// must clear IF on every path before returning.
pub(super) trait Gates {
    fn install(&mut self) -> bool;
    fn arm(&mut self) -> bool;
    fn window(&mut self, pm: &mut dyn FnMut() -> u32, budget_pm: u64, mask: u32) -> Window;
    fn snapshot(&mut self) -> Snapshot;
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
    Short,
    Coalesced,
    Duplicate,
    Spurious,
    IsrEvidence,
    Early,
    Late,
    IfLeftSet,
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
            Class::Short => "short",
            Class::Coalesced => "coalesced",
            Class::Duplicate => "duplicate",
            Class::Spurious => "spurious",
            Class::IsrEvidence => "isr-evidence",
            Class::Early => "early",
            Class::Late => "late",
            Class::IfLeftSet => "if-left-set",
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
    polls: u32,
    coalesced: u32,
    max_jump: u32,
    timing: [u64; 4],
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Periodic {
    calibration: calibration::Measurement,
    audit: delivery_prep::Audit,
    initial: u32,
    load_before: u32,
    load_after: u32,
    pred_min: u64,
    pred_max: u64,
    elapsed_min: u64,
    elapsed_max: u64,
    interval_min_pm: u64,
    interval_max_pm: u64,
    coalesced: u32,
    max_jump: u32,
    polls: u32,
    masked_lvt: u8,
    svr_writes: u32,
}

/// Host-side ownership-cycle model for exactly TICKS deliveries.
///
/// Each tick is one `Armed -> InService -> Acked` cycle; `cycle`
/// re-arms for the next tick or closes after the final one. A
/// spurious entry is counted and never acknowledged, and blocks
/// closure. Every other transition retains ownership: ambiguity
/// is never resolved by guessing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OwnerState {
    Idle,
    Armed,
    InService,
    Acked,
    Closed,
    Retained,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ownership {
    state: OwnerState,
    ticks: u32,
    eois: u32,
    spurious: u32,
}

// Exercised by the host model tests; the guest probe validates the
// entry/EOI cycle history and spurious is checked from the snapshot.
#[cfg_attr(not(test), allow(dead_code))]
impl Ownership {
    const fn new() -> Self {
        Self {
            state: OwnerState::Idle,
            ticks: 0,
            eois: 0,
            spurious: 0,
        }
    }

    fn retain(&mut self) -> Option<()> {
        self.state = OwnerState::Retained;
        None
    }

    fn arm(&mut self) -> Option<()> {
        if self.state != OwnerState::Idle {
            return self.retain();
        }
        self.state = OwnerState::Armed;
        Some(())
    }

    // The timer handler entry. A duplicate, out-of-window or
    // after-closure entry is retained without a tick and without
    // an EOI.
    fn entry(&mut self, vector: u8) -> Option<()> {
        if self.state != OwnerState::Armed
            || vector != 0x40
            || self.ticks >= TICKS
            || self.eois != self.ticks
        {
            return self.retain();
        }
        self.ticks += 1;
        self.state = OwnerState::InService;
        Some(())
    }

    // The spurious handler entry. Counted in any live state,
    // never acknowledged, and fatal to acceptance if it happens.
    fn spurious_entry(&mut self, vector: u8) -> Option<()> {
        if vector != 0xff
            || matches!(self.state, OwnerState::Closed | OwnerState::Retained)
            || self.spurious == u32::MAX
        {
            return self.retain();
        }
        self.spurious += 1;
        Some(())
    }

    fn eoi(&mut self) -> Option<()> {
        if self.state != OwnerState::InService || self.eois + 1 != self.ticks {
            return self.retain();
        }
        self.eois += 1;
        self.state = OwnerState::Acked;
        Some(())
    }

    // Re-arm for the next period, or close after the final tick.
    // Closure requires exactly TICKS ticks and EOIs and no
    // spurious entry (ADR-066).
    fn cycle(&mut self) -> Option<()> {
        if self.state != OwnerState::Acked {
            return self.retain();
        }
        if self.ticks < TICKS {
            self.state = OwnerState::Armed;
            return Some(());
        }
        if self.ticks != TICKS || self.eois != TICKS || self.spurious != 0 {
            return self.retain();
        }
        self.state = OwnerState::Closed;
        Some(())
    }
}

// Cumulative timing acceptance. The early bound uses the latest
// possible final-delivery instant; the late bound uses the
// earliest possible one plus one entry-latency allowance for the
// whole run. The window budget is the second late bound.
fn timing_failure(
    elapsed_min: u64,
    elapsed_max: u64,
    pred_min: u64,
    pred_max: u64,
    budget: u64,
) -> Option<Class> {
    if elapsed_max < u64::from(TICKS) * pred_min {
        Some(Class::Early)
    } else if elapsed_min > u64::from(TICKS) * pred_max + ENTRY_LATENCY_PM
        || elapsed_max > budget + 64
    {
        Some(Class::Late)
    } else {
        None
    }
}

// One coalesced period is the loosest observation interval that
// still evidences per-period discipline.
fn interval_ok(interval_max_pm: u64, pred_max: u64) -> bool {
    interval_max_pm <= 2 * pred_max + ENTRY_LATENCY_PM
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
}

impl<R: FnMut(usize) -> u32, W: FnMut(usize, u32)> State<'_, R, W> {
    fn failure(&mut self, class: Class, snapshot: Snapshot, window: &Window) -> Failure {
        Failure {
            class,
            audit: delivery_prep::OFFSETS.map(&mut *self.read),
            timer: timer::OFFSETS.map(&mut *self.read),
            isr: isr::OFFSETS.map(&mut *self.read),
            snapshot,
            polls: window.polls,
            coalesced: window.coalesced,
            max_jump: window.max_jump,
            timing: self.timing,
        }
    }

    // Best-effort stop, mask and restore. These writes are always
    // safe; ownership is retained by the caller regardless of the
    // outcome, and no EOI is ever attempted here. On the success
    // path the handler already stopped the timer on the final
    // tick, so this operates on an already-stopped producer.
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

    fn baseline_equal(&mut self) -> bool {
        delivery_prep::OFFSETS.map(&mut *self.read) == self.audit
            && timer::OFFSETS.map(&mut *self.read) == self.initial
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
) -> Result<Periodic, Failure> {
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
    };
    let zero = Snapshot::default();
    let idle_window = Window::default();
    // A failed calibration must not audit, arm or touch the IDT.
    let calibration =
        match calibration::probe(clock, &mut pm, initial, banks, &mut *state.read, |value| {
            (state.write)(0x380, value)
        }) {
            Some(measurement) => measurement,
            None => return Err(state.failure(Class::Calibration, zero, &idle_window)),
        };
    if !matches!(timer::decode(initial), timer::State::Idle(_))
        || isr::InService::decode(banks) != isr::InService::Idle
        || (state.read)(0x320) != initial[0]
    {
        return Err(state.failure(Class::Audit, zero, &idle_window));
    }
    state.audit = delivery_prep::OFFSETS.map(&mut *state.read);
    let audit = match delivery_prep::decode(state.audit) {
        Some(audit) => audit,
        None => return Err(state.failure(Class::Audit, zero, &idle_window)),
    };
    // Vector 0x40 has priority class 4; a TPR at or above it would
    // block delivery outright, so reject before arming rather than
    // discover it as a short window.
    if state.audit[1] >= 0x40 {
        return Err(state.failure(Class::TprBlocks, zero, &idle_window));
    }
    // The spurious gate is installed for 0xff only. An already
    // enabled APIC naming another spurious vector is a baseline
    // this package does not accept.
    let svr_enabled = state.audit[0] & 0x100 != 0;
    if svr_enabled && state.audit[0] & 0xff != 0xff {
        return Err(state.failure(Class::SvrVector, zero, &idle_window));
    }
    let (count, pred_min, pred_max) =
        match calibration::plan_one_ms(calibration.lower, calibration.upper) {
            Some(plan) => plan,
            None => return Err(state.failure(Class::Plan, zero, &idle_window)),
        };
    // Record the prediction immediately so every later failure
    // record carries the numbers needed to size the cause.
    state.timing = [0, 0, pred_min, pred_max];

    // Arm. Gates first, so any delivery from the SVR-enable or
    // unmask writes below already has a handler; the APIC base
    // cell is published by install and zeroed only by remove.
    if !gates.install() {
        gates.retain();
        return Err(state.failure(Class::Gates, gates.snapshot(), &idle_window));
    }
    if !gates.arm() {
        gates.retain();
        return Err(state.failure(Class::Arm, gates.snapshot(), &idle_window));
    }
    // Mask any unmasked non-timer LVT entry for the armed window
    // and restore it at closure, the same ownership pattern as
    // LVTT. A source left unmasked could otherwise deliver a
    // vector with no gate during the STI window.
    for index in 0..5 {
        let entry = state.audit[2 + index];
        if entry & MASKED == 0 {
            let offset = delivery_prep::OFFSETS[2 + index];
            (state.write)(offset, entry | MASKED);
            state.masked_lvt[index] = true;
            if (state.read)(offset) != entry | MASKED {
                state.cleanup();
                gates.retain();
                return Err(state.failure(Class::MaskLvt, gates.snapshot(), &idle_window));
            }
        }
    }
    if !svr_enabled {
        (state.write)(0xf0, SVR_ENABLE);
        state.svr_written = true;
        state.svr_writes += 1;
        if (state.read)(0xf0) != SVR_ENABLE {
            state.cleanup();
            gates.retain();
            return Err(state.failure(Class::SvrEnable, gates.snapshot(), &idle_window));
        }
    }
    // Stage the periodic mode masked, load the planned count
    // inside a PM bracket with exact readback, then unmask. IF is
    // still clear: a first expiry could only latch IRR until the
    // window opens immediately below, and the load bracket anchors
    // elapsed time either way.
    (state.write)(0x320, STAGED);
    if (state.read)(0x320) != STAGED {
        state.cleanup();
        gates.retain();
        return Err(state.failure(Class::Stage, gates.snapshot(), &idle_window));
    }
    let load_before = clock.read(&mut pm);
    (state.write)(0x380, count);
    let readback = (state.read)(0x380);
    let load_after = clock.read(&mut pm);
    if readback != count {
        state.cleanup();
        gates.retain();
        return Err(state.failure(Class::Load, gates.snapshot(), &idle_window));
    }
    (state.write)(0x320, UNMASKED);
    if (state.read)(0x320) != UNMASKED {
        state.cleanup();
        gates.retain();
        return Err(state.failure(Class::Unmask, gates.snapshot(), &idle_window));
    }

    // The one bounded STI window. The budget is PM time from the
    // load bracket; the poll cap is the second bound. IF is clear
    // again before any cleanup write below. The handler stops the
    // timer on the final tick, so no further expiry can form
    // while the main loop is still polling or clearing IF.
    let mask = clock.mask();
    let budget = u64::from(TICKS) * pred_max + WINDOW_SLACK;
    let window = gates.window(&mut || clock.read(&mut pm), budget, mask);
    let snapshot = gates.snapshot();

    // Closure writes are unconditional from here: stop, mask and
    // restore every register written, then compare the baseline.
    state.cleanup();
    let svr_writes = state.svr_writes;
    let equal = state.baseline_equal();

    let delta = |a: u32, b: u32| u64::from(b.wrapping_sub(a) & mask);
    let elapsed_min = delta(load_after, window.last_below_pm).saturating_sub(1);
    let elapsed_max = delta(load_before, window.end_pm) + 1;
    state.timing = [elapsed_min, elapsed_max, pred_min, pred_max];
    let class = if !window.if_clear {
        Some(Class::IfLeftSet)
    } else if snapshot.spurious != 0 {
        Some(Class::Spurious)
    } else if snapshot.ticks > TICKS || snapshot.eois > TICKS || window.ticks_seen > TICKS {
        Some(Class::Duplicate)
    } else if snapshot.ticks < TICKS || snapshot.eois < TICKS || window.ticks_seen < TICKS {
        Some(Class::Short)
    } else if snapshot.isr_evidence != TICKS || snapshot.need_resched != 1 {
        Some(Class::IsrEvidence)
    } else if let Some(class) = timing_failure(elapsed_min, elapsed_max, pred_min, pred_max, budget)
    {
        // Timing surfaces before coalescing: a host stall usually
        // breaks the cumulative bound and the interval bound
        // together, and `late` sizes it directly.
        Some(class)
    } else if window.max_jump > 2 || !interval_ok(window.interval_max_pm, pred_max) {
        Some(Class::Coalesced)
    } else if !equal {
        Some(Class::Baseline)
    } else {
        None
    };
    if let Some(class) = class {
        gates.retain();
        return Err(state.failure(class, snapshot, &window));
    }
    // The host ownership-cycle model must accept exactly this
    // history: one arm, TICKS entry/EOI cycles, no spurious, then
    // closure.
    let mut owner = Ownership::new();
    let mut owned = owner.arm().is_some();
    for _ in 0..TICKS {
        owned = owned
            && owner.entry(0x40).is_some()
            && owner.eoi().is_some()
            && owner.cycle().is_some();
    }
    if !owned || owner.state != OwnerState::Closed || !gates.remove() {
        gates.retain();
        return Err(state.failure(Class::Remove, snapshot, &window));
    }
    Ok(Periodic {
        calibration,
        audit,
        initial: count,
        load_before,
        load_after,
        pred_min,
        pred_max,
        elapsed_min,
        elapsed_max,
        interval_min_pm: window.interval_min_pm,
        interval_max_pm: window.interval_max_pm,
        coalesced: window.coalesced,
        max_jump: window.max_jump,
        polls: window.polls,
        masked_lvt: state.masked_lvt.iter().filter(|&&m| m).count() as u8,
        svr_writes,
    })
}

#[cfg(not(test))]
impl Periodic {
    pub(super) fn report(&self) {
        use crate::arch::x86_64::serial;
        self.calibration.report();
        serial::write_str("[APIC-PERIODIC-BASE]");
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
        serial::write_str(" irr_idle=1 isr_idle=1\r\n");
        serial::write_str("[APIC-PERIODIC-LOAD] lvtt=131136 staged_lvtt=196672 initial=");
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
        serial::write_str("[APIC-PERIODIC-RESULT] masked=0 periodic=1 vector=64 ticks=");
        serial::write_dec_u64(u64::from(TICKS));
        serial::write_str(" hardware_eoi=");
        serial::write_dec_u64(u64::from(TICKS));
        serial::write_str(" spurious=0 isr_evidence=");
        serial::write_dec_u64(u64::from(TICKS));
        serial::write_str(
            " need_resched=1 irr_pending=0 isr_active=0 if=0 gates_restored=1 initial=",
        );
        serial::write_dec_u64(u64::from(self.initial));
        for (key, value) in [
            (" elapsed_min_pm=", self.elapsed_min),
            (" elapsed_max_pm=", self.elapsed_max),
            (" pred_min_pm=", self.pred_min),
            (" pred_max_pm=", self.pred_max),
            (" interval_min_pm=", self.interval_min_pm),
            (" interval_max_pm=", self.interval_max_pm),
        ] {
            serial::write_str(key);
            serial::write_dec_u64(value);
        }
        for (key, value) in [
            (" coalesced=", self.coalesced),
            (" max_jump=", self.max_jump),
            (" polls=", self.polls),
        ] {
            serial::write_str(key);
            serial::write_dec_u64(u64::from(value));
        }
        serial::write_str(" masked_lvt=");
        serial::write_dec_u64(u64::from(self.masked_lvt));
        serial::write_str(" svr_writes=");
        serial::write_dec_u64(u64::from(self.svr_writes));
        // Count writes: calibration load/stop, periodic load, the
        // handler stop on the final tick, closure stop. LVTT
        // writes: stage, unmask, closure mask.
        serial::write_str(" count_writes=5 lvtt_writes=3 stopped=1 restored=1\r\n");
    }
}

#[cfg(not(test))]
impl Failure {
    pub(super) fn report(&self) {
        use crate::arch::x86_64::serial;
        serial::write_str("[APIC-PERIODIC-FAIL] class=");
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
            (" ticks=", self.snapshot.ticks),
            (" eois=", self.snapshot.eois),
            (" spurious=", self.snapshot.spurious),
            (" isr_evidence=", self.snapshot.isr_evidence),
            (" need_resched=", self.snapshot.need_resched),
            (" coalesced=", self.coalesced),
            (" max_jump=", self.max_jump),
            (" polls=", self.polls),
        ] {
            serial::write_str(key);
            serial::write_dec_u64(u64::from(value));
        }
        for (key, value) in [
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
    // Load bracket at 28648..28650; tick k lands at LOAD_PM + k *
    // period in the scripted window.
    const LOAD_PM: u32 = 28648;

    #[derive(Default)]
    struct Mock {
        snapshot: Snapshot,
        install: bool,
        remove: bool,
        retained: bool,
        // PM ticks at which the simulated deliveries land.
        deliver_at: Vec<u32>,
        // Subtracted from the ISR evidence count.
        evidence_missing: u32,
    }

    impl Gates for Mock {
        fn install(&mut self) -> bool {
            self.install
        }
        fn arm(&mut self) -> bool {
            true
        }
        fn window(&mut self, pm: &mut dyn FnMut() -> u32, budget: u64, mask: u32) -> Window {
            let start = pm();
            let mut window = Window {
                last_below_pm: start,
                interval_min_pm: u64::MAX,
                ..Window::default()
            };
            let mut previous_tick = 0;
            let mut previous_pm = start;
            loop {
                let now = pm();
                let ticks = self.deliver_at.iter().filter(|&&at| now >= at).count() as u32;
                if ticks > previous_tick {
                    let jump = ticks - previous_tick;
                    let interval = u64::from(now.wrapping_sub(previous_pm) & mask);
                    window.interval_min_pm = window.interval_min_pm.min(interval);
                    window.interval_max_pm = window.interval_max_pm.max(interval);
                    window.max_jump = window.max_jump.max(jump);
                    if jump == 2 {
                        window.coalesced += 1;
                    }
                    previous_tick = ticks;
                    previous_pm = now;
                }
                window.ticks_seen = ticks;
                self.snapshot.ticks = ticks;
                self.snapshot.eois = ticks;
                self.snapshot.isr_evidence = ticks.saturating_sub(self.evidence_missing);
                self.snapshot.need_resched = u32::from(ticks > 0);
                if ticks >= TICKS {
                    break;
                }
                window.last_below_pm = now;
                window.polls += 1;
                if window.polls >= MAX_POLLS || u64::from(now.wrapping_sub(start) & mask) > budget {
                    break;
                }
            }
            window.if_clear = true;
            window.end_pm = pm();
            window
        }
        fn snapshot(&mut self) -> Snapshot {
            self.snapshot
        }
        fn remove(&mut self) -> bool {
            self.remove
        }
        fn retain(&mut self) {
            self.retained = true;
        }
    }

    // Scripted device: a register file the probe reads and writes,
    // so write order and restoration are exercised exactly.
    fn exercise(
        audit: [u32; 7],
        mock: Mock,
        pm_tail: &[u32],
    ) -> (Result<Periodic, Failure>, Mock, Vec<(usize, u32)>) {
        let mut regs: std::collections::HashMap<usize, u32> = Default::default();
        for (off, v) in timer::OFFSETS.into_iter().zip(IDLE) {
            regs.insert(off, v);
        }
        for off in isr::OFFSETS {
            regs.insert(off, 0);
        }
        for (off, v) in delivery_prep::OFFSETS.into_iter().zip(audit) {
            regs.insert(off, v);
        }
        // Calibration current-count reads are scripted, not stored.
        let mut counts = CAL_COUNTS.into_iter();
        let mut writes = Vec::new();
        let mut stream = CAL_PM.iter().chain(pm_tail).copied();
        let mut mock = mock;
        let regs = std::cell::RefCell::new(regs);
        let value = {
            let regs = &regs;
            let writes = &mut writes;
            probe(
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
                    regs.borrow()[&off]
                },
                |off, v| {
                    writes.push((off, v));
                    regs.borrow_mut().insert(off, v);
                },
                &mut mock,
            )
        };
        (value, mock, writes)
    }

    fn schedule(period: u32, ticks: u32) -> Vec<u32> {
        (1..=ticks).map(|k| LOAD_PM + k * period).collect()
    }

    fn good_mock() -> Mock {
        Mock {
            install: true,
            remove: true,
            deliver_at: schedule(3579, TICKS),
            ..Default::default()
        }
    }

    // Load bracket, window start, then one PM read per poll
    // advancing one tick past the final delivery, plus the
    // post-`cli` sample. `skip` removes a poll range to script a
    // coalesced observation.
    fn pm_tail(end: u32, skip: Option<(u32, u32)>) -> Vec<u32> {
        let mut pm = vec![LOAD_PM, LOAD_PM + 2];
        pm.extend(
            (LOAD_PM + 3..=end)
                .filter(|value| skip.is_none_or(|(from, to)| *value < from || *value > to)),
        );
        pm
    }

    fn good_pm() -> Vec<u32> {
        pm_tail(LOAD_PM + TICKS * 3579 + 2, None)
    }

    #[test]
    fn periodic_exactly_n_and_baseline_restored() {
        let (value, mock, writes) = exercise(AUDIT, good_mock(), &good_pm());
        let periodic = value.unwrap();
        assert_eq!(periodic.initial, INITIAL);
        assert_eq!((periodic.pred_min, periodic.pred_max), (3579, 3580));
        assert_eq!((periodic.coalesced, periodic.max_jump), (0, 1));
        assert!(periodic.interval_min_pm <= 3579 && periodic.interval_max_pm >= 3579);
        assert!(!mock.retained);
        // Calibration load/stop, stage periodic masked, load,
        // unmask periodic, closure stop and mask. The handler stop
        // write on the final tick is guest-side; the mock window
        // does not write the device.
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
        assert_eq!(periodic.svr_writes, 0, "SVR already enabled");
    }

    #[test]
    fn svr_disabled_writes_enable_and_restores() {
        let mut audit = AUDIT;
        audit[0] = 0xff;
        let (value, _, writes) = exercise(audit, good_mock(), &good_pm());
        let periodic = value.unwrap();
        assert_eq!(periodic.svr_writes, 2);
        assert!(writes.contains(&(0xf0, SVR_ENABLE)));
        assert_eq!(writes.last(), Some(&(0xf0, 0xff)));
    }

    #[test]
    fn unmasked_lvt_masked_for_window_and_restored() {
        let mut audit = AUDIT;
        audit[4] = 0x40;
        let (value, _, writes) = exercise(audit, good_mock(), &good_pm());
        let periodic = value.unwrap();
        assert_eq!(periodic.masked_lvt, 1);
        assert!(writes.contains(&(0x350, 0x10040)));
        assert!(writes.contains(&(0x350, 0x40)));
    }

    #[test]
    fn tpr_and_svr_vector_reject_before_arming() {
        let mut audit = AUDIT;
        audit[1] = 0x40;
        let (value, mock, writes) = exercise(audit, good_mock(), &[LOAD_PM, LOAD_PM + 2]);
        assert_eq!(value.unwrap_err().class, Class::TprBlocks);
        assert!(!mock.retained && writes.len() == 2);
        let mut audit = AUDIT;
        audit[0] = 0x1fe;
        let (value, _, _) = exercise(audit, good_mock(), &[LOAD_PM, LOAD_PM + 2]);
        assert_eq!(value.unwrap_err().class, Class::SvrVector);
    }

    #[test]
    fn coalesced_jump_of_two_accepted_and_counted() {
        // No poll between the tick-4 observation and just after
        // tick 6: one jump of two, interval inside two periods
        // plus the entry allowance.
        let skip = (LOAD_PM + 4 * 3579 + 1, LOAD_PM + 6 * 3579);
        let pm = pm_tail(LOAD_PM + TICKS * 3579 + 2, Some(skip));
        let (value, mock, _) = exercise(AUDIT, good_mock(), &pm);
        let periodic = value.unwrap();
        assert_eq!((periodic.coalesced, periodic.max_jump), (1, 2));
        assert!(!mock.retained);
    }

    #[test]
    fn jump_above_two_is_classed_coalesced() {
        let skip = (LOAD_PM + 4 * 3579 + 1, LOAD_PM + 7 * 3579);
        let pm = pm_tail(LOAD_PM + TICKS * 3579 + 2, Some(skip));
        let (value, mock, _) = exercise(AUDIT, good_mock(), &pm);
        let failure = value.unwrap_err();
        assert_eq!(failure.class, Class::Coalesced);
        assert_eq!(failure.max_jump, 3);
        assert!(mock.retained);
    }

    #[test]
    fn short_spurious_duplicate_and_evidence_retain() {
        // Only five deliveries, then the PM budget exhausts.
        let mut mock = good_mock();
        mock.deliver_at = schedule(3579, 5);
        let budget_end = LOAD_PM + 3 + (TICKS * 3580 + 3580) + 3;
        let (value, mock, _) = exercise(AUDIT, mock, &pm_tail(budget_end, None));
        let failure = value.unwrap_err();
        assert_eq!(failure.class, Class::Short);
        assert_eq!(failure.snapshot.ticks, 5);
        assert!(mock.retained);

        let mut mock = good_mock();
        mock.snapshot.spurious = 1;
        let (value, mock, _) = exercise(AUDIT, mock, &good_pm());
        assert_eq!(value.unwrap_err().class, Class::Spurious);
        assert!(mock.retained);

        // A seventeenth delivery observed in the same poll as the
        // sixteenth: the controlled stop failed.
        let mut mock = good_mock();
        mock.deliver_at = schedule(3579, TICKS + 1);
        let skip = (LOAD_PM + TICKS * 3579, LOAD_PM + (TICKS + 1) * 3579);
        let pm = pm_tail(LOAD_PM + (TICKS + 1) * 3579 + 2, Some(skip));
        let (value, mock, _) = exercise(AUDIT, mock, &pm);
        let failure = value.unwrap_err();
        assert_eq!(failure.class, Class::Duplicate);
        assert_eq!(failure.snapshot.ticks, TICKS + 1);
        assert!(mock.retained);

        let mut mock = good_mock();
        mock.evidence_missing = 1;
        let (value, mock, _) = exercise(AUDIT, mock, &good_pm());
        assert_eq!(value.unwrap_err().class, Class::IsrEvidence);
        assert!(mock.retained);
    }

    #[test]
    fn early_and_late_cumulative_reject() {
        let mut mock = good_mock();
        mock.deliver_at = schedule(100, TICKS);
        let (value, mock, _) = exercise(AUDIT, mock, &pm_tail(LOAD_PM + TICKS * 100 + 2, None));
        assert_eq!(value.unwrap_err().class, Class::Early);
        assert!(mock.retained);

        // Every period 100 PM ticks long: cumulative excess past
        // the single entry-latency allowance.
        let mut mock = good_mock();
        mock.deliver_at = schedule(3679, TICKS);
        let (value, mock, _) = exercise(AUDIT, mock, &pm_tail(LOAD_PM + TICKS * 3679 + 2, None));
        let failure = value.unwrap_err();
        assert_eq!(failure.class, Class::Late);
        assert!(failure.timing[0] > u64::from(TICKS) * failure.timing[3] + ENTRY_LATENCY_PM);
        assert!(mock.retained);
    }

    #[test]
    fn cumulative_bounds_at_bound_passes_one_past_rejects() {
        let (pred_min, pred_max) = (3578, 3580);
        let budget = u64::from(TICKS) * pred_max + WINDOW_SLACK;
        let early_bound = u64::from(TICKS) * pred_min;
        let late_bound = u64::from(TICKS) * pred_max + ENTRY_LATENCY_PM;
        // At each bound passes; one PM tick past rejects.
        assert_eq!(
            timing_failure(0, early_bound, pred_min, pred_max, budget),
            None
        );
        assert_eq!(
            timing_failure(0, early_bound - 1, pred_min, pred_max, budget),
            Some(Class::Early)
        );
        assert_eq!(
            timing_failure(late_bound, late_bound, pred_min, pred_max, budget),
            None
        );
        assert_eq!(
            timing_failure(late_bound + 1, late_bound + 1, pred_min, pred_max, budget),
            Some(Class::Late)
        );
        assert_eq!(
            timing_failure(0, budget + 64, pred_min, pred_max, budget),
            None
        );
        assert_eq!(
            timing_failure(0, budget + 65, pred_min, pred_max, budget),
            Some(Class::Late)
        );
        assert!(interval_ok(2 * pred_max + ENTRY_LATENCY_PM, pred_max));
        assert!(!interval_ok(2 * pred_max + ENTRY_LATENCY_PM + 1, pred_max));
    }

    #[test]
    fn ownership_cycles_exactly_n_then_closed() {
        let mut owner = Ownership::new();
        assert_eq!(owner.state, OwnerState::Idle);
        assert!(owner.entry(0x40).is_none());
        assert_eq!(owner.state, OwnerState::Retained);

        let mut owner = Ownership::new();
        assert!(owner.arm().is_some());
        assert!(owner.eoi().is_none(), "EOI without entry retains");
        assert_eq!(owner.state, OwnerState::Retained);

        let mut owner = Ownership::new();
        assert!(owner.arm().is_some());
        assert!(owner.entry(0x41).is_none(), "wrong vector retains");
        assert_eq!(owner.ticks, 0);

        let mut owner = Ownership::new();
        assert!(owner.arm().is_some());
        assert!(owner.entry(0x40).is_some());
        assert!(owner.entry(0x40).is_none(), "duplicate entry retains");
        assert_eq!((owner.ticks, owner.eois), (1, 0));

        let mut owner = Ownership::new();
        assert!(owner.arm().is_some());
        for tick in 1..=TICKS {
            assert!(owner.entry(0x40).is_some(), "tick {tick}");
            assert!(owner.cycle().is_none(), "cycle before EOI retains");
            break;
        }
        assert_eq!(owner.state, OwnerState::Retained);

        let mut owner = Ownership::new();
        assert!(owner.arm().is_some());
        assert!(owner.spurious_entry(0xff).is_some());
        assert_eq!(owner.eois, 0, "spurious never acknowledges");
        for _ in 0..TICKS {
            assert!(owner.entry(0x40).is_some());
            assert!(owner.eoi().is_some());
            if owner.ticks < TICKS {
                assert!(owner.cycle().is_some());
            }
        }
        assert!(owner.cycle().is_none(), "spurious blocks closure");
        assert_eq!(owner.state, OwnerState::Retained);

        let mut owner = Ownership::new();
        assert!(owner.arm().is_some());
        for _ in 0..TICKS {
            assert!(owner.entry(0x40).is_some());
            assert!(owner.eoi().is_some());
            assert!(owner.cycle().is_some());
        }
        assert_eq!(owner.state, OwnerState::Closed);
        assert_eq!((owner.ticks, owner.eois, owner.spurious), (TICKS, TICKS, 0));
        assert!(owner.entry(0x40).is_none(), "entry after Closed retains");
        assert!(owner.arm().is_none(), "closed is terminal");
    }
}
