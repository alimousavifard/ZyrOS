// SPDX-License-Identifier: MIT OR Apache-2.0
//! Scheduler policy and KH-02 lock discipline core (KS-01b, ADR-077).
//!
//! Pure policy state machine plus the guest execution engine. The
//! state machine is host-testable without pointers: a bounded FIFO
//! run queue (ring buffer inside the table, no allocation), quantum
//! of [`QUANTUM_TICKS`] ticks with reset-on-dispatch, voluntary
//! yield, sleep-until-tick with level-triggered exactly-once wake,
//! the boot context as idle, and an IRQ-save lock model (save IF,
//! clear IF, depth counter) guarding heap use. KS-01a (`sched.rs`)
//! proved the preemption mechanism and stays frozen as evidence;
//! this module is the separate policy profile, mirroring how the
//! periodic and scheduler transaction probes are separate modules.
//!
//! IF discipline: workers run with IF=1 (schedpol trampoline
//! `sti`); handler, schedule and switch run with IF=0 (interrupt
//! gate); yield/sleep/exit clear IF before any state change; the
//! idle boot context waits with the architected `sti; hlt` pair.
//! The lock is single-BSP IF discipline plus depth assertion, not
//! an SMP spinlock, and allocation in IRQ context is forbidden by
//! assertion. `GlobalAlloc` remains deferred.
//!
//! GATE-02a (ADR-084) runs this same engine in normal boot: the
//! script, table, lock and worker bodies are shared verbatim; only
//! the claim source differs (production Buddy manager, retained
//! arena/stacks, guarded stack window) via `execute_production`.

/// Script workers in the policy script.
pub const WORKERS: u32 = 4;
/// Worker capacity including never-run capacity workers.
pub const CAPACITY: u32 = 8;
/// Run-queue ring capacity. Only script workers are ever queued,
/// so at most `WORKERS - 1` entries exist once one worker runs.
pub const QUEUE_CAPACITY: usize = 8;
/// Quantum in ticks. A worker is preempted only when its quantum
/// expires with another worker Ready; leftover quantum is never
/// banked across a yield or sleep (reset on dispatch).
pub const QUANTUM_TICKS: u64 = 4;
/// Minimum preemptions each script worker must observe. At
/// quantum 4 this is distinguishable from the KS-01a every-tick
/// rotation: a quantum-1 regression produces no quantum ticks.
pub const MIN_PREEMPTIONS: u64 = 4;
/// Exact work units each script worker completes in the quantum
/// phase. Reused from KS-01a sizing: about twenty-six running
/// ticks per worker, so roughly six quantum expiries per worker
/// before the yield/sleep phases, far below the tick cap.
pub const WORK_UNITS: u64 = 6_000_000;
/// Exact voluntary yields per script worker.
pub const YIELDS_PER_WORKER: u64 = 8;
/// Exact sleeps (and wakes) per script worker.
pub const SLEEPS_PER_WORKER: u64 = 2;
/// Exact locked heap blocks allocated and freed per script worker.
pub const HEAP_BLOCKS_PER_WORKER: u64 = 16;
/// Tick cap: the handler stops the timer and aborts at this tick.
pub const TICK_CAP: u64 = 512;
/// Boot context id. Boot is also the idle context; it is never
/// queued.
pub const BOOT_ID: u32 = 0;
/// Sacrificial guard victim id (CR3-02, ADR-079). Only queued when
/// the table's victim mode is enabled by the `cr3-scheduler`
/// engine; in the KS-01b profile worker 5 stays a never-run
/// capacity worker and every identity is unchanged.
pub const VICTIM_ID: u32 = 5;

/// Staggered sleep duration for a script worker: 4, 8, 12, 16
/// ticks for workers 1..=4.
pub const fn sleep_ticks_for(id: u32) -> u64 {
    4 * id as u64
}

/// Heap block payload bytes for a script worker: a distinct size
/// class per worker (64, 128, 256, 512).
pub const fn heap_block_bytes(id: u32) -> usize {
    64usize << (id - 1)
}

/// Scheduler lifecycle states. Discriminants 0..=5 mirror
/// `thread.rs`; `Blocked` extends the set for sleep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum SchedState {
    New = 0,
    Ready = 1,
    Running = 2,
    Exited = 3,
    Reaped = 4,
    Retained = 5,
    Blocked = 6,
    /// Killed by the authorized guard fault (CR3-02). Never resumed.
    Killed = 7,
}

impl SchedState {
    pub const fn as_u32(self) -> u32 {
        self as u32
    }
}

/// Why a scheduler operation was rejected. Fail-closed: table state
/// is unchanged when an error is returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchedError {
    Capacity,
    UnknownThread,
    IllegalTransition,
    Queue,
    Lock,
    IrqAlloc,
    InvalidSleep,
}

/// Classification of one claimed tick. Every tick is exactly one
/// of these, so `ticks == preempt_ticks + quantum_ticks +
/// solo_ticks + idle_ticks + stop_ticks` where preempt ticks equal
/// the preemption count minus deferred preemptions (which happen
/// at lock unlock, not on a tick).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickAction {
    /// Quantum not yet expired; the Running worker continues.
    Quantum { id: u32 },
    /// Quantum expired with a Ready worker queued; switch.
    Preempt { from: u32, to: u32 },
    /// Quantum expired but the queue is empty; quantum resets and
    /// the only runnable worker continues without a switch.
    Solo { id: u32 },
    /// Tick delivered to the idle boot context. Due sleepers wake;
    /// `dispatch` is the queue head switched to, if any.
    Idle { woke: u32, dispatch: Option<u32> },
    /// Tick-cap stop tick. `id` is the retained Running worker, or
    /// boot when the cap tick arrived while idle.
    Stop { id: u32 },
}

/// Result of a voluntary yield or sleep switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchAction {
    /// Switch directly to the queue head.
    To { from: u32, to: u32 },
    /// Queue empty; switch to the boot context, which then
    /// dispatches, idles, or closes.
    ToBoot { from: u32 },
}

/// What the boot context should do next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootAction {
    /// Dispatch the queue head (initial dispatch or after an exit
    /// with a worker Ready).
    Dispatch { id: u32 },
    /// Nothing runnable but sleepers are blocked: idle-wait.
    Idle,
    /// Every script worker has exited: run closure.
    Complete,
}

/// KH-02 IRQ-save lock model. Single-BSP discipline: acquiring
/// saves the caller's IF state and clears IF, so no tick can
/// deliver inside the critical section; releasing restores the
/// exact saved IF. The depth counter makes nesting and
/// unlock-without-lock checkable, and the `in_irq` flag makes
/// allocation in IRQ context a classed rejection. This is not a
/// contended SMP spinlock and claims no atomicity beyond IF.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IrqLock {
    depth: u32,
    max_depth: u32,
    acquisitions: u64,
    releases: u64,
    in_irq: bool,
    irq_alloc_rejected: u64,
}

impl IrqLock {
    pub const fn new() -> Self {
        Self {
            depth: 0,
            max_depth: 0,
            acquisitions: 0,
            releases: 0,
            in_irq: false,
            irq_alloc_rejected: 0,
        }
    }

    pub fn depth(&self) -> u32 {
        self.depth
    }

    pub fn max_depth(&self) -> u32 {
        self.max_depth
    }

    pub fn acquisitions(&self) -> u64 {
        self.acquisitions
    }

    pub fn releases(&self) -> u64 {
        self.releases
    }

    #[allow(dead_code)]
    pub fn in_irq(&self) -> bool {
        self.in_irq
    }

    #[allow(dead_code)]
    pub fn irq_alloc_rejected(&self) -> u64 {
        self.irq_alloc_rejected
    }

    pub fn set_in_irq(&mut self, in_irq: bool) {
        self.in_irq = in_irq;
    }

    /// Acquire: returns the saved IF state the caller must hand
    /// back to `release`. Locking in IRQ context is rejected.
    pub fn acquire(&mut self, if_enabled: bool) -> Result<bool, SchedError> {
        if self.in_irq {
            self.irq_alloc_rejected += 1;
            return Err(SchedError::IrqAlloc);
        }
        self.depth += 1;
        self.max_depth = self.max_depth.max(self.depth);
        self.acquisitions += 1;
        Ok(if_enabled)
    }

    /// Release: returns the IF state to restore, exactly the saved
    /// value. Releasing at depth zero is rejected and changes
    /// nothing; depth never goes negative.
    pub fn release(&mut self, saved_if: bool) -> Result<bool, SchedError> {
        if self.depth == 0 {
            return Err(SchedError::Lock);
        }
        self.depth -= 1;
        self.releases += 1;
        Ok(saved_if)
    }

    /// Heap entry assertion: allocation or free in IRQ context is
    /// forbidden, and heap use outside the lock is a lock error.
    pub fn check_heap_entry(&mut self) -> Result<(), SchedError> {
        if self.in_irq {
            self.irq_alloc_rejected += 1;
            return Err(SchedError::IrqAlloc);
        }
        if self.depth == 0 {
            return Err(SchedError::Lock);
        }
        Ok(())
    }

    /// Switch assertion: the lock is never held across a switch.
    pub fn check_switch(&self) -> Result<(), SchedError> {
        if self.depth != 0 {
            return Err(SchedError::Lock);
        }
        Ok(())
    }
}

/// Bounded FIFO run queue: fixed ring of worker ids inside the
/// table. No allocation and no links through TCBs, so queue and
/// TCB states cross-check each other in `validate`.
#[derive(Clone, Copy, Debug)]
struct RunQueue {
    ring: [u8; QUEUE_CAPACITY],
    head: usize,
    len: usize,
    max_len: usize,
}

impl RunQueue {
    const fn new() -> Self {
        Self {
            ring: [0; QUEUE_CAPACITY],
            head: 0,
            len: 0,
            max_len: 0,
        }
    }

    fn contains(&self, id: u32) -> bool {
        (0..self.len).any(|offset| self.ring[(self.head + offset) % QUEUE_CAPACITY] as u32 == id)
    }

    fn enqueue(&mut self, id: u32) -> Result<(), SchedError> {
        if id == BOOT_ID || id > VICTIM_ID || self.len >= QUEUE_CAPACITY || self.contains(id) {
            return Err(SchedError::Queue);
        }
        let tail = (self.head + self.len) % QUEUE_CAPACITY;
        self.ring[tail] = id as u8;
        self.len += 1;
        Ok(())
    }

    fn dequeue(&mut self) -> Option<u32> {
        if self.len == 0 {
            return None;
        }
        let id = self.ring[self.head] as u32;
        self.ring[self.head] = 0;
        self.head = (self.head + 1) % QUEUE_CAPACITY;
        self.len -= 1;
        Some(id)
    }
}

/// Policy scheduler table: boot/idle context plus up to
/// [`CAPACITY`] workers, of which the first [`WORKERS`] run the
/// script. Capacity workers hold heap TCBs without stacks, are
/// created `New`, are never queued, and are reaped never-run
/// (KS-01a deviation inherited). Exactly one context is Running.
#[derive(Clone, Debug)]
pub struct SchedTable {
    states: [SchedState; CAPACITY as usize + 1],
    queue: RunQueue,
    quantum_used: [u64; CAPACITY as usize + 1],
    preemptions: [u64; CAPACITY as usize + 1],
    yields: [u64; CAPACITY as usize + 1],
    sleeps: [u64; CAPACITY as usize + 1],
    wakes: [u64; CAPACITY as usize + 1],
    runs: [u64; CAPACITY as usize + 1],
    wake_tick: [u64; CAPACITY as usize + 1],
    sleep_start: [u64; CAPACITY as usize + 1],
    sleep_requested: [u64; CAPACITY as usize + 1],
    created: usize,
    current: u32,
    need_resched: bool,
    lock: IrqLock,
    switches: u64,
    preempt_total: u64,
    deferred_preemptions: u64,
    quantum_ticks: u64,
    solo_ticks: u64,
    idle_ticks: u64,
    stop_ticks: u64,
    stop_switches: u64,
    yield_total: u64,
    yield_to_boot: u64,
    sleep_switches: u64,
    sleep_to_boot: u64,
    exits: u64,
    kills: u64,
    victim_enabled: bool,
    boot_dispatches: u64,
    idle_dispatches: u64,
    idle_entries: u64,
    first_runs: u64,
    wake_sequence: u64,
    sleep_min_slack: u64,
    sleep_max_slack: u64,
}

impl Default for SchedTable {
    fn default() -> Self {
        Self::new()
    }
}

impl SchedTable {
    pub const fn new() -> Self {
        let mut states = [SchedState::Reaped; CAPACITY as usize + 1];
        states[BOOT_ID as usize] = SchedState::Running;
        Self {
            states,
            queue: RunQueue::new(),
            quantum_used: [0; CAPACITY as usize + 1],
            preemptions: [0; CAPACITY as usize + 1],
            yields: [0; CAPACITY as usize + 1],
            sleeps: [0; CAPACITY as usize + 1],
            wakes: [0; CAPACITY as usize + 1],
            runs: [0; CAPACITY as usize + 1],
            wake_tick: [0; CAPACITY as usize + 1],
            sleep_start: [0; CAPACITY as usize + 1],
            sleep_requested: [0; CAPACITY as usize + 1],
            created: 0,
            current: BOOT_ID,
            need_resched: false,
            lock: IrqLock::new(),
            switches: 0,
            preempt_total: 0,
            deferred_preemptions: 0,
            quantum_ticks: 0,
            solo_ticks: 0,
            idle_ticks: 0,
            stop_ticks: 0,
            stop_switches: 0,
            yield_total: 0,
            yield_to_boot: 0,
            sleep_switches: 0,
            sleep_to_boot: 0,
            exits: 0,
            kills: 0,
            victim_enabled: false,
            boot_dispatches: 0,
            idle_dispatches: 0,
            idle_entries: 0,
            first_runs: 0,
            wake_sequence: 0,
            sleep_min_slack: u64::MAX,
            sleep_max_slack: 0,
        }
    }

    #[allow(dead_code)]
    pub fn created(&self) -> usize {
        self.created
    }

    pub fn current(&self) -> u32 {
        self.current
    }

    pub fn need_resched(&self) -> bool {
        self.need_resched
    }

    #[allow(dead_code)]
    pub fn lock(&self) -> &IrqLock {
        &self.lock
    }

    pub fn lock_mut(&mut self) -> &mut IrqLock {
        &mut self.lock
    }

    pub fn switches(&self) -> u64 {
        self.switches
    }

    pub fn preempt_total(&self) -> u64 {
        self.preempt_total
    }

    pub fn deferred_preemptions(&self) -> u64 {
        self.deferred_preemptions
    }

    pub fn quantum_ticks(&self) -> u64 {
        self.quantum_ticks
    }

    pub fn solo_ticks(&self) -> u64 {
        self.solo_ticks
    }

    pub fn idle_ticks(&self) -> u64 {
        self.idle_ticks
    }

    pub fn stop_ticks(&self) -> u64 {
        self.stop_ticks
    }

    pub fn yield_total(&self) -> u64 {
        self.yield_total
    }

    pub fn yield_to_boot(&self) -> u64 {
        self.yield_to_boot
    }

    pub fn sleep_switches(&self) -> u64 {
        self.sleep_switches
    }

    #[allow(dead_code)]
    pub fn sleep_to_boot(&self) -> u64 {
        self.sleep_to_boot
    }

    pub fn exits(&self) -> u64 {
        self.exits
    }

    pub fn kills(&self) -> u64 {
        self.kills
    }

    #[allow(dead_code)]
    pub fn victim_enabled(&self) -> bool {
        self.victim_enabled
    }

    /// Enable the CR3-02 sacrificial victim before any worker is
    /// created. Worker [`VICTIM_ID`] then enters Ready at the FIFO
    /// tail instead of staying a never-run capacity worker.
    pub fn enable_victim(&mut self) -> Result<(), SchedError> {
        if self.created != 0 || self.victim_enabled {
            return Err(SchedError::IllegalTransition);
        }
        self.victim_enabled = true;
        Ok(())
    }

    pub fn boot_dispatches(&self) -> u64 {
        self.boot_dispatches
    }

    pub fn idle_dispatches(&self) -> u64 {
        self.idle_dispatches
    }

    pub fn idle_entries(&self) -> u64 {
        self.idle_entries
    }

    pub fn first_runs(&self) -> u64 {
        self.first_runs
    }

    pub fn wake_sequence(&self) -> u64 {
        self.wake_sequence
    }

    /// Minimum observed sleep duration minus the requested
    /// duration. Level-triggered wake can only lengthen a sleep,
    /// so this is never negative in a correct run; `u64::MAX`
    /// before the first wake.
    pub fn sleep_min_slack(&self) -> u64 {
        self.sleep_min_slack
    }

    pub fn sleep_max_slack(&self) -> u64 {
        self.sleep_max_slack
    }

    pub fn queue_len(&self) -> usize {
        self.queue.len
    }

    pub fn queue_max_len(&self) -> usize {
        self.queue.max_len
    }

    pub fn state(&self, id: u32) -> Option<SchedState> {
        if id == BOOT_ID || (id as usize) <= self.created {
            Some(self.states[id as usize])
        } else {
            None
        }
    }

    pub fn preempt_count(&self, id: u32) -> u64 {
        self.preemptions.get(id as usize).copied().unwrap_or(0)
    }

    pub fn yield_count(&self, id: u32) -> u64 {
        self.yields.get(id as usize).copied().unwrap_or(0)
    }

    pub fn sleep_count(&self, id: u32) -> u64 {
        self.sleeps.get(id as usize).copied().unwrap_or(0)
    }

    pub fn wake_count(&self, id: u32) -> u64 {
        self.wakes.get(id as usize).copied().unwrap_or(0)
    }

    pub fn run_count(&self, id: u32) -> u64 {
        self.runs.get(id as usize).copied().unwrap_or(0)
    }

    #[allow(dead_code)]
    pub fn quantum_used(&self, id: u32) -> u64 {
        self.quantum_used.get(id as usize).copied().unwrap_or(0)
    }

    #[allow(dead_code)]
    pub fn wake_tick(&self, id: u32) -> u64 {
        self.wake_tick.get(id as usize).copied().unwrap_or(0)
    }

    /// Script workers not yet exited (Ready, Running or Blocked).
    #[allow(dead_code)]
    pub fn live_count(&self) -> u32 {
        (1..=WORKERS)
            .filter(|&id| {
                matches!(
                    self.states[id as usize],
                    SchedState::Ready | SchedState::Running | SchedState::Blocked
                )
            })
            .count() as u32
    }

    pub fn blocked_count(&self) -> u32 {
        (1..=WORKERS)
            .filter(|&id| self.states[id as usize] == SchedState::Blocked)
            .count() as u32
    }

    pub fn all_script_exited(&self) -> bool {
        (1..=WORKERS).all(|id| self.states[id as usize] == SchedState::Exited)
    }

    pub fn all_reaped(&self) -> bool {
        (1..=self.created).all(|id| self.states[id] == SchedState::Reaped)
    }

    /// Queue and state invariants, checked by the guest before
    /// every switch and by the host model after transitions:
    /// queue length equals the Ready worker count, no duplicates,
    /// boot is never queued, every queued worker is Ready, and
    /// exactly the current context is Running.
    pub fn validate(&self) -> bool {
        if self.queue.len > QUEUE_CAPACITY || self.queue.contains(BOOT_ID) {
            return false;
        }
        let ready = (1..=CAPACITY)
            .filter(|&id| self.states[id as usize] == SchedState::Ready)
            .count();
        if ready != self.queue.len {
            return false;
        }
        for offset in 0..self.queue.len {
            let id = self.queue.ring[(self.queue.head + offset) % QUEUE_CAPACITY] as u32;
            if id == BOOT_ID
                || id > VICTIM_ID
                || self.states[id as usize] != SchedState::Ready
                || (offset + 1..self.queue.len).any(|later| {
                    self.queue.ring[(self.queue.head + later) % QUEUE_CAPACITY] as u32 == id
                })
            {
                return false;
            }
        }
        if self.states[self.current as usize] != SchedState::Running {
            return false;
        }
        (0..=CAPACITY)
            .all(|id| id == self.current || self.states[id as usize] != SchedState::Running)
    }

    /// Record the queue length at a schedule point. Transient
    /// lengths inside a transition (the initial queue, or a
    /// coalesced tick waking every sleeper before the idle
    /// dispatch) are not schedule points; with one worker
    /// Running the recorded maximum is at most `WORKERS - 1`,
    /// which is the bound that catches a duplicate enqueue.
    fn note_queue(&mut self) {
        self.queue.max_len = self.queue.max_len.max(self.queue.len);
    }

    /// Create a worker. Script workers enter Ready and are
    /// enqueued in creation order; capacity workers stay New and
    /// are never queued.
    pub fn create(&mut self) -> Result<u32, SchedError> {
        if self.created >= CAPACITY as usize {
            return Err(SchedError::Capacity);
        }
        let id = self.created as u32 + 1;
        if id <= WORKERS || (self.victim_enabled && id == VICTIM_ID) {
            self.states[id as usize] = SchedState::Ready;
            self.queue.enqueue(id)?;
        } else {
            self.states[id as usize] = SchedState::New;
        }
        self.created += 1;
        Ok(id)
    }

    /// Dispatch the queue head as Running. Shared by every switch
    /// cause; resets the incoming worker's quantum so leftover
    /// quantum is never banked across a yield or sleep.
    fn dispatch_head(&mut self) -> Option<u32> {
        let id = self.queue.dequeue()?;
        if self.runs[id as usize] == 0 {
            self.first_runs += 1;
        }
        self.states[id as usize] = SchedState::Running;
        self.current = id;
        self.quantum_used[id as usize] = 0;
        self.runs[id as usize] += 1;
        self.switches += 1;
        self.need_resched = false;
        Some(id)
    }

    /// Boot decides its next action. Dispatching from boot without
    /// an idle wait is a boot dispatch; an empty queue with
    /// blocked sleepers is an idle entry; all exited is closure.
    pub fn boot_action(&mut self) -> Result<BootAction, SchedError> {
        if self.current != BOOT_ID {
            return Err(SchedError::IllegalTransition);
        }
        self.lock.check_switch()?;
        if self.queue.len > 0 {
            self.states[BOOT_ID as usize] = SchedState::Ready;
            let id = self.dispatch_head().ok_or(SchedError::Queue)?;
            self.boot_dispatches += 1;
            self.note_queue();
            return Ok(BootAction::Dispatch { id });
        }
        if self.all_script_exited()
            && (!self.victim_enabled || self.states[VICTIM_ID as usize] == SchedState::Killed)
        {
            return Ok(BootAction::Complete);
        }
        if self.blocked_count() > 0 {
            self.idle_entries += 1;
            return Ok(BootAction::Idle);
        }
        Err(SchedError::IllegalTransition)
    }

    /// Wake every Blocked worker whose deadline has passed, in
    /// worker-id order, enqueuing each at the tail. The condition
    /// is a level (`wake_tick <= now`) re-evaluated on every tick,
    /// so a deadline that passed during a host stall wakes on the
    /// next delivered tick; the state check makes wake
    /// exactly-once and spurious wake impossible by construction.
    fn wake_due(&mut self, now: u64) -> Result<u32, SchedError> {
        let mut woke = 0;
        for id in 1..=WORKERS {
            if self.states[id as usize] == SchedState::Blocked && self.wake_tick[id as usize] <= now
            {
                self.states[id as usize] = SchedState::Ready;
                self.queue.enqueue(id)?;
                self.wakes[id as usize] += 1;
                self.wake_sequence = self.wake_sequence * 10 + id as u64;
                let observed = now.saturating_sub(self.sleep_start[id as usize]);
                let slack = observed.saturating_sub(self.sleep_requested[id as usize]);
                self.sleep_min_slack = self.sleep_min_slack.min(slack);
                self.sleep_max_slack = self.sleep_max_slack.max(slack);
                woke += 1;
            }
        }
        Ok(woke)
    }

    /// One claimed tick at tick-cell value `now`, after the
    /// handler's EOI. Due sleepers wake first; then the tick is
    /// classified exactly once as idle, quantum, solo or preempt.
    pub fn on_tick(&mut self, now: u64) -> Result<TickAction, SchedError> {
        let action = self.on_tick_inner(now);
        if action.is_ok() {
            self.note_queue();
        }
        action
    }

    fn on_tick_inner(&mut self, now: u64) -> Result<TickAction, SchedError> {
        self.lock.check_switch()?;
        if self.states[self.current as usize] != SchedState::Running {
            return Err(SchedError::IllegalTransition);
        }
        self.need_resched = true;
        let woke = self.wake_due(now)?;
        if self.current == BOOT_ID {
            self.idle_ticks += 1;
            if self.queue.len > 0 {
                self.states[BOOT_ID as usize] = SchedState::Ready;
                let id = self.dispatch_head().ok_or(SchedError::Queue)?;
                self.idle_dispatches += 1;
                return Ok(TickAction::Idle {
                    woke,
                    dispatch: Some(id),
                });
            }
            return Ok(TickAction::Idle {
                woke,
                dispatch: None,
            });
        }
        let from = self.current;
        self.quantum_used[from as usize] += 1;
        if self.quantum_used[from as usize] < QUANTUM_TICKS {
            self.quantum_ticks += 1;
            return Ok(TickAction::Quantum { id: from });
        }
        if self.queue.len == 0 {
            self.solo_ticks += 1;
            self.quantum_used[from as usize] = 0;
            return Ok(TickAction::Solo { id: from });
        }
        self.states[from as usize] = SchedState::Ready;
        self.queue.enqueue(from)?;
        self.preemptions[from as usize] += 1;
        self.preempt_total += 1;
        let to = self.dispatch_head().ok_or(SchedError::Queue)?;
        Ok(TickAction::Preempt { from, to })
    }

    /// Tick-cap stop tick: the Running worker is retained and boot
    /// regains control to report the classed failure; from idle,
    /// no switch is needed. Counted as a stop tick, never as a
    /// preemption.
    pub fn on_stop_tick(&mut self) -> Result<TickAction, SchedError> {
        let id = self.current;
        if self.states[id as usize] != SchedState::Running {
            return Err(SchedError::IllegalTransition);
        }
        self.stop_ticks += 1;
        self.need_resched = false;
        if id != BOOT_ID {
            self.states[id as usize] = SchedState::Retained;
            self.states[BOOT_ID as usize] = SchedState::Running;
            self.current = BOOT_ID;
            self.switches += 1;
            self.stop_switches += 1;
        }
        Ok(TickAction::Stop { id })
    }

    /// Voluntary yield: the Running worker goes to the queue tail
    /// and the head is dispatched. With an empty queue the yield
    /// switches to boot, which immediately dispatches the same
    /// worker back as a boot dispatch.
    pub fn yield_current(&mut self, id: u32) -> Result<SwitchAction, SchedError> {
        let action = self.yield_inner(id);
        if action.is_ok() {
            self.note_queue();
        }
        action
    }

    fn yield_inner(&mut self, id: u32) -> Result<SwitchAction, SchedError> {
        if id == BOOT_ID
            || self.current != id
            || self.states.get(id as usize) != Some(&SchedState::Running)
        {
            return Err(SchedError::IllegalTransition);
        }
        self.lock.check_switch()?;
        self.yields[id as usize] += 1;
        self.yield_total += 1;
        self.states[id as usize] = SchedState::Ready;
        self.queue.enqueue(id)?;
        if self.queue.len == 1 {
            // Only the yielding worker is Ready: switch to boot.
            self.states[BOOT_ID as usize] = SchedState::Running;
            self.current = BOOT_ID;
            self.switches += 1;
            self.yield_to_boot += 1;
            self.need_resched = false;
            return Ok(SwitchAction::ToBoot { from: id });
        }
        let to = self.dispatch_head().ok_or(SchedError::Queue)?;
        Ok(SwitchAction::To { from: id, to })
    }

    /// Sleep until an absolute tick deadline. Duration zero is
    /// classed misuse. The deadline is computed from the tick
    /// cell read under IF=0, so it cannot race a tick increment.
    pub fn sleep_current(
        &mut self,
        id: u32,
        now: u64,
        duration: u64,
    ) -> Result<SwitchAction, SchedError> {
        let action = self.sleep_inner(id, now, duration);
        if action.is_ok() {
            self.note_queue();
        }
        action
    }

    fn sleep_inner(
        &mut self,
        id: u32,
        now: u64,
        duration: u64,
    ) -> Result<SwitchAction, SchedError> {
        if duration == 0 {
            return Err(SchedError::InvalidSleep);
        }
        if id == BOOT_ID
            || self.current != id
            || self.states.get(id as usize) != Some(&SchedState::Running)
        {
            return Err(SchedError::IllegalTransition);
        }
        self.lock.check_switch()?;
        let wake_tick = now.checked_add(duration).ok_or(SchedError::InvalidSleep)?;
        self.states[id as usize] = SchedState::Blocked;
        self.wake_tick[id as usize] = wake_tick;
        self.sleep_start[id as usize] = now;
        self.sleep_requested[id as usize] = duration;
        self.sleeps[id as usize] += 1;
        self.sleep_switches += 1;
        if self.queue.len == 0 {
            self.states[BOOT_ID as usize] = SchedState::Running;
            self.current = BOOT_ID;
            self.switches += 1;
            self.sleep_to_boot += 1;
            self.need_resched = false;
            return Ok(SwitchAction::ToBoot { from: id });
        }
        let to = self.dispatch_head().ok_or(SchedError::Queue)?;
        Ok(SwitchAction::To { from: id, to })
    }

    /// Deferred preemption check at lock unlock: if need-resched
    /// is pending, the Running worker's quantum has expired and a
    /// worker is Ready, preempt now instead of waiting for the
    /// next tick. Counted inside preemptions, and separately as a
    /// subset, so every switch is still classified exactly once.
    /// With IF clear inside the lock a tick cannot deliver there,
    /// so in the guest this normally finds the handler has already
    /// acted at the expiry tick; the host model proves the path.
    pub fn deferred_preempt(&mut self) -> Option<(u32, u32)> {
        let from = self.current;
        if from == BOOT_ID
            || !self.need_resched
            || self.quantum_used[from as usize] < QUANTUM_TICKS
            || self.queue.len == 0
            || self.lock.check_switch().is_err()
        {
            return None;
        }
        self.states[from as usize] = SchedState::Ready;
        self.queue.enqueue(from).ok()?;
        self.preemptions[from as usize] += 1;
        self.preempt_total += 1;
        self.deferred_preemptions += 1;
        let to = self.dispatch_head()?;
        Some((from, to))
    }

    /// Running worker exits to boot; never resumed, never queued.
    pub fn exit_current(&mut self, id: u32) -> Result<(), SchedError> {
        if id == BOOT_ID
            || self.current != id
            || self.states.get(id as usize) != Some(&SchedState::Running)
        {
            return Err(SchedError::IllegalTransition);
        }
        self.lock.check_switch()?;
        self.states[id as usize] = SchedState::Exited;
        self.states[BOOT_ID as usize] = SchedState::Running;
        self.current = BOOT_ID;
        self.exits += 1;
        self.switches += 1;
        self.need_resched = false;
        Ok(())
    }

    /// Running victim is killed by the authorized guard fault
    /// (CR3-02): Running -> Killed, control returns to boot, the
    /// queue is untouched and the victim is never resumed. Mirrors
    /// `exit_current` accounting with its own counter so the switch
    /// identity stays exact. Only the victim may be killed, and
    /// only in victim mode.
    pub fn kill_current(&mut self, id: u32) -> Result<(), SchedError> {
        if !self.victim_enabled
            || id != VICTIM_ID
            || self.current != id
            || self.states.get(id as usize) != Some(&SchedState::Running)
        {
            return Err(SchedError::IllegalTransition);
        }
        self.lock.check_switch()?;
        self.states[id as usize] = SchedState::Killed;
        self.states[BOOT_ID as usize] = SchedState::Running;
        self.current = BOOT_ID;
        self.kills += 1;
        self.switches += 1;
        self.need_resched = false;
        Ok(())
    }

    /// Boot reaps an Exited worker, a Killed victim, or a New
    /// capacity worker that never ran.
    pub fn reap(&mut self, id: u32) -> Result<(), SchedError> {
        let state = self.state(id).ok_or(SchedError::UnknownThread)?;
        if id == BOOT_ID
            || self.current != BOOT_ID
            || !matches!(
                state,
                SchedState::Exited | SchedState::Killed | SchedState::New
            )
        {
            return Err(SchedError::IllegalTransition);
        }
        self.states[id as usize] = SchedState::Reaped;
        Ok(())
    }

    /// Mark every created worker Retained on failure. Terminal.
    pub fn retain_all(&mut self) {
        for id in 1..=self.created {
            self.states[id] = SchedState::Retained;
        }
        self.states[BOOT_ID as usize] = SchedState::Retained;
        self.current = BOOT_ID;
        self.queue = RunQueue::new();
    }
}

/// Host ownership-cycle model for tick delivery, mirroring TM-01:
/// each tick is one `Armed -> InService -> Acked -> Armed` cycle,
/// the cap tick closes after its EOI, normal closure is an explicit
/// `Armed -> Closed` once the timer is stopped and masked, spurious
/// entries count and never acknowledge, and every other transition
/// retains ownership without a tick or an EOI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnerState {
    Idle,
    Armed,
    InService,
    Acked,
    Closed,
    Retained,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickOwnership {
    pub state: OwnerState,
    pub ticks: u64,
    pub eois: u64,
    pub spurious: u64,
}

impl Default for TickOwnership {
    fn default() -> Self {
        Self::new()
    }
}

impl TickOwnership {
    pub const fn new() -> Self {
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

    pub fn arm(&mut self) -> Option<()> {
        if self.state != OwnerState::Idle {
            return self.retain();
        }
        self.state = OwnerState::Armed;
        Some(())
    }

    pub fn entry(&mut self, vector: u8) -> Option<()> {
        if self.state != OwnerState::Armed
            || vector != 0x40
            || self.ticks >= TICK_CAP
            || self.eois != self.ticks
        {
            return self.retain();
        }
        self.ticks += 1;
        self.state = OwnerState::InService;
        Some(())
    }

    #[allow(dead_code)]
    pub fn spurious_entry(&mut self, vector: u8) -> Option<()> {
        if vector != 0xff
            || matches!(self.state, OwnerState::Closed | OwnerState::Retained)
            || self.spurious == u64::MAX
        {
            return self.retain();
        }
        self.spurious += 1;
        Some(())
    }

    pub fn eoi(&mut self) -> Option<()> {
        if self.state != OwnerState::InService || self.eois + 1 != self.ticks {
            return self.retain();
        }
        self.eois += 1;
        self.state = OwnerState::Acked;
        Some(())
    }

    /// Re-arm for the next period, or close after the cap tick.
    pub fn cycle(&mut self) -> Option<()> {
        if self.state != OwnerState::Acked {
            return self.retain();
        }
        if self.ticks < TICK_CAP {
            self.state = OwnerState::Armed;
            return Some(());
        }
        if self.ticks != TICK_CAP || self.eois != TICK_CAP || self.spurious != 0 {
            return self.retain();
        }
        self.state = OwnerState::Closed;
        Some(())
    }

    /// Normal closure: timer stopped and masked by boot with IF
    /// clear, every tick acknowledged exactly once, no spurious.
    pub fn close(&mut self) -> Option<()> {
        if self.state != OwnerState::Armed || self.eois != self.ticks || self.spurious != 0 {
            return self.retain();
        }
        self.state = OwnerState::Closed;
        Some(())
    }
}

#[cfg(not(test))]
mod guest {
    use core::cell::UnsafeCell;
    use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};

    use super::{
        heap_block_bytes, sleep_ticks_for, BootAction, SchedError, SchedState, SchedTable,
        SwitchAction, TickAction, BOOT_ID, CAPACITY, HEAP_BLOCKS_PER_WORKER, MIN_PREEMPTIONS,
        SLEEPS_PER_WORKER, VICTIM_ID, WORKERS, WORK_UNITS, YIELDS_PER_WORKER,
    };
    use crate::arch;
    use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
    use crate::arch::x86_64::exceptions::schedpol as gates;
    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    use crate::arch::x86_64::paging_inspect::PageTableInspector;
    use crate::arch::x86_64::serial;
    #[cfg(feature = "qemu-cr3-scheduler-test")]
    use crate::arch::x86_64::{
        activation,
        borrowed_frame::BorrowedPhysicalFrame,
        cpu::CpuInfo,
        paging_build::{DetachedPageTable, PageTableBuildError},
        paging_inspect::PageTableLeafRecord,
        pat::PatSnapshot,
    };
    #[cfg(feature = "qemu-cr3-scheduler-test")]
    use crate::cr3sched::{self, Cr3gModel};
    use crate::memory::heap::KernelHeap;
    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    use crate::memory::{
        BuddyFreeBlockSlot, BuddyZoneClass, FrameSize, MemoryRegion, MemoryRegionKind,
        MemoryZoneClassPolicy, MemoryZonePlan, PhysicalFrameAllocator, PhysicalMemoryDomain,
        PhysicalMemoryDomainOwner, VirtualAddress,
    };
    use crate::memory::{ClaimedBuddyZoneManager, MemoryRegionSource};
    #[cfg(feature = "qemu-cr3-scheduler-test")]
    use crate::memory::{PageMapping, PagePermissions, PageSize, PhysicalAddress};
    use crate::thread::{
        context_switch, initial_frame, schedpol_trampoline_address, Tcb, ThreadState,
        MIN_STACK_HEADROOM_BYTES, STACK_BYTES, STACK_CANARY_BYTES, STACK_FILL_PATTERN, STACK_ORDER,
    };

    const PAGE_BYTES: u64 = 4096;
    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    const ZONE_FRAMES: u64 = 32;
    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    const ZONE_ORDER: u8 = 5;
    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    const ZONE_BYTES: u64 = PAGE_BYTES * ZONE_FRAMES;
    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    const BUFFER_BYTES: usize = 256 * 1024;
    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    const ARENA_ORDER: u8 = 3;
    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    const ARENA_FRAMES: u64 = 1 << ARENA_ORDER;
    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    const ARENA_BYTES: usize = (ARENA_FRAMES * PAGE_BYTES) as usize;
    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    const FREE_BLOCK_SLOTS: usize = 32;
    /// Stack-bearing workers: script workers, plus the CR3-02 victim.
    const STACK_SLOTS: usize = if cfg!(feature = "qemu-cr3-scheduler-test") {
        5
    } else {
        WORKERS as usize
    };
    #[cfg(feature = "qemu-cr3-scheduler-test")]
    const APIC_WINDOW_BASE: u64 = 0xffff_fe00_0000_0000;

    // 64 KiB matches the linker script .bss alignment; the 256 KiB
    // span then always contains a 128 KiB-aligned zone window.
    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    #[repr(C, align(65536))]
    struct SchedpolMemory([u8; BUFFER_BYTES]);

    // Dedicated profile-only backing for the policy Buddy zone,
    // inherited from KS-01a: a kernel-image BSS subrange reserved
    // from the normal PMM by the KernelImage reservation, claimed
    // by a separate one-shot owner because the APIC mapping
    // lifetime does not overlap the final Buddy manager.
    // Allocation, return and accounting equality are the same
    // Buddy operations. Compiled out of every other profile.
    #[used]
    #[cfg(all(
        feature = "qemu-kernel-sched-policy-test",
        not(feature = "qemu-cr3-scheduler-test")
    ))]
    #[link_section = ".bss.zyros_kernel_schedpol"]
    static mut SCHEDPOL_MEMORY: SchedpolMemory = SchedpolMemory([0; BUFFER_BYTES]);

    // CR3-02 uses its own section so the candidate-window audit can
    // name the zone backing exactly; layout and size are identical.
    #[used]
    #[cfg(feature = "qemu-cr3-scheduler-test")]
    #[link_section = ".bss.zyros_kernel_cr3sched"]
    static mut SCHEDPOL_MEMORY: SchedpolMemory = SchedpolMemory([0; BUFFER_BYTES]);

    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    static SCHEDPOL_DOMAIN_OWNER: PhysicalMemoryDomainOwner = PhysicalMemoryDomainOwner::new();

    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    #[derive(Clone, Copy)]
    struct DedicatedRegion {
        region: MemoryRegion,
    }

    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    impl MemoryRegionSource for DedicatedRegion {
        fn region_count(&self) -> usize {
            1
        }

        fn region_at(&self, index: usize) -> Option<MemoryRegion> {
            if index == 0 {
                Some(self.region)
            } else {
                None
            }
        }
    }

    struct SyncCell<T>(UnsafeCell<T>);
    // SAFETY: single BSP; exactly one context runs at a time
    // (worker, handler/schedule with IF clear, or boot/idle), so
    // every access is serialized by the switch discipline itself.
    unsafe impl<T> Sync for SyncCell<T> {}

    static TABLE: SyncCell<SchedTable> = SyncCell(UnsafeCell::new(SchedTable::new()));
    static BOOT_TCB: SyncCell<Tcb> = SyncCell(UnsafeCell::new(Tcb::new(BOOT_ID)));
    static TCB_PTRS: SyncCell<[u64; CAPACITY as usize]> =
        SyncCell(UnsafeCell::new([0; CAPACITY as usize]));
    // The heap lives in a static so workers can reach it under the
    // KH-02 lock; its arena slice is the Buddy claim owned by
    // `execute` for exactly the engine lifetime.
    static HEAP: SyncCell<Option<KernelHeap<'static>>> = SyncCell(UnsafeCell::new(None));
    static ARENA_BASE: AtomicU64 = AtomicU64::new(0);
    static CURRENT_TCB: AtomicU64 = AtomicU64::new(0);
    static ABORT: AtomicU32 = AtomicU32::new(0);
    static WORKER_HEAP_ALLOCS: SyncCell<[u64; WORKERS as usize]> =
        SyncCell(UnsafeCell::new([0; WORKERS as usize]));
    static WORKER_HEAP_FREES: SyncCell<[u64; WORKERS as usize]> =
        SyncCell(UnsafeCell::new([0; WORKERS as usize]));
    /// Kernel-alias stack bases per stack slot. In the KS-01b profile
    /// these equal the TCB stack bases (HHDM); under CR3-02 the TCB
    /// names the candidate-only window while paint, canary and
    /// watermark access stays on the kernel alias, valid under both
    /// roots.
    static STACK_KERNEL_BASES: SyncCell<[u64; STACK_SLOTS]> =
        SyncCell(UnsafeCell::new([0; STACK_SLOTS]));

    /// CR3-02 candidate evidence carried into the engine snapshot.
    #[derive(Clone, Copy, Default)]
    struct Cr3Evidence {
        blocker_mask: u64,
        old_cr3: u64,
        candidate_cr3: u64,
        mappings_before: u64,
        mappings_after: u64,
        mappings_final: u64,
        guards_before: u64,
        guards_after: u64,
        guards_final: u64,
        used_before: u64,
        used_after: u64,
        used_final: u64,
        candidate_capacity: u64,
        apic_phys: u64,
        apic_aliases: u64,
        kill_cr2: u64,
        kill_tick: u64,
        smep_advertised: u64,
        smap_advertised: u64,
        smep_enabled: u64,
        smap_enabled: u64,
        additions_removed: u64,
        switch_back_verified: u64,
        victim_watermark: u64,
        victim_headroom: u64,
    }

    static CR3_EVIDENCE: SyncCell<Cr3Evidence> = SyncCell(UnsafeCell::new(Cr3Evidence {
        blocker_mask: 0,
        old_cr3: 0,
        candidate_cr3: 0,
        mappings_before: 0,
        mappings_after: 0,
        mappings_final: 0,
        guards_before: 0,
        guards_after: 0,
        guards_final: 0,
        used_before: 0,
        used_after: 0,
        used_final: 0,
        candidate_capacity: 0,
        apic_phys: 0,
        apic_aliases: 0,
        kill_cr2: 0,
        kill_tick: 0,
        smep_advertised: 0,
        smap_advertised: 0,
        smep_enabled: 0,
        smap_enabled: 0,
        additions_removed: 0,
        switch_back_verified: 0,
        victim_watermark: 0,
        victim_headroom: 0,
    }));

    fn cr3_evidence() -> &'static mut Cr3Evidence {
        // SAFETY: see SyncCell note; single context at a time.
        unsafe { &mut *CR3_EVIDENCE.0.get() }
    }

    fn table() -> &'static mut SchedTable {
        // SAFETY: see SyncCell note; no concurrent access is possible.
        unsafe { &mut *TABLE.0.get() }
    }

    fn boot_tcb() -> *mut Tcb {
        BOOT_TCB.0.get()
    }

    fn tcb_ptr(id: u32) -> *mut Tcb {
        // SAFETY: see SyncCell note.
        unsafe { (*TCB_PTRS.0.get())[(id - 1) as usize] as *mut Tcb }
    }

    fn current_tcb() -> *mut Tcb {
        CURRENT_TCB.load(Ordering::Relaxed) as *mut Tcb
    }

    fn heap() -> &'static mut KernelHeap<'static> {
        // SAFETY: see SyncCell note; installed by execute before
        // any worker runs and removed after the last exit.
        unsafe { (*HEAP.0.get()).as_mut().expect("heap installed") }
    }

    fn cli() {
        // SAFETY: clearing IF is always safe.
        unsafe {
            core::arch::asm!("cli", options(nomem, nostack));
        }
    }

    fn sti() {
        // SAFETY: callers restore IF only in worker code or the
        // idle wait, where a tick delivery is handled by design.
        unsafe {
            core::arch::asm!("sti", options(nomem, nostack));
        }
    }

    fn if_enabled() -> bool {
        let flags: u64;
        // SAFETY: pushfq/pop reads RFLAGS without side effects.
        unsafe {
            core::arch::asm!("pushfq", "pop {}", out(reg) flags, options(nomem));
        }
        flags & (1 << 9) != 0
    }

    /// Retained classed failure: log the snapshot, halt with IF
    /// clear, return nothing. Callable from worker, handler or
    /// boot context; the serial write is failure-only.
    fn fail(class: &str, detail: u64) -> ! {
        cli();
        let table = table();
        let snapshot = (
            table.current(),
            table.switches(),
            table.preempt_total(),
            table.quantum_ticks(),
            table.solo_ticks(),
            table.idle_ticks(),
            table.yield_total(),
            table.sleep_switches(),
            table.exits(),
            table.queue_len() as u64,
            table.lock().depth() as u64,
        );
        table.retain_all();
        #[cfg(feature = "qemu-cr3-scheduler-test")]
        serial::write_str("[CR3G-FAIL] class=");
        #[cfg(not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        )))]
        serial::write_str("[RT-FAIL] class=");
        #[cfg(feature = "qemu-unified-sched-test")]
        serial::write_str("[USCHED-FAIL] class=");
        #[cfg(all(
            not(feature = "qemu-cr3-scheduler-test"),
            not(feature = "qemu-unified-sched-test"),
            not(not(any(
                feature = "qemu-buddy-page-table-test",
                feature = "qemu-irq-entry-test",
                feature = "qemu-pm-clock-test"
            )))
        ))]
        serial::write_str("[SCHEDPOL-FAIL] class=");
        serial::write_str(class);
        for (key, value) in [
            (" detail=", detail),
            (" current=", snapshot.0 as u64),
            (" switches=", snapshot.1),
            (" preemptions=", snapshot.2),
            (" quantum_ticks=", snapshot.3),
            (" solo_ticks=", snapshot.4),
            (" idle_ticks=", snapshot.5),
            (" yields=", snapshot.6),
            (" sleep_switches=", snapshot.7),
            (" exits=", snapshot.8),
            (" queue_len=", snapshot.9),
            (" lock_depth=", snapshot.10),
        ] {
            serial::write_str(key);
            serial::write_dec_u64(value);
        }
        serial::write_str(" retained=1\r\n");
        #[cfg(feature = "qemu-cr3-scheduler-test")]
        debugcon_write_str("[DEBUG] ZYROS_CR3_SCHEDULER_FAILED\r\n");
        #[cfg(not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        )))]
        debugcon_write_str("[DEBUG] ZYROS_RUNTIME_FAILED\r\n");
        #[cfg(feature = "qemu-unified-sched-test")]
        debugcon_write_str("[DEBUG] ZYROS_UNIFIED_SCHED_FAILED\r\n");
        #[cfg(all(
            not(feature = "qemu-cr3-scheduler-test"),
            not(feature = "qemu-unified-sched-test"),
            not(not(any(
                feature = "qemu-buddy-page-table-test",
                feature = "qemu-irq-entry-test",
                feature = "qemu-pm-clock-test"
            )))
        ))]
        debugcon_write_str("[DEBUG] ZYROS_KERNEL_SCHEDPOL_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    fn check_queue() {
        if !table().validate() {
            fail("queue", table().queue_len() as u64);
        }
    }

    /// KH-02 lock guard: saved IF state plus the model depth.
    struct LockGuard {
        saved_if: bool,
    }

    /// Acquire the IRQ-save lock: save IF, clear IF, depth += 1.
    /// Allocation in IRQ context is rejected here and at heap
    /// entry.
    fn lock_acquire() -> LockGuard {
        let saved_if = if_enabled();
        cli();
        match table().lock_mut().acquire(saved_if) {
            Ok(saved) => LockGuard { saved_if: saved },
            Err(SchedError::IrqAlloc) => fail("irq-alloc", 1),
            Err(_) => fail("lock", 1),
        }
    }

    /// Release the lock: depth -= 1, restore the exact saved IF,
    /// then run the deferred-preemption check when a worker
    /// resumes with IF set.
    fn lock_release(guard: LockGuard) {
        let restored = match table().lock_mut().release(guard.saved_if) {
            Ok(restored) => restored,
            Err(_) => fail("lock", 2),
        };
        if restored {
            sti();
            maybe_deferred_preempt();
        } else {
            cli();
        }
    }

    /// Deferred preemption at unlock. Normally finds nothing to
    /// do: the handler acts at the expiry tick itself and IF is
    /// clear inside the lock, so no tick can expire there. The
    /// check is armed regardless and counted when it fires.
    fn maybe_deferred_preempt() {
        let from = table().current();
        if from == BOOT_ID {
            return;
        }
        cli();
        let Some((from, to)) = table().deferred_preempt() else {
            sti();
            return;
        };
        check_queue();
        gates::clear_need_resched();
        switch_worker_to_worker(from, to, "quantum");
        sti();
    }

    /// Locked heap allocation. The payload pattern is written by
    /// the owning worker after unlock; the block itself is
    /// exclusively owned from allocation to free.
    fn locked_alloc(size: usize, align: usize) -> usize {
        let guard = lock_acquire();
        if table().lock_mut().check_heap_entry().is_err() {
            fail("irq-alloc", 2);
        }
        let offset = match heap().allocate(size, align) {
            Ok(offset) => offset,
            Err(error) => fail("tcb-alloc", error as u64),
        };
        lock_release(guard);
        offset
    }

    fn locked_free(offset: usize) {
        let guard = lock_acquire();
        if table().lock_mut().check_heap_entry().is_err() {
            fail("irq-alloc", 3);
        }
        if heap().free(offset).is_err() {
            fail("accounting", offset as u64);
        }
        lock_release(guard);
    }

    /// Kernel-alias base of the dedicated backing buffer. NV-01a
    /// reuses the same buffer/zone for its worker stacks and heap
    /// arena instead of reserving a second 256 KiB BSS span.
    #[cfg(feature = "qemu-unified-sched-test")]
    pub fn buffer_virtual_base() -> u64 {
        // SAFETY: only the raw address is obtained.
        unsafe { core::ptr::addr_of!(SCHEDPOL_MEMORY.0) as u64 }
    }

    /// Verify the dedicated backing buffer is physically
    /// contiguous, supervisor-writable through both its kernel
    /// alias and the HHDM, and return its physical base. Called
    /// by the APIC transaction adapter, which owns the page-table
    /// inspector.
    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    pub fn verify_buffer(active: &PageTableInspector<'_>, hhdm_offset: u64) -> Option<u64> {
        // SAFETY: only the raw address is obtained; no reference
        // to the mutable static is created.
        let virtual_base = unsafe { core::ptr::addr_of!(SCHEDPOL_MEMORY.0) as u64 };
        if virtual_base % PAGE_BYTES != 0 {
            return None;
        }
        let first = active.translate(VirtualAddress::new(virtual_base)).ok()??;
        let physical_base = first.physical_address().value();
        if physical_base == 0 || physical_base % PAGE_BYTES != 0 {
            return None;
        }
        let mut offset = 0u64;
        while offset < BUFFER_BYTES as u64 {
            let physical = physical_base.checked_add(offset)?;
            let kernel = active
                .translate(VirtualAddress::new(virtual_base.checked_add(offset)?))
                .ok()??;
            let kernel_permissions = kernel.permissions();
            if kernel.physical_address().value() != physical
                || !kernel_permissions.is_writable()
                || kernel_permissions.is_user_accessible()
                || kernel_permissions.is_executable()
            {
                return None;
            }
            let hhdm = active
                .translate(VirtualAddress::new(hhdm_offset.checked_add(physical)?))
                .ok()??;
            let hhdm_permissions = hhdm.permissions();
            if hhdm.physical_address().value() != physical
                || !hhdm_permissions.is_writable()
                || hhdm_permissions.is_user_accessible()
            {
                return None;
            }
            offset += PAGE_BYTES;
        }
        Some(physical_base)
    }

    fn stack_words(stack_base: u64) -> &'static mut [u64] {
        // SAFETY: stack_base is the HHDM address of an exclusively
        // owned Buddy order-2 claim whose HHDM coverage was
        // verified by verify_buffer; exactly one context accesses
        // it at a time.
        unsafe { core::slice::from_raw_parts_mut(stack_base as *mut u64, STACK_BYTES / 8) }
    }

    fn canary_zone_intact(stack_base: u64) -> bool {
        stack_words(stack_base)[..STACK_CANARY_BYTES / 8]
            .iter()
            .all(|&word| word == STACK_FILL_PATTERN)
    }

    fn watermark(stack_base: u64) -> (u64, u64) {
        let words = stack_words(stack_base);
        let first_changed = words
            .iter()
            .position(|&word| word != STACK_FILL_PATTERN)
            .unwrap_or(words.len());
        let headroom = (first_changed * 8) as u64;
        (STACK_BYTES as u64 - headroom, headroom)
    }

    fn stack_kernel_base(id: u32) -> u64 {
        // SAFETY: see SyncCell note.
        unsafe { (*STACK_KERNEL_BASES.0.get())[(id - 1) as usize] }
    }

    fn check_worker_tcb(id: u32) {
        let tcb = tcb_ptr(id);
        // SAFETY: heap TCB created in execute, exclusively owned;
        // the worker is not running when boot/schedule checks it,
        // except the outgoing worker, suspended with IF clear.
        unsafe {
            if tcb.is_null() || !(*tcb).canary_intact() {
                fail("canary", id as u64);
            }
            if (id <= WORKERS || (table().victim_enabled() && id == VICTIM_ID))
                && (!(*tcb).saved_rsp_in_bounds() || !canary_zone_intact(stack_kernel_base(id)))
            {
                fail("canary", id as u64 + 100);
            }
        }
    }

    /// Record a dispatch in the incoming TCB and switch. The
    /// outgoing context is `from` (a worker, or boot for idle and
    /// boot dispatches); its saved rsp is wherever its switch
    /// call or IRQ frame left it.
    fn switch_to(from: u32, to: u32) {
        check_worker_tcb(to);
        let from_tcb = if from == BOOT_ID {
            boot_tcb()
        } else {
            tcb_ptr(from)
        };
        let to_tcb = tcb_ptr(to);
        // SAFETY: both TCBs exclusively owned; outgoing is
        // suspended in its IRQ frame or switch call, incoming is
        // Ready with a valid saved_rsp. IF clear throughout.
        unsafe {
            if from_tcb.is_null() || !(*from_tcb).canary_intact() {
                fail("canary", from as u64);
            }
            (*to_tcb).state = SchedState::Running.as_u32();
            (*to_tcb).run_count += 1;
            CURRENT_TCB.store(to_tcb as u64, Ordering::Relaxed);
            context_switch(
                core::ptr::addr_of_mut!((*from_tcb).saved_rsp),
                (*to_tcb).saved_rsp,
            );
        }
    }

    /// Switch between workers and verify the resume identity.
    /// `class` names the failure class if the wrong context
    /// resumes.
    fn switch_worker_to_worker(from: u32, to: u32, class: &str) {
        let from_tcb = tcb_ptr(from);
        // SAFETY: outgoing worker TCB; mirror its new state.
        unsafe {
            (*from_tcb).state = table().state(from).unwrap_or(SchedState::Retained).as_u32();
        }
        switch_to(from, to);
        if current_tcb() != from_tcb || table().current() != from {
            fail(class, from as u64);
        }
    }

    /// Switch from a worker to the boot context (exit, sleep or
    /// yield with an empty queue, tick-cap stop). Exit never
    /// resumes; sleep/yield resume here when redispatched.
    fn switch_worker_to_boot(from: u32, class: &str) {
        let from_tcb = tcb_ptr(from);
        // SAFETY: outgoing worker TCB; mirror its new state.
        unsafe {
            (*from_tcb).state = table().state(from).unwrap_or(SchedState::Retained).as_u32();
            CURRENT_TCB.store(boot_tcb() as u64, Ordering::Relaxed);
            context_switch(
                core::ptr::addr_of_mut!((*from_tcb).saved_rsp),
                (*boot_tcb()).saved_rsp,
            );
        }
        if current_tcb() != from_tcb || table().current() != from {
            fail(class, from as u64);
        }
    }

    /// Schedule one claimed tick after the handler's EOI. Returns
    /// true to resume through the IRQ exit path (`iretq`); a
    /// switch to another worker returns here only when this
    /// worker is dispatched again. `stop` is the tick-cap tick:
    /// abort and switch to boot, which reports the retained
    /// failure.
    pub fn on_tick(stop: bool) -> bool {
        table().lock_mut().set_in_irq(true);
        if stop {
            ABORT.store(1, Ordering::SeqCst);
            let action = table().on_stop_tick();
            table().lock_mut().set_in_irq(false);
            gates::clear_need_resched();
            match action {
                Ok(TickAction::Stop { id }) if id != BOOT_ID => {
                    switch_worker_to_boot(id, "state");
                    fail("state", id as u64);
                }
                Ok(TickAction::Stop { .. }) => return true,
                _ => return false,
            }
        }
        let now = gates::tick_cell() as u64;
        let action = table().on_tick(now);
        table().lock_mut().set_in_irq(false);
        if !table().need_resched() {
            gates::clear_need_resched();
        }
        match action {
            Ok(TickAction::Quantum { .. }) | Ok(TickAction::Solo { .. }) => true,
            Ok(TickAction::Idle { dispatch: None, .. }) => true,
            Ok(TickAction::Idle {
                dispatch: Some(to), ..
            }) => {
                check_queue();
                // Idle dispatch from the boot IRQ frame: boot's
                // saved rsp points into this handler, so the
                // worker switching back to boot resumes here and
                // iretq returns to the idle wait loop.
                switch_to(BOOT_ID, to);
                if table().current() != BOOT_ID {
                    fail("idle", to as u64);
                }
                true
            }
            Ok(TickAction::Preempt { from, to }) => {
                check_queue();
                let from_tcb = tcb_ptr(from);
                // SAFETY: outgoing worker TCB, suspended in its
                // IRQ frame with IF clear.
                unsafe {
                    core::ptr::write_volatile(
                        core::ptr::addr_of_mut!((*from_tcb).preempt_count),
                        table().preempt_count(from),
                    );
                }
                switch_worker_to_worker(from, to, "quantum");
                true
            }
            Ok(TickAction::Stop { .. }) => false,
            Err(SchedError::Queue) => fail("queue", table().current() as u64),
            Err(SchedError::Lock) => fail("lock", table().current() as u64),
            Err(_) => false,
        }
    }

    /// Voluntary yield from worker code (IF=1 on entry and exit).
    fn yield_now(id: u32) {
        cli();
        let action = match table().yield_current(id) {
            Ok(action) => action,
            Err(SchedError::Lock) => fail("lock", id as u64),
            Err(SchedError::Queue) => fail("queue", id as u64),
            Err(_) => fail("yield", id as u64),
        };
        check_queue();
        gates::clear_need_resched();
        match action {
            SwitchAction::To { from, to } => switch_worker_to_worker(from, to, "yield"),
            SwitchAction::ToBoot { from } => switch_worker_to_boot(from, "yield"),
        }
        sti();
    }

    /// Sleep for `duration` ticks from worker code (IF=1 on
    /// entry and exit). The deadline is read from the tick cell
    /// with IF clear.
    fn sleep_now(id: u32, duration: u64) {
        cli();
        let now = gates::tick_cell() as u64;
        let action = match table().sleep_current(id, now, duration) {
            Ok(action) => action,
            Err(SchedError::Lock) => fail("lock", id as u64),
            Err(SchedError::Queue) => fail("queue", id as u64),
            Err(_) => fail("sleep", id as u64),
        };
        check_queue();
        gates::clear_need_resched();
        match action {
            SwitchAction::To { from, to } => switch_worker_to_worker(from, to, "wake"),
            SwitchAction::ToBoot { from } => switch_worker_to_boot(from, "wake"),
        }
        sti();
    }

    /// Final handoff from a worker to boot; never returns. Called
    /// by the schedpol trampoline with IF already clear.
    #[no_mangle]
    extern "C" fn zyros_schedpol_thread_exit(tcb: *mut Tcb, result: u64) -> ! {
        cli();
        // SAFETY: the trampoline passes this worker's TCB pointer
        // from its fabricated initial frame.
        let id = unsafe { (*tcb).id };
        if id == BOOT_ID || id > WORKERS || unsafe { !(*tcb).canary_intact() } {
            fail("canary", id as u64);
        }
        match table().exit_current(id) {
            Ok(()) => {}
            Err(SchedError::Lock) => fail("lock", id as u64),
            Err(_) => fail("state", id as u64),
        }
        check_queue();
        gates::clear_need_resched();
        // SAFETY: as above; this worker is never resumed.
        unsafe {
            (*tcb).state = SchedState::Exited.as_u32();
            (*tcb).result = result;
            CURRENT_TCB.store(boot_tcb() as u64, Ordering::Relaxed);
            context_switch(
                core::ptr::addr_of_mut!((*tcb).saved_rsp),
                (*boot_tcb()).saved_rsp,
            );
        }
        fail("state", id as u64);
    }

    fn block_pattern(id: u32, block: usize, index: usize) -> u8 {
        (id as usize * 37 + block * 11 + index) as u8
    }

    /// Allocate one script heap block under the KH-02 lock while
    /// the timer is armed, pattern-fill it as its exclusive
    /// owner, and return its heap offset.
    fn worker_heap_alloc(id: u32, block: usize) -> usize {
        let size = heap_block_bytes(id);
        let offset = locked_alloc(size, 16);
        let base = ARENA_BASE.load(Ordering::Relaxed);
        // SAFETY: offset names a live block of `size` bytes in
        // the arena, exclusively owned by this worker until free.
        let payload =
            unsafe { core::slice::from_raw_parts_mut((base + offset as u64) as *mut u8, size) };
        for (index, byte) in payload.iter_mut().enumerate() {
            *byte = block_pattern(id, block, index);
        }
        // SAFETY: see SyncCell note.
        unsafe { (*WORKER_HEAP_ALLOCS.0.get())[(id - 1) as usize] += 1 };
        offset
    }

    /// Verify a script block's pattern, then free it under lock.
    /// Returns false on pattern corruption.
    fn worker_heap_free(id: u32, block: usize, offset: usize) -> bool {
        let size = heap_block_bytes(id);
        let base = ARENA_BASE.load(Ordering::Relaxed);
        // SAFETY: as in worker_heap_alloc; still exclusively owned.
        let payload =
            unsafe { core::slice::from_raw_parts((base + offset as u64) as *const u8, size) };
        let intact = payload
            .iter()
            .enumerate()
            .all(|(index, &byte)| byte == block_pattern(id, block, index));
        if !intact {
            return false;
        }
        locked_free(offset);
        // SAFETY: see SyncCell note.
        unsafe { (*WORKER_HEAP_FREES.0.get())[(id - 1) as usize] += 1 };
        true
    }

    /// Scripted worker body, phases in order so each proof is
    /// attributable: (A) quantum work with (D) locked heap blocks
    /// interleaved at checkpoints, (B) exactly
    /// [`YIELDS_PER_WORKER`] yields, (C) two staggered sleeps with
    /// the remaining heap frees between them, then exit. The last
    /// second-sleep block necessarily leaves every other worker
    /// exited or blocked, which forces the all-asleep idle
    /// window. Runs with IF=1; never logs.
    extern "C" fn worker_entry(arg: u64) -> u64 {
        let id = arg as u32;
        let tcb = current_tcb();
        let seed = 0x5a59_524f_5350_4f4cu64 ^ ((id as u64) << 8) ^ id as u64;
        let mut pattern = [0u64; 16];
        for (index, word) in pattern.iter_mut().enumerate() {
            *word = seed ^ (index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
        let verify = |pattern: &[u64; 16]| -> bool {
            pattern.iter().enumerate().all(|(index, &word)| {
                word == seed ^ (index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)
            })
        };
        let mut mix = seed;
        let mut work = 0u64;
        let mut blocks = [usize::MAX; HEAP_BLOCKS_PER_WORKER as usize];
        // Phase A + D: sixteen work rounds; allocate one locked
        // heap block per round, free with a lag of eight so up to
        // eight blocks stay live across preemptions.
        let rounds = HEAP_BLOCKS_PER_WORKER;
        let chunk = WORK_UNITS / rounds;
        for round in 0..rounds {
            let target = chunk * (round + 1);
            while work < target {
                for _ in 0..256 {
                    mix = mix.rotate_left(7) ^ work.wrapping_mul(0x2545_f491_4f6c_dd1d);
                    mix ^= mix >> 29;
                    work += 1;
                    if work >= target {
                        break;
                    }
                }
                core::hint::black_box(&pattern);
                if !verify(&pattern) {
                    // SAFETY: current worker TCB.
                    unsafe { (*tcb).pattern_errors += 1 };
                    return 0;
                }
                if ABORT.load(Ordering::Relaxed) != 0 {
                    return 0;
                }
            }
            // SAFETY: current worker TCB; boot reads work_count
            // only after exit.
            unsafe {
                core::ptr::write_volatile(core::ptr::addr_of_mut!((*tcb).work_count), work);
            }
            blocks[round as usize] = worker_heap_alloc(id, round as usize);
            if round >= 8
                && !worker_heap_free(id, (round - 8) as usize, blocks[(round - 8) as usize])
            {
                // SAFETY: current worker TCB.
                unsafe { (*tcb).pattern_errors += 1 };
                return 0;
            }
        }
        // Quantum proof safeguard, as in KS-01a: spin with IF=1
        // until preempted at least MIN_PREEMPTIONS times. Nobody
        // has exited or blocked yet, so the queue cannot empty
        // and quantum expiry must preempt this worker.
        loop {
            // SAFETY: schedule writes preempt_count with IF clear
            // while this worker is suspended; volatile read here.
            let preemptions =
                unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*tcb).preempt_count)) };
            if preemptions >= MIN_PREEMPTIONS || ABORT.load(Ordering::Relaxed) != 0 {
                break;
            }
            core::hint::spin_loop();
        }
        // Phase B: exactly YIELDS_PER_WORKER voluntary yields,
        // freeing four more heap blocks along the way.
        for step in 0..YIELDS_PER_WORKER {
            for _ in 0..8192 {
                mix = mix.rotate_left(7) ^ mix.wrapping_mul(0x2545_f491_4f6c_dd1d);
                mix ^= mix >> 29;
            }
            core::hint::black_box(&pattern);
            if !verify(&pattern) {
                // SAFETY: current worker TCB.
                unsafe { (*tcb).pattern_errors += 1 };
                return 0;
            }
            if step < 4 {
                let block = 8 + step as usize;
                if !worker_heap_free(id, block, blocks[block]) {
                    // SAFETY: current worker TCB.
                    unsafe { (*tcb).pattern_errors += 1 };
                    return 0;
                }
            }
            if ABORT.load(Ordering::Relaxed) != 0 {
                return 0;
            }
            yield_now(id);
        }
        // Phase C: two staggered sleeps; free the last four heap
        // blocks between them so heap accounting returns to the
        // TCB-only baseline before the final sleep.
        sleep_now(id, sleep_ticks_for(id));
        for block in 12..HEAP_BLOCKS_PER_WORKER as usize {
            if !worker_heap_free(id, block, blocks[block]) {
                // SAFETY: current worker TCB.
                unsafe { (*tcb).pattern_errors += 1 };
                return 0;
            }
        }
        if ABORT.load(Ordering::Relaxed) != 0 {
            return 0;
        }
        sleep_now(id, sleep_ticks_for(id));
        core::hint::black_box(mix);
        ((id as u64) << 32) | WORK_UNITS
    }

    /// CR3-02 sacrificial victim body. On its first dispatch (FIFO
    /// tail, before any sleep phase can complete) it asserts the
    /// KH-02 lock is not held and touches its candidate-only guard
    /// page through the exact probe instruction. The authorized
    /// fault kills it in the dispatcher; it never returns here. A
    /// return means the guard was mapped: retained failure. It
    /// allocates nothing, yields nothing and sleeps never, so heap,
    /// lock and sleep accounting stay exactly the KS-01b totals.
    #[cfg(feature = "qemu-cr3-scheduler-test")]
    extern "C" fn victim_entry(arg: u64) -> u64 {
        if arg != VICTIM_ID as u64 || table().current() != VICTIM_ID {
            fail("kill-state", arg);
        }
        if table().lock().depth() != 0 {
            fail("lock", VICTIM_ID as u64);
        }
        let guard = cr3sched::guard_base(VICTIM_ID);
        // SAFETY: authorization was armed for this guard address and
        // the candidate CR3 before the timer was armed; the
        // candidate root is active and the guard leaf is a reserved
        // non-present page in it.
        unsafe { activation::run_guard_probe(guard) };
        fail("guard-mapped", guard);
    }

    /// CR3-02 guard-fault kill, called from the exception
    /// dispatcher. Authorization is exact and conjunctive: engine
    /// state first (victim current and Running, lock depth zero,
    /// not in IRQ, tick ownership armed, exception frame inside
    /// the victim window stack), then the one-shot hardware
    /// authorization (vector 14, error 0, CPL 0, CR2 == guard ==
    /// probe argument, RIP == probe instruction, candidate CR3
    /// observed active). Any mismatch returns to the dispatcher,
    /// which halts retained: no kill, no resume, no EOI. On an
    /// exact match the victim is killed, `[CR3G-KILL]` is printed,
    /// and control switches to boot abandoning the exception
    /// frame; the victim is never resumed.
    #[cfg(feature = "qemu-cr3-scheduler-test")]
    pub fn guard_kill(
        vector: u64,
        error_code: u64,
        rip: u64,
        cs: u64,
        rdi: u64,
        fault_address: u64,
        frame_ptr: u64,
    ) {
        let guard = cr3sched::guard_base(VICTIM_ID);
        let stack_lo = cr3sched::stack_base(VICTIM_ID);
        let stack_hi = cr3sched::stack_top(VICTIM_ID);
        let engine_ok = table().victim_enabled()
            && table().current() == VICTIM_ID
            && table().state(VICTIM_ID) == Some(SchedState::Running)
            && table().lock().depth() == 0
            && !table().lock().in_irq()
            && gates::ownership_armed()
            && fault_address == guard
            && frame_ptr >= stack_lo
            && frame_ptr + 160 <= stack_hi;
        if !engine_ok {
            return;
        }
        if !activation::authorize_guard_kill(vector, error_code, rip, fault_address, cs, rdi) {
            return;
        }
        if table().kill_current(VICTIM_ID).is_err() {
            fail("kill-state", VICTIM_ID as u64);
        }
        check_queue();
        gates::clear_need_resched();
        let tick = gates::tick_cell() as u64;
        cr3_evidence().kill_cr2 = fault_address;
        cr3_evidence().kill_tick = tick;
        serial::write_str("[CR3G-KILL] victim=");
        serial::write_dec_u64(VICTIM_ID as u64);
        serial::write_str(" vector=14 error=0 cr2=");
        serial::write_hex_u64(fault_address);
        serial::write_str(" rip=");
        serial::write_hex_u64(rip);
        serial::write_str(" candidate_active=1 lock_depth=0 tick=");
        serial::write_dec_u64(tick);
        serial::write_str(" kills=1 queue_len=");
        serial::write_dec_u64(table().queue_len() as u64);
        serial::write_str(" resumed=0\r\n");
        let tcb = tcb_ptr(VICTIM_ID);
        // SAFETY: victim TCB exclusively owned; mirror the Killed
        // state and switch to boot, abandoning the exception frame
        // on the victim stack. IF is clear (interrupt gate).
        unsafe {
            (*tcb).state = SchedState::Killed.as_u32();
            CURRENT_TCB.store(boot_tcb() as u64, Ordering::Relaxed);
            context_switch(
                core::ptr::addr_of_mut!((*tcb).saved_rsp),
                (*boot_tcb()).saved_rsp,
            );
        }
        fail("kill-state", VICTIM_ID as u64 + 100);
    }

    /// Engine evidence returned to the APIC probe for identity
    /// checks and the RESULT record.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct EngineSnapshot {
        pub switches: u64,
        pub preemptions: u64,
        pub deferred_preemptions: u64,
        pub quantum_ticks: u64,
        pub solo_ticks: u64,
        pub idle_ticks: u64,
        pub stop_ticks: u64,
        pub yields: u64,
        pub yield_to_boot: u64,
        pub sleep_switches: u64,
        pub sleep_to_boot: u64,
        pub exits: u64,
        pub boot_dispatches: u64,
        pub idle_dispatches: u64,
        pub idle_entries: u64,
        pub first_runs: u64,
        pub current: u64,
        pub work_total: u64,
        pub preempt_min: u64,
        pub preempt_max: u64,
        pub preempts: [u64; WORKERS as usize],
        pub preempt_sum: u64,
        pub runs: [u64; WORKERS as usize],
        pub run_sum: u64,
        pub yield_sum: u64,
        pub sleep_sum: u64,
        pub wake_sum: u64,
        pub wake_sequence: u64,
        pub sleep_min_slack: u64,
        pub sleep_max_slack: u64,
        pub queue_max_len: u64,
        pub queue_final_len: u64,
        pub lock_acquisitions: u64,
        pub lock_releases: u64,
        pub lock_max_depth: u64,
        pub lock_final_depth: u64,
        pub worker_heap_allocs: u64,
        pub worker_heap_frees: u64,
        pub results_sum: u64,
        pub pattern_errors: u64,
        pub capacity_rejected: u64,
        pub misuse_rejected: u64,
        pub heap_allocs: u64,
        pub heap_frees: u64,
        pub heap_live_blocks: u64,
        pub heap_live_bytes: u64,
        pub buddy_free_before: u64,
        pub buddy_free_after: u64,
        pub buddy_alloc_after: u64,
        pub max_watermark: u64,
        pub min_headroom: u64,
        pub abort: u64,
        pub kills: u64,
        pub victim_preemptions: u64,
        pub victim_runs: u64,
        pub victim_watermark: u64,
        pub victim_headroom: u64,
        pub blocker_mask: u64,
        pub old_cr3: u64,
        pub candidate_cr3: u64,
        pub mappings_before: u64,
        pub mappings_after: u64,
        pub mappings_final: u64,
        pub guards_before: u64,
        pub guards_after: u64,
        pub guards_final: u64,
        pub used_before: u64,
        pub used_after: u64,
        pub used_final: u64,
        pub candidate_capacity: u64,
        pub apic_phys: u64,
        pub apic_aliases: u64,
        pub kill_cr2: u64,
        pub kill_tick: u64,
        pub smep_advertised: u64,
        pub smap_advertised: u64,
        pub smep_enabled: u64,
        pub smap_enabled: u64,
        pub additions_removed: u64,
        pub switch_back_verified: u64,
    }

    /// Per-worker TCB sums, captured while the TCBs are still
    /// heap-live; teardown frees (and the heap poisons) them.
    fn capture_sums() -> (u64, u64, u64) {
        let mut work_total = 0u64;
        let mut results_sum = 0u64;
        let mut pattern_errors = 0u64;
        for id in 1..=WORKERS {
            let tcb = tcb_ptr(id);
            // SAFETY: script worker TCB, not running at capture
            // time (boot context, IF clear).
            unsafe {
                work_total += (*tcb).work_count;
                results_sum += (*tcb).result;
                pattern_errors += (*tcb).pattern_errors;
            }
        }
        (work_total, results_sum, pattern_errors)
    }

    fn snapshot(
        sums: (u64, u64, u64),
        capacity_rejected: bool,
        misuse_rejected: bool,
        heap_accounting: crate::memory::heap::HeapAccounting,
        buddy_free_before: u64,
        buddy_free_after: u64,
        buddy_alloc_after: u64,
        max_watermark: u64,
        min_headroom: u64,
    ) -> EngineSnapshot {
        let table = table();
        let mut snap = EngineSnapshot {
            switches: table.switches(),
            preemptions: table.preempt_total(),
            deferred_preemptions: table.deferred_preemptions(),
            quantum_ticks: table.quantum_ticks(),
            solo_ticks: table.solo_ticks(),
            idle_ticks: table.idle_ticks(),
            stop_ticks: table.stop_ticks(),
            yields: table.yield_total(),
            yield_to_boot: table.yield_to_boot(),
            sleep_switches: table.sleep_switches(),
            sleep_to_boot: table.sleep_to_boot(),
            exits: table.exits(),
            boot_dispatches: table.boot_dispatches(),
            idle_dispatches: table.idle_dispatches(),
            idle_entries: table.idle_entries(),
            first_runs: table.first_runs(),
            current: table.current() as u64,
            work_total: sums.0,
            results_sum: sums.1,
            pattern_errors: sums.2,
            wake_sequence: table.wake_sequence(),
            sleep_min_slack: table.sleep_min_slack(),
            sleep_max_slack: table.sleep_max_slack(),
            queue_max_len: table.queue_max_len() as u64,
            queue_final_len: table.queue_len() as u64,
            lock_acquisitions: table.lock().acquisitions(),
            lock_releases: table.lock().releases(),
            lock_max_depth: table.lock().max_depth() as u64,
            lock_final_depth: table.lock().depth() as u64,
            capacity_rejected: capacity_rejected as u64,
            misuse_rejected: misuse_rejected as u64,
            heap_allocs: heap_accounting.allocations,
            heap_frees: heap_accounting.frees,
            heap_live_blocks: heap_accounting.live_blocks,
            heap_live_bytes: heap_accounting.live_bytes,
            buddy_free_before,
            buddy_free_after,
            buddy_alloc_after,
            max_watermark,
            min_headroom,
            abort: ABORT.load(Ordering::Relaxed) as u64,
            kills: table.kills(),
            victim_preemptions: table.preempt_count(VICTIM_ID),
            victim_runs: table.run_count(VICTIM_ID),
            victim_watermark: cr3_evidence().victim_watermark,
            victim_headroom: cr3_evidence().victim_headroom,
            blocker_mask: cr3_evidence().blocker_mask,
            old_cr3: cr3_evidence().old_cr3,
            candidate_cr3: cr3_evidence().candidate_cr3,
            mappings_before: cr3_evidence().mappings_before,
            mappings_after: cr3_evidence().mappings_after,
            mappings_final: cr3_evidence().mappings_final,
            guards_before: cr3_evidence().guards_before,
            guards_after: cr3_evidence().guards_after,
            guards_final: cr3_evidence().guards_final,
            used_before: cr3_evidence().used_before,
            used_after: cr3_evidence().used_after,
            used_final: cr3_evidence().used_final,
            candidate_capacity: cr3_evidence().candidate_capacity,
            apic_phys: cr3_evidence().apic_phys,
            apic_aliases: cr3_evidence().apic_aliases,
            kill_cr2: cr3_evidence().kill_cr2,
            kill_tick: cr3_evidence().kill_tick,
            smep_advertised: cr3_evidence().smep_advertised,
            smap_advertised: cr3_evidence().smap_advertised,
            smep_enabled: cr3_evidence().smep_enabled,
            smap_enabled: cr3_evidence().smap_enabled,
            additions_removed: cr3_evidence().additions_removed,
            switch_back_verified: cr3_evidence().switch_back_verified,
            ..EngineSnapshot::default()
        };
        snap.preempt_min = u64::MAX;
        for id in 1..=WORKERS {
            let preemptions = table.preempt_count(id);
            snap.preempts[(id - 1) as usize] = preemptions;
            snap.preempt_min = snap.preempt_min.min(preemptions);
            snap.preempt_max = snap.preempt_max.max(preemptions);
            snap.preempt_sum += preemptions;
            snap.runs[(id - 1) as usize] = table.run_count(id);
            snap.run_sum += table.run_count(id);
            snap.yield_sum += table.yield_count(id);
            snap.sleep_sum += table.sleep_count(id);
            snap.wake_sum += table.wake_count(id);
            // SAFETY: see SyncCell note.
            unsafe {
                snap.worker_heap_allocs += (*WORKER_HEAP_ALLOCS.0.get())[(id - 1) as usize];
                snap.worker_heap_frees += (*WORKER_HEAP_FREES.0.get())[(id - 1) as usize];
            }
        }
        snap
    }

    /// CR3-02: extend the detached candidate root (APIC alias,
    /// candidate-only stack window, guard reservations), re-audit,
    /// print `[CR3G-BASE]`, enable SMEP/SMAP if advertised and
    /// switch to the candidate with IF clear and the timer still
    /// masked. Returns the transition model and prior CR4. Every
    /// mismatch is a retained classed failure; nothing is retried.
    #[cfg(feature = "qemu-cr3-scheduler-test")]
    fn candidate_extend_and_switch(
        zone_virtual: u64,
        arena_virtual: u64,
    ) -> (cr3sched::context::Context, Cr3gModel, u64) {
        let ctx = match cr3sched::context::take() {
            Some(ctx) => ctx,
            None => fail("candidate-audit", 0),
        };
        // SAFETY: one-shot context contract (see cr3sched::context):
        // the orchestrator installed these erased pointers
        // immediately before the APIC transaction, its frame is
        // alive for the whole engine run, single BSP, IF clear.
        let candidate: &mut DetachedPageTable<'static, 'static, 'static> = unsafe {
            &mut *(ctx.candidate_table as *mut DetachedPageTable<'static, 'static, 'static>)
        };
        // SAFETY: same contract; the inspector is root-bound to the
        // boot root and walks it through the HHDM.
        let inspector: &PageTableInspector<'static> =
            unsafe { &*(ctx.inspector as *const PageTableInspector<'static>) };

        let mut model = Cr3gModel::new();
        if model.audit(ctx.blocker_mask).is_err() {
            fail("blocker-mask", ctx.blocker_mask as u64);
        }
        if if_enabled()
            || table().lock().depth() != 0
            || activation::observed_cr3() != ctx.old_cr3
            || candidate.root_physical_address() != (ctx.candidate_cr3 & !0xfff)
            || ctx.candidate_cr3 == ctx.old_cr3
        {
            fail("candidate-audit", ctx.candidate_cr3);
        }
        let evidence = cr3_evidence();
        evidence.blocker_mask = ctx.blocker_mask as u64;
        evidence.old_cr3 = ctx.old_cr3;
        evidence.candidate_cr3 = ctx.candidate_cr3;
        evidence.mappings_before = candidate.mapping_count() as u64;
        evidence.guards_before = candidate.guard_count() as u64;
        evidence.used_before = candidate.used_table_frames() as u64;
        evidence.candidate_capacity = candidate.table_frame_capacity() as u64;

        // Preflight: the whole stack window (guards + stack pages +
        // trailing guard) is unmapped in both roots.
        let window_pages = cr3sched::STACK_SLOTS * 5 + 1;
        for page in 0..window_pages {
            let va = cr3sched::STACK_WINDOW_BASE + page * PAGE_BYTES;
            match inspector.translate(VirtualAddress::new(va)) {
                Ok(None) => {}
                _ => fail("candidate-audit", va),
            }
            match candidate.translate(VirtualAddress::new(va)) {
                Ok(None) => {}
                _ => fail("candidate-audit", va),
            }
        }

        // APIC alias: fresh complete active-root alias audit for the
        // published local-APIC page, then the existing exact-UC
        // detached MMIO mapping at the same VA/physical page.
        let apic_active = match inspector.translate(VirtualAddress::new(APIC_WINDOW_BASE)) {
            Ok(Some(translation)) => translation,
            _ => fail("apic-alias", 0),
        };
        let apic_phys = apic_active.physical_address().value();
        if apic_phys == 0
            || apic_phys % PAGE_BYTES != 0
            || !apic_active.permissions().is_writable()
            || apic_active.permissions().is_user_accessible()
            || apic_active.permissions().is_executable()
        {
            fail("apic-alias", apic_phys);
        }
        let mut aliases = [PageTableLeafRecord::EMPTY; 32];
        let alias_count =
            match inspector.collect_physical_aliases(apic_phys, PAGE_BYTES, &mut aliases) {
                Ok(count) if count >= 1 => count,
                _ => fail("apic-alias", 1),
            };
        // SAFETY: CPL 0; CPUID snapshot of this processor; PAT is
        // not written anywhere in this profile.
        let pat = match unsafe { PatSnapshot::capture(CpuInfo::detect().features()) } {
            Ok(pat) => pat,
            Err(_) => fail("apic-alias", 2),
        };
        // SAFETY: `aliases[..alias_count]` is the complete
        // active-root inventory just collected for this page.
        let audit = match unsafe { pat.audit_mmio_page_aliases(apic_phys, &aliases[..alias_count]) }
        {
            Ok(audit) => audit,
            Err(_) => fail("apic-alias", 3),
        };
        if audit.pat_index().value() != apic_active.pat_index() {
            fail("apic-alias", audit.pat_index().value() as u64);
        }
        let page_size = match PageSize::new(PAGE_BYTES) {
            Ok(size) => size,
            Err(_) => fail("apic-alias", 4),
        };
        let permissions = match PagePermissions::new(true, true, false) {
            Ok(permissions) => permissions,
            Err(_) => fail("apic-alias", 5),
        };
        let mapping = match PageMapping::new(
            VirtualAddress::new(APIC_WINDOW_BASE),
            PhysicalAddress::new(apic_phys),
            page_size,
            permissions,
        ) {
            Ok(mapping) => mapping,
            Err(_) => fail("apic-alias", 6),
        };
        // SAFETY: the physical page is the published local-APIC MMIO
        // page, reserved from RAM, with a complete exact-UC alias
        // audit from the same PAT snapshot; the VA is the existing
        // APIC window, exclusively reserved for this mapping. The
        // addition is removed after switch-back, before the
        // transaction unmaps the active alias.
        if unsafe { candidate.map_mmio_4k(mapping, &pat, &audit) }.is_err() {
            fail("apic-alias", 7);
        }
        cr3_evidence().apic_phys = apic_phys;
        cr3_evidence().apic_aliases = alias_count as u64 + 1;

        // Stack window: guard reservation below each slot, then the
        // four stack pages borrowed from their kernel-alias source
        // pages, supervisor RW/NX, candidate-only.
        for id in 1..=VICTIM_ID {
            if candidate
                .reserve_guard_4k(VirtualAddress::new(cr3sched::guard_base(id)))
                .is_err()
            {
                fail("candidate-audit", id as u64);
            }
            for page in 0..4u64 {
                let source_va = stack_kernel_base(id) + page * PAGE_BYTES;
                let borrowed = match BorrowedPhysicalFrame::from_active_mapping(
                    inspector,
                    VirtualAddress::new(source_va),
                ) {
                    Ok(borrowed) => borrowed,
                    Err(_) => fail("candidate-audit", source_va),
                };
                let mapping = match PageMapping::new(
                    VirtualAddress::new(cr3sched::stack_base(id) + page * PAGE_BYTES),
                    borrowed.physical_start(),
                    page_size,
                    permissions,
                ) {
                    Ok(mapping) => mapping,
                    Err(_) => fail("candidate-audit", id as u64 + 100),
                };
                // SAFETY: the source page is an exclusively owned
                // Buddy stack claim inside the kernel-image
                // reservation, ordinary RAM, supervisor RW/NX in the
                // active root; it stays claimed until teardown under
                // the candidate, and this leaf is removed after
                // switch-back before the claim is returned... the
                // claim itself is returned under the candidate while
                // the leaf still exists but is never dereferenced
                // again (boot stack and heap are elsewhere), and the
                // leaf is removed before reclaim.
                if unsafe { candidate.map_borrowed_4k(mapping, &borrowed) }.is_err() {
                    fail("candidate-audit", id as u64 + 200);
                }
            }
        }
        if candidate
            .reserve_guard_4k(VirtualAddress::new(cr3sched::trailing_guard_base()))
            .is_err()
        {
            fail("candidate-audit", 300);
        }

        let evidence = cr3_evidence();
        evidence.mappings_after = candidate.mapping_count() as u64;
        evidence.guards_after = candidate.guard_count() as u64;
        evidence.used_after = candidate.used_table_frames() as u64;
        if evidence.mappings_after - evidence.mappings_before != cr3sched::MAPPING_ADDITIONS
            || evidence.guards_after - evidence.guards_before != cr3sched::GUARD_PAGES
            || model
                .mapped(
                    evidence.mappings_after - evidence.mappings_before,
                    evidence.guards_after - evidence.guards_before,
                )
                .is_err()
        {
            fail("candidate-audit", evidence.mappings_after);
        }

        // Re-audit the extended candidate: stack first/last pages,
        // guard leaves, APIC leaf, and the kernel-alias samples the
        // engine and handler dereference under the candidate (zone,
        // arena/heap, current stack, IDT, engine text).
        for id in 1..=VICTIM_ID {
            for page in [0u64, 3] {
                let va = cr3sched::stack_base(id) + page * PAGE_BYTES;
                let source_va = stack_kernel_base(id) + page * PAGE_BYTES;
                let expected = match inspector.translate(VirtualAddress::new(source_va)) {
                    Ok(Some(translation)) => translation.physical_address().value(),
                    _ => fail("candidate-audit", source_va),
                };
                match candidate.translate(VirtualAddress::new(va)) {
                    Ok(Some(translation))
                        if translation.physical_address().value() == expected
                            && translation.is_writable()
                            && !translation.is_executable()
                            && !translation.is_user_accessible() => {}
                    _ => fail("candidate-audit", va),
                }
            }
            match candidate.translate(VirtualAddress::new(cr3sched::guard_base(id))) {
                Err(PageTableBuildError::GuardPageEncountered) => {}
                _ => fail("guard-mapped", cr3sched::guard_base(id)),
            }
        }
        match candidate.translate(VirtualAddress::new(cr3sched::trailing_guard_base())) {
            Err(PageTableBuildError::GuardPageEncountered) => {}
            _ => fail("guard-mapped", cr3sched::trailing_guard_base()),
        }
        match candidate.translate(VirtualAddress::new(APIC_WINDOW_BASE)) {
            Ok(Some(translation))
                if translation.physical_address().value() == apic_phys
                    && translation.pat_index() == audit.pat_index().value()
                    && translation.is_writable()
                    && !translation.is_executable()
                    && !translation.is_user_accessible() => {}
            _ => fail("apic-alias", 8),
        }
        // SAFETY: read-only descriptor/stack observations at CPL 0.
        let idt_base = unsafe { activation::read_current_idtr() }.base();
        let rsp = unsafe { activation::read_current_stack_pointer() };
        for sample in [
            zone_virtual,
            zone_virtual + ZONE_BYTES - PAGE_BYTES,
            arena_virtual,
            arena_virtual + ARENA_BYTES as u64 - PAGE_BYTES,
            idt_base,
            rsp & !(PAGE_BYTES - 1),
            candidate_extend_and_switch as *const () as usize as u64,
            worker_entry as *const () as usize as u64,
            victim_entry as *const () as usize as u64,
        ] {
            let active = match inspector.translate(VirtualAddress::new(sample)) {
                Ok(Some(translation)) => translation.physical_address().value(),
                _ => fail("candidate-audit", sample),
            };
            match candidate.translate(VirtualAddress::new(sample)) {
                Ok(Some(translation)) if translation.physical_address().value() == active => {}
                _ => fail("candidate-audit", sample),
            }
        }

        let (smep_advertised, smap_advertised) = activation::smep_smap_advertised();
        let evidence = cr3_evidence();
        evidence.smep_advertised = smep_advertised as u64;
        evidence.smap_advertised = smap_advertised as u64;

        serial::write_str("[CR3G-BASE] blocker_mask=");
        serial::write_dec_u64(ctx.blocker_mask as u64);
        serial::write_str(" blockers=21 workers=4 victim=5 capacity=8 quantum=4");
        for (key, value) in [
            (" candidate_capacity=", evidence.candidate_capacity),
            (" mappings_before=", evidence.mappings_before),
            (" mappings_after=", evidence.mappings_after),
            (" guards_before=", evidence.guards_before),
            (" guards_after=", evidence.guards_after),
            (" used_before=", evidence.used_before),
            (" used_after=", evidence.used_after),
            (" apic_aliases=", evidence.apic_aliases),
            (" smep_advertised=", evidence.smep_advertised),
            (" smap_advertised=", evidence.smap_advertised),
        ] {
            serial::write_str(key);
            serial::write_dec_u64(value);
        }
        serial::write_str(" stack_window=");
        serial::write_hex_u64(cr3sched::STACK_WINDOW_BASE);
        serial::write_str(" guard_pages=6 stack_pages=20 apic_pages=1 production_no_go=1\r\n");
        debugcon_write_str("[DEBUG] ZYROS_CR3_SCHEDULER_BASE\r\n");

        // Switch: IF clear, timer still masked (LVTT readback under
        // the candidate before arming proves the alias), SMEP/SMAP
        // enabled only if advertised.
        // SAFETY: 21-blocker audit passed with only the production
        // NO-GO blocker; the extended candidate preserves kernel
        // text/data/stack/descriptors/HHDM/serial and adds the APIC
        // alias and stack window audited above; IF=0; single BSP.
        let prior_cr4 = unsafe { activation::enable_smep_smap_if_advertised() };
        let cr4_under = activation::current_cr4();
        cr3_evidence().smep_enabled = (cr4_under & (1 << 20) != 0) as u64;
        cr3_evidence().smap_enabled = (cr4_under & (1 << 21) != 0) as u64;
        if model.activate().is_err() {
            fail("state", 0);
        }
        // SAFETY: see above; flush policy matches the readiness plan.
        unsafe { activation::load_cr3_sustained(ctx.candidate_cr3) };
        if activation::observed_cr3() != ctx.candidate_cr3 || if_enabled() {
            fail("switch", activation::observed_cr3());
        }
        // APIC LVTT readback through the candidate alias: still
        // masked, so no expiry can deliver before the arm callback.
        // SAFETY: the candidate APIC leaf was audited exact-UC above;
        // offset 0x320 is the aligned LVTT register, read-only here.
        let lvtt = unsafe {
            core::ptr::read_volatile(core::ptr::without_provenance::<u32>(
                (APIC_WINDOW_BASE + 0x320) as usize,
            ))
        };
        if lvtt & (1 << 16) == 0 {
            fail("switch", lvtt as u64);
        }
        if !activation::arm_sustained_guard_fault(
            ctx.candidate_cr3,
            cr3sched::guard_base(VICTIM_ID),
        ) {
            fail("fault-auth", 0);
        }
        (ctx, model, prior_cr4)
    }

    /// CR3-02: after controlled stop and teardown under the
    /// candidate, switch back to the boot root (IF clear, timer
    /// masked), restore CR4 exactly, remove every candidate
    /// addition under the boot root and require the mapping, guard
    /// and used-frame counts restored exactly. The transaction then
    /// unmaps the active APIC alias and the orchestrator reclaims
    /// the candidate frames.
    #[cfg(feature = "qemu-cr3-scheduler-test")]
    fn candidate_switch_back_and_remove(
        ctx: cr3sched::context::Context,
        mut model: Cr3gModel,
        prior_cr4: u64,
    ) {
        if model.close().is_err() {
            fail("state", 1);
        }
        if if_enabled() || activation::observed_cr3() != ctx.candidate_cr3 {
            fail("switch-back", activation::observed_cr3());
        }
        // SAFETY: teardown completed under the candidate with the
        // timer stopped and masked; the boot root preserves the
        // current stack and text; IF=0; single BSP.
        unsafe { activation::load_cr3_sustained(ctx.old_cr3) };
        if activation::observed_cr3() != ctx.old_cr3 || if_enabled() {
            fail("switch-back", activation::observed_cr3());
        }
        // SAFETY: `prior_cr4` is the exact value captured before the
        // candidate window.
        unsafe { activation::restore_cr4(prior_cr4) };
        if activation::current_cr4() != prior_cr4 {
            fail("switch-back", activation::current_cr4());
        }
        cr3_evidence().switch_back_verified = 1;
        if model.returned().is_err() {
            fail("state", 2);
        }
        // SAFETY: same one-shot context contract as the extension;
        // edits happen only under the boot root, where the builder's
        // HHDM entry access is valid.
        let candidate: &mut DetachedPageTable<'static, 'static, 'static> = unsafe {
            &mut *(ctx.candidate_table as *mut DetachedPageTable<'static, 'static, 'static>)
        };
        let mut mappings_removed = 0u64;
        let mut guards_removed = 0u64;
        match candidate.unmap_4k(VirtualAddress::new(APIC_WINDOW_BASE)) {
            Ok(Some(_)) => mappings_removed += 1,
            _ => fail("apic-alias", 9),
        }
        for id in 1..=VICTIM_ID {
            for page in 0..4u64 {
                match candidate.unmap_4k(VirtualAddress::new(
                    cr3sched::stack_base(id) + page * PAGE_BYTES,
                )) {
                    Ok(Some(_)) => mappings_removed += 1,
                    _ => fail("candidate-audit", id as u64 + 400),
                }
            }
            match candidate.release_guard_4k(VirtualAddress::new(cr3sched::guard_base(id))) {
                Ok(true) => guards_removed += 1,
                _ => fail("candidate-audit", id as u64 + 500),
            }
        }
        match candidate.release_guard_4k(VirtualAddress::new(cr3sched::trailing_guard_base())) {
            Ok(true) => guards_removed += 1,
            _ => fail("candidate-audit", 600),
        }
        let evidence = cr3_evidence();
        evidence.mappings_final = candidate.mapping_count() as u64;
        evidence.guards_final = candidate.guard_count() as u64;
        evidence.used_final = candidate.used_table_frames() as u64;
        evidence.additions_removed = 1;
        if evidence.mappings_final != evidence.mappings_before
            || evidence.guards_final != evidence.guards_before
            || evidence.used_final != evidence.used_before
            || model
                .unmapped(
                    mappings_removed,
                    guards_removed,
                    evidence.used_final == evidence.used_before,
                )
                .is_err()
        {
            fail("reclaim-mismatch", evidence.used_final);
        }
    }

    /// Boot dispatch / idle loop, shared verbatim by the isolated
    /// KS-01b/CR3-02 engine and the GATE-02a production runtime:
    /// boot dispatches the queue head, regains control on exit or
    /// on a sleep/yield with an empty queue, and idle-waits with
    /// the architected `sti; hlt` pair while every live worker is
    /// blocked. Returns when all workers exit or the tick cap
    /// aborts.
    fn dispatch_loop() {
        // Boot dispatch / idle loop. Boot dispatches the queue
        // head, regains control on exit or on a sleep/yield with
        // an empty queue, and idle-waits with the architected
        // sti;hlt pair while every live worker is blocked. A tick
        // in the idle wait wakes due sleepers in the handler and
        // either idle-dispatches the head from the IRQ frame or
        // returns through iretq to re-check here, so a spurious
        // wake is a counted no-op, never a dispatch. Preemption,
        // yield and sleep switches between workers do not pass
        // through boot.
        loop {
            if ABORT.load(Ordering::Relaxed) != 0 {
                break;
            }
            let action = match table().boot_action() {
                Ok(action) => action,
                Err(SchedError::Lock) => fail("lock", 3),
                Err(_) => fail("idle", table().current() as u64),
            };
            match action {
                BootAction::Complete => break,
                BootAction::Idle => {
                    check_queue();
                    // SAFETY: sti;hlt is the architected pair: an
                    // interrupt arriving between them is not lost
                    // (STI shadow), it delivers out of the hlt.
                    unsafe {
                        core::arch::asm!("sti", "hlt", "cli", options(nomem, nostack));
                    }
                }
                BootAction::Dispatch { id } => {
                    check_queue();
                    switch_to(BOOT_ID, id);
                    if ABORT.load(Ordering::Relaxed) != 0 {
                        break;
                    }
                    if current_tcb() != boot_tcb() || table().current() != BOOT_ID {
                        fail("state", id as u64 + 100);
                    }
                }
            }
        }
    }

    /// Run the KS-01b experiment. Setup (Buddy zone, heap,
    /// workers) happens with IF clear before `arm_timer` stages,
    /// loads and unmasks the periodic timer; boot then dispatches
    /// from the run queue, idles with `sti; hlt` while every live
    /// worker is blocked, and closes when all workers exit or the
    /// tick cap aborts; `close_timer` stops, masks and restores
    /// the timer and checks APIC baseline equality; teardown
    /// returns every claim. A false callback retains all
    /// resources and returns the snapshot for the probe's classed
    /// failure report. Engine-internal mismatches halt retained
    /// directly with a `[SCHEDPOL-FAIL]` record.
    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    #[inline(never)]
    pub fn execute(
        hhdm_offset: u64,
        buffer_physical_base: u64,
        arm_timer: &mut dyn FnMut() -> bool,
        close_timer: &mut dyn FnMut() -> bool,
    ) -> EngineSnapshot {
        let zone_base = buffer_physical_base
            .checked_add(ZONE_BYTES - 1)
            .map(|value| value & !(ZONE_BYTES - 1))
            .unwrap_or(0);
        if zone_base == 0
            || zone_base < buffer_physical_base
            || zone_base - buffer_physical_base + ZONE_BYTES > BUFFER_BYTES as u64
        {
            fail("arena-claim", buffer_physical_base);
        }
        let frame_size = match FrameSize::new(PAGE_BYTES) {
            Ok(size) => size,
            Err(_) => fail("arena-claim", 1),
        };
        let source = DedicatedRegion {
            region: MemoryRegion {
                base: zone_base,
                length: ZONE_BYTES,
                kind: MemoryRegionKind::Usable,
            },
        };
        // SAFETY: the source describes only the aligned subrange
        // of the dedicated BSS buffer verified by verify_buffer;
        // the KernelImage reservation excludes it from the normal
        // PMM and the one-shot owner excludes a second claim.
        let domain = match unsafe {
            PhysicalMemoryDomain::claim_exclusive(&SCHEDPOL_DOMAIN_OWNER, source)
        } {
            Ok(domain) => domain,
            Err(_) => fail("arena-claim", 2),
        };
        let mut pmm_reuse = [0u64; 1];
        let pmm = match PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse) {
            Ok(pmm) => pmm,
            Err(_) => fail("arena-claim", 3),
        };
        // SAFETY: the PMM is quiescent and manages only the
        // dedicated scheduler pool; no other allocator or CPU
        // accesses this subdomain.
        let handoff = match unsafe { pmm.into_handoff_domain() } {
            Ok(handoff) => handoff,
            Err(_) => fail("arena-claim", 4),
        };
        let classes = MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2));
        let mut plans = [MemoryZonePlan::EMPTY; 1];
        let plan_count = match handoff.plan_zones(ZONE_ORDER, classes, &mut plans) {
            Ok(count) => count,
            Err(_) => fail("arena-claim", 5),
        };
        if plan_count != 1
            || plans[0].base_address() != zone_base
            || plans[0].frame_count() != ZONE_FRAMES
            || plans[0].order() != ZONE_ORDER
        {
            fail("arena-claim", 6);
        }
        let mut claim_words = [AtomicUsize::new(0)];
        let claims = match handoff.claim_zone_plans(
            ZONE_ORDER,
            classes,
            &plans[..plan_count],
            &mut claim_words,
        ) {
            Ok(claims) => claims,
            Err(_) => fail("arena-claim", 7),
        };
        let claim = match claims.claim(0) {
            Ok(claim) => claim,
            Err(_) => fail("arena-claim", 8),
        };
        let mut free_blocks = [BuddyFreeBlockSlot::EMPTY; FREE_BLOCK_SLOTS];
        let mut allocation_bitmap = [0u64; 1];
        let zone = match claim.into_buddy_allocator(&mut free_blocks, &mut allocation_bitmap) {
            Ok(zone) => zone,
            Err(_) => fail("arena-claim", 9),
        };
        let mut zones = [zone];
        let mut manager = match ClaimedBuddyZoneManager::new(&mut zones) {
            Ok(manager) => manager,
            Err(_) => fail("arena-claim", 10),
        };
        let baseline = match manager.audit() {
            Ok(accounting) => accounting,
            Err(_) => fail("audit", 0),
        };
        if baseline.total_frames() != ZONE_FRAMES
            || baseline.free_frames() != ZONE_FRAMES
            || baseline.allocated_frames() != 0
            || !baseline.is_quiescent()
            || baseline.largest_free_order() != Some(ZONE_ORDER)
        {
            fail("audit", baseline.free_frames());
        }
        let buddy_free_before = baseline.free_frames();

        let arena_allocation = match manager.allocate(ARENA_ORDER, None) {
            Ok(Some(allocation)) => allocation,
            Ok(None) => fail("arena-claim", 11),
            Err(_) => fail("arena-claim", 12),
        };
        if arena_allocation.frame_count() != ARENA_FRAMES
            || arena_allocation.physical_start() % ARENA_BYTES as u64 != 0
        {
            fail("arena-claim", arena_allocation.physical_start());
        }
        // Kernel-alias zone base: valid under both roots, so the
        // CR3-02 heap arena and stack paint/canary/watermark access
        // never dereference the HHDM alias under the candidate.
        let buffer_virtual = unsafe { core::ptr::addr_of!(SCHEDPOL_MEMORY.0) as u64 };
        let zone_virtual = buffer_virtual + (zone_base - buffer_physical_base);
        #[cfg(feature = "qemu-cr3-scheduler-test")]
        let arena_virtual = zone_virtual + (arena_allocation.physical_start() - zone_base);
        #[cfg(not(feature = "qemu-cr3-scheduler-test"))]
        let arena_virtual = match hhdm_offset.checked_add(arena_allocation.physical_start()) {
            Some(address) => address,
            None => fail("arena-claim", 13),
        };
        // SAFETY: exclusively owned Buddy claim, HHDM coverage
        // verified, IF clear. The slice is handed to the static
        // heap for the engine lifetime and dropped before the
        // claim is returned at teardown.
        let arena: &'static mut [u8] =
            unsafe { core::slice::from_raw_parts_mut(arena_virtual as *mut u8, ARENA_BYTES) };
        arena.fill(0);
        ARENA_BASE.store(arena_virtual, Ordering::Relaxed);
        // SAFETY: see SyncCell note.
        unsafe { *HEAP.0.get() = Some(KernelHeap::new(arena)) };

        // Create workers up to capacity: TCB from the heap under
        // the KH-02 lock for all, a painted Buddy stack for each
        // script worker. Script workers enter the run queue in
        // creation order; capacity workers never run, are never
        // queued, and are reaped from New.
        #[cfg(feature = "qemu-cr3-scheduler-test")]
        if table().enable_victim().is_err() {
            fail("kill-state", 0);
        }
        let mut tcb_offsets = [0usize; CAPACITY as usize];
        let mut stack_allocations: [Option<_>; STACK_SLOTS] = [const { None }; STACK_SLOTS];
        for slot in 0..CAPACITY as usize {
            let id = match table().create() {
                Ok(id) => id,
                Err(_) => fail("capacity", slot as u64),
            };
            let offset = locked_alloc(256, 16);
            let tcb_address = arena_virtual + offset as u64;
            let tcb = tcb_address as *mut Tcb;
            // SAFETY: offset names a live 256-byte heap block,
            // 16-byte aligned relative to the page-aligned arena.
            unsafe { core::ptr::write(tcb, Tcb::new(id)) };
            // SAFETY: see SyncCell note.
            unsafe { (*TCB_PTRS.0.get())[slot] = tcb_address };
            tcb_offsets[slot] = offset;
            if id as usize <= STACK_SLOTS {
                let allocation = match manager.allocate(STACK_ORDER, None) {
                    Ok(Some(allocation)) => allocation,
                    Ok(None) => fail("stack-claim", id as u64),
                    Err(_) => fail("stack-claim", id as u64 + 100),
                };
                if allocation.frame_count() != (1u64 << STACK_ORDER)
                    || allocation.physical_start() % STACK_BYTES as u64 != 0
                {
                    fail("stack-claim", allocation.physical_start());
                }
                #[cfg(feature = "qemu-cr3-scheduler-test")]
                let stack_kernel = zone_virtual + (allocation.physical_start() - zone_base);
                #[cfg(not(feature = "qemu-cr3-scheduler-test"))]
                let stack_kernel = match hhdm_offset.checked_add(allocation.physical_start()) {
                    Some(address) => address,
                    None => fail("stack-claim", id as u64 + 200),
                };
                // TCB stack bounds name the address the worker
                // actually runs on: the candidate-only window under
                // CR3-02, the HHDM alias in KS-01b. Paint and frame
                // words go through the kernel/HHDM alias either way.
                #[cfg(feature = "qemu-cr3-scheduler-test")]
                let stack_base = cr3sched::stack_base(id);
                #[cfg(not(feature = "qemu-cr3-scheduler-test"))]
                let stack_base = stack_kernel;
                // SAFETY: see SyncCell note.
                unsafe { (*STACK_KERNEL_BASES.0.get())[slot] = stack_kernel };
                stack_words(stack_kernel).fill(STACK_FILL_PATTERN);
                #[cfg(feature = "qemu-cr3-scheduler-test")]
                let entry = if id == VICTIM_ID {
                    victim_entry as *const () as usize as u64
                } else {
                    worker_entry as *const () as usize as u64
                };
                #[cfg(not(feature = "qemu-cr3-scheduler-test"))]
                let entry = worker_entry as *const () as usize as u64;
                let (saved_rsp, words) = initial_frame(
                    stack_base,
                    schedpol_trampoline_address(),
                    tcb_address,
                    entry,
                    id as u64,
                );
                for (byte_offset, word) in words {
                    stack_words(stack_kernel)[byte_offset / 8] = word;
                }
                // SAFETY: heap TCB created above, not running.
                unsafe {
                    (*tcb).saved_rsp = saved_rsp;
                    (*tcb).stack_base = stack_base;
                    (*tcb).stack_top = stack_base + STACK_BYTES as u64;
                    (*tcb).entry = entry;
                    (*tcb).arg = id as u64;
                    (*tcb).state = SchedState::Ready.as_u32();
                }
                check_worker_tcb(id);
                stack_allocations[slot] = Some(allocation);
            }
        }
        let capacity_rejected =
            table().created() == CAPACITY as usize && table().create() == Err(SchedError::Capacity);
        if !capacity_rejected {
            fail("capacity", CAPACITY as u64);
        }
        check_queue();
        // Misuse before arming, all rejected without state
        // change: sleep of zero ticks, yield and exit with no
        // Running worker, unlock without lock, and a deferred
        // preemption check with nothing pending.
        let misuse_rejected = table().sleep_current(1, 0, 0) == Err(SchedError::InvalidSleep)
            && table().yield_current(BOOT_ID).is_err()
            && table().exit_current(1).is_err()
            && table().lock_mut().release(false) == Err(SchedError::Lock)
            && table().deferred_preempt().is_none()
            && table().kill_current(1).is_err()
            && table().kill_current(VICTIM_ID).is_err()
            && table().switches() == 0
            && table().validate();
        if !misuse_rejected {
            fail("state", 0);
        }

        // SAFETY: boot TCB is a static record; IF clear.
        unsafe {
            (*boot_tcb()).state = ThreadState::Running.as_u32();
        }
        CURRENT_TCB.store(boot_tcb() as u64, Ordering::Relaxed);

        // CR3-02: extend and switch to the candidate before the
        // arm callback stages/loads/unmasks the timer, so arming,
        // delivery, EOI, scheduling and the guard kill all happen
        // under the candidate root. Both CR3 switches have the
        // timer masked.
        #[cfg(feature = "qemu-cr3-scheduler-test")]
        let (cr3_ctx, mut cr3_model, cr3_prior_cr4) =
            candidate_extend_and_switch(zone_virtual, arena_virtual);

        if !arm_timer() {
            return snapshot(
                capture_sums(),
                capacity_rejected,
                misuse_rejected,
                heap().accounting(),
                buddy_free_before,
                buddy_free_before,
                baseline.allocated_frames(),
                0,
                0,
            );
        }

        #[cfg(feature = "qemu-cr3-scheduler-test")]
        {
            if cr3_model.arm().is_err() {
                fail("state", 3);
            }
            serial::write_str("[CR3G-LOAD] candidate_active=1 if=0 lvtt=131136 armed_under_candidate=1 smep_enabled=");
            serial::write_dec_u64(cr3_evidence().smep_enabled);
            serial::write_str(" smap_enabled=");
            serial::write_dec_u64(cr3_evidence().smap_enabled);
            serial::write_str(" serial_under_candidate=1\r\n");
        }

        dispatch_loop();

        #[cfg(feature = "qemu-cr3-scheduler-test")]
        if table().kills() != 1 || cr3_model.kill().is_err() {
            fail("kill-accounting", table().kills());
        }

        let closed = close_timer();
        if !closed || ABORT.load(Ordering::Relaxed) != 0 {
            // Retained failure: the probe reports the class; no
            // claim is returned and boot halts in the caller.
            let after = manager.audit().ok();
            return snapshot(
                capture_sums(),
                capacity_rejected,
                misuse_rejected,
                heap().accounting(),
                buddy_free_before,
                after.map_or(0, |accounting| accounting.free_frames()),
                after.map_or(0, |accounting| accounting.allocated_frames()),
                0,
                0,
            );
        }

        // Exact per-worker accounting, cross-checked table vs TCBs.
        let mut max_watermark = 0u64;
        let mut min_headroom = STACK_BYTES as u64;
        for id in 1..=WORKERS {
            let tcb = tcb_ptr(id);
            check_worker_tcb(id);
            // SAFETY: exited worker TCB, not running, IF clear.
            unsafe {
                if (*tcb).pattern_errors != 0 {
                    fail("pattern", id as u64);
                }
                if (*tcb).work_count != WORK_UNITS
                    || (*tcb).result != ((id as u64) << 32) | WORK_UNITS
                {
                    fail("accounting", id as u64);
                }
                if (*tcb).preempt_count != table().preempt_count(id)
                    || (*tcb).preempt_count < MIN_PREEMPTIONS
                    || (*tcb).run_count != table().run_count(id)
                    || table().yield_count(id) != YIELDS_PER_WORKER
                    || table().sleep_count(id) != SLEEPS_PER_WORKER
                    || table().wake_count(id) != SLEEPS_PER_WORKER
                    || table().run_count(id)
                        != table().preempt_count(id)
                            + table().yield_count(id)
                            + table().sleep_count(id)
                            + 1
                {
                    fail("accounting", id as u64 + 100);
                }
                let (mark, headroom) = watermark(stack_kernel_base(id));
                if mark == 0
                    || mark >= (STACK_BYTES - STACK_CANARY_BYTES) as u64
                    || headroom < (STACK_CANARY_BYTES + MIN_STACK_HEADROOM_BYTES) as u64
                {
                    fail("headroom", headroom);
                }
                max_watermark = max_watermark.max(mark);
                min_headroom = min_headroom.min(headroom);
            }
        }
        #[cfg(feature = "qemu-cr3-scheduler-test")]
        {
            let tcb = tcb_ptr(VICTIM_ID);
            check_worker_tcb(VICTIM_ID);
            // SAFETY: killed victim TCB, not running, IF clear.
            unsafe {
                if (*tcb).state != SchedState::Killed.as_u32()
                    || (*tcb).run_count != table().run_count(VICTIM_ID)
                    || table().run_count(VICTIM_ID) != table().preempt_count(VICTIM_ID) + 1
                {
                    fail("kill-accounting", VICTIM_ID as u64);
                }
            }
            let (mark, headroom) = watermark(stack_kernel_base(VICTIM_ID));
            if mark == 0
                || mark >= (STACK_BYTES - STACK_CANARY_BYTES) as u64
                || headroom < (STACK_CANARY_BYTES + MIN_STACK_HEADROOM_BYTES) as u64
            {
                fail("headroom", headroom);
            }
            cr3_evidence().victim_watermark = mark;
            cr3_evidence().victim_headroom = headroom;
        }
        let table_ref = table();
        if table_ref.exits() != WORKERS as u64
            || table_ref.kills() != u64::from(cfg!(feature = "qemu-cr3-scheduler-test"))
            || table_ref.first_runs()
                != WORKERS as u64 + u64::from(cfg!(feature = "qemu-cr3-scheduler-test"))
            || table_ref.switches()
                != table_ref.preempt_total()
                    + table_ref.yield_total()
                    + table_ref.sleep_switches()
                    + table_ref.exits()
                    + table_ref.kills()
                    + table_ref.boot_dispatches()
                    + table_ref.idle_dispatches()
            || table_ref.queue_len() != 0
            || table_ref.idle_entries() == 0
            || table_ref.idle_ticks() == 0
            || table_ref.lock().depth() != 0
            || table_ref.lock().acquisitions() != table_ref.lock().releases()
        {
            fail("accounting", table_ref.switches());
        }

        let sums = capture_sums();

        // Teardown: reap all, free TCBs under lock, return stacks
        // and arena, exact heap-zero and Buddy equality.
        for slot in 0..CAPACITY as usize {
            let id = slot as u32 + 1;
            if table().reap(id).is_err() {
                fail("state", id as u64 + 400);
            }
            locked_free(tcb_offsets[slot]);
        }
        if !table().all_reaped() {
            fail("state", 2);
        }
        let heap_accounting = heap().accounting();
        let expected_heap_ops = CAPACITY as u64 + WORKERS as u64 * HEAP_BLOCKS_PER_WORKER;
        if heap_accounting.live_blocks != 0
            || heap_accounting.live_bytes != 0
            || heap_accounting.allocations != expected_heap_ops
            || heap_accounting.frees != expected_heap_ops
        {
            fail("accounting", heap_accounting.live_blocks);
        }
        for slot in 0..STACK_SLOTS {
            let allocation = match stack_allocations[slot].take() {
                Some(allocation) => allocation,
                None => fail("accounting", slot as u64 + 200),
            };
            if manager.free(allocation).is_err() {
                fail("accounting", slot as u64 + 300);
            }
        }
        // SAFETY: see SyncCell note; drop the heap before its
        // arena claim is returned.
        unsafe { *HEAP.0.get() = None };
        if manager.free(arena_allocation).is_err() {
            fail("accounting", 3);
        }
        let after = match manager.audit() {
            Ok(accounting) => accounting,
            Err(_) => fail("audit", 1),
        };
        if after.free_frames() != buddy_free_before
            || after.allocated_frames() != 0
            || !after.is_quiescent()
            || after.largest_free_order() != baseline.largest_free_order()
        {
            fail("accounting", after.free_frames());
        }
        // CR3-02: teardown above ran under the candidate; now
        // switch back and remove the candidate additions under the
        // boot root before returning the snapshot.
        #[cfg(feature = "qemu-cr3-scheduler-test")]
        candidate_switch_back_and_remove(cr3_ctx, cr3_model, cr3_prior_cr4);

        // Sums were captured before teardown freed the TCBs.
        snapshot(
            sums,
            capacity_rejected,
            misuse_rejected,
            heap_accounting,
            buddy_free_before,
            after.free_frames(),
            after.allocated_frames(),
            max_watermark,
            min_headroom,
        )
    }
    /// GATE-02a production engine (ADR-084). Same script, table,
    /// lock and worker bodies as the isolated KS-01b engine; the
    /// differences are ownership only: the heap arena was claimed
    /// from the production Buddy manager by the caller and stays
    /// installed, worker stacks are order-2 Buddy claims mapped
    /// permanently into the guarded stack window by the
    /// `publish_stacks` callback (guard page below each stack,
    /// non-present), and nothing is returned at close — arena,
    /// stacks, gates and window are retained for the boot. TCBs
    /// are reaped and freed so heap accounting returns to zero
    /// live blocks inside the retained arena. A false arm/close
    /// callback returns the snapshot with every claim retained;
    /// the caller reports the classed failure and halts.
    #[cfg(not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    )))]
    #[inline(never)]
    pub fn execute_production<S: MemoryRegionSource>(
        manager: &mut ClaimedBuddyZoneManager<'_, '_, '_, '_, '_, S>,
        hhdm_offset: u64,
        arena_virtual: u64,
        arena_bytes: usize,
        stack_window_base: u64,
        publish_stacks: &mut dyn FnMut(&[u64; WORKERS as usize]) -> bool,
        arm_timer: &mut dyn FnMut() -> bool,
        close_timer: &mut dyn FnMut() -> bool,
    ) -> EngineSnapshot {
        let baseline = match manager.audit() {
            Ok(accounting) => accounting,
            Err(_) => fail("audit", 0),
        };
        let buddy_free_before = baseline.free_frames();
        if arena_virtual == 0 || arena_virtual % PAGE_BYTES != 0 || arena_bytes == 0 {
            fail("arena-claim", arena_virtual);
        }
        // SAFETY: the caller claimed the arena frames exclusively
        // from this manager, zeroed them through the audited HHDM,
        // and retains them for the whole boot; the slice is handed
        // to the static heap and never dropped.
        let arena: &'static mut [u8] =
            unsafe { core::slice::from_raw_parts_mut(arena_virtual as *mut u8, arena_bytes) };
        ARENA_BASE.store(arena_virtual, Ordering::Relaxed);
        // SAFETY: see SyncCell note.
        unsafe { *HEAP.0.get() = Some(KernelHeap::new(arena)) };

        // Claim and paint the four worker stacks first so the
        // caller can publish the guarded window in one audited
        // atomic step before any TCB names a window address.
        let mut stack_allocations: [Option<_>; WORKERS as usize] =
            [const { None }; WORKERS as usize];
        let mut stack_physical = [0u64; WORKERS as usize];
        for slot in 0..WORKERS as usize {
            let allocation = match manager.allocate(STACK_ORDER, None) {
                Ok(Some(allocation)) => allocation,
                Ok(None) => fail("stack-claim", slot as u64),
                Err(_) => fail("stack-claim", slot as u64 + 100),
            };
            if allocation.frame_count() != (1u64 << STACK_ORDER)
                || allocation.physical_start() % STACK_BYTES as u64 != 0
            {
                fail("stack-claim", allocation.physical_start());
            }
            let stack_kernel = match hhdm_offset.checked_add(allocation.physical_start()) {
                Some(address) => address,
                None => fail("stack-claim", slot as u64 + 200),
            };
            // SAFETY: see SyncCell note.
            unsafe { (*STACK_KERNEL_BASES.0.get())[slot] = stack_kernel };
            stack_words(stack_kernel).fill(STACK_FILL_PATTERN);
            stack_physical[slot] = allocation.physical_start();
            stack_allocations[slot] = Some(allocation);
        }
        if !publish_stacks(&stack_physical) {
            fail("stack-publish", stack_window_base);
        }

        // Create workers up to capacity exactly as KS-01b: heap
        // TCB under the KH-02 lock for all, script workers queued
        // in creation order on their guarded window stacks,
        // capacity workers never run and are reaped from New.
        let mut tcb_offsets = [0usize; CAPACITY as usize];
        for slot in 0..CAPACITY as usize {
            let id = match table().create() {
                Ok(id) => id,
                Err(_) => fail("capacity", slot as u64),
            };
            let offset = locked_alloc(256, 16);
            let tcb_address = arena_virtual + offset as u64;
            let tcb = tcb_address as *mut Tcb;
            // SAFETY: offset names a live 256-byte heap block,
            // 16-byte aligned relative to the page-aligned arena.
            unsafe { core::ptr::write(tcb, Tcb::new(id)) };
            // SAFETY: see SyncCell note.
            unsafe { (*TCB_PTRS.0.get())[slot] = tcb_address };
            tcb_offsets[slot] = offset;
            if id <= WORKERS {
                let stack_kernel = stack_kernel_base(id);
                let stack_base = stack_window_base
                    + (id as u64 - 1) * (STACK_BYTES as u64 + PAGE_BYTES)
                    + PAGE_BYTES;
                let entry = worker_entry as *const () as usize as u64;
                let (saved_rsp, words) = initial_frame(
                    stack_base,
                    schedpol_trampoline_address(),
                    tcb_address,
                    entry,
                    id as u64,
                );
                for (byte_offset, word) in words {
                    stack_words(stack_kernel)[byte_offset / 8] = word;
                }
                // SAFETY: heap TCB created above, not running.
                unsafe {
                    (*tcb).saved_rsp = saved_rsp;
                    (*tcb).stack_base = stack_base;
                    (*tcb).stack_top = stack_base + STACK_BYTES as u64;
                    (*tcb).entry = entry;
                    (*tcb).arg = id as u64;
                    (*tcb).state = SchedState::Ready.as_u32();
                }
                check_worker_tcb(id);
            }
        }
        let capacity_rejected =
            table().created() == CAPACITY as usize && table().create() == Err(SchedError::Capacity);
        if !capacity_rejected {
            fail("capacity", CAPACITY as u64);
        }
        check_queue();
        let misuse_rejected = table().sleep_current(1, 0, 0) == Err(SchedError::InvalidSleep)
            && table().yield_current(BOOT_ID).is_err()
            && table().exit_current(1).is_err()
            && table().lock_mut().release(false) == Err(SchedError::Lock)
            && table().deferred_preempt().is_none()
            && table().kill_current(1).is_err()
            && table().kill_current(VICTIM_ID).is_err()
            && table().switches() == 0
            && table().validate();
        if !misuse_rejected {
            fail("state", 0);
        }

        // SAFETY: boot TCB is a static record; IF clear.
        unsafe {
            (*boot_tcb()).state = ThreadState::Running.as_u32();
        }
        CURRENT_TCB.store(boot_tcb() as u64, Ordering::Relaxed);

        if !arm_timer() {
            let after = manager.audit().ok();
            return snapshot(
                capture_sums(),
                capacity_rejected,
                misuse_rejected,
                heap().accounting(),
                buddy_free_before,
                after.map_or(0, |accounting| accounting.free_frames()),
                after.map_or(0, |accounting| accounting.allocated_frames()),
                0,
                0,
            );
        }

        dispatch_loop();

        let closed = close_timer();
        if !closed || ABORT.load(Ordering::Relaxed) != 0 {
            let after = manager.audit().ok();
            return snapshot(
                capture_sums(),
                capacity_rejected,
                misuse_rejected,
                heap().accounting(),
                buddy_free_before,
                after.map_or(0, |accounting| accounting.free_frames()),
                after.map_or(0, |accounting| accounting.allocated_frames()),
                0,
                0,
            );
        }

        // Exact per-worker accounting, cross-checked table vs TCBs
        // (identical identities to the isolated engine).
        let mut max_watermark = 0u64;
        let mut min_headroom = STACK_BYTES as u64;
        for id in 1..=WORKERS {
            let tcb = tcb_ptr(id);
            check_worker_tcb(id);
            // SAFETY: exited worker TCB, not running, IF clear.
            unsafe {
                if (*tcb).pattern_errors != 0 {
                    fail("pattern", id as u64);
                }
                if (*tcb).work_count != WORK_UNITS
                    || (*tcb).result != ((id as u64) << 32) | WORK_UNITS
                {
                    fail("accounting", id as u64);
                }
                if (*tcb).preempt_count != table().preempt_count(id)
                    || (*tcb).preempt_count < MIN_PREEMPTIONS
                    || (*tcb).run_count != table().run_count(id)
                    || table().yield_count(id) != YIELDS_PER_WORKER
                    || table().sleep_count(id) != SLEEPS_PER_WORKER
                    || table().wake_count(id) != SLEEPS_PER_WORKER
                    || table().run_count(id)
                        != table().preempt_count(id)
                            + table().yield_count(id)
                            + table().sleep_count(id)
                            + 1
                {
                    fail("accounting", id as u64 + 100);
                }
                let (mark, headroom) = watermark(stack_kernel_base(id));
                if mark == 0
                    || mark >= (STACK_BYTES - STACK_CANARY_BYTES) as u64
                    || headroom < (STACK_CANARY_BYTES + MIN_STACK_HEADROOM_BYTES) as u64
                {
                    fail("headroom", headroom);
                }
                max_watermark = max_watermark.max(mark);
                min_headroom = min_headroom.min(headroom);
            }
        }
        let table_ref = table();
        if table_ref.exits() != WORKERS as u64
            || table_ref.kills() != 0
            || table_ref.first_runs() != WORKERS as u64
            || table_ref.switches()
                != table_ref.preempt_total()
                    + table_ref.yield_total()
                    + table_ref.sleep_switches()
                    + table_ref.exits()
                    + table_ref.boot_dispatches()
                    + table_ref.idle_dispatches()
            || table_ref.queue_len() != 0
            || table_ref.idle_entries() == 0
            || table_ref.idle_ticks() == 0
            || table_ref.lock().depth() != 0
            || table_ref.lock().acquisitions() != table_ref.lock().releases()
        {
            fail("accounting", table_ref.switches());
        }

        let sums = capture_sums();

        // Reap all and free TCBs under lock; heap returns to zero
        // live blocks inside the retained arena. Stacks and arena
        // are retained permanently: tokens are forgotten, never
        // returned to Buddy.
        for slot in 0..CAPACITY as usize {
            let id = slot as u32 + 1;
            if table().reap(id).is_err() {
                fail("state", id as u64 + 400);
            }
            locked_free(tcb_offsets[slot]);
        }
        if !table().all_reaped() {
            fail("state", 2);
        }
        let heap_accounting = heap().accounting();
        let expected_heap_ops = CAPACITY as u64 + WORKERS as u64 * HEAP_BLOCKS_PER_WORKER;
        if heap_accounting.live_blocks != 0
            || heap_accounting.live_bytes != 0
            || heap_accounting.allocations != expected_heap_ops
            || heap_accounting.frees != expected_heap_ops
        {
            fail("accounting", heap_accounting.live_blocks);
        }
        for slot in 0..WORKERS as usize {
            let allocation = match stack_allocations[slot].take() {
                Some(allocation) => allocation,
                None => fail("accounting", slot as u64 + 200),
            };
            core::mem::forget(allocation);
        }
        let after = match manager.audit() {
            Ok(accounting) => accounting,
            Err(_) => fail("audit", 1),
        };
        // Exact retained delta inside the engine: four order-2
        // worker stacks, nothing returned.
        if buddy_free_before - after.free_frames() != WORKERS as u64 * (1u64 << STACK_ORDER) {
            fail("accounting", after.free_frames());
        }
        snapshot(
            sums,
            capacity_rejected,
            misuse_rejected,
            heap_accounting,
            buddy_free_before,
            after.free_frames(),
            after.allocated_frames(),
            max_watermark,
            min_headroom,
        )
    }
}

#[cfg(all(not(test), feature = "qemu-unified-sched-test"))]
pub use guest::buffer_virtual_base;
#[cfg(all(
    not(test),
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
pub use guest::execute_production;
#[cfg(all(not(test), feature = "qemu-cr3-scheduler-test"))]
pub use guest::guard_kill;
#[cfg(all(not(test), feature = "qemu-kernel-sched-policy-test"))]
pub use guest::{execute, verify_buffer};
#[cfg(not(test))]
pub use guest::{on_tick, EngineSnapshot};

#[cfg(test)]
mod tests {
    use super::*;

    fn table_with_workers() -> SchedTable {
        let mut table = SchedTable::new();
        for _ in 0..CAPACITY {
            table.create().unwrap();
        }
        table
    }

    #[test]
    fn state_discriminants_extend_thread_tcb() {
        assert_eq!(SchedState::New.as_u32(), 0);
        assert_eq!(SchedState::Ready.as_u32(), 1);
        assert_eq!(SchedState::Running.as_u32(), 2);
        assert_eq!(SchedState::Exited.as_u32(), 3);
        assert_eq!(SchedState::Reaped.as_u32(), 4);
        assert_eq!(SchedState::Retained.as_u32(), 5);
        assert_eq!(SchedState::Blocked.as_u32(), 6);
        assert_eq!(SchedState::Killed.as_u32(), 7);
        assert_eq!(sleep_ticks_for(1), 4);
        assert_eq!(sleep_ticks_for(4), 16);
        assert_eq!(heap_block_bytes(1), 64);
        assert_eq!(heap_block_bytes(4), 512);
    }

    #[test]
    fn capacity_workers_never_queued() {
        let mut table = table_with_workers();
        assert_eq!(table.create(), Err(SchedError::Capacity));
        assert_eq!(table.queue_len(), WORKERS as usize);
        for id in 5..=CAPACITY {
            assert_eq!(table.state(id), Some(SchedState::New));
        }
        assert!(table.validate());
        assert_eq!(table.boot_action(), Ok(BootAction::Dispatch { id: 1 }));
        // Running maximum queue length is WORKERS - 1 from here.
        assert_eq!(table.queue_max_len(), (WORKERS - 1) as usize);
        assert!(table.validate());
    }

    #[test]
    fn fifo_order_and_quantum_expiry() {
        let mut table = table_with_workers();
        assert_eq!(table.boot_action(), Ok(BootAction::Dispatch { id: 1 }));
        // Quantum 4: three quantum ticks, then preempt to the
        // FIFO head; the outgoing worker goes to the tail.
        for tick in 1..QUANTUM_TICKS {
            assert_eq!(table.on_tick(tick), Ok(TickAction::Quantum { id: 1 }));
            assert_eq!(table.current(), 1);
        }
        assert_eq!(
            table.on_tick(QUANTUM_TICKS),
            Ok(TickAction::Preempt { from: 1, to: 2 })
        );
        assert_eq!(table.quantum_ticks(), QUANTUM_TICKS - 1);
        assert_eq!(table.quantum_used(2), 0, "reset on dispatch");
        assert!(table.validate());
        // Rotation continues 2 -> 3 -> 4 -> 1 through the queue.
        let mut now = QUANTUM_TICKS;
        for (from, to) in [(2, 3), (3, 4), (4, 1)] {
            for _ in 1..QUANTUM_TICKS {
                now += 1;
                assert_eq!(table.on_tick(now), Ok(TickAction::Quantum { id: from }));
            }
            now += 1;
            assert_eq!(table.on_tick(now), Ok(TickAction::Preempt { from, to }));
            assert!(table.validate());
        }
        assert_eq!(table.first_runs(), WORKERS as u64);
        assert_eq!(table.preempt_total(), 4);
    }

    #[test]
    fn yield_goes_to_tail_and_cannot_bank_quantum() {
        let mut table = table_with_workers();
        table.boot_action().unwrap();
        table.on_tick(1).unwrap();
        table.on_tick(2).unwrap();
        assert_eq!(table.quantum_used(1), 2);
        assert_eq!(
            table.yield_current(1),
            Ok(SwitchAction::To { from: 1, to: 2 })
        );
        assert!(table.validate());
        // Yield 2 and 3 away; 4 runs, then 1 is dispatched again
        // with a full quantum, not the two ticks it banked.
        assert_eq!(
            table.yield_current(2),
            Ok(SwitchAction::To { from: 2, to: 3 })
        );
        assert_eq!(
            table.yield_current(3),
            Ok(SwitchAction::To { from: 3, to: 4 })
        );
        assert_eq!(
            table.yield_current(4),
            Ok(SwitchAction::To { from: 4, to: 1 })
        );
        assert_eq!(table.quantum_used(1), 0);
        assert_eq!(table.yield_total(), 4);
        assert_eq!(table.run_count(1), 2);
        assert!(table.validate());
    }

    #[test]
    fn sleep_wake_exactly_once_and_idle_dispatch() {
        let mut table = table_with_workers();
        table.boot_action().unwrap();
        // Workers 1..=4 sleep staggered durations in turn; the
        // last sleep leaves the queue empty and boot idles.
        let now = 0;
        for id in 1..=WORKERS {
            let action = table.sleep_current(id, now, sleep_ticks_for(id)).unwrap();
            if id < WORKERS {
                assert_eq!(
                    action,
                    SwitchAction::To {
                        from: id,
                        to: id + 1
                    }
                );
            } else {
                assert_eq!(action, SwitchAction::ToBoot { from: id });
            }
            assert!(table.validate());
        }
        assert_eq!(table.current(), BOOT_ID);
        assert_eq!(table.boot_action(), Ok(BootAction::Idle));
        assert_eq!(table.idle_entries(), 1);
        // Idle ticks before the first deadline wake nobody.
        for tick in 1..4 {
            assert_eq!(
                table.on_tick(tick),
                Ok(TickAction::Idle {
                    woke: 0,
                    dispatch: None
                })
            );
        }
        // At tick 4 worker 1 wakes exactly once and is
        // idle-dispatched; later ticks do not re-wake it.
        assert_eq!(
            table.on_tick(4),
            Ok(TickAction::Idle {
                woke: 1,
                dispatch: Some(1)
            })
        );
        assert_eq!(table.wake_count(1), 1);
        assert_eq!(table.idle_dispatches(), 1);
        assert_eq!(table.idle_ticks(), 4);
        assert!(table.validate());
        // Worker 1 exits; boot idles again for the remaining
        // sleepers, whose deadlines wake them in deadline order.
        table.exit_current(1).unwrap();
        assert_eq!(table.boot_action(), Ok(BootAction::Idle));
        assert_eq!(
            table.on_tick(8),
            Ok(TickAction::Idle {
                woke: 1,
                dispatch: Some(2)
            })
        );
        table.exit_current(2).unwrap();
        assert_eq!(table.boot_action(), Ok(BootAction::Idle));
        assert_eq!(
            table.on_tick(12),
            Ok(TickAction::Idle {
                woke: 1,
                dispatch: Some(3)
            })
        );
        table.exit_current(3).unwrap();
        assert_eq!(table.boot_action(), Ok(BootAction::Idle));
        assert_eq!(
            table.on_tick(16),
            Ok(TickAction::Idle {
                woke: 1,
                dispatch: Some(4)
            })
        );
        table.exit_current(4).unwrap();
        assert_eq!(table.boot_action(), Ok(BootAction::Complete));
        assert_eq!(table.wake_sequence(), 1234);
        assert_eq!(table.sleep_min_slack(), 0);
        assert_eq!(
            table.switches(),
            table.preempt_total()
                + table.yield_total()
                + table.sleep_switches()
                + table.exits()
                + table.boot_dispatches()
                + table.idle_dispatches()
        );
        assert!(table.validate());
    }

    #[test]
    fn tick_jump_wakes_all_due_in_id_order_once() {
        let mut table = table_with_workers();
        table.boot_action().unwrap();
        // Equal deadlines: wake order is worker-id order even
        // after a coalescing jump past every deadline.
        for id in 1..=WORKERS {
            table.sleep_current(id, 0, 10).unwrap();
        }
        assert_eq!(table.boot_action(), Ok(BootAction::Idle));
        assert_eq!(
            table.on_tick(100),
            Ok(TickAction::Idle {
                woke: 4,
                dispatch: Some(1)
            })
        );
        assert_eq!(table.wake_sequence(), 1234);
        assert_eq!(table.sleep_min_slack(), 90);
        assert_eq!(table.sleep_max_slack(), 90);
        for id in 1..=WORKERS {
            assert_eq!(table.wake_count(id), 1);
            assert_eq!(table.sleep_count(id), 1);
        }
        assert!(table.validate());
        // No second wake: a later preemption cycle keeps counts.
        for tick in 101..=104 {
            table.on_tick(tick).unwrap();
        }
        assert_eq!(table.wake_sequence(), 1234);
    }

    #[test]
    fn solo_quantum_expiry_resets_without_switch() {
        let mut table = table_with_workers();
        table.boot_action().unwrap();
        // Exit 2..=4 by yielding around to each in turn, leaving
        // worker 1 alone.
        for _ in 0..3 {
            let current = table.current();
            table.yield_current(current).unwrap();
            let next = table.current();
            table.exit_current(next).unwrap();
            table.boot_action().unwrap();
        }
        assert_eq!(table.live_count(), 1);
        let switches = table.switches();
        for tick in 1..QUANTUM_TICKS {
            assert_eq!(
                table.on_tick(tick),
                Ok(TickAction::Quantum {
                    id: table.current()
                })
            );
        }
        assert_eq!(
            table.on_tick(QUANTUM_TICKS),
            Ok(TickAction::Solo {
                id: table.current()
            })
        );
        assert_eq!(table.switches(), switches);
        assert_eq!(table.solo_ticks(), 1);
        assert_eq!(table.quantum_used(table.current()), 0);
        assert!(table.validate());
    }

    #[test]
    fn yield_with_empty_queue_switches_through_boot() {
        let mut table = table_with_workers();
        table.boot_action().unwrap();
        for _ in 0..3 {
            let current = table.current();
            table.yield_current(current).unwrap();
            let next = table.current();
            table.exit_current(next).unwrap();
            table.boot_action().unwrap();
        }
        let only = table.current();
        assert_eq!(
            table.yield_current(only),
            Ok(SwitchAction::ToBoot { from: only })
        );
        assert_eq!(table.yield_to_boot(), 1);
        assert_eq!(table.boot_action(), Ok(BootAction::Dispatch { id: only }));
        assert!(table.validate());
    }

    #[test]
    fn full_script_simulation_identities() {
        // Deterministic simulation of the guest script shape:
        // work rounds with ticks, eight yields, two staggered
        // sleeps, exit. Tick delivery is modelled one per work
        // quantum slice; identities must close exactly.
        let mut table = table_with_workers();
        let mut now = 0u64;
        let mut ticks = 0u64;
        let mut phase = [0u32; WORKERS as usize + 1];
        table.boot_action().unwrap();
        loop {
            let current = table.current();
            if current == BOOT_ID {
                match table.boot_action().unwrap() {
                    BootAction::Complete => break,
                    BootAction::Idle => {
                        now += 1;
                        ticks += 1;
                        table.on_tick(now).unwrap();
                    }
                    BootAction::Dispatch { .. } => {}
                }
                assert!(ticks <= TICK_CAP);
                continue;
            }
            let step = phase[current as usize];
            phase[current as usize] += 1;
            match step {
                // Work phase: 24 slices, a tick every slice.
                0..=23 => {
                    now += 1;
                    ticks += 1;
                    table.on_tick(now).unwrap();
                }
                // Yield phase.
                24..=31 => {
                    table.yield_current(current).unwrap();
                }
                32 => {
                    table
                        .sleep_current(current, now, sleep_ticks_for(current))
                        .unwrap();
                }
                33 => {
                    table
                        .sleep_current(current, now, sleep_ticks_for(current))
                        .unwrap();
                }
                _ => {
                    table.exit_current(current).unwrap();
                }
            }
            assert!(table.validate());
            assert!(ticks <= TICK_CAP, "simulation must stay under cap");
        }
        for id in 1..=WORKERS {
            assert_eq!(table.yield_count(id), YIELDS_PER_WORKER);
            assert_eq!(table.sleep_count(id), SLEEPS_PER_WORKER);
            assert_eq!(table.wake_count(id), SLEEPS_PER_WORKER);
            assert_eq!(
                table.run_count(id),
                table.preempt_count(id) + table.yield_count(id) + table.sleep_count(id) + 1
            );
        }
        assert_eq!(
            ticks,
            (table.preempt_total() - table.deferred_preemptions())
                + table.quantum_ticks()
                + table.solo_ticks()
                + table.idle_ticks()
                + table.stop_ticks()
        );
        assert_eq!(
            table.switches(),
            table.preempt_total()
                + table.yield_total()
                + table.sleep_switches()
                + table.exits()
                + table.boot_dispatches()
                + table.idle_dispatches()
        );
        assert!(table.idle_entries() >= 1);
        assert!(table.idle_ticks() >= 1);
        assert_eq!(table.queue_len(), 0);
        assert!(table.queue_max_len() <= (WORKERS - 1) as usize);
        for id in 1..=CAPACITY {
            table.reap(id).unwrap();
        }
        assert!(table.all_reaped());
    }

    #[test]
    fn lock_depth_if_restore_and_irq_rules() {
        let mut lock = IrqLock::new();
        // Unlock without lock and heap entry without lock reject.
        assert_eq!(lock.release(true), Err(SchedError::Lock));
        assert_eq!(lock.depth(), 0);
        assert_eq!(lock.check_heap_entry(), Err(SchedError::Lock));
        // Nested acquisition restores the exact saved IF each
        // time: inner saved IF=0, outer saved IF=1.
        let outer = lock.acquire(true).unwrap();
        assert!(outer);
        assert_eq!(lock.check_heap_entry(), Ok(()));
        assert_eq!(lock.check_switch(), Err(SchedError::Lock));
        let inner = lock.acquire(false).unwrap();
        assert!(!inner);
        assert_eq!(lock.max_depth(), 2);
        assert_eq!(lock.release(inner), Ok(false));
        assert_eq!(lock.release(outer), Ok(true));
        assert_eq!(lock.depth(), 0);
        assert_eq!(lock.acquisitions(), lock.releases());
        // Boot-context acquisition restores IF=0.
        let boot = lock.acquire(false).unwrap();
        assert_eq!(lock.release(boot), Ok(false));
        // IRQ context: lock and heap entry are classed rejections.
        lock.set_in_irq(true);
        assert_eq!(lock.acquire(true), Err(SchedError::IrqAlloc));
        assert_eq!(lock.check_heap_entry(), Err(SchedError::IrqAlloc));
        assert_eq!(lock.irq_alloc_rejected(), 2);
        lock.set_in_irq(false);
        assert_eq!(lock.depth(), 0);
    }

    #[test]
    fn switch_with_lock_held_is_rejected() {
        let mut table = table_with_workers();
        table.boot_action().unwrap();
        let saved = table.lock_mut().acquire(true).unwrap();
        assert_eq!(table.yield_current(1), Err(SchedError::Lock));
        assert_eq!(table.sleep_current(1, 0, 4), Err(SchedError::Lock));
        assert_eq!(table.exit_current(1), Err(SchedError::Lock));
        assert_eq!(table.on_tick(1), Err(SchedError::Lock));
        assert_eq!(table.current(), 1);
        assert_eq!(table.switches(), 1);
        table.lock_mut().release(saved).unwrap();
        assert!(table.yield_current(1).is_ok());
    }

    #[test]
    fn deferred_preempt_at_unlock_counts_once() {
        let mut table = table_with_workers();
        table.boot_action().unwrap();
        // Expire the quantum with an empty queue (solo would
        // reset it, so model the pending state directly): run
        // three quantum ticks, then make the fourth tick land
        // while need-resched is pending and a worker is Ready by
        // yielding the others back is complex; instead set the
        // exact pending state the unlock check consumes.
        for tick in 1..QUANTUM_TICKS {
            table.on_tick(tick).unwrap();
        }
        assert!(table.need_resched());
        assert_eq!(table.deferred_preempt(), None, "quantum not expired");
        table.quantum_used[1] = QUANTUM_TICKS;
        assert_eq!(table.deferred_preempt(), Some((1, 2)));
        assert_eq!(table.preempt_total(), 1);
        assert_eq!(table.deferred_preemptions(), 1);
        assert!(!table.need_resched());
        assert_eq!(table.deferred_preempt(), None, "exactly once");
        assert!(table.validate());
    }

    #[test]
    fn illegal_transitions_change_nothing() {
        let mut table = table_with_workers();
        assert_eq!(table.sleep_current(1, 0, 0), Err(SchedError::InvalidSleep));
        assert_eq!(
            table.yield_current(BOOT_ID),
            Err(SchedError::IllegalTransition)
        );
        assert_eq!(table.exit_current(1), Err(SchedError::IllegalTransition));
        assert_eq!(table.reap(99), Err(SchedError::UnknownThread));
        assert_eq!(table.switches(), 0);
        assert!(table.validate());

        table.boot_action().unwrap();
        assert_eq!(table.boot_action(), Err(SchedError::IllegalTransition));
        assert_eq!(table.yield_current(2), Err(SchedError::IllegalTransition));
        assert_eq!(
            table.sleep_current(2, 0, 4),
            Err(SchedError::IllegalTransition)
        );
        assert_eq!(table.exit_current(2), Err(SchedError::IllegalTransition));
        assert_eq!(table.reap(1), Err(SchedError::IllegalTransition));
        assert_eq!(table.current(), 1);
        assert!(table.validate());

        // Double enqueue is a queue error and changes nothing.
        let mut queue = RunQueue::new();
        queue.enqueue(1).unwrap();
        assert_eq!(queue.enqueue(1), Err(SchedError::Queue));
        assert_eq!(queue.enqueue(BOOT_ID), Err(SchedError::Queue));
        assert_eq!(queue.len, 1);
    }

    #[test]
    fn stop_tick_from_worker_and_idle() {
        let mut table = table_with_workers();
        table.boot_action().unwrap();
        assert_eq!(table.on_stop_tick(), Ok(TickAction::Stop { id: 1 }));
        assert_eq!(table.current(), BOOT_ID);
        assert_eq!(table.state(1), Some(SchedState::Retained));
        assert_eq!(table.stop_ticks(), 1);

        let mut table = table_with_workers();
        table.boot_action().unwrap();
        for id in 1..=WORKERS {
            table.sleep_current(id, 0, sleep_ticks_for(id)).unwrap();
        }
        assert_eq!(table.boot_action(), Ok(BootAction::Idle));
        let switches = table.switches();
        assert_eq!(table.on_stop_tick(), Ok(TickAction::Stop { id: BOOT_ID }));
        assert_eq!(table.switches(), switches, "idle stop needs no switch");
        assert_eq!(table.stop_ticks(), 1);
    }

    #[test]
    fn retain_all_is_terminal() {
        let mut table = table_with_workers();
        table.boot_action().unwrap();
        table.retain_all();
        assert_eq!(table.state(1), Some(SchedState::Retained));
        assert_eq!(table.queue_len(), 0);
        assert_eq!(table.yield_current(1), Err(SchedError::IllegalTransition));
        assert_eq!(table.reap(1), Err(SchedError::IllegalTransition));
    }

    #[test]
    fn victim_kill_accounting_and_reap() {
        // Without victim mode worker 5 is a capacity worker and
        // kill is illegal.
        let mut table = table_with_workers();
        assert_eq!(table.state(VICTIM_ID), Some(SchedState::New));
        assert_eq!(
            table.kill_current(VICTIM_ID),
            Err(SchedError::IllegalTransition)
        );
        assert_eq!(table.kills(), 0);

        // Victim mode: queued at the FIFO tail, dispatched after
        // the script workers yield around, killed exactly once.
        let mut table = SchedTable::new();
        table.enable_victim().unwrap();
        assert!(table.enable_victim().is_err(), "exactly once");
        for _ in 0..CAPACITY {
            table.create().unwrap();
        }
        assert_eq!(table.state(VICTIM_ID), Some(SchedState::Ready));
        assert_eq!(table.queue_len(), (WORKERS + 1) as usize);
        for id in 6..=CAPACITY {
            assert_eq!(table.state(id), Some(SchedState::New));
        }
        assert!(table.validate());
        assert_eq!(table.boot_action(), Ok(BootAction::Dispatch { id: 1 }));
        assert_eq!(table.queue_max_len(), WORKERS as usize);
        // Script workers cannot be killed; only the victim.
        assert_eq!(table.kill_current(1), Err(SchedError::IllegalTransition));
        for id in 1..=WORKERS {
            assert_eq!(
                table.yield_current(id),
                Ok(SwitchAction::To {
                    from: id,
                    to: id + 1
                })
            );
            assert!(table.validate());
        }
        assert_eq!(table.current(), VICTIM_ID);
        assert_eq!(table.first_runs(), (WORKERS + 1) as u64);
        // Lock held blocks the kill and changes nothing.
        let saved = table.lock_mut().acquire(true).unwrap();
        assert_eq!(table.kill_current(VICTIM_ID), Err(SchedError::Lock));
        assert_eq!(table.state(VICTIM_ID), Some(SchedState::Running));
        table.lock_mut().release(saved).unwrap();
        let switches = table.switches();
        table.kill_current(VICTIM_ID).unwrap();
        assert_eq!(table.state(VICTIM_ID), Some(SchedState::Killed));
        assert_eq!(table.current(), BOOT_ID);
        assert_eq!(table.kills(), 1);
        assert_eq!(table.switches(), switches + 1);
        assert!(table.validate());
        // Never resumed: boot dispatches a script worker, and a
        // second kill is illegal.
        assert_eq!(
            table.kill_current(VICTIM_ID),
            Err(SchedError::IllegalTransition)
        );
        assert_eq!(table.boot_action(), Ok(BootAction::Dispatch { id: 1 }));
        // Exit the script workers; closure requires the kill.
        for id in 1..=WORKERS {
            table.exit_current(id).unwrap();
            if id < WORKERS {
                assert_eq!(table.boot_action(), Ok(BootAction::Dispatch { id: id + 1 }));
            }
        }
        assert_eq!(table.boot_action(), Ok(BootAction::Complete));
        assert_eq!(
            table.switches(),
            table.preempt_total()
                + table.yield_total()
                + table.sleep_switches()
                + table.exits()
                + table.kills()
                + table.boot_dispatches()
                + table.idle_dispatches()
        );
        for id in 1..=CAPACITY {
            table.reap(id).unwrap();
        }
        assert!(table.all_reaped());
    }

    #[test]
    fn ownership_cycles_and_cap_closure() {
        let mut owner = TickOwnership::new();
        assert!(owner.entry(0x40).is_none());
        assert_eq!(owner.state, OwnerState::Retained);

        let mut owner = TickOwnership::new();
        assert!(owner.arm().is_some());
        for _ in 0..20 {
            assert!(owner.entry(0x40).is_some());
            assert!(owner.eoi().is_some());
            assert!(owner.cycle().is_some());
        }
        assert!(owner.close().is_some());
        assert_eq!(owner.state, OwnerState::Closed);

        let mut owner = TickOwnership::new();
        assert!(owner.arm().is_some());
        assert!(owner.spurious_entry(0xff).is_some());
        assert_eq!(owner.eois, 0, "spurious never acknowledges");
        assert!(owner.entry(0x40).is_some());
        assert!(owner.eoi().is_some());
        assert!(owner.cycle().is_some());
        assert!(owner.close().is_none(), "spurious blocks closure");

        let mut owner = TickOwnership::new();
        assert!(owner.arm().is_some());
        for _ in 0..TICK_CAP {
            assert!(owner.entry(0x40).is_some());
            assert!(owner.eoi().is_some());
            assert!(owner.cycle().is_some());
        }
        assert_eq!(owner.state, OwnerState::Closed);
        assert_eq!((owner.ticks, owner.eois), (TICK_CAP, TICK_CAP));
    }
}
