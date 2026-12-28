// SPDX-License-Identifier: MIT OR Apache-2.0
//! REF-02 (ADR-128): scheduler policy geometry,
//! split verbatim from `schedpol.rs` and re-exported
//! there; the guest engine is not split (stack and
//! cfg surface make that unsafe in this stage).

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
