// SPDX-License-Identifier: MIT OR Apache-2.0
//! NV-01a unified kernel+user dispatcher model (ADR-086).
//!
//! Pure, allocation-free host model for the isolated
//! `unified-sched` profile: one FIFO run queue holding both
//! kernel workers and user processes, one tick classification
//! (every tick exactly once: `kernel_worker`, `user_quantum`,
//! `user_preempt` or `idle`; dispatcher/IRQ ticks are counted
//! separately and asserted zero by the guest), quantum
//! [`QUANTUM_TICKS`] reset on dispatch, expiry always preempts
//! to the boot dispatcher (even solo, so a lone entity is really
//! switched out and back in), unified sleep/wake, and CR3-load
//! accounting recomputed from the root-transition matrix
//! (kernel root / user root 1 / user root 2): a load happens
//! exactly when consecutive dispatches (or an idle entry) name
//! different roots. The guest adapter owns all hardware access
//! (context switches, `iretq` entry, CR3 loads, EOI); this core
//! only decides legality and exact accounting so it is
//! host-testable without pointers, standalone via `rustc --test`.
//!
//! Timing evidence is count-based only (the UM-02b lesson): tick,
//! EOI and ISR-evidence identities, classification sums, floors
//! and sleep lower bounds. No elapsed-time bound exists here;
//! the tick cap is a watchdog only.

/// Kernel workers in the NV-01a script.
pub const WORKERS: u64 = 2;
/// User processes in the NV-01a script.
pub const USERS: u64 = 2;
/// Total script entities (workers first, then users).
pub const ENTITIES: usize = (WORKERS + USERS) as usize;
/// Quantum in ticks for every entity kind, reset on dispatch.
pub const QUANTUM_TICKS: u64 = 4;
/// Tick-cap watchdog: a wedged script fails instead of hanging.
pub const TICK_CAP: u64 = 1024;
/// Minimum preemptions per entity (floor, not exact). Workers
/// spin until reached; user compute is sized for it (UM-02b).
pub const MIN_PREEMPTIONS: u64 = 4;
/// Exact voluntary yields per kernel worker.
pub const WORKER_YIELDS: u64 = 4;
/// Exact sleeps (and wakes) per kernel worker.
pub const WORKER_SLEEPS: u64 = 2;
/// Exact locked heap blocks allocated and freed per worker.
pub const WORKER_HEAP_BLOCKS: u64 = 8;
/// Exact work units each worker completes in the compute phase
/// (KS-01b sizing).
pub const WORKER_WORK_UNITS: u64 = 6_000_000;
/// Exact voluntary yields per user process.
pub const USER_YIELDS: u64 = 2;
/// Exact sleeps (and wakes) per user process.
pub const USER_SLEEPS: u64 = 1;
/// Exact compute iterations per user process (UM-02b sizing).
#[allow(dead_code)]
pub const USER_COMPUTE_ITERS: u64 = 24_000_000;
/// Scripted clean-exit codes: pid 1 exits 42, pid 2 exits 7.
pub const USER_EXIT_CODES: [u64; 2] = [42, 7];
/// Maximum accepted sleep duration in ticks (ABI v0.1 cap).
pub const SLEEP_MAX_TICKS: u64 = 4096;

/// Initial staggered sleep per entity id (1..=4): every entity
/// sleeps before its compute phase, so the boot idle window is
/// forced by construction (all four blocked, earliest wake at
/// tick 32) rather than by compute timing.
pub const fn initial_sleep_ticks(id: u64) -> u64 {
    32 * id
}

/// Second sleep per kernel worker (id 1..=2), after the yield
/// phase; user processes sleep only the initial sleep.
pub const fn worker_second_sleep_ticks(id: u64) -> u64 {
    16 + 8 * id
}

/// Total requested sleep ticks across the whole script.
pub const SLEEP_REQUESTED_TOTAL: u64 = initial_sleep_ticks(1)
    + worker_second_sleep_ticks(1)
    + initial_sleep_ticks(2)
    + worker_second_sleep_ticks(2)
    + initial_sleep_ticks(3)
    + initial_sleep_ticks(4);
/// Total sleeps (and wakes) across the whole script.
pub const SLEEPS_TOTAL: u64 = WORKERS * WORKER_SLEEPS + USERS * USER_SLEEPS;
/// Total voluntary yields across the whole script.
pub const YIELDS_TOTAL: u64 = WORKERS * WORKER_YIELDS + USERS * USER_YIELDS;
/// Total getpid syscalls (one per user process).
pub const GETPID_TOTAL: u64 = USERS;
/// Total user syscalls: getpid + yields + sleep + exit per user.
pub const USER_SYSCALLS_TOTAL: u64 = USERS * (1 + USER_YIELDS + USER_SLEEPS + 1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKind {
    KernelWorker,
    UserProcess,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityState {
    Ready,
    Running,
    Blocked,
    Exited,
}

/// Which root an entity (or the idle boot context) runs on.
/// Workers and idle share the kernel root; each user process has
/// its own cloned root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootClass {
    Kernel = 0,
    User1 = 1,
    User2 = 2,
}

impl RootClass {
    pub const fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnifiedError {
    Capacity,
    UnknownEntity,
    IllegalTransition,
    InvalidSleep,
    Queue,
}

/// Classification of one claimed tick. Every tick is exactly one
/// of these, so `ticks == kernel_worker_ticks + user_quantum_ticks
/// + user_preempt_ticks + idle_ticks` in a clean run, with
/// dispatcher/IRQ ticks asserted zero separately. A worker
/// quantum-expiry tick counts as `kernel_worker` (the tick landed
/// in worker code) and also as a worker preemption; a user
/// expiry tick counts as `user_preempt` instead of
/// `user_quantum`, mirroring UM-02b.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickAction {
    /// Quantum not yet expired; the Running entity continues.
    Resume { id: u64 },
    /// Quantum expired; the entity is requeued and control
    /// returns to the boot dispatcher, which picks the queue
    /// head (possibly the same entity when solo).
    PreemptToBoot { id: u64 },
    /// Tick delivered to the idle boot context; due sleepers
    /// woke before classification. Resume the idle wait; the
    /// dispatcher loop re-checks the queue.
    Idle { woke: u64 },
    /// Tick delivered while the boot dispatcher itself was
    /// running (not idle). Counted, never a statistic: the
    /// guest fails retained. Dispatcher slices run IF-clear, so
    /// this must stay zero.
    Dispatcher,
}

/// One boot-dispatcher dispatch decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dispatch {
    pub id: u64,
    pub kind: EntityKind,
    pub root: RootClass,
    /// A CR3 load is required before this dispatch (the root
    /// differs from the previously active root).
    pub cr3_load: bool,
    pub first_run: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entity {
    kind: EntityKind,
    state: EntityState,
    quantum_used: u64,
    dispatches: u64,
    preemptions: u64,
    yields: u64,
    sleeps: u64,
    wakes: u64,
    sleep_requested: u64,
    sleep_observed: u64,
    sleep_slack_max: u64,
    wake_tick: u64,
    sleep_start: u64,
    exit_code: u64,
}

impl Entity {
    const fn new(kind: EntityKind) -> Self {
        Self {
            kind,
            state: EntityState::Ready,
            quantum_used: 0,
            dispatches: 0,
            preemptions: 0,
            yields: 0,
            sleeps: 0,
            wakes: 0,
            sleep_requested: 0,
            sleep_observed: 0,
            sleep_slack_max: 0,
            wake_tick: 0,
            sleep_start: 0,
            exit_code: 0,
        }
    }

    const fn root(self, id: u64) -> RootClass {
        match self.kind {
            EntityKind::KernelWorker => RootClass::Kernel,
            // User entity ids are 3 and 4 (pids 1 and 2).
            EntityKind::UserProcess => {
                if id == WORKERS + 1 {
                    RootClass::User1
                } else {
                    RootClass::User2
                }
            }
        }
    }
}

/// The unified table: one FIFO queue, at most one Running
/// entity, boot idle as a dispatcher state (never queued).
/// Rejected operations leave the table unchanged.
pub struct UnifiedTable {
    entities: [Option<Entity>; ENTITIES],
    created: usize,
    queue: [u64; ENTITIES],
    queue_len: usize,
    queue_max_len: usize,
    current: Option<u64>,
    idle_waiting: bool,
    idle_pending_dispatch: bool,
    need_resched: bool,
    last_root: RootClass,
    // Tick classification counters.
    kernel_worker_ticks: u64,
    user_quantum_ticks: u64,
    user_preempt_ticks: u64,
    idle_ticks: u64,
    dispatcher_ticks: u64,
    irq_ticks: u64,
    // Switch accounting.
    dispatches: u64,
    preemptions: u64,
    deferred_preemptions: u64,
    yields: u64,
    sleep_switches: u64,
    resumes: u64,
    exits: u64,
    first_runs: u64,
    idle_entries: u64,
    idle_dispatches: u64,
    queue_final_len: u64,
    // Root-transition matrix over dispatches: [from][to].
    transitions: [[u64; 3]; 3],
    cr3_loads: u64,
    idle_cr3_loads: u64,
}

impl Default for UnifiedTable {
    fn default() -> Self {
        Self::new()
    }
}

impl UnifiedTable {
    pub const fn new() -> Self {
        Self {
            entities: [None; ENTITIES],
            created: 0,
            queue: [0; ENTITIES],
            queue_len: 0,
            queue_max_len: 0,
            current: None,
            idle_waiting: false,
            idle_pending_dispatch: false,
            need_resched: false,
            last_root: RootClass::Kernel,
            kernel_worker_ticks: 0,
            user_quantum_ticks: 0,
            user_preempt_ticks: 0,
            idle_ticks: 0,
            dispatcher_ticks: 0,
            irq_ticks: 0,
            dispatches: 0,
            preemptions: 0,
            deferred_preemptions: 0,
            yields: 0,
            sleep_switches: 0,
            resumes: 0,
            exits: 0,
            first_runs: 0,
            idle_entries: 0,
            idle_dispatches: 0,
            queue_final_len: 0,
            transitions: [[0; 3]; 3],
            cr3_loads: 0,
            idle_cr3_loads: 0,
        }
    }

    fn entity(&self, id: u64) -> Option<&Entity> {
        if id == 0 || id as usize > ENTITIES {
            return None;
        }
        self.entities[(id - 1) as usize].as_ref()
    }

    fn entity_mut(&mut self, id: u64) -> Option<&mut Entity> {
        if id == 0 || id as usize > ENTITIES {
            return None;
        }
        self.entities[(id - 1) as usize].as_mut()
    }

    fn enqueue(&mut self, id: u64) -> Result<(), UnifiedError> {
        if self.queue_len >= ENTITIES {
            return Err(UnifiedError::Queue);
        }
        self.queue[self.queue_len] = id;
        self.queue_len += 1;
        if self.queue_len > self.queue_max_len {
            self.queue_max_len = self.queue_len;
        }
        Ok(())
    }

    fn dequeue_head(&mut self) -> Option<u64> {
        if self.queue_len == 0 {
            return None;
        }
        let id = self.queue[0];
        let mut index = 0;
        while index + 1 < self.queue_len {
            self.queue[index] = self.queue[index + 1];
            index += 1;
        }
        self.queue_len -= 1;
        self.queue[self.queue_len] = 0;
        Some(id)
    }

    /// Create the next script entity (workers first, then users,
    /// in id order) and queue it Ready at the FIFO tail.
    pub fn create(&mut self, kind: EntityKind) -> Result<u64, UnifiedError> {
        if self.created >= ENTITIES {
            return Err(UnifiedError::Capacity);
        }
        let expected = if (self.created as u64) < WORKERS {
            EntityKind::KernelWorker
        } else {
            EntityKind::UserProcess
        };
        if kind != expected {
            return Err(UnifiedError::IllegalTransition);
        }
        let id = self.created as u64 + 1;
        self.entities[self.created] = Some(Entity::new(kind));
        self.created += 1;
        self.enqueue(id)?;
        Ok(id)
    }

    pub fn created(&self) -> usize {
        self.created
    }

    pub fn current(&self) -> Option<u64> {
        self.current
    }

    #[allow(dead_code)]
    pub fn need_resched(&self) -> bool {
        self.need_resched
    }

    pub fn queue_len(&self) -> usize {
        self.queue_len
    }

    #[allow(dead_code)]
    pub fn queue_max_len(&self) -> usize {
        self.queue_max_len
    }

    pub fn state(&self, id: u64) -> Option<EntityState> {
        self.entity(id).map(|entity| entity.state)
    }

    pub fn kind(&self, id: u64) -> Option<EntityKind> {
        self.entity(id).map(|entity| entity.kind)
    }

    pub fn dispatches(&self) -> u64 {
        self.dispatches
    }

    pub fn preemptions(&self) -> u64 {
        self.preemptions
    }

    pub fn deferred_preemptions(&self) -> u64 {
        self.deferred_preemptions
    }

    pub fn yields(&self) -> u64 {
        self.yields
    }

    #[allow(dead_code)]
    pub fn sleep_switches(&self) -> u64 {
        self.sleep_switches
    }

    pub fn resumes(&self) -> u64 {
        self.resumes
    }

    pub fn exits(&self) -> u64 {
        self.exits
    }

    #[allow(dead_code)]
    pub fn first_runs(&self) -> u64 {
        self.first_runs
    }

    #[allow(dead_code)]
    pub fn idle_entries(&self) -> u64 {
        self.idle_entries
    }

    pub fn idle_dispatches(&self) -> u64 {
        self.idle_dispatches
    }

    pub fn kernel_worker_ticks(&self) -> u64 {
        self.kernel_worker_ticks
    }

    pub fn user_quantum_ticks(&self) -> u64 {
        self.user_quantum_ticks
    }

    pub fn user_preempt_ticks(&self) -> u64 {
        self.user_preempt_ticks
    }

    pub fn idle_ticks(&self) -> u64 {
        self.idle_ticks
    }

    pub fn dispatcher_ticks(&self) -> u64 {
        self.dispatcher_ticks
    }

    #[allow(dead_code)]
    pub fn irq_ticks(&self) -> u64 {
        self.irq_ticks
    }

    pub fn transitions(&self) -> [[u64; 3]; 3] {
        self.transitions
    }

    pub fn cr3_loads(&self) -> u64 {
        self.cr3_loads
    }

    pub fn idle_cr3_loads(&self) -> u64 {
        self.idle_cr3_loads
    }

    #[allow(dead_code)]
    pub fn last_root(&self) -> RootClass {
        self.last_root
    }

    #[allow(dead_code)]
    pub fn entity_dispatches(&self, id: u64) -> u64 {
        self.entity(id).map_or(0, |entity| entity.dispatches)
    }

    pub fn entity_preemptions(&self, id: u64) -> u64 {
        self.entity(id).map_or(0, |entity| entity.preemptions)
    }

    pub fn entity_yields(&self, id: u64) -> u64 {
        self.entity(id).map_or(0, |entity| entity.yields)
    }

    pub fn entity_sleeps(&self, id: u64) -> u64 {
        self.entity(id).map_or(0, |entity| entity.sleeps)
    }

    pub fn entity_wakes(&self, id: u64) -> u64 {
        self.entity(id).map_or(0, |entity| entity.wakes)
    }

    pub fn entity_exit_code(&self, id: u64) -> u64 {
        self.entity(id).map_or(0, |entity| entity.exit_code)
    }

    pub fn sleep_requested_total(&self) -> u64 {
        self.entities
            .iter()
            .filter_map(|entity| entity.as_ref())
            .map(|entity| entity.sleep_requested)
            .sum()
    }

    pub fn sleep_observed_total(&self) -> u64 {
        self.entities
            .iter()
            .filter_map(|entity| entity.as_ref())
            .map(|entity| entity.sleep_observed)
            .sum()
    }

    #[allow(dead_code)]
    pub fn sleep_slack_max(&self) -> u64 {
        self.entities
            .iter()
            .filter_map(|entity| entity.as_ref())
            .map(|entity| entity.sleep_slack_max)
            .max()
            .unwrap_or(0)
    }

    pub fn sleeps_total(&self) -> u64 {
        self.entities
            .iter()
            .filter_map(|entity| entity.as_ref())
            .map(|entity| entity.sleeps)
            .sum()
    }

    pub fn wakes_total(&self) -> u64 {
        self.entities
            .iter()
            .filter_map(|entity| entity.as_ref())
            .map(|entity| entity.wakes)
            .sum()
    }

    #[allow(dead_code)]
    pub fn live_count(&self) -> u64 {
        self.entities
            .iter()
            .filter_map(|entity| entity.as_ref())
            .filter(|entity| entity.state != EntityState::Exited)
            .count() as u64
    }

    pub fn blocked_count(&self) -> u64 {
        self.entities
            .iter()
            .filter_map(|entity| entity.as_ref())
            .filter(|entity| entity.state == EntityState::Blocked)
            .count() as u64
    }

    pub fn all_exited(&self) -> bool {
        self.created == ENTITIES
            && self
                .entities
                .iter()
                .filter_map(|entity| entity.as_ref())
                .all(|entity| entity.state == EntityState::Exited)
    }

    /// Structural invariants, checked by the guest after every
    /// transition and by the host tests: queue holds exactly the
    /// Ready entities once each, at most one Running and it is
    /// `current`, Blocked entities are never queued, Exited
    /// entities are never queued or current.
    pub fn validate(&self) -> bool {
        let mut ready = 0usize;
        let mut running = 0usize;
        for (index, slot) in self.entities.iter().enumerate() {
            let id = index as u64 + 1;
            match slot {
                None => {
                    if index < self.created {
                        return false;
                    }
                }
                Some(entity) => {
                    let queued = self.queue[..self.queue_len].contains(&id);
                    match entity.state {
                        EntityState::Ready => {
                            ready += 1;
                            if !queued || self.current == Some(id) {
                                return false;
                            }
                        }
                        EntityState::Running => {
                            running += 1;
                            if queued || self.current != Some(id) {
                                return false;
                            }
                        }
                        EntityState::Blocked | EntityState::Exited => {
                            if queued || self.current == Some(id) {
                                return false;
                            }
                        }
                    }
                }
            }
        }
        if ready != self.queue_len || running > 1 {
            return false;
        }
        if self.current.is_some() != (running == 1) {
            return false;
        }
        // Queue entries are distinct created Ready ids.
        for index in 0..self.queue_len {
            let id = self.queue[index];
            if self.state(id) != Some(EntityState::Ready) {
                return false;
            }
            if self.queue[..index].contains(&id) {
                return false;
            }
        }
        true
    }

    /// Boot-dispatcher dispatch: pop the FIFO head, mark it
    /// Running with a fresh quantum, and account the root
    /// transition (a CR3 load exactly when the root changes).
    /// `Ok(None)` when the queue is empty (idle or complete).
    pub fn dispatch_next(&mut self) -> Result<Option<Dispatch>, UnifiedError> {
        if self.current.is_some() || self.idle_waiting {
            return Err(UnifiedError::IllegalTransition);
        }
        let Some(id) = self.dequeue_head() else {
            return Ok(None);
        };
        let entity = self.entity_mut(id).ok_or(UnifiedError::UnknownEntity)?;
        if entity.state != EntityState::Ready {
            return Err(UnifiedError::IllegalTransition);
        }
        let kind = entity.kind;
        let root = entity.root(id);
        let first_run = entity.dispatches == 0;
        entity.state = EntityState::Running;
        entity.quantum_used = 0;
        entity.dispatches += 1;
        self.current = Some(id);
        self.dispatches += 1;
        if first_run {
            self.first_runs += 1;
        }
        self.transitions[self.last_root.index()][root.index()] += 1;
        let cr3_load = self.last_root != root;
        if cr3_load {
            self.cr3_loads += 1;
        }
        self.last_root = root;
        self.need_resched = false;
        if self.idle_pending_dispatch {
            self.idle_pending_dispatch = false;
            self.idle_dispatches += 1;
        }
        Ok(Some(Dispatch {
            id,
            kind,
            root,
            cr3_load,
            first_run,
        }))
    }

    /// Enter the boot idle wait: queue empty, at least one live
    /// entity Blocked, nothing Running. Idle runs on the kernel
    /// root; returns whether a CR3 load is required first.
    pub fn begin_idle(&mut self) -> Result<bool, UnifiedError> {
        if self.current.is_some()
            || self.idle_waiting
            || self.queue_len != 0
            || self.blocked_count() == 0
        {
            return Err(UnifiedError::IllegalTransition);
        }
        self.idle_waiting = true;
        self.idle_pending_dispatch = true;
        self.idle_entries += 1;
        let cr3_load = self.last_root != RootClass::Kernel;
        if cr3_load {
            self.idle_cr3_loads += 1;
        }
        self.last_root = RootClass::Kernel;
        Ok(cr3_load)
    }

    /// Leave the idle wait after a wake (tick or spurious). The
    /// dispatcher loop then dispatches or re-enters idle.
    pub fn end_idle(&mut self) -> Result<(), UnifiedError> {
        if !self.idle_waiting {
            return Err(UnifiedError::IllegalTransition);
        }
        self.idle_waiting = false;
        self.need_resched = false;
        Ok(())
    }

    fn wake_due(&mut self, now: u64) -> u64 {
        let mut woke = 0u64;
        for id in 1..=ENTITIES as u64 {
            let due = match self.entity(id) {
                Some(entity) => entity.state == EntityState::Blocked && entity.wake_tick <= now,
                None => false,
            };
            if !due {
                continue;
            }
            let entity = self.entity_mut(id).expect("due entity");
            entity.state = EntityState::Ready;
            entity.wakes += 1;
            let observed = now.saturating_sub(entity.sleep_start);
            entity.sleep_observed += observed;
            let slack = observed.saturating_sub(entity.wake_tick - entity.sleep_start);
            if slack > entity.sleep_slack_max {
                entity.sleep_slack_max = slack;
            }
            // Queue capacity is ENTITIES and a Blocked entity is
            // never queued, so this cannot fail.
            let _ = self.enqueue(id);
            woke += 1;
        }
        woke
    }

    /// Classify one delivered tick exactly once, after the
    /// handler's single EOI. Due sleepers wake before the
    /// decision (wake-before-decision, UM-02b rule).
    pub fn on_tick(&mut self, now: u64) -> TickAction {
        let woke = self.wake_due(now);
        if self.idle_waiting {
            self.idle_ticks += 1;
            self.need_resched = true;
            return TickAction::Idle { woke };
        }
        let Some(id) = self.current else {
            self.dispatcher_ticks += 1;
            return TickAction::Dispatcher;
        };
        self.need_resched = true;
        let entity = self.entity_mut(id).expect("running entity");
        entity.quantum_used += 1;
        let expired = entity.quantum_used >= QUANTUM_TICKS;
        match entity.kind {
            EntityKind::KernelWorker => {
                self.kernel_worker_ticks += 1;
            }
            EntityKind::UserProcess => {
                if expired {
                    self.user_preempt_ticks += 1;
                } else {
                    self.user_quantum_ticks += 1;
                }
            }
        }
        if !expired {
            return TickAction::Resume { id };
        }
        let entity = self.entity_mut(id).expect("running entity");
        entity.state = EntityState::Ready;
        entity.preemptions += 1;
        self.preemptions += 1;
        self.current = None;
        self.need_resched = false;
        let _ = self.enqueue(id);
        TickAction::PreemptToBoot { id }
    }

    /// A tick entry while the tick handler itself was already
    /// running. Counted and asserted zero; the handler runs
    /// IF-clear behind an ownership CAS, so this is unreachable
    /// in a clean run.
    #[allow(dead_code)]
    pub fn note_irq_tick(&mut self) {
        self.irq_ticks += 1;
    }

    fn return_to_boot(
        &mut self,
        id: u64,
        next_state: EntityState,
        requeue: bool,
    ) -> Result<(), UnifiedError> {
        if self.current != Some(id) {
            return Err(UnifiedError::IllegalTransition);
        }
        let entity = self.entity_mut(id).ok_or(UnifiedError::UnknownEntity)?;
        if entity.state != EntityState::Running {
            return Err(UnifiedError::IllegalTransition);
        }
        entity.state = next_state;
        self.current = None;
        self.need_resched = false;
        if requeue {
            self.enqueue(id)?;
        }
        Ok(())
    }

    /// Voluntary yield: Running -> Ready at the FIFO tail,
    /// control returns to the boot dispatcher.
    pub fn yield_current(&mut self, id: u64) -> Result<(), UnifiedError> {
        self.return_to_boot(id, EntityState::Ready, true)?;
        self.entity_mut(id).expect("yielded entity").yields += 1;
        self.yields += 1;
        Ok(())
    }

    /// Sleep until an absolute tick deadline. Duration zero or
    /// above the ABI cap is classed misuse, state unchanged.
    pub fn sleep_current(&mut self, id: u64, now: u64, duration: u64) -> Result<(), UnifiedError> {
        if duration == 0 || duration > SLEEP_MAX_TICKS {
            return Err(UnifiedError::InvalidSleep);
        }
        let wake_tick = now
            .checked_add(duration)
            .ok_or(UnifiedError::InvalidSleep)?;
        self.return_to_boot(id, EntityState::Blocked, false)?;
        let entity = self.entity_mut(id).expect("sleeping entity");
        entity.wake_tick = wake_tick;
        entity.sleep_start = now;
        entity.sleeps += 1;
        entity.sleep_requested += duration;
        self.sleep_switches += 1;
        Ok(())
    }

    /// Resumable syscall return (getpid): the user process goes
    /// back to Ready at the FIFO tail and the dispatcher picks
    /// the head, exactly as UM-02a/b syscall resume.
    pub fn syscall_resume(&mut self, id: u64) -> Result<(), UnifiedError> {
        if self.kind(id) != Some(EntityKind::UserProcess) {
            return Err(UnifiedError::IllegalTransition);
        }
        self.return_to_boot(id, EntityState::Ready, true)?;
        self.resumes += 1;
        Ok(())
    }

    /// Terminal exit: Running -> Exited with its exact code,
    /// never resumed, never queued.
    pub fn exit_current(&mut self, id: u64, code: u64) -> Result<(), UnifiedError> {
        self.return_to_boot(id, EntityState::Exited, false)?;
        self.entity_mut(id).expect("exited entity").exit_code = code;
        self.exits += 1;
        Ok(())
    }

    /// Deferred preemption check at heap-lock unlock (KH-02):
    /// if need-resched is pending and the Running worker's
    /// quantum has expired, preempt to the dispatcher now
    /// instead of waiting for the next tick. Counted inside
    /// preemptions and separately as a subset. With IF clear
    /// inside the lock a tick cannot deliver there, so in the
    /// guest this normally finds the handler has already acted
    /// at the expiry tick; the host model proves the path and
    /// the guest does not claim it while the count stays zero.
    pub fn deferred_preempt(&mut self) -> Option<u64> {
        let id = self.current?;
        if !self.need_resched || self.kind(id) != Some(EntityKind::KernelWorker) {
            return None;
        }
        if self.entity(id)?.quantum_used < QUANTUM_TICKS {
            return None;
        }
        self.return_to_boot(id, EntityState::Ready, true).ok()?;
        self.entity_mut(id).expect("deferred entity").preemptions += 1;
        self.preemptions += 1;
        self.deferred_preemptions += 1;
        Some(id)
    }

    /// Record the final queue length at controlled stop.
    #[allow(dead_code)]
    pub fn finish(&mut self) {
        self.queue_final_len = self.queue_len as u64;
    }

    pub fn queue_final_len(&self) -> u64 {
        self.queue_final_len
    }

    /// Count-based clean-run identities over the table alone
    /// (the guest joins tick/EOI/ISR and frame accounting).
    /// Host stalls add ticks and preemptions; every identity
    /// still holds, so nothing here bounds elapsed time.
    pub fn is_clean(&self, ticks: u64) -> bool {
        let preempt_min = (1..=ENTITIES as u64)
            .map(|id| self.entity_preemptions(id))
            .min()
            .unwrap_or(0);
        self.all_exited()
            && self.validate()
            && ticks > 0
            && ticks < TICK_CAP
            && ticks
                == self.kernel_worker_ticks
                    + self.user_quantum_ticks
                    + self.user_preempt_ticks
                    + self.idle_ticks
            && self.dispatcher_ticks == 0
            && self.irq_ticks == 0
            && self.kernel_worker_ticks > 0
            && self.user_quantum_ticks > 0
            && self.idle_ticks > 0
            && self.idle_entries >= 1
            && self.idle_dispatches >= 1
            && self.idle_dispatches <= self.idle_entries
            && preempt_min >= MIN_PREEMPTIONS
            && self.user_preempt_ticks
                == self.entity_preemptions(WORKERS + 1) + self.entity_preemptions(WORKERS + 2)
            && self.deferred_preemptions <= self.preemptions
            && self.dispatches
                == self.preemptions + self.yields + self.sleep_switches + self.resumes + self.exits
            && self.yields == YIELDS_TOTAL
            && self.sleep_switches == SLEEPS_TOTAL
            && self.sleeps_total() == SLEEPS_TOTAL
            && self.wakes_total() == SLEEPS_TOTAL
            && self.sleep_requested_total() == SLEEP_REQUESTED_TOTAL
            && self.sleep_observed_total() >= self.sleep_requested_total()
            && self.resumes == GETPID_TOTAL
            && self.exits == ENTITIES as u64
            && self.first_runs == ENTITIES as u64
            && self.entity_exit_code(WORKERS + 1) == USER_EXIT_CODES[0]
            && self.entity_exit_code(WORKERS + 2) == USER_EXIT_CODES[1]
            && self.queue_len == 0
            && self.current.is_none()
            && !self.need_resched
            && self.transitions.iter().flatten().sum::<u64>() == self.dispatches
            && self.cr3_loads
                == self.transitions[0][1]
                    + self.transitions[0][2]
                    + self.transitions[1][0]
                    + self.transitions[1][2]
                    + self.transitions[2][0]
                    + self.transitions[2][1]
    }
}

/// Engine evidence returned to the APIC probe for identity
/// checks and the `[USCHED-RESULT]` record. All counts are
/// exact; timing fields are the calibration/PM brackets only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnifiedSnapshot {
    pub dispatches: u64,
    pub switches: u64,
    pub preemptions: u64,
    pub deferred_preemptions: u64,
    pub preempts: [u64; ENTITIES],
    pub preempt_min: u64,
    pub yields: u64,
    pub sleeps: u64,
    pub wakes: u64,
    pub sleep_requested: u64,
    pub sleep_observed: u64,
    pub sleep_slack_max: u64,
    pub exits: u64,
    pub exit_code1: u64,
    pub exit_code2: u64,
    pub syscalls: u64,
    pub resumes: u64,
    pub getpid: u64,
    pub kernel_worker_ticks: u64,
    pub user_quantum_ticks: u64,
    pub user_preempt_ticks: u64,
    pub idle_ticks: u64,
    pub dispatcher_ticks: u64,
    pub irq_ticks: u64,
    pub idle_entries: u64,
    pub idle_dispatches: u64,
    pub first_runs: u64,
    pub queue_max_len: u64,
    pub queue_final_len: u64,
    pub transitions: [[u64; 3]; 3],
    pub cr3_loads: u64,
    pub idle_cr3_loads: u64,
    pub cr3_setup_loads: u64,
    pub cr3_total_loads: u64,
    pub worker_heap_allocs: u64,
    pub worker_heap_frees: u64,
    pub heap_allocs: u64,
    pub heap_frees: u64,
    pub heap_live_blocks: u64,
    pub heap_live_bytes: u64,
    pub lock_acquisitions: u64,
    pub lock_releases: u64,
    pub lock_max_depth: u64,
    pub lock_final_depth: u64,
    pub buddy_free_before: u64,
    pub buddy_free_after: u64,
    pub buddy_alloc_after: u64,
    pub frames_claimed: u64,
    pub frames_returned: u64,
    pub blocker_mask: u64,
    pub old_cr3: u64,
    pub kernel_cr3: u64,
    pub user_root1: u64,
    pub user_root2: u64,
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
    pub smep_advertised: u64,
    pub smap_advertised: u64,
    pub smep_enabled: u64,
    pub smap_enabled: u64,
    pub additions_removed: u64,
    pub switch_back_verified: u64,
    pub entry_watermark: u64,
    pub worker_watermark_max: u64,
    pub worker_headroom_min: u64,
    pub work_total: u64,
    pub results_sum: u64,
    pub abort: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table_with_entities() -> UnifiedTable {
        let mut table = UnifiedTable::new();
        assert_eq!(table.create(EntityKind::KernelWorker), Ok(1));
        assert_eq!(table.create(EntityKind::KernelWorker), Ok(2));
        assert_eq!(table.create(EntityKind::UserProcess), Ok(3));
        assert_eq!(table.create(EntityKind::UserProcess), Ok(4));
        assert!(table.validate());
        table
    }

    #[test]
    fn creation_order_and_capacity_are_fail_closed() {
        let mut table = UnifiedTable::new();
        assert_eq!(
            table.create(EntityKind::UserProcess),
            Err(UnifiedError::IllegalTransition)
        );
        assert_eq!(table.created(), 0);
        let mut table = table_with_entities();
        assert_eq!(
            table.create(EntityKind::KernelWorker),
            Err(UnifiedError::Capacity)
        );
        assert_eq!(table.queue_len(), ENTITIES);
        assert!(table.validate());
    }

    #[test]
    fn fifo_dispatch_and_root_transitions_recompute() {
        let mut table = table_with_entities();
        // Worker on the kernel root: no CR3 load.
        let dispatch = table.dispatch_next().unwrap().unwrap();
        assert_eq!(dispatch.id, 1);
        assert_eq!(dispatch.root, RootClass::Kernel);
        assert!(!dispatch.cr3_load);
        assert!(dispatch.first_run);
        // Dispatch while Running is illegal and changes nothing.
        assert_eq!(table.dispatch_next(), Err(UnifiedError::IllegalTransition));
        table.yield_current(1).unwrap();
        let dispatch = table.dispatch_next().unwrap().unwrap();
        assert_eq!(dispatch.id, 2);
        assert!(!dispatch.cr3_load);
        table.yield_current(2).unwrap();
        // User 1: kernel -> user1 load.
        let dispatch = table.dispatch_next().unwrap().unwrap();
        assert_eq!(dispatch.id, 3);
        assert_eq!(dispatch.root, RootClass::User1);
        assert!(dispatch.cr3_load);
        table.syscall_resume(3).unwrap();
        // User 2: user1 -> user2 load.
        let dispatch = table.dispatch_next().unwrap().unwrap();
        assert_eq!(dispatch.id, 4);
        assert_eq!(dispatch.root, RootClass::User2);
        assert!(dispatch.cr3_load);
        table.yield_current(4).unwrap();
        // Worker again: user2 -> kernel load.
        let dispatch = table.dispatch_next().unwrap().unwrap();
        assert_eq!(dispatch.id, 1);
        assert!(dispatch.cr3_load);
        assert!(!dispatch.first_run);
        table.exit_current(1, 0).unwrap();
        assert_eq!(table.cr3_loads(), 3);
        assert_eq!(table.transitions().iter().flatten().sum::<u64>(), 5);
        assert!(table.validate());
    }

    #[test]
    fn tick_classification_is_exactly_once_per_kind() {
        let mut table = table_with_entities();
        // Dispatcher tick: counted, never classified as work.
        assert_eq!(table.on_tick(1), TickAction::Dispatcher);
        assert_eq!(table.dispatcher_ticks(), 1);
        // Worker quantum ticks, expiry on the fourth.
        table.dispatch_next().unwrap().unwrap();
        for tick in 1..QUANTUM_TICKS {
            assert_eq!(table.on_tick(tick), TickAction::Resume { id: 1 });
        }
        assert_eq!(
            table.on_tick(QUANTUM_TICKS),
            TickAction::PreemptToBoot { id: 1 }
        );
        assert_eq!(table.kernel_worker_ticks(), QUANTUM_TICKS);
        assert_eq!(table.entity_preemptions(1), 1);
        // Drain to user 1 and classify its ticks.
        table.dispatch_next().unwrap().unwrap(); // worker 2
        table.yield_current(2).unwrap();
        table.dispatch_next().unwrap().unwrap(); // user 1 (id 3)
        for tick in 5..5 + QUANTUM_TICKS - 1 {
            assert_eq!(table.on_tick(tick), TickAction::Resume { id: 3 });
        }
        assert_eq!(table.on_tick(8), TickAction::PreemptToBoot { id: 3 });
        assert_eq!(table.user_quantum_ticks(), QUANTUM_TICKS - 1);
        assert_eq!(table.user_preempt_ticks(), 1);
        assert!(table.validate());
    }

    #[test]
    fn solo_expiry_still_preempts_to_boot() {
        let mut table = table_with_entities();
        // Exit/sleep everyone else away is complex; instead run
        // worker 1, block the rest via dispatch+sleep cycles is
        // overkill: preempt with a non-empty queue already
        // requeues at the tail, and the solo case is the same
        // transition with an empty queue. Drive it directly:
        table.dispatch_next().unwrap().unwrap();
        table.yield_current(1).unwrap();
        for id in [2, 3, 4] {
            let dispatch = table.dispatch_next().unwrap().unwrap();
            assert_eq!(dispatch.id, id);
            table.sleep_current(id, 0, 1000).unwrap();
        }
        let dispatch = table.dispatch_next().unwrap().unwrap();
        assert_eq!(dispatch.id, 1);
        assert_eq!(table.queue_len(), 0);
        for tick in 1..QUANTUM_TICKS {
            assert_eq!(table.on_tick(tick), TickAction::Resume { id: 1 });
        }
        assert_eq!(
            table.on_tick(QUANTUM_TICKS),
            TickAction::PreemptToBoot { id: 1 }
        );
        assert_eq!(table.queue_len(), 1);
        assert!(table.validate());
    }

    #[test]
    fn sleep_wake_and_idle_window() {
        let mut table = table_with_entities();
        // Every entity sleeps its initial staggered duration.
        let mut now = 0u64;
        for id in 1..=4u64 {
            let dispatch = table.dispatch_next().unwrap().unwrap();
            assert_eq!(dispatch.id, id);
            table
                .sleep_current(id, now, initial_sleep_ticks(id))
                .unwrap();
            now += 1;
        }
        assert_eq!(table.blocked_count(), 4);
        // Idle entry loads the kernel root back from user2.
        assert_eq!(table.begin_idle(), Ok(true));
        assert_eq!(table.idle_cr3_loads(), 1);
        assert_eq!(table.begin_idle(), Err(UnifiedError::IllegalTransition));
        // Idle ticks until worker 1 wakes at tick 32.
        let mut ticks = 0u64;
        loop {
            now += 1;
            ticks += 1;
            match table.on_tick(now) {
                TickAction::Idle { woke: 0 } => {}
                TickAction::Idle { woke: 1 } => break,
                other => panic!("unexpected idle action {other:?}"),
            }
            assert!(now < 64);
        }
        assert!(table.idle_ticks() > 0);
        table.end_idle().unwrap();
        let dispatch = table.dispatch_next().unwrap().unwrap();
        assert_eq!(dispatch.id, 1);
        assert_eq!(table.idle_dispatches(), 1);
        assert_eq!(table.entity_wakes(1), 1);
        assert!(table.sleep_observed_total() >= initial_sleep_ticks(1));
        assert!(table.validate());
        let _ = ticks;
    }

    #[test]
    fn illegal_transitions_change_nothing() {
        let mut table = table_with_entities();
        assert_eq!(
            table.sleep_current(1, 0, 0),
            Err(UnifiedError::InvalidSleep)
        );
        assert_eq!(
            table.sleep_current(1, 0, SLEEP_MAX_TICKS + 1),
            Err(UnifiedError::InvalidSleep)
        );
        assert_eq!(table.yield_current(1), Err(UnifiedError::IllegalTransition));
        assert_eq!(
            table.exit_current(1, 42),
            Err(UnifiedError::IllegalTransition)
        );
        assert_eq!(
            table.syscall_resume(1),
            Err(UnifiedError::IllegalTransition)
        );
        assert_eq!(table.begin_idle(), Err(UnifiedError::IllegalTransition));
        assert_eq!(table.end_idle(), Err(UnifiedError::IllegalTransition));
        assert_eq!(table.dispatches(), 0);
        assert!(table.validate());
        // Worker syscall_resume is illegal even while Running.
        table.dispatch_next().unwrap().unwrap();
        assert_eq!(
            table.syscall_resume(1),
            Err(UnifiedError::IllegalTransition)
        );
        assert_eq!(table.current(), Some(1));
        assert!(table.validate());
    }

    #[test]
    fn deferred_preempt_at_unlock_counts_once() {
        let mut table = table_with_entities();
        table.dispatch_next().unwrap().unwrap();
        for tick in 1..QUANTUM_TICKS {
            table.on_tick(tick);
        }
        assert!(table.need_resched());
        assert_eq!(table.deferred_preempt(), None, "quantum not expired");
        // Model the pending state the unlock check consumes (a
        // tick cannot deliver inside the IF-clear lock in the
        // guest, so this state is host-modelled, not claimed).
        table.entities[0].as_mut().unwrap().quantum_used = QUANTUM_TICKS;
        assert_eq!(table.deferred_preempt(), Some(1));
        assert_eq!(table.preemptions(), 1);
        assert_eq!(table.deferred_preemptions(), 1);
        assert_eq!(table.deferred_preempt(), None, "exactly once");
        assert!(table.validate());
    }

    #[test]
    fn full_script_replay_is_clean() {
        // Deterministic replay of the guest script shape: initial
        // staggered sleeps (forced idle), then per entity enough
        // quantum expiries for the preemption floor, exact
        // yields/sleeps/getpid, exact exit codes.
        let mut table = table_with_entities();
        let mut now = 0u64;
        let mut ticks = 0u64;
        let tick = |table: &mut UnifiedTable, now: &mut u64, ticks: &mut u64| {
            *now += 1;
            *ticks += 1;
            table.on_tick(*now)
        };
        // Phase 0: users getpid+yield before sleeping is folded
        // into the counts below; dispatch order here is the
        // simple FIFO sleep-first order.
        for id in 1..=4u64 {
            let dispatch = table.dispatch_next().unwrap().unwrap();
            assert_eq!(dispatch.id, id);
            if id > WORKERS {
                table.syscall_resume(id).unwrap();
                // Re-dispatch after the getpid resume: queue head
                // is the next entity, so rotate until id returns.
                loop {
                    let next = table.dispatch_next().unwrap().unwrap();
                    if next.id == id {
                        break;
                    }
                    table.yield_current(next.id).unwrap();
                    // Undo the rotation yield in the accounting by
                    // treating it as part of the script yields:
                    // workers/users still owe their exact totals,
                    // adjusted in phase 1 below.
                }
            }
            table
                .sleep_current(id, now, initial_sleep_ticks(id))
                .unwrap();
        }
        // Idle until every sleeper has woken at least once is not
        // required; wake worker 1, then run the main phase while
        // the rest wake in deadline order.
        assert_eq!(table.begin_idle(), Ok(true));
        loop {
            match tick(&mut table, &mut now, &mut ticks) {
                TickAction::Idle { woke } if woke > 0 => break,
                TickAction::Idle { .. } => {}
                other => panic!("unexpected {other:?}"),
            }
        }
        table.end_idle().unwrap();
        // Main phase: dispatch whoever is head; each entity runs
        // quanta until its preemption floor, yields/sleeps its
        // exact remaining script, then exits. Rotation yields
        // from phase 0 count toward the yield totals.
        let mut exited = 0u64;
        while exited < ENTITIES as u64 {
            let Some(dispatch) = table.dispatch_next().unwrap() else {
                // All live entities blocked: idle-wait.
                table.begin_idle().unwrap();
                loop {
                    match tick(&mut table, &mut now, &mut ticks) {
                        TickAction::Idle { woke } if woke > 0 => break,
                        TickAction::Idle { .. } => {}
                        other => panic!("unexpected {other:?}"),
                    }
                }
                table.end_idle().unwrap();
                continue;
            };
            let id = dispatch.id;
            if table.entity_preemptions(id) < MIN_PREEMPTIONS {
                // Run one full quantum; expiry preempts to boot.
                for _ in 0..QUANTUM_TICKS {
                    tick(&mut table, &mut now, &mut ticks);
                }
                continue;
            }
            let yields_owed = if id <= WORKERS {
                WORKER_YIELDS
            } else {
                USER_YIELDS
            };
            if table.entity_yields(id) < yields_owed {
                table.yield_current(id).unwrap();
                continue;
            }
            let sleeps_owed = if id <= WORKERS {
                WORKER_SLEEPS
            } else {
                USER_SLEEPS
            };
            if table.entity_sleeps(id) < sleeps_owed {
                table
                    .sleep_current(id, now, worker_second_sleep_ticks(id))
                    .unwrap();
                continue;
            }
            let code = if id <= WORKERS {
                0
            } else {
                USER_EXIT_CODES[(id - WORKERS - 1) as usize]
            };
            table.exit_current(id, code).unwrap();
            exited += 1;
        }
        table.finish();
        assert_eq!(table.queue_final_len(), 0);
        assert!(
            table.is_clean(ticks),
            "ticks={ticks} dispatches={} preemptions={} yields={} \
             sleeps={} resumes={} exits={} kw={} uq={} up={} idle={}",
            table.dispatches(),
            table.preemptions(),
            table.yields(),
            table.sleep_switches(),
            table.resumes(),
            table.exits(),
            table.kernel_worker_ticks(),
            table.user_quantum_ticks(),
            table.user_preempt_ticks(),
            table.idle_ticks(),
        );
    }
}
