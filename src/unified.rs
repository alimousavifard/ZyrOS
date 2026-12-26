// SPDX-License-Identifier: MIT OR Apache-2.0
//! Unified kernel+user dispatcher model (ADR-086, AD-05/06
//! ADR-098).
//!
//! Pure, allocation-free host model shared by the isolated
//! `unified-sched` profile (NV-01a, 2 workers + 2 users),
//! validation normal boot (`demo`, 4 schedpol kernel test
//! workers + embedded init pid 1 as entity 5) and
//! operational normal boot (`serial`/`shutdown`/`reboot`,
//! zero kernel test workers, init pid 1 as entity 1,
//! unbounded ticks/dispatches): one FIFO run
//! queue holding both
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
/// Bounded tick-cap watchdog for the isolated and validation
/// scripts only: a wedged script fails instead of hanging.
/// Operational scenarios have no tick cap (ADR-098).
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

/// Validation geometry: the four GATE-02a schedpol kernel
/// test workers plus embedded init (pid 1) in the same
/// queue. Operational scenarios run zero test workers.
pub const PROD_WORKERS: u64 = 4;
/// Operational kernel test workers: none (ADR-098).
pub const OPERATIONAL_WORKERS: u64 = 0;
/// Production user-process cap (NV-02): init plus up to seven
/// spawned children live/zombie at once. Initially only init is
/// created; children are created by spawn and their entity slots
/// are reused after reap.
pub const PROD_USERS: u64 = 8;
/// Production entities (workers first, then init id 5).
pub const PROD_ENTITIES: u64 = PROD_WORKERS + PROD_USERS;
/// Table storage capacity: the larger of the two geometries.
pub const MAX_ENTITIES: usize = PROD_ENTITIES as usize;
/// Schedpol script totals kept verbatim in production
/// (KS-01b/GATE-02a): yields and sleeps per worker.
pub const PROD_WORKER_YIELDS: u64 = 8;
/// Sleeps (and wakes) per production worker.
pub const PROD_WORKER_SLEEPS: u64 = 2;
/// Locked heap blocks allocated and freed per production worker.
pub const PROD_WORKER_HEAP_BLOCKS: u64 = 16;
/// Work units per production worker (schedpol sizing).
pub const PROD_WORKER_WORK_UNITS: u64 = 6_000_000;
/// Init script totals kept verbatim from GATE-02b: one yield,
/// one sleep(32), getpid/write/write(-EFAULT)/unknown(-ENOSYS)
/// resumes, exit(0).
pub const PROD_INIT_YIELDS: u64 = 1;
/// Init sleeps (and wakes): GATE-02b sleep(32), the NV-05
/// supervision backoffs (faultsvc 4+4, oksvc 2, killsvc 2)
/// and the NW-03 netsvc restart backoff (2).
pub const PROD_INIT_SLEEPS: u64 = 6;
/// Init GATE-02b sleep request in ticks.
pub const PROD_INIT_SLEEP_TICKS: u64 = 32;
/// Total init sleep request: 32 + backoff 4 + 4 + 2 (NV-05).
pub const PROD_INIT_SLEEP_REQUESTED: u64 = PROD_INIT_SLEEP_TICKS + 4 + 4 + 2 + 2 + 2;
/// Resumable init syscalls: getpid, banner write, -EFAULT
/// write probe, -ENOSYS probe.
#[allow(dead_code)]
pub const PROD_RESUMES_TOTAL: u64 = 4;
/// Init script through NV-06: GATE-02b script, NV-02
/// spawn/wait cycles and cap proof, NV-03 console/IPC script,
/// malformed-ELF spawn (-EINVAL), ELF workload spawn/wait
/// (exit 42), the NV-05 supervised phase (faultsvc
/// 3 starts/2 restarts/failed + refused 4th start, oksvc
/// 2 starts/1 restart, oncesvc 1 start + refused restart,
/// 3 svc_status queries, backoff sleeps), then the NV-06
/// operator phase: six console commands (bogus/help/status/
/// spawn/kill/shutdown) parsed by `opcmd`, status queries,
/// an ELF spawn, a waiter spawn/kill/wait, the shutdown
/// power request, console stop, exit(0), plus the NV-07
/// storage commands (`read note`, `write note`, `read
/// note`: three opcmd blocks, three store calls, three
/// reply writes), NV-08 health, and the NW-02 net
/// probes (net_status + net_send/net_recv -EPERM), the
/// NW-03 netsvc start/status queries and the operator
/// `net status`/`ping`/`udp`/`kill net`/`ping`/`udp`
/// sequence, the NW-04 versioned net_status probes, plus the
/// clean netsvc stop at shutdown. The boot is
/// non-terminating until the shutdown command (or the
/// tick-cap watchdog). AD-07 adds the over-quota ELF
/// spawn (-ENOMEM), the Rust hello spawn and its wait:
/// 169 init syscalls.
#[allow(dead_code)]
pub const PROD_INIT_SYSCALLS_TOTAL: u64 = 169;
/// Children spawned in the production script (through AD-07).
pub const PROD_CHILDREN: u64 = 32;
/// Spawn attempts (32 ok + unknown + at-cap + malformed ELF
/// + over-quota ELF + 2 supervised refusals).
#[allow(dead_code)]
pub const PROD_SPAWN_ATTEMPTS: u64 = 38;
/// Wait calls (32 reaping + one -ECHILD probe).
#[allow(dead_code)]
pub const PROD_WAIT_CALLS: u64 = 33;
/// Resumable-syscall + wait/ipc-block transitions across
/// init and children; each blocking wait/recv/opcmd counted
/// instead of its resume. NV-06 adds 28 (six opcmd blocks,
/// command writes/queries/spawns/waits/kill probes/power,
/// the second ELF child's resumes, the waiter's
/// getpid/send resumes + recv block, and the console
/// service's recv/write transitions for 44 extra messages).
/// NV-07 adds 101 (init 9, console recv/write for 46 extra
/// echo/reply messages); NW-02 adds 3 (init net probes);
/// NW-03 adds 165 with a NIC (init 24, console recv/write
/// for 52 extra echo/reply messages, netsvc 37 including
/// 10 blocking net_recv frame waits) and 143 without one
/// (netsvc makes no frame syscalls when absent). NW-04
/// adds 68 with a NIC (init 12: four extra net_status
/// probes and two udp commands; console recv/write for
/// 12 extra echo/ready/result messages; netsvc 32:
/// two deadline probes and two UDP echo sessions of
/// 8 net_recv blocks, 4 net_send resumes, request
/// block and reply resume) and 44 without one (netsvc
/// makes no frame syscalls when absent).
/// PERF-06 (ADR-103): console echo is batched per
/// available burst, so the 153 per-byte echo messages
/// become 17 line batches; each removed message removes
/// the console service's write resume and recv block
/// (2 transitions), 772 - 2*136 = 500.
pub const PROD_RESUMES_PLUS_WAIT_BLOCKS: u64 = 500;
/// Same total with the NIC absent (Node v0 demo still
/// passes; the net service reports the absent class).
pub const PROD_RESUMES_PLUS_WAIT_BLOCKS_ABSENT: u64 = 454;
/// Total user syscalls in the production script through
/// AD-07 with a NIC (init 169 + children 636, including
/// the console service's recv/write pair per output
/// message and netsvc frame syscalls).
#[allow(dead_code)]
pub const PROD_SYSCALLS_TOTAL: u64 = 533;
/// Total user syscalls with the NIC absent.
#[allow(dead_code)]
pub const PROD_SYSCALLS_TOTAL_ABSENT: u64 = 487;
/// Entity exits: 4 workers + init + 32 children (fault kills
/// and the operator kills count as exit transitions; the
/// operator kills terminate non-running entities, so the
/// dispatch-end identity subtracts `killed_nonrunning`).
pub const PROD_EXITS_TOTAL: u64 = 37;
/// Exact production yield total across all five entities.
pub const PROD_YIELDS_TOTAL: u64 = PROD_WORKERS * PROD_WORKER_YIELDS + PROD_INIT_YIELDS;
/// Exact production sleep/wake total across all five entities.
pub const PROD_SLEEPS_TOTAL: u64 = PROD_WORKERS * PROD_WORKER_SLEEPS + PROD_INIT_SLEEPS;
/// Production worker sleep duration: schedpol `4 * id` ticks,
/// twice per worker (ids 1..=4).
pub const fn prod_worker_sleep_ticks(id: u64) -> u64 {
    4 * id
}
/// Exact requested sleep ticks in production: workers
/// 2*(4+8+12+16)=80 plus init 42 (32 + NV-05 backoffs).
pub const PROD_SLEEP_REQUESTED_TOTAL: u64 = 2
    * (prod_worker_sleep_ticks(1)
        + prod_worker_sleep_ticks(2)
        + prod_worker_sleep_ticks(3)
        + prod_worker_sleep_ticks(4))
    + PROD_INIT_SLEEP_REQUESTED;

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
    sleep_slack_min: u64,
    sleep_slack_max: u64,
    wake_tick: u64,
    sleep_start: u64,
    wait_blocked: bool,
    ipc_blocked: bool,
    io_blocked: bool,
    net_blocked: bool,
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
            sleep_slack_min: u64::MAX,
            sleep_slack_max: 0,
            wake_tick: 0,
            sleep_start: 0,
            wait_blocked: false,
            ipc_blocked: false,
            io_blocked: false,
            net_blocked: false,
            exit_code: 0,
        }
    }

    const fn root(self, id: u64, workers: u64) -> RootClass {
        match self.kind {
            EntityKind::KernelWorker => RootClass::Kernel,
            // Pid 1 is the first user entity (isolated id 3,
            // production id 5); pid 2 exists only in isolation.
            EntityKind::UserProcess => {
                if id == workers + 1 {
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
    entities: [Option<Entity>; MAX_ENTITIES],
    workers: u64,
    users: u64,
    /// Entities created before first dispatch (isolated 4,
    /// validation 5, operational 1): `all_exited` may only
    /// close once at least these existed.
    initial_entities: u64,
    created: usize,
    created_total: u64,
    workers_created: u64,
    queue: [u64; MAX_ENTITIES],
    /// PERF-07 (ADR-103): ring head index; dequeue is
    /// O(1) instead of shifting the whole FIFO.
    queue_head: usize,
    queue_len: usize,
    queue_max_len: usize,
    /// PERF-07: bit (id - 1) set exactly when the entity
    /// is Ready and queued; maintained by enqueue /
    /// dequeue / kill, cross-checked by `validate`.
    ready_bitmap: u16,
    /// PERF-07: incremental Blocked / live-Exited counts
    /// so `blocked_count` and `all_exited` are O(1)
    /// instead of scanning every entity per pass.
    blocked: u64,
    exited_live: u64,
    /// PERF-07: earliest sleep deadline (u64::MAX when
    /// no sleeper); ticks before it skip the sleeper
    /// scan entirely. A stale-early value (sleeper
    /// killed) only costs one scan, which recomputes it.
    next_wake_tick: u64,
    wake_scan_skips: u64,
    current: Option<u64>,
    idle_waiting: bool,
    idle_pending_dispatch: bool,
    need_resched: bool,
    last_root: RootClass,
    last_root_id: u64,
    user_user_loads: u64,
    user_preemptions_total: u64,
    wait_switches: u64,
    wait_wakes: u64,
    ipc_switches: u64,
    ipc_wakes: u64,
    net_switches: u64,
    net_wakes: u64,
    killed_nonrunning: u64,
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
    // Worker wake order as decimal digits (production
    // [RT-WAKE] replay; isolated profile does not record it).
    wake_sequence: u64,
}

impl Default for UnifiedTable {
    fn default() -> Self {
        Self::new()
    }
}

impl UnifiedTable {
    /// Isolated NV-01a geometry: 2 workers + 2 users.
    pub const fn new() -> Self {
        Self::with_counts(WORKERS, USERS, WORKERS + USERS)
    }

    /// Validation geometry: 4 kernel test workers + init
    /// (entity 5) + spawned children.
    pub const fn production() -> Self {
        Self::with_counts(PROD_WORKERS, PROD_USERS, PROD_WORKERS + 1)
    }

    /// Operational geometry (ADR-098): no kernel test
    /// workers; init is entity 1, children take entities
    /// 2..=8 under the same user cap.
    #[allow(dead_code)]
    pub const fn operational() -> Self {
        Self::with_counts(OPERATIONAL_WORKERS, PROD_USERS, 1)
    }

    /// Normal-boot geometry for a scenario class.
    #[allow(dead_code)]
    pub const fn for_scenario(validation: bool) -> Self {
        if validation {
            Self::production()
        } else {
            Self::operational()
        }
    }

    /// Entity id of embedded init (pid 1) in this geometry.
    #[allow(dead_code)]
    pub fn init_entity(&self) -> u64 {
        self.workers + 1
    }

    const fn with_counts(workers: u64, users: u64, initial_entities: u64) -> Self {
        Self {
            entities: [None; MAX_ENTITIES],
            workers,
            users,
            initial_entities,
            created: 0,
            created_total: 0,
            workers_created: 0,
            queue: [0; MAX_ENTITIES],
            queue_head: 0,
            queue_len: 0,
            queue_max_len: 0,
            ready_bitmap: 0,
            blocked: 0,
            exited_live: 0,
            next_wake_tick: u64::MAX,
            wake_scan_skips: 0,
            current: None,
            idle_waiting: false,
            idle_pending_dispatch: false,
            need_resched: false,
            last_root: RootClass::Kernel,
            last_root_id: 0,
            user_user_loads: 0,
            user_preemptions_total: 0,
            wait_switches: 0,
            wait_wakes: 0,
            ipc_switches: 0,
            ipc_wakes: 0,
            net_switches: 0,
            net_wakes: 0,
            killed_nonrunning: 0,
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
            wake_sequence: 0,
        }
    }

    pub fn workers(&self) -> u64 {
        self.workers
    }

    pub fn users(&self) -> u64 {
        self.users
    }

    fn capacity(&self) -> usize {
        (self.workers + self.users) as usize
    }

    fn entity(&self, id: u64) -> Option<&Entity> {
        if id == 0 || id as usize > MAX_ENTITIES {
            return None;
        }
        self.entities[(id - 1) as usize].as_ref()
    }

    fn entity_mut(&mut self, id: u64) -> Option<&mut Entity> {
        if id == 0 || id as usize > MAX_ENTITIES {
            return None;
        }
        self.entities[(id - 1) as usize].as_mut()
    }

    fn enqueue(&mut self, id: u64) -> Result<(), UnifiedError> {
        if self.queue_len >= MAX_ENTITIES {
            return Err(UnifiedError::Queue);
        }
        let tail = (self.queue_head + self.queue_len) % MAX_ENTITIES;
        self.queue[tail] = id;
        self.queue_len += 1;
        self.ready_bitmap |= 1u16 << (id - 1);
        if self.queue_len > self.queue_max_len {
            self.queue_max_len = self.queue_len;
        }
        Ok(())
    }

    fn dequeue_head(&mut self) -> Option<u64> {
        if self.queue_len == 0 {
            return None;
        }
        let id = self.queue[self.queue_head];
        self.queue[self.queue_head] = 0;
        self.queue_head = (self.queue_head + 1) % MAX_ENTITIES;
        self.queue_len -= 1;
        self.ready_bitmap &= !(1u16 << (id - 1));
        Some(id)
    }

    /// Queue entry at FIFO position `index` (0 = head).
    fn queue_at(&self, index: usize) -> u64 {
        self.queue[(self.queue_head + index) % MAX_ENTITIES]
    }

    fn queue_contains(&self, id: u64) -> bool {
        id != 0 && (id as usize) <= MAX_ENTITIES && self.ready_bitmap & (1u16 << (id - 1)) != 0
    }

    /// Create an entity and queue it Ready at the FIFO tail.
    /// Workers are created first in id order; user entities then
    /// take the lowest free user slot, so a reaped child's slot
    /// (NV-02) is reused by the next spawn. Capacity is the
    /// live-entity cap, not a lifetime bound.
    pub fn create(&mut self, kind: EntityKind) -> Result<u64, UnifiedError> {
        if self.created >= self.capacity() {
            return Err(UnifiedError::Capacity);
        }
        let expected = if self.workers_created < self.workers {
            EntityKind::KernelWorker
        } else {
            EntityKind::UserProcess
        };
        if kind != expected {
            return Err(UnifiedError::IllegalTransition);
        }
        let start = if kind == EntityKind::KernelWorker {
            0
        } else {
            self.workers as usize
        };
        let slot = (start..MAX_ENTITIES)
            .find(|&index| self.entities[index].is_none())
            .ok_or(UnifiedError::Capacity)?;
        let id = slot as u64 + 1;
        self.entities[slot] = Some(Entity::new(kind));
        self.created += 1;
        self.created_total += 1;
        if kind == EntityKind::KernelWorker {
            self.workers_created += 1;
        }
        self.enqueue(id)?;
        Ok(id)
    }

    /// Remove an Exited entity (NV-02 reap): frees its slot for
    /// reuse. Cumulative counters keep the exit/first-run totals.
    pub fn remove_exited(&mut self, id: u64) -> Result<(), UnifiedError> {
        if self.state(id) != Some(EntityState::Exited)
            || self.current == Some(id)
            || self.queue_contains(id)
        {
            return Err(UnifiedError::IllegalTransition);
        }
        self.entities[(id - 1) as usize] = None;
        self.created -= 1;
        self.exited_live -= 1;
        Ok(())
    }

    #[allow(dead_code)]
    pub fn created_total(&self) -> u64 {
        self.created_total
    }

    pub fn wait_switches(&self) -> u64 {
        self.wait_switches
    }

    pub fn wait_wakes(&self) -> u64 {
        self.wait_wakes
    }

    #[allow(dead_code)]
    pub fn ipc_switches(&self) -> u64 {
        self.ipc_switches
    }

    #[allow(dead_code)]
    pub fn ipc_wakes(&self) -> u64 {
        self.ipc_wakes
    }

    #[allow(dead_code)]
    pub fn net_switches(&self) -> u64 {
        self.net_switches
    }

    #[allow(dead_code)]
    pub fn net_wakes(&self) -> u64 {
        self.net_wakes
    }

    /// Entities terminated by operator kill while not Running
    /// (NV-06): counted in `exits` with no dispatch end of
    /// their own, so the dispatch-end identity subtracts them.
    pub fn killed_nonrunning(&self) -> u64 {
        self.killed_nonrunning
    }

    #[allow(dead_code)]
    pub fn user_preemptions_total(&self) -> u64 {
        self.user_preemptions_total
    }

    #[allow(dead_code)]
    pub fn user_user_loads(&self) -> u64 {
        self.user_user_loads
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

    /// PERF-07: ticks that skipped the sleeper scan
    /// because no sleep deadline was due.
    #[allow(dead_code)]
    pub fn wake_scan_skips(&self) -> u64 {
        self.wake_scan_skips
    }

    #[allow(dead_code)]
    pub fn ready_bitmap(&self) -> u16 {
        self.ready_bitmap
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

    pub fn entity_sleep_requested(&self, id: u64) -> u64 {
        self.entity(id).map_or(0, |entity| entity.sleep_requested)
    }

    pub fn entity_sleep_observed(&self, id: u64) -> u64 {
        self.entity(id).map_or(0, |entity| entity.sleep_observed)
    }

    #[allow(dead_code)]
    pub fn entity_sleep_slack_min(&self, id: u64) -> u64 {
        self.entity(id).map_or(0, |entity| entity.sleep_slack_min)
    }

    #[allow(dead_code)]
    pub fn entity_sleep_slack_max(&self, id: u64) -> u64 {
        self.entity(id).map_or(0, |entity| entity.sleep_slack_max)
    }

    /// Worker wake order as decimal digits, in wake order.
    pub fn wake_sequence(&self) -> u64 {
        self.wake_sequence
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
        self.blocked
    }

    pub fn all_exited(&self) -> bool {
        self.created_total >= self.initial_entities
            && self.queue_len == 0
            && self.current.is_none()
            && self.exited_live == self.created as u64
    }

    /// Structural invariants, checked by the guest after every
    /// transition and by the host tests: queue holds exactly the
    /// Ready entities once each, at most one Running and it is
    /// `current`, Blocked entities are never queued, Exited
    /// entities are never queued or current.
    pub fn validate(&self) -> bool {
        let mut ready = 0usize;
        let mut running = 0usize;
        let mut blocked = 0usize;
        let mut exited = 0usize;
        for (index, slot) in self.entities.iter().enumerate() {
            let id = index as u64 + 1;
            match slot {
                None => {
                    if index < self.workers as usize && (index as u64) < self.workers_created {
                        return false;
                    }
                    if self.queue_contains(id) {
                        return false;
                    }
                }
                Some(entity) => {
                    let queued = self.queue_contains(id);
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
                        EntityState::Blocked => {
                            blocked += 1;
                            if queued || self.current == Some(id) {
                                return false;
                            }
                        }
                        EntityState::Exited => {
                            exited += 1;
                            if queued || self.current == Some(id) {
                                return false;
                            }
                        }
                    }
                }
            }
        }
        if ready != self.queue_len
            || running > 1
            || blocked as u64 != self.blocked
            || exited as u64 != self.exited_live
            || self.ready_bitmap.count_ones() as usize != self.queue_len
        {
            return false;
        }
        if self.current.is_some() != (running == 1) {
            return false;
        }
        // Queue entries are distinct created Ready ids:
        // the bitmap popcount above plus every entry
        // being a Ready id inside the bitmap proves
        // distinctness without a quadratic scan.
        for index in 0..self.queue_len {
            let id = self.queue_at(index);
            if self.state(id) != Some(EntityState::Ready) || !self.queue_contains(id) {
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
        let workers = self.workers;
        let entity = self.entity_mut(id).ok_or(UnifiedError::UnknownEntity)?;
        if entity.state != EntityState::Ready {
            return Err(UnifiedError::IllegalTransition);
        }
        let kind = entity.kind;
        let root = entity.root(id, workers);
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
        // Root identity is the entity id for users (each spawned
        // child has its own root even when it reuses a slot);
        // workers/idle share identity 0.
        let root_id = if kind == EntityKind::KernelWorker {
            0
        } else {
            id
        };
        let cr3_load = self.last_root_id != root_id;
        if cr3_load {
            self.cr3_loads += 1;
            if self.last_root == root && root != RootClass::Kernel {
                // Same class, different root identity (child to
                // child): a load the 3x3 class matrix diagonal
                // does not show.
                self.user_user_loads += 1;
            }
        }
        self.last_root = root;
        self.last_root_id = root_id;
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
        let cr3_load = self.last_root_id != 0;
        if cr3_load {
            self.idle_cr3_loads += 1;
        }
        self.last_root = RootClass::Kernel;
        self.last_root_id = 0;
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
        // PERF-07: no sleeper can be due before the
        // earliest recorded deadline, so most ticks
        // skip the entity scan entirely.
        if now < self.next_wake_tick {
            self.wake_scan_skips += 1;
            return 0;
        }
        let mut woke = 0u64;
        let mut next_wake = u64::MAX;
        for id in 1..=MAX_ENTITIES as u64 {
            let due = match self.entity(id) {
                Some(entity) => {
                    entity.state == EntityState::Blocked
                        && !entity.wait_blocked
                        && !entity.ipc_blocked
                        && !entity.io_blocked
                        && !entity.net_blocked
                        && entity.wake_tick <= now
                }
                None => false,
            };
            if !due {
                // Track the earliest remaining sleeper
                // deadline for the next skip window.
                if let Some(entity) = self.entity(id) {
                    if entity.state == EntityState::Blocked
                        && !entity.wait_blocked
                        && !entity.ipc_blocked
                        && !entity.io_blocked
                        && !entity.net_blocked
                        && entity.wake_tick < next_wake
                    {
                        next_wake = entity.wake_tick;
                    }
                }
                continue;
            }
            let entity = self.entity_mut(id).expect("due entity");
            entity.state = EntityState::Ready;
            entity.wakes += 1;
            let observed = now.saturating_sub(entity.sleep_start);
            entity.sleep_observed += observed;
            let slack = observed.saturating_sub(entity.wake_tick - entity.sleep_start);
            if slack < entity.sleep_slack_min {
                entity.sleep_slack_min = slack;
            }
            if slack > entity.sleep_slack_max {
                entity.sleep_slack_max = slack;
            }
            if entity.kind == EntityKind::KernelWorker {
                self.wake_sequence = self.wake_sequence * 10 + id;
            }
            // Queue capacity is ENTITIES and a Blocked entity is
            // never queued, so this cannot fail.
            self.blocked -= 1;
            let _ = self.enqueue(id);
            woke += 1;
        }
        self.next_wake_tick = next_wake;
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
        if entity.kind == EntityKind::UserProcess {
            self.user_preemptions_total += 1;
        }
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
        match next_state {
            EntityState::Blocked => self.blocked += 1,
            EntityState::Exited => self.exited_live += 1,
            _ => {}
        }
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
        if wake_tick < self.next_wake_tick {
            self.next_wake_tick = wake_tick;
        }
        let entity = self.entity_mut(id).expect("sleeping entity");
        entity.wake_tick = wake_tick;
        entity.sleep_start = now;
        entity.sleeps += 1;
        entity.sleep_requested += duration;
        self.sleep_switches += 1;
        Ok(())
    }

    /// Blocking wait (NV-02): Running user -> Blocked until a
    /// child termination wakes it. Distinct from sleep: tick
    /// wake-before-decision never wakes a waiter.
    pub fn wait_current(&mut self, id: u64) -> Result<(), UnifiedError> {
        if self.kind(id) != Some(EntityKind::UserProcess) {
            return Err(UnifiedError::IllegalTransition);
        }
        self.return_to_boot(id, EntityState::Blocked, false)?;
        self.entity_mut(id).expect("waiting entity").wait_blocked = true;
        self.wait_switches += 1;
        Ok(())
    }

    /// Wake a wait-blocked user (child became a zombie):
    /// Blocked -> Ready at the FIFO tail, exactly once.
    pub fn wake_waiter(&mut self, id: u64) -> Result<(), UnifiedError> {
        let entity = self.entity_mut(id).ok_or(UnifiedError::UnknownEntity)?;
        if entity.state != EntityState::Blocked || !entity.wait_blocked {
            return Err(UnifiedError::IllegalTransition);
        }
        entity.state = EntityState::Ready;
        entity.wait_blocked = false;
        self.wait_wakes += 1;
        self.blocked -= 1;
        self.enqueue(id)
    }

    /// One init-only storage call. Count the resume when completion arrives.
    pub fn block_io(&mut self, id: u64) -> Result<(), UnifiedError> {
        if self.kind(id) != Some(EntityKind::UserProcess) {
            return Err(UnifiedError::IllegalTransition);
        }
        self.return_to_boot(id, EntityState::Blocked, false)?;
        self.entity_mut(id)
            .ok_or(UnifiedError::UnknownEntity)?
            .io_blocked = true;
        Ok(())
    }
    pub fn complete_io(&mut self, id: u64) -> Result<(), UnifiedError> {
        let entity = self.entity_mut(id).ok_or(UnifiedError::UnknownEntity)?;
        if entity.state != EntityState::Blocked || !entity.io_blocked {
            return Err(UnifiedError::IllegalTransition);
        }
        entity.io_blocked = false;
        entity.state = EntityState::Ready;
        self.resumes += 1;
        self.blocked -= 1;
        self.enqueue(id)
    }

    /// Blocking recv (NV-03): Running user -> Blocked until a
    /// send on its channel wakes it. Distinct from sleep and
    /// wait: tick wake-before-decision never wakes it.
    #[allow(dead_code)]
    pub fn ipc_current(&mut self, id: u64) -> Result<(), UnifiedError> {
        if self.kind(id) != Some(EntityKind::UserProcess) {
            return Err(UnifiedError::IllegalTransition);
        }
        self.return_to_boot(id, EntityState::Blocked, false)?;
        self.entity_mut(id).expect("ipc entity").ipc_blocked = true;
        self.ipc_switches += 1;
        Ok(())
    }

    /// Wake an IPC-blocked user (message delivered): Blocked
    /// -> Ready at the FIFO tail, exactly once.
    #[allow(dead_code)]
    pub fn wake_ipc(&mut self, id: u64) -> Result<(), UnifiedError> {
        let entity = self.entity_mut(id).ok_or(UnifiedError::UnknownEntity)?;
        if entity.state != EntityState::Blocked || !entity.ipc_blocked {
            return Err(UnifiedError::IllegalTransition);
        }
        entity.state = EntityState::Ready;
        entity.ipc_blocked = false;
        self.ipc_wakes += 1;
        self.blocked -= 1;
        self.enqueue(id)
    }

    #[allow(dead_code)]
    pub fn is_ipc_blocked(&self, id: u64) -> bool {
        self.entity(id).is_some_and(|entity| entity.ipc_blocked)
    }

    /// Blocking net_recv (NW-03): Running user -> Blocked
    /// until the dispatcher poll delivers a frame (or the
    /// bounded tick deadline wakes it with -EAGAIN).
    /// Distinct from sleep/wait/ipc: tick wake-before-
    /// decision never wakes it, so frame waits are exact
    /// transitions, never poll/yield counts.
    #[allow(dead_code)]
    pub fn net_current(&mut self, id: u64) -> Result<(), UnifiedError> {
        if self.kind(id) != Some(EntityKind::UserProcess) {
            return Err(UnifiedError::IllegalTransition);
        }
        self.return_to_boot(id, EntityState::Blocked, false)?;
        self.entity_mut(id).expect("net entity").net_blocked = true;
        self.net_switches += 1;
        Ok(())
    }

    /// Wake a net-blocked user (frame delivered or deadline
    /// expired): Blocked -> Ready at the FIFO tail, once.
    #[allow(dead_code)]
    pub fn wake_net(&mut self, id: u64) -> Result<(), UnifiedError> {
        let entity = self.entity_mut(id).ok_or(UnifiedError::UnknownEntity)?;
        if entity.state != EntityState::Blocked || !entity.net_blocked {
            return Err(UnifiedError::IllegalTransition);
        }
        entity.state = EntityState::Ready;
        entity.net_blocked = false;
        self.net_wakes += 1;
        self.blocked -= 1;
        self.enqueue(id)
    }

    #[allow(dead_code)]
    pub fn is_net_blocked(&self, id: u64) -> bool {
        self.entity(id).is_some_and(|entity| entity.net_blocked)
    }

    /// Dispatcher loaded the kernel root to reap a child whose
    /// root was active: root identity resets so the next
    /// dispatch's CR3-load decision stays exact.
    #[allow(dead_code)]
    pub fn note_reap_root_load(&mut self) {
        self.last_root = RootClass::Kernel;
        self.last_root_id = 0;
    }

    pub fn is_wait_blocked(&self, id: u64) -> bool {
        self.entity(id).is_some_and(|entity| entity.wait_blocked)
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

    /// Terminal kill (production init fault, GATE-02b
    /// semantics): Running -> Exited, never resumed, no exit
    /// code. Counted in `exits` so the dispatch-end identity
    /// holds; the caller records `terminal=kill` and the
    /// checker rejects it. Workers keep dispatching after it.
    pub fn kill_current(&mut self, id: u64) -> Result<(), UnifiedError> {
        if self.kind(id) != Some(EntityKind::UserProcess) {
            return Err(UnifiedError::IllegalTransition);
        }
        self.return_to_boot(id, EntityState::Exited, false)?;
        self.exits += 1;
        Ok(())
    }

    /// Operator kill (NV-06): terminate a non-running user
    /// entity (Ready queued or Blocked) from another entity's
    /// syscall context. The entity is dequeued if Ready, its
    /// wait/ipc block marks are cleared, and it counts in
    /// `exits` plus `killed_nonrunning` (no dispatch ended
    /// for it). Running, Exited, worker and unknown entities
    /// are refused with the table unchanged.
    pub fn kill_entity(&mut self, id: u64) -> Result<(), UnifiedError> {
        if self.kind(id) != Some(EntityKind::UserProcess) || self.current == Some(id) {
            return Err(UnifiedError::IllegalTransition);
        }
        match self.state(id) {
            Some(EntityState::Ready) => {
                // Rare path: compact the ring in FIFO
                // order; dispatch dequeue stays O(1).
                let position = (0..self.queue_len)
                    .find(|&index| self.queue_at(index) == id)
                    .ok_or(UnifiedError::Queue)?;
                for index in position..self.queue_len - 1 {
                    let next = self.queue_at(index + 1);
                    let slot = (self.queue_head + index) % MAX_ENTITIES;
                    self.queue[slot] = next;
                }
                let tail = (self.queue_head + self.queue_len - 1) % MAX_ENTITIES;
                self.queue[tail] = 0;
                self.queue_len -= 1;
                self.ready_bitmap &= !(1u16 << (id - 1));
            }
            Some(EntityState::Blocked) => {
                self.blocked -= 1;
            }
            _ => return Err(UnifiedError::IllegalTransition),
        }
        let entity = self.entity_mut(id).ok_or(UnifiedError::UnknownEntity)?;
        entity.state = EntityState::Exited;
        entity.wait_blocked = false;
        entity.ipc_blocked = false;
        entity.io_blocked = false;
        entity.net_blocked = false;
        self.exits += 1;
        self.exited_live += 1;
        self.killed_nonrunning += 1;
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
        if self.workers != WORKERS || self.users != USERS {
            return false;
        }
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

    /// Workload-independent terminal identities. No command,
    /// image or probe totals. Scenario-aware (ADR-098):
    /// validation requires the 4-worker geometry under the
    /// tick cap with kernel-worker ticks present; operational
    /// requires zero workers, zero kernel-worker ticks and
    /// accepts any tick count, however long the node idled.
    pub fn closed_runtime(&self, ticks: u64, validation: bool) -> bool {
        let workers = if validation {
            PROD_WORKERS
        } else {
            OPERATIONAL_WORKERS
        };
        let init = workers + 1;
        if self.workers() != workers
            || self.users() != PROD_USERS
            || self.exits < self.killed_nonrunning
        {
            return false;
        }
        self.all_exited()
            && self.validate()
            && ticks > 0
            && (!validation || ticks < TICK_CAP)
            && ticks
                == self.kernel_worker_ticks
                    + self.user_quantum_ticks
                    + self.user_preempt_ticks
                    + self.idle_ticks
            && self.dispatcher_ticks == 0
            && self.irq_ticks == 0
            && (if validation {
                self.kernel_worker_ticks > 0
            } else {
                self.kernel_worker_ticks == 0
            })
            // PERF-02: the quantum floor is validation
            // script evidence; a clean operational boot may
            // run no entity for a full quantum.
            && (!validation || self.user_quantum_ticks > 0)
            && self.idle_dispatches <= self.idle_entries
            && self.user_preempt_ticks == self.user_preemptions_total
            && self.deferred_preemptions <= self.preemptions
            && self.dispatches
                == self.preemptions
                    + self.yields
                    + self.sleep_switches
                    + self.resumes
                    + self.wait_switches
                    + self.ipc_switches
                    + self.net_switches
                    + self.exits
                    - self.killed_nonrunning
            && self.net_wakes == self.net_switches
            && self.wait_wakes == self.wait_switches
            && self.ipc_wakes + self.killed_nonrunning == self.ipc_switches
            && self.created_total == self.exits
            && self.first_runs == self.exits
            && self.sleeps_total() == self.wakes_total()
            && self.sleep_observed_total() >= self.sleep_requested_total()
            && self.entity_exit_code(init) == 0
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
                    + self.user_user_loads
    }
    /// NV-01b clean-run identities over the production table:
    /// schedpol worker totals and GATE-02b init totals exact,
    /// every tick classified exactly once, dispatcher/IRQ zero,
    /// CR3 loads recomputed from the kernel/init transition
    /// matrix. Idle is recorded but not floored: with workers
    /// and init concurrent, an all-blocked window is possible
    /// but not forced by either script (the isolated profile
    /// forces it with staggered initial sleeps); the identity
    /// `idle_dispatches <= idle_entries` still holds and any
    /// idle tick is classified exactly once.
    pub fn is_clean_production(&self, ticks: u64, net_present: bool) -> bool {
        if self.workers() != PROD_WORKERS || self.users() != PROD_USERS {
            return false;
        }
        let init = PROD_WORKERS + 1;
        let preempt_min = (1..=init)
            .map(|id| self.entity_preemptions(id))
            .min()
            .unwrap_or(0);
        let workers_exact = (1..=PROD_WORKERS).all(|id| {
            self.entity_yields(id) == PROD_WORKER_YIELDS
                && self.entity_sleeps(id) == PROD_WORKER_SLEEPS
                && self.entity_wakes(id) == PROD_WORKER_SLEEPS
                && self.entity_sleep_requested(id)
                    == PROD_WORKER_SLEEPS * prod_worker_sleep_ticks(id)
                && self.entity_preemptions(id) >= MIN_PREEMPTIONS
                && self.entity_dispatches(id)
                    == self.entity_preemptions(id) + PROD_WORKER_YIELDS + PROD_WORKER_SLEEPS + 1
        });
        self.closed_runtime(ticks, true) && workers_exact && preempt_min>=MIN_PREEMPTIONS
            && self.killed_nonrunning == 3
            && self.yields == PROD_YIELDS_TOTAL
            && PROD_WORKER_HEAP_BLOCKS * PROD_WORKERS == 64
            && self.sleep_switches == PROD_SLEEPS_TOTAL
            && self.sleeps_total() == PROD_SLEEPS_TOTAL
            && self.wakes_total() == PROD_SLEEPS_TOTAL
            && self.sleep_requested_total() == PROD_SLEEP_REQUESTED_TOTAL
            && self.sleep_observed_total() >= self.sleep_requested_total()
            && self.resumes + self.wait_switches + self.ipc_switches + self.net_switches
                == if net_present {
                    PROD_RESUMES_PLUS_WAIT_BLOCKS
                } else {
                    PROD_RESUMES_PLUS_WAIT_BLOCKS_ABSENT
                }
            && self.net_switches == if net_present { 26 } else { 0 }
            && self.net_wakes == self.net_switches
            && self.wait_wakes == self.wait_switches
            // The operator-killed waiters and netsvc were
            // IPC-blocked at delivery (immediate or deferred
            // to their recv block), so exactly the killed
            // count of IPC blocks never wakes.
            && self.ipc_wakes + self.killed_nonrunning == self.ipc_switches
            && self.exits == PROD_EXITS_TOTAL
            && self.first_runs == PROD_EXITS_TOTAL
            && self.created_total == PROD_EXITS_TOTAL
            && self.entity_yields(init) == PROD_INIT_YIELDS
            && self.entity_sleeps(init) == PROD_INIT_SLEEPS
            && self.entity_wakes(init) == PROD_INIT_SLEEPS
            && self.entity_sleep_requested(init) == PROD_INIT_SLEEP_REQUESTED
            && self.entity_sleep_observed(init) >= PROD_INIT_SLEEP_REQUESTED
    }

    /// Classed failure mask for `is_clean_production`: bit
    /// n set means identity n failed, so a count drift
    /// names its identity in the `[RT-FAIL]` record.
    /// Bits: 0 workers/users, 1 all-exited/validate,
    /// 2 workers-exact, 3 tick range, 4 tick identity,
    /// 5 dispatcher/irq/kernel/user tick classes,
    /// 6 idle identity, 7 preempt floor, 8 user preempt
    /// ticks, 9 deferred bound, 10 dispatch identity,
    /// 11 killed count, 12 yield/sleep totals,
    /// 13 sleep observed, 14 resumes identity,
    /// 15 net switches/wakes, 16 wait/ipc wake identity,
    /// 17 exits/first/created, 18 init entity totals,
    /// 19 queue/current/need-resched, 20 transitions/cr3.
    #[allow(dead_code)]
    pub fn clean_production_fail_mask(&self, ticks: u64, net_present: bool) -> u64 {
        let init = PROD_WORKERS + 1;
        let preempt_min = (1..=init)
            .map(|id| self.entity_preemptions(id))
            .min()
            .unwrap_or(0);
        let workers_exact = (1..=PROD_WORKERS).all(|id| {
            self.entity_yields(id) == PROD_WORKER_YIELDS
                && self.entity_sleeps(id) == PROD_WORKER_SLEEPS
                && self.entity_wakes(id) == PROD_WORKER_SLEEPS
                && self.entity_sleep_requested(id)
                    == PROD_WORKER_SLEEPS * prod_worker_sleep_ticks(id)
                && self.entity_preemptions(id) >= MIN_PREEMPTIONS
                && self.entity_dispatches(id)
                    == self.entity_preemptions(id) + PROD_WORKER_YIELDS + PROD_WORKER_SLEEPS + 1
        });
        let checks = [
            self.workers() == PROD_WORKERS && self.users() == PROD_USERS,
            self.all_exited() && self.validate(),
            workers_exact,
            ticks > 0 && ticks < TICK_CAP,
            ticks
                == self.kernel_worker_ticks
                    + self.user_quantum_ticks
                    + self.user_preempt_ticks
                    + self.idle_ticks,
            self.dispatcher_ticks == 0
                && self.irq_ticks == 0
                && self.kernel_worker_ticks > 0
                && self.user_quantum_ticks > 0,
            self.idle_dispatches <= self.idle_entries,
            preempt_min >= MIN_PREEMPTIONS,
            self.user_preempt_ticks == self.user_preemptions_total,
            self.deferred_preemptions <= self.preemptions,
            self.dispatches
                == self.preemptions
                    + self.yields
                    + self.sleep_switches
                    + self.resumes
                    + self.wait_switches
                    + self.ipc_switches
                    + self.net_switches
                    + self.exits
                    - self.killed_nonrunning,
            self.killed_nonrunning == 3,
            self.yields == PROD_YIELDS_TOTAL
                && self.sleep_switches == PROD_SLEEPS_TOTAL
                && self.sleeps_total() == PROD_SLEEPS_TOTAL
                && self.wakes_total() == PROD_SLEEPS_TOTAL
                && self.sleep_requested_total() == PROD_SLEEP_REQUESTED_TOTAL,
            self.sleep_observed_total() >= self.sleep_requested_total(),
            self.resumes + self.wait_switches + self.ipc_switches + self.net_switches
                == if net_present {
                    PROD_RESUMES_PLUS_WAIT_BLOCKS
                } else {
                    PROD_RESUMES_PLUS_WAIT_BLOCKS_ABSENT
                },
            self.net_switches == if net_present { 26 } else { 0 }
                && self.net_wakes == self.net_switches,
            self.wait_wakes == self.wait_switches
                && self.ipc_wakes + self.killed_nonrunning == self.ipc_switches,
            self.exits == PROD_EXITS_TOTAL
                && self.first_runs == PROD_EXITS_TOTAL
                && self.created_total == PROD_EXITS_TOTAL,
            self.entity_yields(init) == PROD_INIT_YIELDS
                && self.entity_sleeps(init) == PROD_INIT_SLEEPS
                && self.entity_wakes(init) == PROD_INIT_SLEEPS
                && self.entity_sleep_requested(init) == PROD_INIT_SLEEP_REQUESTED
                && self.entity_sleep_observed(init) >= PROD_INIT_SLEEP_REQUESTED
                && self.entity_exit_code(init) == 0,
            self.queue_len == 0 && self.current.is_none() && !self.need_resched,
            self.transitions.iter().flatten().sum::<u64>() == self.dispatches
                && self.cr3_loads
                    == self.transitions[0][1]
                        + self.transitions[0][2]
                        + self.transitions[1][0]
                        + self.transitions[1][2]
                        + self.transitions[2][0]
                        + self.transitions[2][1]
                        + self.user_user_loads,
        ];
        let mut mask = 0u64;
        for (bit, ok) in checks.iter().enumerate() {
            if !ok {
                mask |= 1u64 << bit;
            }
        }
        mask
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

/// NV-01b production engine evidence returned to the runtime
/// for the `[RT-RESULT]` record. `terminal`: 0 clean (init
/// exit 0), 1 kill (init fault, no restart), 2 fail (init
/// non-zero exit); the checker accepts only clean.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProdSnapshot {
    /// Scenario geometry actually run (ADR-098): kernel test
    /// workers (4 validation, 0 operational) and class.
    pub workers: u64,
    pub validation: bool,
    pub terminal: u64,
    pub dispatches: u64,
    pub switches: u64,
    pub preemptions: u64,
    pub deferred_preemptions: u64,
    pub preempts: [u64; MAX_ENTITIES],
    pub preempt_min: u64,
    pub preempt_max: u64,
    pub worker_preempt_min: u64,
    pub yields: u64,
    pub sleeps: u64,
    pub wakes: u64,
    pub wake_sequence: u64,
    pub sleep_requested: u64,
    pub sleep_observed: u64,
    pub sleep_min_slack: u64,
    pub sleep_max_slack: u64,
    pub exits: u64,
    pub resumes: u64,
    pub first_runs: u64,
    pub queue_max_len: u64,
    pub kernel_worker_ticks: u64,
    pub user_quantum_ticks: u64,
    pub user_preempt_ticks: u64,
    pub idle_ticks: u64,
    pub dispatcher_ticks: u64,
    pub irq_ticks: u64,
    pub idle_entries: u64,
    pub idle_dispatches: u64,
    pub transitions: [[u64; 3]; 3],
    pub cr3_loads: u64,
    pub idle_cr3_loads: u64,
    pub cr3_setup_loads: u64,
    pub cr3_total_loads: u64,
    pub work_total: u64,
    pub lock_acquisitions: u64,
    pub lock_releases: u64,
    pub lock_max_depth: u64,
    pub heap_allocs: u64,
    pub heap_frees: u64,
    pub heap_live_blocks: u64,
    pub worker_heap_allocs: u64,
    pub worker_heap_frees: u64,
    pub max_watermark: u64,
    pub min_headroom: u64,
    pub init_root: u64,
    pub init_exit_code: u64,
    pub init_faults: u64,
    pub init_dispatches: u64,
    pub init_syscalls: u64,
    pub init_yields: u64,
    pub init_sleeps: u64,
    pub init_wakes: u64,
    pub init_sleep_observed: u64,
    pub init_sleep_slack_max: u64,
    pub init_write_ok: u64,
    pub init_write_efault: u64,
    pub init_write_einval: u64,
    pub init_enosys: u64,
    pub init_getpid: u64,
    pub init_spin: u64,
    pub init_error_mask: u64,
    pub spawn_ok: u64,
    pub spawn_enoent: u64,
    pub spawn_eagain: u64,
    pub wait_ok: u64,
    pub wait_echild: u64,
    pub wait_blocks: u64,
    pub reaps: u64,
    pub child_exits: u64,
    pub child_kills: u64,
    pub child_preemptions: u64,
    pub cr3_user_user_loads: u64,
    pub buddy_child_frames: u64,
    pub ipc_blocks: u64,
    pub net_blocks: u64,
    pub ipc_send_ok: u64,
    pub ipc_recv_ok: u64,
    pub ipc_kernel_sends: u64,
    pub ipc_send_eagain: u64,
    pub ipc_send_epipe: u64,
    pub ipc_send_eperm: u64,
    pub ipc_send_efault: u64,
    pub ipc_send_einval: u64,
    pub ipc_recv_efault: u64,
    pub ipc_recv_einval: u64,
    pub init_write_epipe: u64,
    pub console_out_msgs: u64,
    pub console_out_bytes: u64,
    pub console_line_len: u64,
    pub console_lines: u64,
    pub console_injected_bytes: u64,
    pub console_serial_bytes: u64,
    pub console_polls: u64,
    pub op_cmds: u64,
    pub op_unknown: u64,
    pub op_kills: u64,
    pub kill_esrch: u64,
    pub kill_eperm: u64,
    pub power_shutdown: u64,
    pub power_reboot: u64,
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
    pub node_id: u64,
    pub node_health_queries: u64,
    pub net_present: u64,
    pub net_tx_frames: u64,
    pub net_rx_frames: u64,
    pub net_drops: u64,
    pub net_eperm: u64,
    pub net_status_queries: u64,
    pub net_mac_queries: u64,
    pub net_dma_frames: u64,
    /// PERF-01 baseline (ADR-100): tick/dispatches/trace
    /// bytes at the first operator prompt, and total
    /// serial trace bytes at snapshot time.
    pub perf_console_tick: u64,
    pub perf_console_dispatches: u64,
    pub perf_console_trace_bytes: u64,
    pub perf_trace_bytes: u64,
    /// PERF-04 (ADR-102): storage I/O deadline accounting.
    pub io_timeouts: u64,
    pub io_last_success_tick: u64,
    /// PERF-05 (ADR-102): phase milestone ticks, segment
    /// durations and over-budget flags in `Phase` order
    /// (console-ready, net-first-rx, store-write-complete,
    /// shutdown-request), plus exact net-wait ticks.
    pub phase_tick: [u64; 4],
    pub phase_duration: [u64; 4],
    pub phase_over_budget: [u64; 4],
    pub net_wait_ticks: u64,
    /// PERF-06/07 (ADR-103): console echo batches and
    /// bytes, coalesced IPC wake notifications, and
    /// ticks that skipped the sleeper scan.
    pub perf_echo_batches: u64,
    pub perf_echo_bytes: u64,
    pub perf_ipc_coalesced: u64,
    pub perf_wake_scan_skips: u64,
    /// PERF-08 (ADR-104): child frame reuse + spawn
    /// zeroing accounting.
    pub perf_spawn_frames: u64,
    pub perf_spawn_zero_bytes: u64,
    pub perf_spawn_zero_skipped_bytes: u64,
    pub perf_frames_freed: u64,
    pub perf_child_frames_max: u64,
    /// PERF-09 (ADR-104): batch RX harvest accounting.
    pub perf_net_rx_polls: u64,
    pub perf_net_rx_harvested: u64,
    pub perf_net_rx_batches: u64,
    pub perf_net_rx_held_max: u64,
    pub perf_net_rx_isr_reads: u64,
    pub perf_net_rx_notifies: u64,
    pub perf_tx_reap_skips: u64,
}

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
    fn prod_table() -> UnifiedTable {
        let mut table = UnifiedTable::production();
        for id in 1..=PROD_WORKERS {
            assert_eq!(table.create(EntityKind::KernelWorker), Ok(id));
        }
        assert_eq!(table.create(EntityKind::UserProcess), Ok(5));
        assert_eq!(
            table.create(EntityKind::KernelWorker),
            Err(UnifiedError::IllegalTransition)
        );
        assert!(table.validate());
        table
    }

    #[test]
    fn production_geometry_and_roots() {
        assert_eq!(ProdSnapshot::default().terminal, 0);
        let mut table = prod_table();
        // Workers first on the kernel root, init last (id 5,
        // pid 1) on the User1 root; FIFO order is creation
        // order, so init is concurrent from the first dispatch
        // cycle, not a later phase.
        for id in 1..=PROD_WORKERS {
            let dispatch = table.dispatch_next().unwrap().unwrap();
            assert_eq!(dispatch.id, id);
            assert_eq!(dispatch.root, RootClass::Kernel);
            assert!(!dispatch.cr3_load);
            table.yield_current(id).unwrap();
        }
        let dispatch = table.dispatch_next().unwrap().unwrap();
        assert_eq!(dispatch.id, 5);
        assert_eq!(dispatch.root, RootClass::User1);
        assert!(dispatch.cr3_load);
        table.syscall_resume(5).unwrap();
        assert!(table.validate());
        // Isolated clean identities reject the production table
        // and vice versa.
        assert!(!table.is_clean(10));
        assert!(!table_with_entities().is_clean_production(10, true));
    }

    #[test]
    fn production_kill_is_terminal_and_workers_continue() {
        let mut table = prod_table();
        // Worker kill is illegal; only the user entity can die.
        table.dispatch_next().unwrap().unwrap();
        assert_eq!(table.kill_current(1), Err(UnifiedError::IllegalTransition));
        table.yield_current(1).unwrap();
        for id in 2..=PROD_WORKERS {
            table.dispatch_next().unwrap().unwrap();
            table.yield_current(id).unwrap();
        }
        table.dispatch_next().unwrap().unwrap(); // init
        table.kill_current(5).unwrap();
        assert_eq!(table.state(5), Some(EntityState::Exited));
        assert_eq!(table.exits(), 1);
        // Workers keep dispatching after the kill.
        let dispatch = table.dispatch_next().unwrap().unwrap();
        assert_eq!(dispatch.id, 1);
        assert!(dispatch.cr3_load, "init root back to kernel root");
        table.exit_current(1, 0).unwrap();
        assert!(table.validate());
    }

    #[test]
    fn production_script_replay_is_clean() {
        // Deterministic replay of the production script shape:
        // workers owe 8 yields / 2 sleeps(4*id), init owes
        // resumes / 1 yield / sleeps 32+4+4+2 / exit(0), every
        // entity at least MIN_PREEMPTIONS quantum expiries.
        let mut table = prod_table();
        let mut now = 0u64;
        let mut ticks = 0u64;
        let mut exited = 0u64;
        let mut init_resumes = 0u64;
        let mut spawned = 0u64;
        let mut children_live = 0u64;
        let mut child_resumes = 0u64;
        let mut child_net_blocks = 0u64;
        while exited < PROD_EXITS_TOTAL {
            let Some(dispatch) = table.dispatch_next().unwrap() else {
                table.begin_idle().unwrap();
                loop {
                    now += 1;
                    ticks += 1;
                    match table.on_tick(now) {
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
                for _ in 0..QUANTUM_TICKS {
                    now += 1;
                    ticks += 1;
                    table.on_tick(now);
                }
                continue;
            }
            if id <= PROD_WORKERS {
                if table.entity_yields(id) < PROD_WORKER_YIELDS {
                    table.yield_current(id).unwrap();
                } else if table.entity_sleeps(id) < PROD_WORKER_SLEEPS {
                    table
                        .sleep_current(id, now, prod_worker_sleep_ticks(id))
                        .unwrap();
                } else {
                    table
                        .exit_current(id, (id << 32) | PROD_WORKER_WORK_UNITS)
                        .unwrap();
                    exited += 1;
                }
            } else if id > PROD_WORKERS + 1 {
                // Children share 582 resumes, 26 blocking
                // net_recv frame waits (NW-03/NW-04, present NIC)
                // and 3 IPC blocks (the operator-killed
                // waiters and netsvc), then exit; slot is
                // reaped (removed) for reuse.
                if child_net_blocks < 26 {
                    child_net_blocks += 1;
                    table.net_current(id).unwrap();
                    table.wake_net(id).unwrap();
                } else if child_resumes < 310 {
                    child_resumes += 1;
                    table.syscall_resume(id).unwrap();
                } else if table.killed_nonrunning() < 3 {
                    // Waiter blocks in recv; operator kill
                    // terminates it non-running.
                    child_resumes += 1;
                    table.ipc_current(id).unwrap();
                    table.kill_entity(id).unwrap();
                    table.remove_exited(id).unwrap();
                    children_live -= 1;
                    exited += 1;
                } else {
                    table.exit_current(id, 7).unwrap();
                    table.remove_exited(id).unwrap();
                    children_live -= 1;
                    exited += 1;
                }
            } else if init_resumes < 161 {
                // Init resumes/blocks 161 + child transitions
                // 339 = 500 resumes/wait/ipc/net blocks
                // (PERF-06 echo batching removed 272 console
                // transitions from the child total)
                // (present NIC); init resumes create the 32
                // children as slots free up.
                if spawned < PROD_CHILDREN && children_live < 7 {
                    table.create(EntityKind::UserProcess).unwrap();
                    spawned += 1;
                    children_live += 1;
                }
                init_resumes += 1;
                table.syscall_resume(id).unwrap();
            } else if table.entity_yields(id) < PROD_INIT_YIELDS {
                table.yield_current(id).unwrap();
            } else if table.entity_sleeps(id) < PROD_INIT_SLEEPS {
                // GATE-02b sleep(32), then backoffs 4/4/2/2/2.
                let duration = [32, 4, 4, 2, 2, 2][table.entity_sleeps(id) as usize];
                table.sleep_current(id, now, duration).unwrap();
            } else {
                table.exit_current(id, 0).unwrap();
                exited += 1;
            }
        }
        assert_eq!(spawned, PROD_CHILDREN);
        assert!(
            table.is_clean_production(ticks, true),
            "ticks={ticks} dispatches={} preemptions={} yields={} \
             sleeps={} resumes={} exits={} kw={} uq={} up={} idle={} \
             wake_sequence={}",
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
            table.wake_sequence(),
        );
        // Wake sequence holds exactly the 8 worker wakes.
        let sequence = table.wake_sequence().to_string();
        assert_eq!(sequence.len(), 8);
        for id in 1..=PROD_WORKERS {
            assert_eq!(sequence.matches(&id.to_string()).count(), 2);
        }
    }
    #[test]
    fn operational_geometry_init_is_entity_one() {
        let mut table = UnifiedTable::operational();
        assert_eq!(table.workers(), 0);
        assert_eq!(table.init_entity(), 1);
        // No kernel worker may be created operationally.
        assert_eq!(
            table.create(EntityKind::KernelWorker),
            Err(UnifiedError::IllegalTransition)
        );
        assert_eq!(table.create(EntityKind::UserProcess), Ok(1));
        let dispatch = table.dispatch_next().unwrap().unwrap();
        assert_eq!(dispatch.id, 1);
        assert_eq!(dispatch.root, RootClass::User1);
        assert!(dispatch.cr3_load);
        // Child takes entity 2; user cap is init + 7 children.
        assert_eq!(table.create(EntityKind::UserProcess), Ok(2));
        table.wait_current(1).unwrap();
        let dispatch = table.dispatch_next().unwrap().unwrap();
        assert_eq!(dispatch.id, 2);
        assert_eq!(dispatch.root, RootClass::User2);
        table.exit_current(2, 7).unwrap();
        table.wake_waiter(1).unwrap();
        table.remove_exited(2).unwrap();
        assert!(table.validate());
    }

    #[test]
    fn operational_closed_runtime_is_unbounded() {
        // Init alone: quantum preemptions past the validation
        // cap, a yield, a sleep/wake, then exit. Ticks and
        // dispatches both exceed 1024 and the operational
        // audit still closes; the validation audit rejects
        // the geometry outright.
        let mut table = UnifiedTable::operational();
        assert_eq!(table.create(EntityKind::UserProcess), Ok(1));
        let mut now = 0u64;
        // 300 quanta = 1200 ticks, 300 preemptions.
        for _ in 0..300 {
            assert_eq!(table.dispatch_next().unwrap().unwrap().id, 1);
            for _ in 0..QUANTUM_TICKS {
                now += 1;
                table.on_tick(now);
            }
        }
        assert!(now > TICK_CAP);
        assert_eq!(table.dispatch_next().unwrap().unwrap().id, 1);
        table.yield_current(1).unwrap();
        assert_eq!(table.dispatch_next().unwrap().unwrap().id, 1);
        table.sleep_current(1, now, 32).unwrap();
        table.begin_idle().unwrap();
        loop {
            now += 1;
            if matches!(table.on_tick(now), TickAction::Idle { woke: 1 }) {
                break;
            }
        }
        table.end_idle().unwrap();
        // Resumes push dispatches past 1024 as well.
        for _ in 0..800 {
            assert_eq!(table.dispatch_next().unwrap().unwrap().id, 1);
            table.syscall_resume(1).unwrap();
        }
        assert!(table.dispatches() > 1024);
        assert_eq!(table.dispatch_next().unwrap().unwrap().id, 1);
        table.exit_current(1, 0).unwrap();
        assert!(table.closed_runtime(now, false), "ticks={now}");
        assert!(!table.closed_runtime(now, true));
        assert_eq!(table.kernel_worker_ticks(), 0);
    }

    #[test]
    fn slow_disk_allows_other_dispatch_and_only_one_resume() {
        let mut t = UnifiedTable::production();
        for _ in 0..PROD_WORKERS {
            t.create(EntityKind::KernelWorker).unwrap();
        }
        t.create(EntityKind::UserProcess).unwrap();
        t.create(EntityKind::UserProcess).unwrap();
        for id in 1..=4 {
            assert_eq!(t.dispatch_next().unwrap().unwrap().id, id);
            t.exit_current(id, 0).unwrap();
        }
        assert_eq!(t.dispatch_next().unwrap().unwrap().id, 5);
        t.block_io(5).unwrap();
        assert!(t.wake_ipc(5).is_err());
        assert_eq!(t.dispatch_next().unwrap().unwrap().id, 6);
        t.exit_current(6, 0).unwrap();
        assert!(t.dispatch_next().unwrap().is_none());
        t.complete_io(5).unwrap();
        assert!(t.complete_io(5).is_err());
        assert_eq!(t.resumes(), 1);
        assert_eq!(t.dispatch_next().unwrap().unwrap().id, 5);
    }
    #[test]
    fn production_spawn_slot_reuse_and_wait_block() {
        let mut table = UnifiedTable::production();
        for _ in 0..PROD_WORKERS {
            table.create(EntityKind::KernelWorker).unwrap();
        }
        assert_eq!(table.create(EntityKind::UserProcess), Ok(5));
        // Init dispatches, spawns a child (entity 6), resumes.
        assert_eq!(table.dispatch_next().unwrap().unwrap().id, 1);
        table.exit_current(1, 0).unwrap();
        for id in 2..=4 {
            assert_eq!(table.dispatch_next().unwrap().unwrap().id, id);
            table.exit_current(id, 0).unwrap();
        }
        assert_eq!(table.dispatch_next().unwrap().unwrap().id, 5);
        assert_eq!(table.create(EntityKind::UserProcess), Ok(6));
        table.wait_current(5).unwrap();
        assert!(table.is_wait_blocked(5));
        assert!(table.validate());
        // Ticks never wake a waiter.
        assert_eq!(table.dispatch_next().unwrap().unwrap().id, 6);
        table.exit_current(6, 7).unwrap();
        table.wake_waiter(5).unwrap();
        assert_eq!(table.wake_waiter(5), Err(UnifiedError::IllegalTransition));
        table.remove_exited(6).unwrap();
        // Slot 6 reused by the next child; root identity differs
        // from init so a CR3 load is required.
        assert_eq!(table.create(EntityKind::UserProcess), Ok(6));
        assert_eq!(table.dispatch_next().unwrap().unwrap().id, 5);
        table.syscall_resume(5).unwrap();
        let dispatch = table.dispatch_next().unwrap().unwrap();
        assert_eq!(dispatch.id, 6);
        assert!(dispatch.cr3_load);
        table.exit_current(6, 7).unwrap();
        table.remove_exited(6).unwrap();
        assert_eq!(table.dispatch_next().unwrap().unwrap().id, 5);
        table.exit_current(5, 0).unwrap();
        assert!(table.validate());
        assert_eq!(table.wait_switches(), 1);
        assert_eq!(table.wait_wakes(), 1);
    }
    #[test]
    fn operator_kill_entity_ready_and_blocked() {
        let mut table = prod_table();
        // Workers and the running entity cannot be killed.
        assert_eq!(table.kill_entity(1), Err(UnifiedError::IllegalTransition));
        assert_eq!(table.kill_entity(99), Err(UnifiedError::IllegalTransition));
        // Spawn two children; kill one Ready (queued), one
        // IPC-blocked. Queue and validate stay exact.
        for id in 1..=PROD_WORKERS {
            table.dispatch_next().unwrap().unwrap();
            table.exit_current(id, 0).unwrap();
        }
        table.dispatch_next().unwrap().unwrap(); // init running
        assert_eq!(table.kill_entity(5), Err(UnifiedError::IllegalTransition));
        assert_eq!(table.create(EntityKind::UserProcess), Ok(6));
        assert_eq!(table.create(EntityKind::UserProcess), Ok(7));
        table.syscall_resume(5).unwrap();
        // FIFO: child 6, child 7, init queued.
        table.kill_entity(6).unwrap();
        assert_eq!(table.state(6), Some(EntityState::Exited));
        assert_eq!(table.killed_nonrunning(), 1);
        assert!(table.validate());
        assert_eq!(table.kill_entity(6), Err(UnifiedError::IllegalTransition));
        table.remove_exited(6).unwrap();
        // Child 7 blocks in recv, then is killed blocked.
        assert_eq!(table.dispatch_next().unwrap().unwrap().id, 7);
        table.ipc_current(7).unwrap();
        table.kill_entity(7).unwrap();
        assert_eq!(table.killed_nonrunning(), 2);
        assert_eq!(table.exits(), 6);
        assert!(table.validate());
        table.remove_exited(7).unwrap();
        assert_eq!(table.dispatch_next().unwrap().unwrap().id, 5);
        table.exit_current(5, 0).unwrap();
        assert_eq!(table.exits(), 7);
        assert!(table.validate());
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
            // Below the 8192-tick runtime progress window.
            assert!(class.deadline_ticks() < 8192);
            // Far beyond any demo I/O phase, and beyond the
            // validation cap, which stays the tighter bound
            // there: no false trip in validation.
            assert!(class.deadline_ticks() > 1024);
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
        // The PERF-04 gap: dispatches keep progressing
        // (the runtime progress watchdog stays happy)
        // while the storage write stalls past its deadline.
        let mut io = IoTracker::new();
        io.begin(IoClass::StoreWrite, 100);
        let mut progress = 0;
        for now in (100..100 + IO_WRITE_DEADLINE_TICKS).step_by(64) {
            progress += 1;
            let _ = progress;
            assert_eq!(io.overdue(now), None);
        }
        let now = 100 + IO_WRITE_DEADLINE_TICKS;
        progress += 1;
        let _ = progress;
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
        // Within the 1024-tick validation cap.
        assert!(total <= 1024);
        assert_eq!(total, 1024);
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
    fn perf07_ring_queue_bitmap_and_blocked_counts() {
        // FIFO order, ready bitmap and incremental counts
        // survive ring wrap-around and a mid-queue kill.
        let mut table = prod_table();
        assert_eq!(table.ready_bitmap(), 0b1_1111);
        assert_eq!(table.blocked_count(), 0);
        // Rotate the queue several times so the ring head
        // wraps past the storage end.
        for _ in 0..3 {
            for _ in 0..5 {
                let dispatch = table.dispatch_next().unwrap().unwrap();
                assert_eq!(
                    table.ready_bitmap().count_ones() as usize,
                    table.queue_len()
                );
                table.yield_current(dispatch.id).unwrap();
                assert!(table.validate());
            }
        }
        // Block init on IPC, then kill a Ready child from
        // the middle of the wrapped queue.
        let child = table.create(EntityKind::UserProcess).unwrap();
        assert!(table.validate());
        table.kill_entity(child).unwrap();
        assert!(table.validate());
        assert_eq!(table.ready_bitmap() & (1u16 << (child - 1)), 0);
        assert!(!table.all_exited());
        // Dispatch order is still strict FIFO rotation.
        let first = table.dispatch_next().unwrap().unwrap().id;
        table.sleep_current(first, 100, 50).unwrap();
        assert_eq!(table.blocked_count(), 1);
        assert!(table.validate());
    }

    #[test]
    fn perf07_wake_scan_skips_until_deadline() {
        let mut table = table_with_entities();
        // No sleepers: every tick skips the scan. Rotate
        // to a user entity (killable) first.
        let dispatch = loop {
            let next = table.dispatch_next().unwrap().unwrap();
            if next.id == 3 {
                break next;
            }
            table.yield_current(next.id).unwrap();
        };
        for now in 1..=3 {
            assert_eq!(table.on_tick(now), TickAction::Resume { id: dispatch.id });
        }
        assert_eq!(table.wake_scan_skips(), 3);
        // Sleep until tick 100; ticks before it skip, the
        // deadline tick scans and wakes exactly once.
        table.sleep_current(dispatch.id, 3, 97).unwrap();
        assert_eq!(table.blocked_count(), 1);
        for now in 4..100 {
            table.on_tick(now);
        }
        assert!(table.wake_scan_skips() > 90);
        let skips = table.wake_scan_skips();
        table.on_tick(100);
        assert_eq!(table.wake_scan_skips(), skips);
        assert_eq!(table.state(dispatch.id), Some(EntityState::Ready));
        assert_eq!(table.blocked_count(), 0);
        assert!(table.validate());
        // A killed sleeper leaves a stale-early deadline:
        // one scan recomputes it, later ticks skip again.
        // Rotate back to the woken user entity, sleep it
        // again and kill it while sleep-blocked.
        let dispatch = loop {
            let next = table.dispatch_next().unwrap().unwrap();
            if next.id == dispatch.id {
                break next;
            }
            table.yield_current(next.id).unwrap();
        };
        table.sleep_current(dispatch.id, 100, 10).unwrap();
        table.kill_entity(dispatch.id).unwrap();
        assert_eq!(table.blocked_count(), 0);
        table.on_tick(110);
        let skips = table.wake_scan_skips();
        table.on_tick(111);
        assert_eq!(table.wake_scan_skips(), skips + 1);
        assert!(table.validate());
    }
}
