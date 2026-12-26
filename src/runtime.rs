// SPDX-License-Identifier: MIT OR Apache-2.0
//! NV-01b production runtime state machine (ADR-086).
//!
//! Pure, allocation-free model of the normal-boot live runtime
//! after the unified-dispatcher flip: construction on the
//! committed production root, permanent APIC window publication,
//! calibration and baseline audit with IF clear, permanent
//! timer/spurious/syscall gates and descriptors, one arming, one
//! live phase in which the four schedpol kernel workers and
//! embedded init (pid 1) are concurrent in a single FIFO queue
//! (Q=4) from the first dispatch, exactly-once controlled stop,
//! and the clean terminal state. There is no second phase and
//! no timer-gate swap (the GATE-02a/b sequence this replaces).
//! Every illegal transition, double arm, double stop, tick past
//! the cap, or accounting mismatch moves the model to `Fail`,
//! which is terminal and retained: post-commit there is no
//! rollback, no unpublish and no baseline restore. Init fault
//! (`terminal=kill`, no restart), non-zero exit
//! (`terminal=fail`) and tick-cap expiry (`terminal=watchdog`,
//! NV-05) are recorded terminal states the checker rejects;
//! only `terminal=clean` finishes clean here. NV-05 adds the
//! supervised phase and NV-06 the operator phase: the boot
//! is non-terminating until the scripted `shutdown` console
//! command (or the tick-cap watchdog, fail-closed). The
//! guest adapter owns all hardware access; this core only
//! decides legality and exact accounting so it is host-testable
//! without pointers.
//!
//! Timing evidence is count-based only (the UM-02b lesson):
//! tick/EOI/ISR-evidence identities, classification sums,
//! floors and sleep lower bounds. No elapsed-time bound exists
//! here; the tick cap is a watchdog only.

/// Periodic tick vector installed permanently in production.
pub const TIMER_VECTOR: u64 = 0x40;
/// Spurious vector installed permanently in production.
pub const SPURIOUS_VECTOR: u64 = 0xff;
/// Syscall gate vector (ABI v0.1, DPL3).
pub const SYSCALL_VECTOR: u64 = 0x80;
/// Unified quantum in ticks for every entity kind (Q=4).
pub const QUANTUM_TICKS: u64 = 4;
/// Kernel compute workers in the schedpol script.
pub const WORKERS: u64 = 4;
/// User processes in production: embedded init only.
pub const USERS: u64 = 1;
/// Total unified entities (workers first, then init id 5).
pub const ENTITIES: u64 = WORKERS + USERS;
/// Tick-cap watchdog for the single live phase (the UM-02b
/// process cap; the two GATE-02 phase caps 512+1024 collapse
/// into this one bound, which the concurrent script meets
/// with the same count-based evidence).
pub const TICK_CAP: u64 = 1024;
/// Embedded init process identity in production (GATE-02b).
pub const INIT_PID: u64 = 1;
/// Init GATE-02b sleep request in ticks.
pub const INIT_SLEEP_TICKS: u64 = 32;
/// Total init sleep request: 32 + backoffs 4+4+2+2+2;
/// observed total must be >= this.
pub const INIT_SLEEP_REQUESTED: u64 = INIT_SLEEP_TICKS + 4 + 4 + 2 + 2 + 2;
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
/// Init frames retained: cloned root + PDPT + PD + PT + code +
/// data + 4 stack pages (guard is a non-present marker).
pub const INIT_FRAMES: u64 = 10;
/// Baseline NV-07 DMA frames retained: order-2 virtqueue + bounce frame
/// (the storage model's `DMA_FRAMES`, duplicated so this
/// model stays standalone).
pub const DMA_FRAMES: u64 = 5;
/// Baseline NW-02 net DMA frames retained when a NIC is present:
/// 2 order-2 virtqueues + 8 packet-buffer frames (the net
/// model's `DMA_FRAMES`, duplicated standalone). An absent
/// NIC claims none and the Node v0 demo still passes.
pub const NET_DMA_FRAMES: u64 = 16;
/// Baseline Buddy frame delta of the whole runtime construction
/// with the NIC present: arena, stacks, tables, init, the
/// NV-07 DMA frames and the NW-02 net DMA frames (116).
pub const BUDDY_DELTA_FRAMES: u64 = ARENA_FRAMES
    + WORKERS * STACK_FRAMES_PER_WORKER
    + TABLE_FRAMES
    + INIT_FRAMES
    + DMA_FRAMES
    + NET_DMA_FRAMES;
/// Baseline Buddy delta with the NIC absent (100, the NV-08
/// total): no net frames are claimed.
pub const BUDDY_DELTA_ABSENT_FRAMES: u64 = BUDDY_DELTA_FRAMES - NET_DMA_FRAMES;
/// Only the audited block queue geometries may contribute to this total.
pub const fn expected_buddy_delta(
    store_frames: u64,
    net_present: u64,
    net_frames: u64,
) -> Option<u64> {
    if !matches!(store_frames, DMA_FRAMES | 9) {
        return None;
    }
    // Eight packet-buffer frames plus two independently sized queues.
    match (net_present, net_frames) {
        (0, 0) | (1, NET_DMA_FRAMES | 20 | 24) => {
            Some(BUDDY_DELTA_ABSENT_FRAMES - DMA_FRAMES + store_frames + net_frames)
        }
        _ => None,
    }
}

/// Guard pages in the worker-stack window (one below each stack
/// plus one trailing guard), all non-present.
pub const GUARD_PAGES: u64 = WORKERS + 1;
/// Exact script totals (schedpol workers + GATE-02b init).
pub const YIELDS_TOTAL: u64 = 33;
/// Exact sleep/wake total: workers 8 + init 6.
pub const SLEEPS_TOTAL: u64 = 14;
/// Exact requested sleep ticks: workers 2*(4+8+12+16) + init 46.
pub const SLEEP_REQUESTED_TOTAL: u64 = 126;
/// Resumable syscalls plus blocking waits/ipc/opcmd/net
/// blocks across init and children through NW-04 with a
/// NIC; each blocking wait/recv/opcmd/net_recv replaces
/// its immediate resume.
pub const RESUMES_PLUS_WAIT_BLOCKS: u64 = 765;
/// Same total with the NIC absent.
pub const RESUMES_PLUS_WAIT_BLOCKS_ABSENT: u64 = 719;
/// Entity exits: workers + init + 31 children.
pub const EXITS_TOTAL: u64 = 36;
/// Total init syscalls including supervision, the operator
/// phase, the NW-02 net probes, NW-03/NW-04 net
/// commands and exit.
pub const INIT_SYSCALLS_TOTAL: u64 = 166;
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
    /// Structural evidence shared by interactive, shutdown, reboot and demo sessions.
    pub const fn consistent(self) -> bool {
        self.ticks > 0
            && self.ticks < TICK_CAP
            && self.eois == self.ticks
            && self.isr_evidence == self.ticks
            && self.spurious == 0
            && self.dispatcher_ticks == 0
            && self.irq_ticks == 0
            && self.deferred_preemptions <= self.preemptions
            && self.ticks
                == self.kernel_worker_ticks
                    + self.user_quantum_ticks
                    + self.user_preempt_ticks
                    + self.idle_ticks
            && self.kernel_worker_ticks > 0
            && self.user_quantum_ticks > 0
            && self.user_preempt_ticks == self.init_preemptions + self.child_preemptions
            && self.preempt_min >= MIN_PREEMPTIONS_PER_ENTITY
            && self.op_kills <= self.exits
            && self.dispatches
                == self.preemptions
                    + self.yields
                    + self.sleeps
                    + self.resumes
                    + self.wait_blocks
                    + self.ipc_blocks
                    + self.net_blocks
                    + self.exits
                    - self.op_kills
            && self.sleeps == self.wakes
            && self.sleep_observed >= self.sleep_requested
            && self.spawn_ok == self.reaps
            && self.wait_ok == self.reaps
            && self.child_exits + self.child_kills == self.reaps
            && self.exits == WORKERS + 1 + self.reaps
            && self.init_exit_code == 0
            && self.init_faults == 0
            && self.init_dispatches == self.init_preemptions + self.init_syscalls
            && self.init_wakes == self.init_sleeps
            && (self.console_serial_bytes == 0 || self.console_injected_bytes == 0)
            && self.power_action().is_some()
            && self.store_boot_count > 0
            && self.store_seq >= self.store_boot_count
            && self.store_flushes == self.store_writes + 2
            && self.store_requests == 19 + self.store_writes * 2
            && matches!(expected_buddy_delta(self.store_dma_frames, self.net_present, self.net_dma_frames),
                Some(delta) if delta == self.buddy_delta_frames)
            && self.node_id_present == 1
            && (self.net_present == 1
                || (self.net_present == 0
                    && self.net_dma_frames == 0
                    && self.net_tx_frames == 0
                    && self.net_rx_frames == 0
                    && self.net_drops == 0))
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
        self.consistent()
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
            && self.child_exits == 24
            && self.child_kills == 7
            && self.ipc_send_ok == 95
            && self.ipc_recv_ok == 270
            && self.ipc_kernel_sends == 154
            && self.ipc_send_eagain == 1
            && self.ipc_send_epipe == 1
            && self.console_out_msgs == 174
            && ((self.store_note_at_boot == 0 && self.console_out_bytes == 879)
                || (self.store_note_at_boot == 1 && self.console_out_bytes == 885))
            && self.console_line_len == 8
            && self.console_lines == 17
            && self.console_injected_bytes == 153
            && self.console_serial_bytes == 0
            && self.op_cmds == 16
            && self.op_unknown == 1
            && self.op_kills == 3
            && self.kill_esrch == 1
            && self.kill_eperm == 1
            && self.power_shutdown == 1
            && self.power_reboot == 0
            && self.init_write_epipe == 1
            && self.elf_loads == 2
            && self.elf_rejects == 1
            && self.svc_starts == 10
            && self.svc_restarts == 5
            && self.svc_failed == 2
            && self.svc_stopped == 3
            && self.svc_heartbeats == 2
            && self.svc_rejects == 2
            && self.svc_status_queries == 8
            && self.store_boot_count >= 1
            && self.store_seq > self.store_boot_count
            && self.store_seq <= 2 * self.store_boot_count
            && self.store_note_len == 11
            && self.store_reads == 2
            && self.store_writes == 1
            && self.store_flushes == 3
            && self.store_requests == 21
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
}

impl Default for RuntimeModel {
    fn default() -> Self {
        Self::new()
    }
}

impl RuntimeModel {
    pub const fn new() -> Self {
        Self {
            state: RuntimeState::Constructed,
            ticks: 0,
            stops: 0,
        }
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
                if self.ticks >= TICK_CAP {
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
            || !evidence.consistent()
            || (cfg!(zyros_demo) && !evidence.is_clean())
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

    /// Record the tick-cap watchdog terminal (NV-05): the
    /// bounded supervised phase did not finish inside the cap,
    /// so the boot records `terminal=watchdog`, which the
    /// checker treats as failure for the demo script. Never
    /// clean; retained like every post-commit terminal.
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
            dispatches: 40 + YIELDS_TOTAL + SLEEPS_TOTAL + RESUMES_PLUS_WAIT_BLOCKS + EXITS_TOTAL
                - 3,
            yields: YIELDS_TOTAL,
            sleeps: SLEEPS_TOTAL,
            wakes: SLEEPS_TOTAL,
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
            child_exits: 24,
            child_kills: 7,
            child_preemptions: 0,
            ipc_blocks: 0,
            net_blocks: 26,
            ipc_send_ok: 95,
            ipc_recv_ok: 270,
            ipc_kernel_sends: 154,
            ipc_send_eagain: 1,
            ipc_send_epipe: 1,
            console_out_msgs: 174,
            console_out_bytes: 885,
            console_line_len: 8,
            console_lines: 17,
            console_injected_bytes: 153,
            console_serial_bytes: 0,
            op_cmds: 16,
            op_unknown: 1,
            op_kills: 3,
            kill_esrch: 1,
            kill_eperm: 1,
            power_shutdown: 1,
            power_reboot: 0,
            init_write_epipe: 1,
            elf_loads: 2,
            elf_rejects: 1,
            svc_starts: 10,
            svc_restarts: 5,
            svc_failed: 2,
            svc_stopped: 3,
            svc_heartbeats: 2,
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
        e.buddy_delta_frames = 128;
        assert!(e.is_clean());
        assert_eq!(expected_buddy_delta(5, 1, 20), Some(120));
        assert_eq!(expected_buddy_delta(9, 0, 16), None);
        e.store_dma_frames = 8;
        e.buddy_delta_frames -= 1;
        assert!(!e.consistent());
        assert_eq!(expected_buddy_delta(9, 0, 0), Some(104));
        assert_eq!(expected_buddy_delta(5, 2, 0), None);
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
        assert_eq!(BUDDY_DELTA_FRAMES, 64 + 16 + 5 + 10 + 5 + 16);
        assert_eq!(BUDDY_DELTA_FRAMES, 116);
        assert_eq!(BUDDY_DELTA_ABSENT_FRAMES, 100);
        assert_eq!(INIT_FRAMES, 10);
        assert_eq!(INIT_PID, 1);
        assert_eq!(GUARD_PAGES, 5);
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
        let mut model = live_model(100);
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
