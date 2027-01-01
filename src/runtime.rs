// SPDX-License-Identifier: MIT OR Apache-2.0
//! Normal-boot runtime state machine (ADR-086, AD-05/06
//! ADR-098).
//!
//! Pure, allocation-free model of the normal-boot live runtime:
//! construction on the committed production root, permanent
//! APIC window publication, calibration and baseline audit
//! with IF clear, permanent timer/spurious/syscall gates and
//! descriptors, one arming, one live phase, exactly-once
//! controlled stop, and the clean terminal state. There is no
//! second phase and no timer-gate swap.
//!
//! Two scenario classes share this model (ADR-098).
//! Validation (`demo`) keeps the NV-01b geometry: the four
//! schedpol kernel test workers and embedded init (pid 1)
//! concurrent in a single FIFO queue (Q=4), exact script
//! counters, and the bounded 1024-tick watchdog. Operational
//! (`serial` production, `shutdown`/`reboot` diagnostic) runs
//! no kernel test workers at all: init is entity 1, there is
//! no tick or dispatch cap, idle is indefinite `sti; hlt`
//! waiting for a late operator command, and the only watchdog
//! is progress-based ([`OperationalWatchdog`]): no dispatch
//! progress for a bounded window while the node is not
//! legitimately waiting on external input is a classed
//! failure, however long legitimate idle lasts.
//!
//! Every illegal transition, double arm, double stop,
//! validation tick past the cap, or accounting mismatch moves
//! the model to `Fail`, which is terminal and retained:
//! post-commit there is no rollback, no unpublish and no
//! baseline restore. Init fault (`terminal=kill`, no
//! restart), non-zero exit (`terminal=fail`) and watchdog
//! expiry (`terminal=watchdog`) are recorded terminal states
//! the checker rejects; only `terminal=clean` finishes clean
//! here. The guest adapter owns all hardware access; this
//! core only decides legality and exact accounting so it is
//! host-testable without pointers.
//!
//! Timing evidence is count-based only (the UM-02b lesson):
//! tick/EOI/ISR-evidence identities, classification sums,
//! floors and sleep lower bounds. No elapsed-time bound
//! exists here.

/// Periodic tick vector installed permanently in production.
pub const TIMER_VECTOR: u64 = 0x40;
/// Spurious vector installed permanently in production.
pub const SPURIOUS_VECTOR: u64 = 0xff;
/// Syscall gate vector (ABI v0.1, DPL3).
pub const SYSCALL_VECTOR: u64 = 0x80;
/// Unified quantum in ticks for every entity kind (Q=4).
pub const QUANTUM_TICKS: u64 = 4;
/// Kernel test workers in the validation (`demo`) script.
/// Operational scenarios run none (ADR-098).
pub const WORKERS: u64 = 4;
/// Kernel test workers in operational scenarios: zero. The
/// schedpol compute script is validation evidence, never
/// production load.
pub const OPERATIONAL_WORKERS: u64 = 0;
/// User processes initially present: embedded init only.
pub const USERS: u64 = 1;
/// Initial unified entities in validation (workers first,
/// then init id 5).
pub const ENTITIES: u64 = WORKERS + USERS;
/// Initial unified entities operationally: init alone, id 1.
pub const OPERATIONAL_ENTITIES: u64 = OPERATIONAL_WORKERS + USERS;
/// Bounded tick-cap watchdog for the validation live phase
/// only (the UM-02b process cap). Operational scenarios
/// report `tick_cap=0` (no cap) and use the progress
/// watchdog instead.
pub const TICK_CAP: u64 = 1024;
/// Operational progress-watchdog window in ticks (~8 s at
/// the 1 ms periodic tick): no dispatch progress for this
/// long while not waiting on external input is a wedge.
/// Legitimate operator idle never trips it, at any length.
pub const PROGRESS_WINDOW_TICKS: u64 = 8192;

/// Kernel test workers for a scenario class.
pub const fn workers_for(validation: bool) -> u64 {
    if validation {
        WORKERS
    } else {
        OPERATIONAL_WORKERS
    }
}

/// Reported tick cap for a scenario class: the bounded
/// validation cap, or 0 for "no cap" operationally.
pub const fn tick_cap_for(validation: bool) -> u64 {
    if validation {
        TICK_CAP
    } else {
        0
    }
}

/// Guard pages in the worker-stack window for a scenario
/// class: one below each validation worker stack plus the
/// trailing guard; operationally the retained window carries
/// only its trailing guard and no stack leaves.
pub const fn guard_pages_for(validation: bool) -> u64 {
    workers_for(validation) + 1
}

/// Progress-based operational watchdog (ADR-098). The guest
/// dispatcher observes it once per loop pass (at least once
/// per idle tick) with a monotone progress counter
/// (dispatches) and whether every live entity is blocked
/// solely on external input (operator console with its
/// service alive, no overdue sleeper/deadline). Progress or
/// legitimate external idle re-arms the window; anything
/// else ageing past the window is a wedge. This bounds
/// wedged states, never uptime or idle time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperationalWatchdog {
    window: u64,
    last_progress_tick: u64,
    last_progress: u64,
    armed: bool,
}

impl Default for OperationalWatchdog {
    fn default() -> Self {
        Self::new()
    }
}

impl OperationalWatchdog {
    pub const fn new() -> Self {
        Self {
            window: PROGRESS_WINDOW_TICKS,
            last_progress_tick: 0,
            last_progress: 0,
            armed: false,
        }
    }

    /// Observe one dispatcher pass. Returns `false` exactly
    /// when the node has made no progress for the full
    /// window without legitimately waiting on external
    /// input.
    pub fn observe(&mut self, now: u64, progress: u64, external_idle: bool) -> bool {
        if !self.armed || progress != self.last_progress || external_idle {
            self.armed = true;
            self.last_progress = progress;
            self.last_progress_tick = now;
            return true;
        }
        now.saturating_sub(self.last_progress_tick) < self.window
    }
}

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

/// Embedded init process identity in production (GATE-02b).
pub const INIT_PID: u64 = 1;
/// Init GATE-02b sleep request in ticks.
pub const INIT_SLEEP_TICKS: u64 = 32;
/// Total init sleep request (SVC-01): 32 + faultsvc
/// exponential backoffs 4+8 + 64 heartbeat settle +
/// kill/restart backoffs 2+2;
/// observed total must be >= this.
pub const INIT_SLEEP_REQUESTED: u64 = INIT_SLEEP_TICKS + 4 + 8 + 64 + 2 + 2;
/// Init sleeps: GATE-02b sleep + 5 supervision backoffs.
pub const INIT_SLEEPS: u64 = 6;
/// Init yields in the production script.
pub const INIT_YIELDS: u64 = 1;
/// Minimum preemptions per entity (floor, not exact).
pub const MIN_PREEMPTIONS_PER_ENTITY: u64 = 4;
/// Heap arena frames claimed from Buddy and retained (KH-01 size).
pub const ARENA_FRAMES: u64 = 64;
/// Order-2 stack frames per worker (16 KiB).
pub const STACK_FRAMES_PER_WORKER: u64 = 4;
/// New page-table frames retained for the APIC and guarded-stack
/// windows (PDPT, two PDs, two PTs under one PML4 slot).
pub const TABLE_FRAMES: u64 = 5;
/// Init frames retained (USR-01, ADR-116): cloned
/// root + PDPT + PD + PT + the Rust init ELF's 18
/// segment pages (text 14, rodata 3, data/bss 1;
/// SHL-01 grew text 6 -> 9, SVC-02 service units
/// grew text 9 -> 11 and rodata 2 -> 3, LOG-01
/// the log command grew text 11 -> 12, USR-05 the
/// group commands grew text 12 -> 14) + the data
/// page (magic/pid/boot-flags slots) + 4 stack
/// pages (guard is a non-present marker). The blob
/// needed 10; the compiled program's proportional
/// claim is 27, exactly the per-process frame quota
/// the loader enforces on it at boot.
pub const INIT_FRAMES: u64 = 27;
/// Baseline NV-07 DMA frames retained: order-2 virtqueue + bounce frame
/// (the storage model's `DMA_FRAMES`, duplicated so this
/// model stays standalone).
pub const DMA_FRAMES: u64 = 5;
/// Baseline NW-02 net DMA frames retained when a NIC is present:
/// 2 order-2 virtqueues + 8 packet-buffer frames (the net
/// model's `DMA_FRAMES`, duplicated standalone). An absent
/// NIC claims none and the Node v0 demo still passes.
pub const NET_DMA_FRAMES: u64 = 16;
/// Validation Buddy frame delta of the whole runtime
/// construction with the NIC present: arena, worker stacks,
/// tables, init, the NV-07 DMA frames and the NW-02 net DMA
/// frames (133 since USR-05 grew init to 18 segment pages).
pub const BUDDY_DELTA_FRAMES: u64 = ARENA_FRAMES
    + WORKERS * STACK_FRAMES_PER_WORKER
    + TABLE_FRAMES
    + INIT_FRAMES
    + DMA_FRAMES
    + NET_DMA_FRAMES;
/// Validation Buddy delta with the NIC absent (117):
/// no net frames are claimed.
pub const BUDDY_DELTA_ABSENT_FRAMES: u64 = BUDDY_DELTA_FRAMES - NET_DMA_FRAMES;
/// Operational Buddy delta with the NIC present: no worker
/// stacks are claimed; the arena, retained stack
/// window tables, init and device DMA frames remain (117).
pub const OPERATIONAL_BUDDY_DELTA_FRAMES: u64 =
    BUDDY_DELTA_FRAMES - WORKERS * STACK_FRAMES_PER_WORKER;
/// Operational Buddy delta with the NIC absent (101).
pub const OPERATIONAL_BUDDY_DELTA_ABSENT_FRAMES: u64 =
    OPERATIONAL_BUDDY_DELTA_FRAMES - NET_DMA_FRAMES;
/// Only the audited block queue geometries may contribute to
/// this total. `workers` is the scenario geometry (4
/// validation, 0 operational); any other count is rejected.
pub const fn expected_buddy_delta(
    workers: u64,
    store_frames: u64,
    net_present: u64,
    net_frames: u64,
) -> Option<u64> {
    if workers != WORKERS && workers != OPERATIONAL_WORKERS {
        return None;
    }
    // STO-01: 0 is the absent-device degraded boot.
    // STO-20: retained AHCI (+1) / NVMe (+2) session DMA
    // frames join the store total on every transport mix.
    if store_frames > 24 {
        return None;
    }
    // Eight packet-buffer frames plus two independently sized queues.
    match (net_present, net_frames) {
        (0, 0) | (1, NET_DMA_FRAMES | 20 | 24) => Some(
            ARENA_FRAMES
                + workers * STACK_FRAMES_PER_WORKER
                + TABLE_FRAMES
                + INIT_FRAMES
                + store_frames
                + net_frames,
        ),
        _ => None,
    }
}

/// Guard pages in the validation worker-stack window (one
/// below each stack plus one trailing guard), all
/// non-present. Operationally see [`guard_pages_for`].
pub const GUARD_PAGES: u64 = WORKERS + 1;
/// Exact script totals (schedpol workers + GATE-02b init).
pub const YIELDS_TOTAL: u64 = 33;
/// Exact live-entity sleep/wake total: workers 8 +
/// init 6 (oksvc's period sleep is a reaped child's,
/// counted in sleep switches, not the live sums).
pub const SLEEPS_TOTAL: u64 = 14;
/// Exact requested sleep ticks (live entities):
/// workers 2*(4+8+12+16)=80 + init 112.
pub const SLEEP_REQUESTED_TOTAL: u64 = 192;
/// Resumable syscalls plus blocking waits/ipc/opcmd/net
/// blocks across init and children through AD-07 with a
/// NIC; each blocking wait/recv/opcmd/net_recv replaces
/// its immediate resume.
pub const RESUMES_PLUS_WAIT_BLOCKS: u64 = 528;
/// Same total with the NIC absent.
pub const RESUMES_PLUS_WAIT_BLOCKS_ABSENT: u64 = 451;
/// Entity exits: workers + init + 31 children (SVC-01:
/// oksvc runs once and is stopped at shutdown).
pub const EXITS_TOTAL: u64 = 36;
/// Total init syscalls including supervision, the operator
/// phase, the NW-02 net probes, NW-03/NW-04 net
/// commands and exit.
pub const INIT_SYSCALLS_TOTAL: u64 = 168;
/// Children spawned/reaped in the production script.
pub const CHILDREN_TOTAL: u64 = 31;
/// Locked heap blocks per worker (schedpol script).
pub const HEAP_BLOCKS_PER_WORKER: u64 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeState {
    Constructed,
    Published,
    Calibrated,
    Gated,
    Live,
    Stopping,
    TerminalClean,
    TerminalKill,
    TerminalFail,
    TerminalWatchdog,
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
            Self::TerminalKill => "terminal-kill",
            Self::TerminalFail => "terminal-fail",
            Self::TerminalWatchdog => "terminal-watchdog",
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

/// Tick classification for one delivered timer tick. Every tick
/// is exactly one of the first four; a tick in dispatcher or
/// IRQ code is never a statistic: it is a classed failure
/// (`dispatcher_ticks == 0`, `irq_ticks == 0` at audit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickClass {
    KernelWorker,
    UserQuantum,
    UserPreempt,
    Idle,
    Kernel,
}

/// Final evidence audited exactly once at controlled stop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RuntimeEvidence {
    /// Scenario geometry: kernel test workers (4 validation,
    /// 0 operational) and whether the bounded validation
    /// watchdog applied.
    pub workers: u64,
    pub validation: bool,
    pub ticks: u64,
    pub eois: u64,
    pub isr_evidence: u64,
    pub spurious: u64,
    pub kernel_worker_ticks: u64,
    pub user_quantum_ticks: u64,
    pub user_preempt_ticks: u64,
    pub idle_ticks: u64,
    pub dispatcher_ticks: u64,
    pub irq_ticks: u64,
    pub preemptions: u64,
    pub deferred_preemptions: u64,
    pub preempt_min: u64,
    pub dispatches: u64,
    pub yields: u64,
    pub sleeps: u64,
    pub wakes: u64,
    /// Sleep switches including reaped children
    /// (SVC-01 heartbeat period sleeps); the dispatch
    /// identity counts switches, not live sleeps.
    pub sleep_switches: u64,
    pub sleep_requested: u64,
    pub sleep_observed: u64,
    pub exits: u64,
    pub resumes: u64,
    pub wait_blocks: u64,
    pub spawn_ok: u64,
    pub spawn_enoent: u64,
    pub spawn_eagain: u64,
    pub wait_ok: u64,
    pub wait_echild: u64,
    pub reaps: u64,
    pub child_exits: u64,
    pub child_kills: u64,
    pub child_preemptions: u64,
    pub ipc_blocks: u64,
    pub net_blocks: u64,
    pub ipc_send_ok: u64,
    pub ipc_recv_ok: u64,
    pub ipc_kernel_sends: u64,
    pub ipc_send_eagain: u64,
    pub ipc_send_epipe: u64,
    pub console_out_msgs: u64,
    pub console_out_bytes: u64,
    pub console_line_len: u64,
    pub console_lines: u64,
    pub console_injected_bytes: u64,
    pub console_serial_bytes: u64,
    pub op_cmds: u64,
    pub op_unknown: u64,
    pub op_kills: u64,
    pub kill_esrch: u64,
    pub kill_eperm: u64,
    pub power_shutdown: u64,
    pub power_reboot: u64,
    pub init_write_epipe: u64,
    pub elf_loads: u64,
    pub elf_rejects: u64,
    pub svc_starts: u64,
    pub svc_restarts: u64,
    pub svc_failed: u64,
    pub svc_stopped: u64,
    pub svc_heartbeats: u64,
    pub svc_rejects: u64,
    pub svc_status_queries: u64,
    pub store_boot_count: u64,
    pub store_seq: u64,
    pub store_note_len: u64,
    pub store_note_at_boot: u64,
    pub store_reads: u64,
    pub store_writes: u64,
    pub store_flushes: u64,
    pub store_corrupt_slots: u64,
    pub store_dma_frames: u64,
    pub store_requests: u64,
    /// REC-01: contained storage I/O failures.
    pub store_io_failures: u64,
    /// STO-01: completed confirmed formats this boot.
    pub store_formats: u64,
    pub node_id_present: u64,
    pub node_health_queries: u64,
    pub net_present: u64,
    pub net_tx_frames: u64,
    pub net_rx_frames: u64,
    pub net_drops: u64,
    pub net_eperm: u64,
    pub net_status_queries: u64,
    pub net_mac_queries: u64,
    pub net_dma_frames: u64,
    pub buddy_delta_frames: u64,
    pub init_preemptions: u64,
    pub init_dispatches: u64,
    pub init_syscalls: u64,
    pub init_yields: u64,
    pub init_sleeps: u64,
    pub init_wakes: u64,
    pub init_sleep_observed: u64,
    pub init_write_ok: u64,
    pub init_write_efault: u64,
    pub init_enosys: u64,
    pub init_getpid: u64,
    pub init_exit_code: u64,
    pub init_faults: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Shutdown,
    Reboot,
}
impl RuntimeEvidence {
    /// Structural evidence shared by production, diagnostic
    /// and validation sessions. The tick cap, kernel-worker
    /// tick class and worker geometry are scenario-aware:
    /// operational evidence must show zero workers, zero
    /// kernel-worker ticks and may exceed the validation cap
    /// without bound; validation evidence stays under it.
    /// STO-20: bit i set means clause i of the structural
    /// evidence failed; `consistent` is mask == 0 and the
    /// shutdown failure detail carries the mask so a guest
    /// proof failure names its clause instead of ticks.
    pub const fn consistent_fail_mask(self) -> u64 {
        let clauses: [bool; 34] = [
            (self.workers == workers_for(self.validation)),
            self.ticks > 0,
            (!self.validation || self.ticks < TICK_CAP),
            self.eois == self.ticks,
            self.isr_evidence == self.ticks,
            self.spurious == 0,
            self.dispatcher_ticks == 0,
            self.irq_ticks == 0,
            self.deferred_preemptions <= self.preemptions,
            self.ticks
                == self.kernel_worker_ticks
                    + self.user_quantum_ticks
                    + self.user_preempt_ticks
                    + self.idle_ticks,
            (if self.validation {
                self.kernel_worker_ticks > 0
            } else {
                self.kernel_worker_ticks == 0
            }),
            // PERF-02: quantum/preempt floors are validation
            // script evidence, not operational requirements.
            (!self.validation || self.user_quantum_ticks > 0),
            self.user_preempt_ticks == self.init_preemptions + self.child_preemptions,
            (!self.validation || self.preempt_min >= MIN_PREEMPTIONS_PER_ENTITY),
            self.op_kills <= self.exits,
            self.sleep_switches >= self.sleeps,
            self.dispatches
                == self.preemptions
                    + self.yields
                    + self.sleep_switches
                    + self.resumes
                    + self.wait_blocks
                    + self.ipc_blocks
                    + self.net_blocks
                    + self.exits
                    - self.op_kills,
            self.sleeps == self.wakes,
            self.sleep_observed >= self.sleep_requested,
            self.spawn_ok == self.reaps,
            self.wait_ok == self.reaps,
            self.child_exits + self.child_kills == self.reaps,
            self.exits == self.workers + 1 + self.reaps,
            self.init_exit_code == 0,
            self.init_faults == 0,
            self.init_dispatches == self.init_preemptions + self.init_syscalls,
            self.init_wakes == self.init_sleeps,
            (self.console_serial_bytes == 0 || self.console_injected_bytes == 0),
            self.power_action().is_some(),
            // FIX-02: a writable mount appends the boot
            // record (flushes = writes + boot + power,
            // requests = 16 reads + 2*boot + 2*writes +
            // power); a recovery/read-only mount appends
            // nothing (one flush/request pair fewer) and
            // may carry boot_count/seq 0 with no identity.
            // STO-20: a consent-format boot mounts at
            // boot_count 1 with seq still 0 until the
            // first append.
            (self.store_seq >= self.store_boot_count
                || (self.store_seq == 0 && self.store_formats > 0)),
            ((self.store_io_failures == 0
                            // A consent-format boot mounts a
                            // fresh store whose counters restart:
                            // boot_count/formats read 0 while
                            // writes already happened.
                            && (self.store_boot_count > 0
                                || self.store_formats > 0
                                || self.store_writes > 0)
                            // STO-20: a consent format batches its
                            // journal/slot writes under fewer flushes
                            // than one-per-write; the legacy exact
                            // writes+2 stays the upper bound.
                            && self.store_flushes >= 1
                            && self.store_flushes <= self.store_writes + 2
                            // STO-01: a format boot erases 16 slots +
                            // flush instead of the boot append pair:
                            // +15 requests per completed format.
                            // STO-20: GPT/ESP/install discovery and
                            // capacity-scaled slot scans submit extra
                            // bounded reads beyond the legacy exact
                            // count; the legacy count stays the floor.
                            // Capacity format zeroing submits
                            // one request per slot write under
                            // batched flushes, so requests grow
                            // with writes, not twice writes.
                            && self.store_requests >= self.store_writes + 17)
                            // STO-20 partitioned read-only mount
                            // (STO-02..06): discovery reads only, no
                            // boot append, one power-stop flush.
                            || (self.store_io_failures == 0
                                && self.store_formats == 0
                                && self.store_writes == 0
                                && self.store_flushes == 1
                                && self.store_requests > 17
                                && self.store_boot_count == 0
                                && self.store_seq == 0)
                            // STO-20 non-virtio mounted store
                            // (AHCI/NVMe, STO-15/16): no virtio queue
                            // requests; writes/flushes are the store
                            // counters, DMA frames are the retained
                            // session frames (1 or 2).
                            || (self.store_io_failures == 0
                                && self.store_requests == 0
                                && self.store_dma_frames >= 1
                                && self.store_dma_frames <= 16
                                && self.store_flushes >= 1
                                && self.store_flushes <= self.store_writes + 2
                                && (self.store_boot_count > 0
                                    || self.store_formats > 0
                                    || (self.store_writes == 0
                                        && self.store_flushes == 1)))
                            || (self.store_io_failures == 0
                                && self.store_formats == 0
                                && self.store_writes == 0
                                && self.store_flushes == 1
                                && self.store_requests == 17)
                            // STO-01 absent-device degraded shape: no
                            // reads, no writes, only the power-stop
                            // flush accounting, no DMA frames.
                            || (self.store_io_failures == 0
                                && self.store_formats == 0
                                && self.store_writes == 0
                                && self.store_flushes == 1
                                && self.store_requests == 0
                                && self.store_dma_frames == 0
                                && self.store_boot_count == 0
                                && self.store_seq == 0)
                            // REC-01 degraded shape: contained I/O
                            // failures skip flushes/requests they
                            // never completed, bounded by the clean
                            // shape plus one submitted request per
                            // failure; exact clean shapes above stay
                            // mandatory when no failure occurred.
                            || (self.store_io_failures > 0
                                && self.store_flushes
                                    <= self.store_writes + 2 + self.store_formats
                                && self.store_requests >= 17
                                && self.store_requests
                                    <= 21 + self.store_writes * 2
                                        + 15 * self.store_formats
                                        + self.store_io_failures)),
            matches!(expected_buddy_delta(self.workers, self.store_dma_frames, self.net_present, self.net_dma_frames),
                            Some(delta) if delta == self.buddy_delta_frames),
            (self.node_id_present == 1 || (self.store_boot_count == 0 && self.store_seq == 0)),
            (self.net_present == 1
                || (self.net_present == 0
                    && self.net_dma_frames == 0
                    && self.net_tx_frames == 0
                    && self.net_rx_frames == 0
                    && self.net_drops == 0)),
        ];
        let mut mask = 0u64;
        let mut index = 0;
        while index < clauses.len() {
            if !clauses[index] {
                mask |= 1 << index;
            }
            index += 1;
        }
        mask
    }
    pub const fn consistent(self) -> bool {
        self.consistent_fail_mask() == 0
    }
    pub const fn power_action(self) -> Option<PowerAction> {
        match (self.power_shutdown, self.power_reboot) {
            (1, 0) => Some(PowerAction::Shutdown),
            (0, 1) => Some(PowerAction::Reboot),
            _ => None,
        }
    }

    /// Count-based identities and floors. Host stalls add ticks
    /// and preemptions; every identity still holds, so nothing
    /// here bounds elapsed time. Idle is not floored (see the
    /// unified model: concurrency does not force an
    /// all-blocked window).
    pub const fn is_clean(self) -> bool {
        self.validation
            && self.consistent()
            && self.yields == YIELDS_TOTAL
            && self.sleeps == SLEEPS_TOTAL
            && self.wakes == SLEEPS_TOTAL
            && self.sleep_requested == SLEEP_REQUESTED_TOTAL
            && self.sleep_observed >= self.sleep_requested
            && self.resumes + self.wait_blocks + self.ipc_blocks + self.net_blocks
                == if self.net_present == 1 {
                    RESUMES_PLUS_WAIT_BLOCKS
                } else {
                    RESUMES_PLUS_WAIT_BLOCKS_ABSENT
                }
            && self.exits == EXITS_TOTAL
            && self.spawn_ok == CHILDREN_TOTAL
            && self.spawn_enoent == 1
            && self.spawn_eagain == 2
            && self.wait_ok == CHILDREN_TOTAL
            && self.wait_echild == 1
            && self.reaps == CHILDREN_TOTAL
            && self.child_exits == 23
            && self.child_kills == 8
            && self.ipc_send_ok == 93
            && self.ipc_recv_ok == 133
            && self.ipc_kernel_sends == 18
            && self.ipc_send_eagain == 1
            && self.ipc_send_epipe == 1
            && self.console_out_msgs == 39
            && ((self.store_note_at_boot == 0 && self.console_out_bytes == 1010)
                || (self.store_note_at_boot == 1 && self.console_out_bytes == 1016)
                // REC-01 degraded demo: note error/empty
                // replies are shorter than stored/hello.
                || (self.store_io_failures == 1 && self.console_out_bytes < 1010))
            && self.console_line_len == 8
            && self.console_lines == 17
            && self.console_injected_bytes == 153
            && self.console_serial_bytes == 0
            && self.op_cmds == 16
            && self.op_unknown == 1
            && self.op_kills == 4
            && self.kill_esrch == 1
            && self.kill_eperm == 1
            && self.power_shutdown == 1
            && self.power_reboot == 0
            && self.init_write_epipe == 1
            && self.elf_loads == 6
            && self.elf_rejects == 2
            && self.svc_starts == 9
            && self.svc_restarts == 4
            && self.svc_failed == 2
            && self.svc_stopped == 3
            && self.svc_heartbeats == 1
            && self.svc_rejects == 2
            && self.svc_status_queries == 8
            && self.store_boot_count >= 1
            && ((self.store_io_failures == 0
                && self.store_seq > self.store_boot_count
                && self.store_seq <= 2 * self.store_boot_count
                && self.store_note_len == 11
                && self.store_writes == 1
                && self.store_flushes == 3
                && self.store_requests == 21)
                // REC-01 degraded demo exact shape.
                || (self.store_io_failures == 1
                    && self.store_seq == self.store_boot_count
                    && self.store_note_len == 0
                    && self.store_writes <= 1
                    && self.store_flushes == 2
                    && (self.store_requests == 20 || self.store_requests == 21)))
            && self.store_reads == 2
            && self.node_id_present == 1
            && self.node_health_queries == 1
            && self.net_eperm == 2
            && self.net_status_queries == 4
            && self.net_mac_queries == 2
            && ((self.net_present == 1
                && self.net_tx_frames == 21
                && self.net_rx_frames == 27
                && self.net_drops == 0
                && self.net_blocks == 26)
                || (self.net_present == 0
                    && self.net_tx_frames == 0
                    && self.net_rx_frames == 0
                    && self.net_drops == 0
                    && self.net_blocks == 0
                    && self.net_dma_frames == 0))
            && self.init_preemptions >= MIN_PREEMPTIONS_PER_ENTITY
            && self.init_dispatches
                == self.init_preemptions
                    + self.init_yields
                    + self.init_sleeps
                    + (INIT_SYSCALLS_TOTAL - INIT_YIELDS - INIT_SLEEPS - 1)
                    + 1
            && self.init_syscalls == INIT_SYSCALLS_TOTAL
            && self.init_yields == INIT_YIELDS
            && self.init_sleeps == INIT_SLEEPS
            && self.init_wakes == INIT_SLEEPS
            && self.init_sleep_observed >= INIT_SLEEP_REQUESTED
            && self.init_write_ok == 19
            && self.init_write_efault == 1
            && self.init_enosys == 1
            && self.init_getpid == 1
            && self.init_exit_code == 0
            && self.init_faults == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeModel {
    state: RuntimeState,
    ticks: u64,
    stops: u64,
    validation: bool,
}

impl Default for RuntimeModel {
    fn default() -> Self {
        Self::new()
    }
}

impl RuntimeModel {
    /// Validation geometry (bounded demo): the historical
    /// default, kept for the exact-counter script.
    pub const fn new() -> Self {
        Self::for_scenario(true)
    }

    /// Scenario geometry: validation is bounded by
    /// [`TICK_CAP`]; operational ticks are unbounded (the
    /// progress watchdog, not a tick count, bounds wedges).
    pub const fn for_scenario(validation: bool) -> Self {
        Self {
            state: RuntimeState::Constructed,
            ticks: 0,
            stops: 0,
            validation,
        }
    }

    pub const fn validation(self) -> bool {
        self.validation
    }

    pub const fn workers(self) -> u64 {
        workers_for(self.validation)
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

    /// Permanent 0x40/0xFF/0x80 gates, descriptors and unified
    /// table construction (workers + init queued together).
    pub fn gate(&mut self) -> Result<(), RuntimeError> {
        self.transition(RuntimeState::Calibrated, RuntimeState::Gated)
    }

    /// Stage masked periodic, load the plan, unmask, first
    /// dispatch. The one and only arming: a second arm (the
    /// GATE-02b re-arm this flip removes) is rejected.
    pub fn arm(&mut self) -> Result<(), RuntimeError> {
        if matches!(self.state, RuntimeState::Live | RuntimeState::Stopping) {
            self.state = RuntimeState::Fail;
            return Err(RuntimeError::DoubleArm);
        }
        self.transition(RuntimeState::Gated, RuntimeState::Live)
    }

    /// One delivered tick, classified exactly once. A
    /// kernel-class (dispatcher/IRQ) tick fails the model.
    pub fn tick(&mut self, class: TickClass) -> Result<(), RuntimeError> {
        if class == TickClass::Kernel {
            self.state = RuntimeState::Fail;
            return Err(RuntimeError::KernelTick);
        }
        match self.state {
            RuntimeState::Live => {
                self.ticks += 1;
                if self.validation && self.ticks >= TICK_CAP {
                    self.state = RuntimeState::Fail;
                    return Err(RuntimeError::TickCap);
                }
                Ok(())
            }
            _ => {
                self.state = RuntimeState::Fail;
                Err(RuntimeError::IllegalTransition)
            }
        }
    }

    /// Replay `count` classified ticks at once (the guest
    /// audits totals after controlled stop; operational
    /// uptime must not turn the audit into a per-tick loop).
    /// Validation cap semantics are identical to [`Self::tick`].
    pub fn tick_batch(&mut self, class: TickClass, count: u64) -> Result<(), RuntimeError> {
        if class == TickClass::Kernel {
            self.state = RuntimeState::Fail;
            return Err(RuntimeError::KernelTick);
        }
        match self.state {
            RuntimeState::Live => {
                self.ticks = self.ticks.saturating_add(count);
                if self.validation && self.ticks >= TICK_CAP {
                    self.state = RuntimeState::Fail;
                    return Err(RuntimeError::TickCap);
                }
                Ok(())
            }
            _ => {
                self.state = RuntimeState::Fail;
                Err(RuntimeError::IllegalTransition)
            }
        }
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
    /// IF clear). Exactly once, from the single live phase.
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
        if evidence.ticks != self.ticks
            || evidence.validation != self.validation
            || !evidence.consistent()
            || (self.validation && !evidence.is_clean())
        {
            self.state = RuntimeState::Fail;
            return Err(RuntimeError::Accounting);
        }
        self.state = RuntimeState::TerminalClean;
        Ok(())
    }

    /// Record a non-clean terminal (init kill or non-zero
    /// exit): kernel alive, tick stopped, everything retained,
    /// no restart. The checker rejects it; the model does not
    /// call it clean.
    pub fn finish_terminal(&mut self, kill: bool) -> Result<(), RuntimeError> {
        if self.state != RuntimeState::Stopping {
            self.state = RuntimeState::Fail;
            return Err(RuntimeError::IllegalTransition);
        }
        self.state = if kill {
            RuntimeState::TerminalKill
        } else {
            RuntimeState::TerminalFail
        };
        Ok(())
    }

    /// Record the watchdog terminal: the validation phase
    /// did not finish inside its tick cap, or the operational
    /// progress watchdog found a wedge. The boot records
    /// `terminal=watchdog`, which the checker treats as
    /// failure. Never clean; retained like every post-commit
    /// terminal.
    pub fn finish_watchdog(&mut self) -> Result<(), RuntimeError> {
        if self.state != RuntimeState::Stopping {
            self.state = RuntimeState::Fail;
            return Err(RuntimeError::IllegalTransition);
        }
        self.state = RuntimeState::TerminalWatchdog;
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
        // 40 preemptions (8/entity average, floor 4), init
        // preempt ticks equal init preemptions, rest quantum.
        RuntimeEvidence {
            workers: WORKERS,
            validation: true,
            ticks,
            eois: ticks,
            isr_evidence: ticks,
            spurious: 0,
            kernel_worker_ticks: ticks - 30,
            user_quantum_ticks: 20,
            user_preempt_ticks: 10,
            idle_ticks: 0,
            dispatcher_ticks: 0,
            irq_ticks: 0,
            preemptions: 40,
            deferred_preemptions: 0,
            preempt_min: 4,
            dispatches: 40
                + YIELDS_TOTAL
                + (SLEEPS_TOTAL + 1)
                + RESUMES_PLUS_WAIT_BLOCKS
                + EXITS_TOTAL
                - 4,
            yields: YIELDS_TOTAL,
            sleeps: SLEEPS_TOTAL,
            wakes: SLEEPS_TOTAL,
            sleep_switches: SLEEPS_TOTAL + 1,
            sleep_requested: SLEEP_REQUESTED_TOTAL,
            sleep_observed: SLEEP_REQUESTED_TOTAL,
            exits: EXITS_TOTAL,
            resumes: RESUMES_PLUS_WAIT_BLOCKS - 26,
            wait_blocks: 0,
            spawn_ok: CHILDREN_TOTAL,
            spawn_enoent: 1,
            spawn_eagain: 2,
            wait_ok: CHILDREN_TOTAL,
            wait_echild: 1,
            reaps: CHILDREN_TOTAL,
            child_exits: 23,
            child_kills: 8,
            child_preemptions: 0,
            ipc_blocks: 0,
            net_blocks: 26,
            ipc_send_ok: 93,
            ipc_recv_ok: 133,
            ipc_kernel_sends: 18,
            ipc_send_eagain: 1,
            ipc_send_epipe: 1,
            console_out_msgs: 39,
            console_out_bytes: 1016,
            console_line_len: 8,
            console_lines: 17,
            console_injected_bytes: 153,
            console_serial_bytes: 0,
            op_cmds: 16,
            op_unknown: 1,
            op_kills: 4,
            kill_esrch: 1,
            kill_eperm: 1,
            power_shutdown: 1,
            power_reboot: 0,
            init_write_epipe: 1,
            elf_loads: 6,
            elf_rejects: 2,
            svc_starts: 9,
            svc_restarts: 4,
            svc_failed: 2,
            svc_stopped: 3,
            svc_heartbeats: 1,
            svc_rejects: 2,
            svc_status_queries: 8,
            store_boot_count: 2,
            store_seq: 4,
            store_note_len: 11,
            store_note_at_boot: 1,
            store_reads: 2,
            store_writes: 1,
            store_flushes: 3,
            store_corrupt_slots: 0,
            store_dma_frames: DMA_FRAMES,
            store_requests: 21,
            store_io_failures: 0,
            store_formats: 0,
            node_id_present: 1,
            node_health_queries: 1,
            net_present: 1,
            net_tx_frames: 21,
            net_rx_frames: 27,
            net_drops: 0,
            net_eperm: 2,
            net_status_queries: 4,
            net_mac_queries: 2,
            net_dma_frames: NET_DMA_FRAMES,
            buddy_delta_frames: BUDDY_DELTA_FRAMES,
            init_preemptions: 10,
            init_dispatches: 10
                + INIT_YIELDS
                + INIT_SLEEPS
                + (INIT_SYSCALLS_TOTAL - INIT_YIELDS - INIT_SLEEPS - 1)
                + 1,
            init_syscalls: INIT_SYSCALLS_TOTAL,
            init_yields: INIT_YIELDS,
            init_sleeps: INIT_SLEEPS,
            init_wakes: INIT_SLEEPS,
            init_sleep_observed: INIT_SLEEP_REQUESTED,
            init_write_ok: 19,
            init_write_efault: 1,
            init_enosys: 1,
            init_getpid: 1,
            init_exit_code: 0,
            init_faults: 0,
        }
    }

    #[test]
    fn large_block_queue_requires_four_more_frames() {
        let mut e = clean_evidence(200);
        e.store_dma_frames = 9;
        assert!(!e.consistent());
        e.buddy_delta_frames += 4;
        assert!(e.is_clean());
        e.net_dma_frames = 24;
        assert!(!e.consistent());
        // Store +4 and net +8 over the baseline geometry.
        e.buddy_delta_frames = BUDDY_DELTA_FRAMES + 12;
        assert!(e.is_clean());
        assert_eq!(
            expected_buddy_delta(WORKERS, 5, 1, 20),
            Some(BUDDY_DELTA_FRAMES + 4)
        );
        assert_eq!(expected_buddy_delta(WORKERS, 9, 0, 16), None);
        // STO-20: retained session DMA frames make any
        // store total up to 24 a valid shape when the
        // Buddy delta tracks it exactly; a delta that is
        // off by one, or a total past the bound, is not.
        e.store_dma_frames = 8;
        e.buddy_delta_frames -= 1;
        assert!(e.is_clean());
        e.buddy_delta_frames -= 1;
        assert!(!e.consistent());
        e.buddy_delta_frames += 1;
        e.store_dma_frames = 25;
        e.buddy_delta_frames += 17;
        assert!(!e.consistent());
        assert_eq!(
            expected_buddy_delta(WORKERS, 9, 0, 0),
            Some(BUDDY_DELTA_ABSENT_FRAMES + 4)
        );
        assert_eq!(expected_buddy_delta(WORKERS, 5, 2, 0), None);
    }

    #[test]
    fn absent_nic_evidence_is_clean_with_absent_delta() {
        let mut evidence = clean_evidence(100);
        evidence.net_present = 0;
        evidence.net_tx_frames = 0;
        evidence.net_rx_frames = 0;
        evidence.net_blocks = 0;
        evidence.resumes -= RESUMES_PLUS_WAIT_BLOCKS - RESUMES_PLUS_WAIT_BLOCKS_ABSENT - 26;
        evidence.dispatches -= RESUMES_PLUS_WAIT_BLOCKS - RESUMES_PLUS_WAIT_BLOCKS_ABSENT;
        evidence.net_dma_frames = 0;
        evidence.buddy_delta_frames = BUDDY_DELTA_ABSENT_FRAMES;
        assert!(evidence.is_clean());
        // Present NIC with the absent delta (or the reverse)
        // is an accounting mismatch, never clean.
        evidence.buddy_delta_frames = BUDDY_DELTA_FRAMES;
        assert!(!evidence.is_clean());
        let mut present = clean_evidence(100);
        present.buddy_delta_frames = BUDDY_DELTA_ABSENT_FRAMES;
        assert!(!present.is_clean());
    }

    fn live_model(ticks: u64) -> RuntimeModel {
        let mut model = RuntimeModel::new();
        model.publish().unwrap();
        model.calibrate().unwrap();
        model.gate().unwrap();
        model.arm().unwrap();
        for _ in 0..ticks {
            model.tick(TickClass::KernelWorker).unwrap();
        }
        model
    }

    #[test]
    fn constants_match_unified_script() {
        assert_eq!(TIMER_VECTOR, 0x40);
        assert_eq!(SPURIOUS_VECTOR, 0xff);
        assert_eq!(SYSCALL_VECTOR, 0x80);
        assert_eq!(QUANTUM_TICKS, 4);
        assert_eq!(WORKERS, 4);
        assert_eq!(USERS, 1);
        assert_eq!(ENTITIES, 5);
        assert_eq!(TICK_CAP, 1024);
        assert_eq!(BUDDY_DELTA_FRAMES, 64 + 16 + 5 + 27 + 5 + 16);
        assert_eq!(BUDDY_DELTA_FRAMES, 133);
        assert_eq!(BUDDY_DELTA_ABSENT_FRAMES, 117);
        assert_eq!(INIT_FRAMES, 27);
        assert_eq!(INIT_PID, 1);
        assert_eq!(GUARD_PAGES, 5);
        assert_eq!(OPERATIONAL_WORKERS, 0);
        assert_eq!(OPERATIONAL_ENTITIES, 1);
        assert_eq!(workers_for(true), 4);
        assert_eq!(workers_for(false), 0);
        assert_eq!(tick_cap_for(true), 1024);
        assert_eq!(tick_cap_for(false), 0);
        assert_eq!(guard_pages_for(true), 5);
        assert_eq!(guard_pages_for(false), 1);
        assert_eq!(OPERATIONAL_BUDDY_DELTA_FRAMES, 117);
        assert_eq!(OPERATIONAL_BUDDY_DELTA_ABSENT_FRAMES, 101);
        assert_eq!(
            expected_buddy_delta(0, DMA_FRAMES, 1, NET_DMA_FRAMES),
            Some(117)
        );
        assert_eq!(expected_buddy_delta(0, DMA_FRAMES, 0, 0), Some(101));
        assert_eq!(expected_buddy_delta(0, 9, 1, 24), Some(129));
        assert_eq!(expected_buddy_delta(2, DMA_FRAMES, 0, 0), None);
        assert_eq!(
            expected_buddy_delta(WORKERS, DMA_FRAMES, 1, NET_DMA_FRAMES),
            Some(BUDDY_DELTA_FRAMES)
        );
        assert_eq!(YIELDS_TOTAL, 4 * 8 + 1);
        assert_eq!(SLEEPS_TOTAL, 4 * 2 + INIT_SLEEPS);
        assert_eq!(
            SLEEP_REQUESTED_TOTAL,
            2 * (4 + 8 + 12 + 16) + INIT_SLEEP_REQUESTED
        );
    }

    #[test]
    fn clean_lifecycle_reaches_terminal_clean() {
        let mut model = live_model(200);
        model.stop().unwrap();
        assert_eq!(model.stops(), 1);
        model.finish(clean_evidence(200)).unwrap();
        assert_eq!(model.state(), RuntimeState::TerminalClean);
    }

    #[test]
    fn single_arm_and_single_stop_enforced() {
        // The GATE-02b second arm no longer exists.
        let mut model = live_model(10);
        assert_eq!(model.arm(), Err(RuntimeError::DoubleArm));
        assert_eq!(model.state(), RuntimeState::Fail);

        let mut model = live_model(10);
        model.stop().unwrap();
        assert_eq!(model.stop(), Err(RuntimeError::DoubleStop));
        assert_eq!(model.state(), RuntimeState::Fail);

        // Stop before live is illegal.
        let mut model = RuntimeModel::new();
        assert!(model.stop().is_err());
    }

    #[test]
    fn out_of_order_transitions_fail_retained() {
        let mut model = RuntimeModel::new();
        assert_eq!(model.arm(), Err(RuntimeError::IllegalTransition));
        assert_eq!(model.state(), RuntimeState::Fail);
        assert!(model.publish().is_err());
        assert_eq!(model.state(), RuntimeState::Fail);
    }

    #[test]
    fn tick_cap_is_watchdog_failure() {
        let mut model = live_model(0);
        for _ in 0..TICK_CAP - 1 {
            model.tick(TickClass::Idle).unwrap();
        }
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
    fn kill_and_fail_terminals_are_not_clean() {
        let mut model = live_model(50);
        model.stop().unwrap();
        model.finish_terminal(true).unwrap();
        assert_eq!(model.state(), RuntimeState::TerminalKill);

        let mut model = live_model(50);
        model.stop().unwrap();
        model.finish_terminal(false).unwrap();
        assert_eq!(model.state(), RuntimeState::TerminalFail);

        // Watchdog terminal is recorded, never clean.
        let mut model = live_model(50);
        model.stop().unwrap();
        model.finish_watchdog().unwrap();
        assert_eq!(model.state(), RuntimeState::TerminalWatchdog);
        assert_eq!(model.state().as_str(), "terminal-watchdog");
    }

    #[test]
    fn power_actions_obey_structural_accounting() {
        let good = clean_evidence(100);
        let reboot = RuntimeEvidence {
            power_shutdown: 0,
            power_reboot: 1,
            ..good
        };
        assert_eq!(reboot.power_action(), Some(PowerAction::Reboot));
        assert!(reboot.consistent());
        assert!(!reboot.is_clean());
        assert!(!RuntimeEvidence {
            power_shutdown: 0,
            ..good
        }
        .consistent());
        assert!(!RuntimeEvidence {
            power_reboot: 1,
            ..good
        }
        .consistent());
        assert!(!RuntimeEvidence { eois: 0, ..reboot }.consistent());
        assert!(!RuntimeEvidence { reaps: 0, ..reboot }.consistent());
        assert!(!RuntimeEvidence {
            net_dma_frames: 0,
            ..reboot
        }
        .consistent());
        assert!(!RuntimeEvidence {
            console_serial_bytes: 1,
            ..reboot
        }
        .consistent());
        // Reboot is a diagnostic (operational) scenario: the
        // operational model finishes it on structural
        // accounting alone, past the validation tick cap.
        let reboot = RuntimeEvidence {
            power_shutdown: 0,
            power_reboot: 1,
            ..operational_evidence(5000)
        };
        assert!(reboot.consistent());
        let mut model = RuntimeModel::for_scenario(false);
        model.publish().unwrap();
        model.calibrate().unwrap();
        model.gate().unwrap();
        model.arm().unwrap();
        for _ in 0..5000 {
            model.tick(TickClass::Idle).unwrap();
        }
        model.stop().unwrap();
        model.finish(reboot).unwrap();
    }
    #[test]
    fn evidence_mutations_rejected() {
        let good = clean_evidence(200);
        assert!(good.is_clean());
        let mutations = [
            RuntimeEvidence { eois: 199, ..good },
            RuntimeEvidence {
                spurious: 1,
                ..good
            },
            RuntimeEvidence {
                dispatcher_ticks: 1,
                ..good
            },
            RuntimeEvidence {
                irq_ticks: 1,
                ..good
            },
            RuntimeEvidence {
                kernel_worker_ticks: good.kernel_worker_ticks + 1,
                ..good
            },
            RuntimeEvidence {
                preempt_min: 3,
                ..good
            },
            RuntimeEvidence { exits: 4, ..good },
            RuntimeEvidence { wakes: 8, ..good },
            RuntimeEvidence {
                yields: YIELDS_TOTAL - 1,
                dispatches: good.dispatches - 1,
                ..good
            },
            RuntimeEvidence {
                buddy_delta_frames: BUDDY_DELTA_FRAMES - 1,
                ..good
            },
            RuntimeEvidence {
                ticks: TICK_CAP,
                eois: TICK_CAP,
                isr_evidence: TICK_CAP,
                kernel_worker_ticks: TICK_CAP - 30,
                ..good
            },
            RuntimeEvidence {
                deferred_preemptions: good.preemptions + 1,
                ..good
            },
            RuntimeEvidence {
                init_preemptions: 3,
                user_preempt_ticks: 3,
                kernel_worker_ticks: good.kernel_worker_ticks + 7,
                init_dispatches: 3
                    + INIT_YIELDS
                    + INIT_SLEEPS
                    + (INIT_SYSCALLS_TOTAL - INIT_YIELDS - INIT_SLEEPS - 1)
                    + 1,
                ..good
            },
            RuntimeEvidence {
                init_sleep_observed: INIT_SLEEP_REQUESTED - 1,
                ..good
            },
            RuntimeEvidence {
                svc_restarts: 2,
                ..good
            },
            RuntimeEvidence {
                svc_failed: 0,
                ..good
            },
            RuntimeEvidence { op_cmds: 5, ..good },
            RuntimeEvidence {
                power_shutdown: 0,
                ..good
            },
            RuntimeEvidence {
                power_reboot: 1,
                ..good
            },
            RuntimeEvidence {
                init_exit_code: 1,
                ..good
            },
            RuntimeEvidence {
                init_faults: 1,
                ..good
            },
            RuntimeEvidence {
                init_write_efault: 0,
                ..good
            },
            RuntimeEvidence {
                resumes: RESUMES_PLUS_WAIT_BLOCKS - 1,
                dispatches: good.dispatches - 1,
                ..good
            },
        ];
        for evidence in mutations {
            assert!(!evidence.is_clean(), "{evidence:?}");
        }
        // Deferred preemption inside the identity still passes:
        // it consumed no tick of its own (worker expiry ticks
        // are kernel_worker class either way).
        let deferred = RuntimeEvidence {
            deferred_preemptions: 2,
            ..good
        };
        assert!(deferred.is_clean());
        // Idle ticks are classified, not floored.
        let idle = RuntimeEvidence {
            idle_ticks: 5,
            kernel_worker_ticks: good.kernel_worker_ticks - 5,
            ..good
        };
        assert!(idle.is_clean());
    }

    fn operational_evidence(ticks: u64) -> RuntimeEvidence {
        // Zero workers: yields/sleeps are init's alone, exits
        // are init plus reaped children, no kernel-worker
        // ticks, operational Buddy delta.
        let mut evidence = clean_evidence(ticks);
        evidence.workers = OPERATIONAL_WORKERS;
        evidence.validation = false;
        evidence.kernel_worker_ticks = 0;
        evidence.idle_ticks = ticks - 30;
        evidence.yields = INIT_YIELDS;
        evidence.sleeps = INIT_SLEEPS;
        evidence.wakes = INIT_SLEEPS;
        // SVC-01: oksvc's period sleep is one extra
        // switch beyond the live-entity sleep sum.
        evidence.sleep_switches = INIT_SLEEPS + 1;
        evidence.sleep_requested = INIT_SLEEP_REQUESTED;
        evidence.sleep_observed = INIT_SLEEP_REQUESTED;
        evidence.exits = EXITS_TOTAL - WORKERS;
        evidence.dispatches -= 44;
        evidence.buddy_delta_frames = OPERATIONAL_BUDDY_DELTA_FRAMES;
        evidence
    }

    #[test]
    fn operational_ticks_are_unbounded() {
        let mut model = RuntimeModel::for_scenario(false);
        assert_eq!(model.workers(), 0);
        model.publish().unwrap();
        model.calibrate().unwrap();
        model.gate().unwrap();
        model.arm().unwrap();
        for _ in 0..TICK_CAP * 4 {
            model.tick(TickClass::Idle).unwrap();
        }
        assert_eq!(model.ticks(), TICK_CAP * 4);
        model.stop().unwrap();
        model.finish(operational_evidence(TICK_CAP * 4)).unwrap();
        assert_eq!(model.state(), RuntimeState::TerminalClean);
    }

    #[test]
    fn operational_evidence_rejects_worker_geometry() {
        let good = operational_evidence(5000);
        assert!(good.consistent());
        assert!(!good.is_clean(), "exact totals are validation-only");
        // A validation-shaped record cannot pass as operational
        // and vice versa.
        assert!(!RuntimeEvidence {
            workers: WORKERS,
            ..good
        }
        .consistent());
        assert!(!RuntimeEvidence {
            kernel_worker_ticks: 1,
            idle_ticks: good.idle_ticks - 1,
            ..good
        }
        .consistent());
        assert!(!RuntimeEvidence {
            buddy_delta_frames: BUDDY_DELTA_FRAMES,
            ..good
        }
        .consistent());
        let mut model = RuntimeModel::for_scenario(false);
        model.publish().unwrap();
        model.calibrate().unwrap();
        model.gate().unwrap();
        model.arm().unwrap();
        for _ in 0..100 {
            model.tick(TickClass::Idle).unwrap();
        }
        model.stop().unwrap();
        assert!(model.finish(clean_evidence(100)).is_err());
    }

    #[test]
    fn progress_watchdog_bounds_wedges_not_idle() {
        let mut watchdog = OperationalWatchdog::new();
        // Legitimate external idle for far beyond the window.
        for now in (0..PROGRESS_WINDOW_TICKS * 10).step_by(997) {
            assert!(watchdog.observe(now, 42, true));
        }
        // Progress re-arms even without external idle.
        let base = PROGRESS_WINDOW_TICKS * 10;
        assert!(watchdog.observe(base, 43, false));
        assert!(watchdog.observe(base + PROGRESS_WINDOW_TICKS - 1, 43, false));
        // No progress and no external wait: wedge at window.
        assert!(!watchdog.observe(base + PROGRESS_WINDOW_TICKS, 43, false));
        // A late command (progress) recovers the observation.
        assert!(watchdog.observe(base + PROGRESS_WINDOW_TICKS + 1, 44, false));
    }

    #[test]
    fn io_deadlines_differ_and_beat_progress_window() {
        assert!(IO_WRITE_DEADLINE_TICKS < IO_FLUSH_DEADLINE_TICKS);
        assert_eq!(IO_FLUSH_DEADLINE_TICKS, IO_STOP_FLUSH_DEADLINE_TICKS);
        for class in [
            IoClass::StoreWrite,
            IoClass::StoreFlush,
            IoClass::StoreStopFlush,
        ] {
            assert!(class.deadline_ticks() < PROGRESS_WINDOW_TICKS);
            // Far beyond any demo I/O phase, and beyond the
            // validation cap, which stays the tighter bound
            // there: no false trip in validation.
            assert!(class.deadline_ticks() > TICK_CAP);
        }
        assert_eq!(IoClass::StoreWrite.timeout_class(), "store-write-timeout");
        assert_eq!(IoClass::StoreFlush.timeout_class(), "store-flush-timeout");
        assert_eq!(
            IoClass::StoreStopFlush.timeout_class(),
            "store-stop-flush-timeout"
        );
    }

    #[test]
    fn io_overdue_detected_while_dispatch_progress_continues() {
        // The PERF-04 gap: dispatches keep progressing, so
        // the progress watchdog stays armed and happy,
        // while the storage write stalls past its deadline.
        let mut watchdog = OperationalWatchdog::new();
        let mut io = IoTracker::new();
        io.begin(IoClass::StoreWrite, 100);
        let mut progress = 0;
        for now in (100..100 + IO_WRITE_DEADLINE_TICKS).step_by(64) {
            progress += 1;
            assert!(watchdog.observe(now, progress, false));
            assert_eq!(io.overdue(now), None);
        }
        let now = 100 + IO_WRITE_DEADLINE_TICKS;
        progress += 1;
        assert!(watchdog.observe(now, progress, false));
        assert_eq!(
            io.overdue(now),
            Some((IoClass::StoreWrite, IO_WRITE_DEADLINE_TICKS, 2048))
        );
        io.note_timeout();
        assert_eq!(io.timeouts(), 1);
    }

    #[test]
    fn io_complete_before_deadline_records_last_success() {
        let mut io = IoTracker::new();
        assert_eq!(io.complete(10), None);
        assert_eq!(io.last_success_any_tick(), 0);
        io.begin(IoClass::StoreWrite, 100);
        assert_eq!(io.pending_class(), Some(IoClass::StoreWrite));
        assert_eq!(io.complete(112), Some(12));
        assert_eq!(io.pending_class(), None);
        assert_eq!(io.overdue(100_000), None);
        assert_eq!(io.last_success_tick(IoClass::StoreWrite), 112);
        assert_eq!(io.completed(IoClass::StoreWrite), 1);
        // Write -> flush transition re-begins as StoreFlush
        // with the longer deadline.
        io.begin(IoClass::StoreFlush, 112);
        assert_eq!(io.overdue(112 + IO_WRITE_DEADLINE_TICKS), None);
        assert_eq!(io.complete(140), Some(28));
        assert_eq!(io.last_success_tick(IoClass::StoreFlush), 140);
        assert_eq!(io.last_success_any_tick(), 140);
        io.begin(IoClass::StoreStopFlush, 500);
        assert_eq!(io.complete(510), Some(10));
        assert_eq!(io.completed(IoClass::StoreStopFlush), 1);
        assert_eq!(io.timeouts(), 0);
    }

    #[test]
    fn phase_budgets_sum_within_tick_cap() {
        let total: u64 = PHASE_BUDGETS.iter().map(|(_, budget)| budget).sum();
        assert!(total <= TICK_CAP);
        assert_eq!(total, TICK_CAP);
        for (phase, budget) in PHASE_BUDGETS {
            assert_eq!(phase.budget_ticks(), budget);
        }
    }

    #[test]
    fn phase_tracker_segments_over_budget_and_net_wait() {
        let mut phases = PhaseTracker::new();
        assert_eq!(phases.last_phase(), None);
        assert!(phases.mark(Phase::ConsoleReady, 429));
        // First occurrence only.
        assert!(!phases.mark(Phase::ConsoleReady, 500));
        assert_eq!(phases.tick(Phase::ConsoleReady), 429);
        assert_eq!(phases.duration(Phase::ConsoleReady), 429);
        assert!(!phases.over_budget(Phase::ConsoleReady));
        assert!(phases.mark(Phase::NetFirstRx, 700));
        assert_eq!(phases.duration(Phase::NetFirstRx), 271);
        // Over-budget is flagged, never a failure.
        assert!(phases.over_budget(Phase::NetFirstRx));
        assert_eq!(phases.last_phase(), Some(Phase::NetFirstRx));
        assert_eq!(phases.last_phase_tick(), 700);
        assert!(!phases.seen(Phase::StoreWriteComplete));
        assert_eq!(phases.tick(Phase::StoreWriteComplete), 0);
        phases.add_net_wait(120);
        phases.add_net_wait(80);
        assert_eq!(phases.net_wait_ticks(), 200);
        assert_eq!(phases.kernel_ticks(680), 480);
        assert_eq!(phases.kernel_ticks(100), 0);
    }

    #[test]
    fn finish_requires_stop_and_matching_ticks() {
        let mut model = live_model(200);
        assert_eq!(
            model.finish(clean_evidence(200)),
            Err(RuntimeError::IllegalTransition)
        );
        let mut model = live_model(200);
        model.stop().unwrap();
        assert_eq!(
            model.finish(clean_evidence(199)),
            Err(RuntimeError::Accounting)
        );
        assert_eq!(model.state(), RuntimeState::Fail);
    }
}
