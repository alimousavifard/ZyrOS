// SPDX-License-Identifier: MIT OR Apache-2.0
//! REF-03 (ADR-128): dispatcher geometry constants,
//! split verbatim from `unified.rs` and re-exported
//! there; every `crate::unified::` path is unchanged.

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
/// supervision backoffs (faultsvc exponential 4+8,
/// killsvc 2), the SVC-01 oksvc heartbeat settle sleep
/// (64, so the boot heartbeat lands before the exact
/// status words are pinned) and the NW-03 netsvc
/// restart backoff (2).
pub const PROD_INIT_SLEEPS: u64 = 6;
/// Init GATE-02b sleep request in ticks.
pub const PROD_INIT_SLEEP_TICKS: u64 = 32;
/// Total init sleep request: 32 + 4 + 8 + 64 + 2 + 2.
pub const PROD_INIT_SLEEP_REQUESTED: u64 = PROD_INIT_SLEEP_TICKS + 4 + 8 + 64 + 2 + 2;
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
/// spawn (-ENOMEM), the Rust hello spawn and its wait,
/// FIX-08 dynamic status node query: 168 init syscalls.
#[allow(dead_code)]
pub const PROD_INIT_SYSCALLS_TOTAL: u64 = 168;
/// Children spawned in the production script (SVC-01:
/// oksvc starts once and stays running, so one fewer
/// child than the AD-07 script).
pub const PROD_CHILDREN: u64 = 31;
/// Spawn attempts (31 ok + unknown + at-cap + malformed ELF
/// + over-quota ELF + 2 supervised refusals).
#[allow(dead_code)]
pub const PROD_SPAWN_ATTEMPTS: u64 = 37;
/// Wait calls (31 reaping + one -ECHILD probe).
#[allow(dead_code)]
pub const PROD_WAIT_CALLS: u64 = 32;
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
/// NET-01 (ADR-112): the Rust netsvc reads the tick
/// through net_info for its overall ping/udp deadlines
/// (status link query 1 + ping 2x6 + udp 2x9 = 31 extra
/// resumes with a NIC; absent makes none). FIX-08
/// (ADR-113): the dynamic status line adds one init
/// node syscall resume in both classes.
pub const PROD_RESUMES_PLUS_WAIT_BLOCKS: u64 = 528;
/// Same total with the NIC absent (Node v0 demo still
/// passes; the net service reports the absent class).
pub const PROD_RESUMES_PLUS_WAIT_BLOCKS_ABSENT: u64 = 451;
/// Total user syscalls in the production script with a
/// NIC (NET-01 adds the 31 net_info tick/link queries
/// and FIX-08 one status node query to the SVC-01
/// total of 528).
#[allow(dead_code)]
pub const PROD_SYSCALLS_TOTAL: u64 = 560;
/// Total user syscalls with the NIC absent.
#[allow(dead_code)]
pub const PROD_SYSCALLS_TOTAL_ABSENT: u64 = 483;
/// Entity exits: 4 workers + init + 31 children (fault kills
/// and the operator kills count as exit transitions; the
/// operator kills terminate non-running entities, so the
/// dispatch-end identity subtracts `killed_nonrunning`).
pub const PROD_EXITS_TOTAL: u64 = 36;
/// Exact production yield total across all five entities.
pub const PROD_YIELDS_TOTAL: u64 = PROD_WORKERS * PROD_WORKER_YIELDS + PROD_INIT_YIELDS;
/// Exact production sleep/wake total over the entities
/// still live at the audit (workers + init; reaped
/// children, including the heartbeat service's period
/// sleep, are excluded from the live sums).
pub const PROD_SLEEPS_TOTAL: u64 = PROD_WORKERS * PROD_WORKER_SLEEPS + PROD_INIT_SLEEPS;
/// Sleep switches including oksvc's one period sleep
/// (SVC-01): the dispatch-end identity counts every
/// sleep switch, even a reaped child's.
pub const PROD_SLEEP_SWITCHES_TOTAL: u64 = PROD_SLEEPS_TOTAL + 1;
/// Production worker sleep duration: schedpol `4 * id` ticks,
/// twice per worker (ids 1..=4).
pub const fn prod_worker_sleep_ticks(id: u64) -> u64 {
    4 * id
}
/// Exact requested sleep ticks in production (live
/// entities at the audit): workers 2*(4+8+12+16)=80
/// plus init 112.
pub const PROD_SLEEP_REQUESTED_TOTAL: u64 = 2
    * (prod_worker_sleep_ticks(1)
        + prod_worker_sleep_ticks(2)
        + prod_worker_sleep_ticks(3)
        + prod_worker_sleep_ticks(4))
    + PROD_INIT_SLEEP_REQUESTED;
