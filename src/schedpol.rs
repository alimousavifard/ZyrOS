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
        if id == BOOT_ID || id > WORKERS || self.len >= QUEUE_CAPACITY || self.contains(id) {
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
                || id > WORKERS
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
        if id <= WORKERS {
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
        if self.all_script_exited() {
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

    /// Boot reaps an Exited worker, or a New capacity worker that
    /// never ran.
    pub fn reap(&mut self, id: u32) -> Result<(), SchedError> {
        let state = self.state(id).ok_or(SchedError::UnknownThread)?;
        if id == BOOT_ID
            || self.current != BOOT_ID
            || !matches!(state, SchedState::Exited | SchedState::New)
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
        SLEEPS_PER_WORKER, WORKERS, WORK_UNITS, YIELDS_PER_WORKER,
    };
    use crate::arch;
    use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
    use crate::arch::x86_64::exceptions::schedpol as gates;
    use crate::arch::x86_64::paging_inspect::PageTableInspector;
    use crate::arch::x86_64::serial;
    use crate::memory::heap::KernelHeap;
    use crate::memory::{
        BuddyFreeBlockSlot, BuddyZoneClass, ClaimedBuddyZoneManager, FrameSize, MemoryRegion,
        MemoryRegionKind, MemoryRegionSource, MemoryZoneClassPolicy, MemoryZonePlan,
        PhysicalFrameAllocator, PhysicalMemoryDomain, PhysicalMemoryDomainOwner, VirtualAddress,
    };
    use crate::thread::{
        context_switch, initial_frame, schedpol_trampoline_address, Tcb, ThreadState,
        MIN_STACK_HEADROOM_BYTES, STACK_BYTES, STACK_CANARY_BYTES, STACK_FILL_PATTERN, STACK_ORDER,
    };

    const PAGE_BYTES: u64 = 4096;
    const ZONE_FRAMES: u64 = 32;
    const ZONE_ORDER: u8 = 5;
    const ZONE_BYTES: u64 = PAGE_BYTES * ZONE_FRAMES;
    const BUFFER_BYTES: usize = 256 * 1024;
    const ARENA_ORDER: u8 = 3;
    const ARENA_FRAMES: u64 = 1 << ARENA_ORDER;
    const ARENA_BYTES: usize = (ARENA_FRAMES * PAGE_BYTES) as usize;
    const FREE_BLOCK_SLOTS: usize = 32;

    // 64 KiB matches the linker script .bss alignment; the 256 KiB
    // span then always contains a 128 KiB-aligned zone window.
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
    #[link_section = ".bss.zyros_kernel_schedpol"]
    static mut SCHEDPOL_MEMORY: SchedpolMemory = SchedpolMemory([0; BUFFER_BYTES]);

    static SCHEDPOL_DOMAIN_OWNER: PhysicalMemoryDomainOwner = PhysicalMemoryDomainOwner::new();

    #[derive(Clone, Copy)]
    struct DedicatedRegion {
        region: MemoryRegion,
    }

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

    /// Verify the dedicated backing buffer is physically
    /// contiguous, supervisor-writable through both its kernel
    /// alias and the HHDM, and return its physical base. Called
    /// by the APIC transaction adapter, which owns the page-table
    /// inspector.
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

    fn check_worker_tcb(id: u32) {
        let tcb = tcb_ptr(id);
        // SAFETY: heap TCB created in execute, exclusively owned;
        // the worker is not running when boot/schedule checks it,
        // except the outgoing worker, suspended with IF clear.
        unsafe {
            if tcb.is_null() || !(*tcb).canary_intact() {
                fail("canary", id as u64);
            }
            if id <= WORKERS
                && (!(*tcb).saved_rsp_in_bounds() || !canary_zone_intact((*tcb).stack_base))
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
        let mut tcb_offsets = [0usize; CAPACITY as usize];
        let mut stack_allocations: [Option<_>; WORKERS as usize] = [None, None, None, None];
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
                let stack_base = match hhdm_offset.checked_add(allocation.physical_start()) {
                    Some(address) => address,
                    None => fail("stack-claim", id as u64 + 200),
                };
                stack_words(stack_base).fill(STACK_FILL_PATTERN);
                let (saved_rsp, words) = initial_frame(
                    stack_base,
                    schedpol_trampoline_address(),
                    tcb_address,
                    worker_entry as *const () as usize as u64,
                    id as u64,
                );
                for (byte_offset, word) in words {
                    stack_words(stack_base)[byte_offset / 8] = word;
                }
                // SAFETY: heap TCB created above, not running.
                unsafe {
                    (*tcb).saved_rsp = saved_rsp;
                    (*tcb).stack_base = stack_base;
                    (*tcb).stack_top = stack_base + STACK_BYTES as u64;
                    (*tcb).entry = worker_entry as *const () as usize as u64;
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
                let (mark, headroom) = watermark((*tcb).stack_base);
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
        for slot in 0..WORKERS as usize {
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
}

#[cfg(not(test))]
pub use guest::{execute, on_tick, verify_buffer, EngineSnapshot};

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
