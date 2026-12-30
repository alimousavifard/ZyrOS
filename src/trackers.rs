// SPDX-License-Identifier: MIT OR Apache-2.0
//! PERF-10 (ADR-105) runtime split: the PERF-04/05
//! I/O-deadline and phase trackers, moved out of
//! `unified.rs` so the dispatcher model and the runtime
//! accounting model evolve separately. Declared from
//! `unified.rs` with `#[path]` and re-exported there, so
//! guest call sites (`crate::unified::{IoTracker,
//! PhaseTracker, ..}`) and the standalone MODEL host
//! tests (including the timer-lifecycle inclusion of
//! `unified.rs`) are unchanged.

// PERF-04/05 (ADR-102): the I/O-deadline and phase
// trackers live here, not in `runtime`, because the
// unified guest compiles in the isolated
// `unified-sched` profile too, where `zyros_runtime`
// (and thus `crate::runtime`) does not exist;
// `zyros_unified` covers both, and this file's
// standalone host tests cover the trackers.
/// Storage I/O classes with separate completion deadlines
/// (PERF-04, ADR-102). The operational progress watchdog
/// only sees dispatch progress: a stalled storage request
/// while other entities keep dispatching is invisible to
/// it, so each outstanding request carries its own tick
/// deadline, checked by the dispatcher on every pass.
///
/// Deadlines at the 1 ms periodic tick: a single-sector
/// virtio-blk write completes in a few ticks on any
/// healthy device, so 2048 ticks (~2 s) is already three
/// orders of magnitude of headroom; a flush may wait on
/// the host backing store (write-through cache, fsync
/// semantics) and gets 4096 ticks (~4 s), as does the
/// power-stop flush, which must not be cut shorter than
/// the flush it replaces. Both are below the 8192-tick
/// progress window, so an I/O stall is named as an I/O
/// stall before the generic wedge watchdog could fire.
/// In validation the 1024-tick cap is the tighter bound
/// and fires first; the deadline check still runs there
/// and cannot false-trip, since every demo I/O phase
/// completes in a handful of ticks.
// Variant names are the stable store-operation
// vocabulary used in records (QUAL-01).
#[allow(clippy::enum_variant_names)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IoClass {
    StoreWrite,
    StoreFlush,
    StoreStopFlush,
}

/// Store-write completion deadline in ticks (~2 s).
pub const IO_WRITE_DEADLINE_TICKS: u64 = 2048;
/// Store-flush completion deadline in ticks (~4 s).
pub const IO_FLUSH_DEADLINE_TICKS: u64 = 4096;
/// Power-stop flush completion deadline in ticks (~4 s).
pub const IO_STOP_FLUSH_DEADLINE_TICKS: u64 = 4096;

impl IoClass {
    pub const fn deadline_ticks(self) -> u64 {
        match self {
            Self::StoreWrite => IO_WRITE_DEADLINE_TICKS,
            Self::StoreFlush => IO_FLUSH_DEADLINE_TICKS,
            Self::StoreStopFlush => IO_STOP_FLUSH_DEADLINE_TICKS,
        }
    }

    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StoreWrite => "store-write",
            Self::StoreFlush => "store-flush",
            Self::StoreStopFlush => "store-stop-flush",
        }
    }

    /// Classed failure name when the deadline expires.
    pub const fn timeout_class(self) -> &'static str {
        match self {
            Self::StoreWrite => "store-write-timeout",
            Self::StoreFlush => "store-flush-timeout",
            Self::StoreStopFlush => "store-stop-flush-timeout",
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::StoreWrite => 0,
            Self::StoreFlush => 1,
            Self::StoreStopFlush => 2,
        }
    }

    const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::StoreWrite),
            1 => Some(Self::StoreFlush),
            2 => Some(Self::StoreStopFlush),
            _ => None,
        }
    }
}

/// Single-outstanding storage I/O deadline tracker
/// (PERF-04). The guest begins a class on submit (the
/// write -> flush transition re-begins as `StoreFlush`,
/// so each device request is bounded separately),
/// completes it on the completion poll, and asks
/// `overdue` on every dispatcher pass. Last-success
/// ticks and completed counts are retained per class so
/// a timeout record can name when I/O last worked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IoTracker {
    /// Pending class index + 1 (0 = nothing outstanding).
    pending: usize,
    pending_since: u64,
    last_success_tick: [u64; 3],
    completed: [u64; 3],
    timeouts: u64,
}

impl Default for IoTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl IoTracker {
    pub const fn new() -> Self {
        Self {
            pending: 0,
            pending_since: 0,
            last_success_tick: [0; 3],
            completed: [0; 3],
            timeouts: 0,
        }
    }

    /// Begin one outstanding request of `class` at `now`.
    /// The guest keeps at most one request outstanding;
    /// beginning replaces any previous pending entry (the
    /// write -> flush transition completes the write
    /// first, then begins the flush).
    pub fn begin(&mut self, class: IoClass, now: u64) {
        self.pending = class.index() + 1;
        self.pending_since = now;
    }

    /// Complete the outstanding request at `now`.
    /// Returns the elapsed ticks, or `None` when nothing
    /// was outstanding. Records the per-class
    /// last-success tick and completed count.
    pub fn complete(&mut self, now: u64) -> Option<u64> {
        let class = self.pending_class()?;
        self.pending = 0;
        self.last_success_tick[class.index()] = now;
        self.completed[class.index()] += 1;
        Some(now.saturating_sub(self.pending_since))
    }

    pub const fn pending_class(&self) -> Option<IoClass> {
        if self.pending == 0 {
            None
        } else {
            IoClass::from_index(self.pending - 1)
        }
    }

    /// The outstanding request is past its class deadline
    /// at `now`: `(class, age_ticks, deadline_ticks)`.
    /// Age reaching the deadline is overdue, matching the
    /// progress watchdog's window semantics. Pure: the
    /// guest counts the timeout with `note_timeout`
    /// before failing classed, so repeated observation
    /// in a test cannot inflate the count.
    pub fn overdue(&self, now: u64) -> Option<(IoClass, u64, u64)> {
        let class = self.pending_class()?;
        let age = now.saturating_sub(self.pending_since);
        let deadline = class.deadline_ticks();
        if age >= deadline {
            Some((class, age, deadline))
        } else {
            None
        }
    }

    /// Count one deadline expiry (the guest fails
    /// immediately after, so this runs at most once per
    /// boot in practice; the count is reported in
    /// `[RT-PERF] io_timeouts`).
    pub fn note_timeout(&mut self) {
        self.timeouts += 1;
    }

    pub const fn timeouts(&self) -> u64 {
        self.timeouts
    }

    #[allow(dead_code)]
    pub const fn completed(&self, class: IoClass) -> u64 {
        self.completed[class.index()]
    }

    #[allow(dead_code)]
    pub const fn last_success_tick(&self, class: IoClass) -> u64 {
        self.last_success_tick[class.index()]
    }

    /// Most recent successful completion of any class
    /// (0 = none yet this boot).
    pub const fn last_success_any_tick(&self) -> u64 {
        let write = self.last_success_tick[0];
        let flush = self.last_success_tick[1];
        let stop = self.last_success_tick[2];
        let latest = if write > flush { write } else { flush };
        if latest > stop {
            latest
        } else {
            stop
        }
    }
}

/// Kernel-visible validation milestones (PERF-05,
/// ADR-102), in validation-script order: first operator
/// prompt, first received net frame, store-write
/// completion, operator shutdown request. No init-script
/// change: each is observed where the kernel already
/// handles the event. A milestone that never happens
/// (no NIC, no note written operationally) keeps tick 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    ConsoleReady,
    NetFirstRx,
    StoreWriteComplete,
    ShutdownRequest,
}

/// Per-phase tick budgets for the validation script
/// (segment from the previous milestone, or from tick 0
/// for console-ready). They sum to the 1024-tick cap, so
/// a script inside every budget is inside the cap by
/// construction. Console-ready carries the bulk (the
/// whole supervision/ELF/IPC script precedes the first
/// prompt: tick ~429 in the local no-NIC demo, inside a
/// ~680-tick CI boot); net and store segments cover the
/// ping/UDP exchange and the write/read-note commands;
/// shutdown covers the final commands and power stop.
/// Over-budget is recorded, never a boot failure: the
/// tick cap remains the only hard bound, so budgets
/// cannot become a new flake source.
pub const PHASE_BUDGETS: [(Phase, u64); 4] = [
    (Phase::ConsoleReady, 512),
    (Phase::NetFirstRx, 160),
    (Phase::StoreWriteComplete, 160),
    (Phase::ShutdownRequest, 192),
];

impl Phase {
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ConsoleReady => "console-ready",
            Self::NetFirstRx => "net-first-rx",
            Self::StoreWriteComplete => "store-write-complete",
            Self::ShutdownRequest => "shutdown-request",
        }
    }

    pub const fn budget_ticks(self) -> u64 {
        PHASE_BUDGETS[self.index()].1
    }

    const fn index(self) -> usize {
        match self {
            Self::ConsoleReady => 0,
            Self::NetFirstRx => 1,
            Self::StoreWriteComplete => 2,
            Self::ShutdownRequest => 3,
        }
    }

    const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::ConsoleReady),
            1 => Some(Self::NetFirstRx),
            2 => Some(Self::StoreWriteComplete),
            3 => Some(Self::ShutdownRequest),
            _ => None,
        }
    }
}

/// Phase accounting (PERF-05): first tick, segment
/// duration and over-budget flag per milestone, the
/// last milestone reached (named by the watchdog
/// terminal record), and exact net-wait ticks — the sum
/// of `net_recv` park intervals (park tick to wake
/// tick), so network waiting can be separated from
/// kernel time as `kernel_ticks = ticks - net_wait`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhaseTracker {
    tick: [u64; 4],
    seen: [bool; 4],
    duration: [u64; 4],
    over_budget: [bool; 4],
    /// Last milestone index + 1 (0 = none reached).
    last: usize,
    last_tick: u64,
    previous_tick: u64,
    net_wait_ticks: u64,
}

impl Default for PhaseTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl PhaseTracker {
    pub const fn new() -> Self {
        Self {
            tick: [0; 4],
            seen: [false; 4],
            duration: [0; 4],
            over_budget: [false; 4],
            last: 0,
            last_tick: 0,
            previous_tick: 0,
            net_wait_ticks: 0,
        }
    }

    /// Record a milestone at `now`. Only the first
    /// occurrence counts (first frame, first prompt);
    /// returns whether this call recorded it. Duration
    /// is the segment since the previous recorded
    /// milestone (tick 0 for the first), flagged
    /// over-budget past the phase budget — recorded
    /// only, never a failure.
    pub fn mark(&mut self, phase: Phase, now: u64) -> bool {
        let index = phase.index();
        if self.seen[index] {
            return false;
        }
        self.seen[index] = true;
        self.tick[index] = now;
        self.duration[index] = now.saturating_sub(self.previous_tick);
        self.over_budget[index] = self.duration[index] > phase.budget_ticks();
        self.previous_tick = now;
        self.last = index + 1;
        self.last_tick = now;
        true
    }

    /// Add one exact `net_recv` park interval.
    pub fn add_net_wait(&mut self, ticks: u64) {
        self.net_wait_ticks = self.net_wait_ticks.saturating_add(ticks);
    }

    pub const fn net_wait_ticks(&self) -> u64 {
        self.net_wait_ticks
    }

    /// Kernel time separated from network wait.
    #[allow(dead_code)]
    pub const fn kernel_ticks(&self, ticks: u64) -> u64 {
        ticks.saturating_sub(self.net_wait_ticks)
    }

    pub const fn tick(&self, phase: Phase) -> u64 {
        self.tick[phase.index()]
    }

    #[allow(dead_code)]
    pub const fn seen(&self, phase: Phase) -> bool {
        self.seen[phase.index()]
    }

    pub const fn duration(&self, phase: Phase) -> u64 {
        self.duration[phase.index()]
    }

    pub const fn over_budget(&self, phase: Phase) -> bool {
        self.over_budget[phase.index()]
    }

    pub const fn last_phase(&self) -> Option<Phase> {
        if self.last == 0 {
            None
        } else {
            Phase::from_index(self.last - 1)
        }
    }

    pub const fn last_phase_tick(&self) -> u64 {
        self.last_tick
    }
}
