// SPDX-License-Identifier: MIT OR Apache-2.0
//! Process lifecycle core: user frame/event authorization, process table, tick ownership and preemption snapshot (ARCH-01 split of `process.rs`; behavior unchanged).
//!
//! Declared from `src/process.rs` with `#[path]` and
//! re-exported at the process root, so the standalone
//! `MODEL=src/process.rs` host steps and every caller
//! path (`crate::process::...`) are unchanged.
use super::*;

/// Per-process data-page magic: distinct per pid at the same VA.
pub const fn process_magic(pid: u64) -> u64 {
    DATA_MAGIC ^ pid
}

/// FNV-1a 64-bit checksum, the `[UPROC-WRITE]` evidence digest.
pub fn checksum_fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Why a write range was rejected before any page walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteRangeError {
    /// Length 0 or above `WRITE_MAX_LEN` -> `-EINVAL`.
    Invalid,
    /// Overflow or outside the caller's window -> `-EFAULT`.
    Fault,
}

/// Pure copyin range validation: length bound, overflow, and
/// containment in `[WINDOW_BASE, WINDOW_END)`. The guest then walks
/// the caller's root for every spanned page; this predicate never
/// touches memory.
pub fn validate_write_range(ptr: u64, len: u64) -> Result<(), WriteRangeError> {
    if len == 0 || len > WRITE_MAX_LEN {
        return Err(WriteRangeError::Invalid);
    }
    let end = match ptr.checked_add(len) {
        Some(end) => end,
        None => return Err(WriteRangeError::Fault),
    };
    if ptr < WINDOW_BASE || end > WINDOW_END {
        return Err(WriteRangeError::Fault);
    }
    Ok(())
}

/// Maximum raw frame length for the NW-02 frame pipe
/// (Ethernet II header + MTU, FCS excluded; mirrors the
/// net model's MAX_FRAME_BYTES, duplicated standalone).
#[allow(dead_code)]
pub const NET_FRAME_MAX_BYTES: u64 = 1514;
/// Copyin/copyout range validation for one raw frame:
/// same containment as `validate_write_range` with the
/// frame-length bound instead of the write bound. The
/// guest walks the caller's root for every spanned page.
#[allow(dead_code)]
pub fn validate_frame_range(ptr: u64, len: u64) -> Result<(), WriteRangeError> {
    if len == 0 || len > NET_FRAME_MAX_BYTES {
        return Err(WriteRangeError::Invalid);
    }
    let end = match ptr.checked_add(len) {
        Some(end) => end,
        None => return Err(WriteRangeError::Fault),
    };
    if ptr < WINDOW_BASE || end > WINDOW_END {
        return Err(WriteRangeError::Fault);
    }
    Ok(())
}

/// First and last page base spanned by a validated write range.
pub fn write_page_span(ptr: u64, len: u64) -> (u64, u64) {
    (ptr & !0xfff, (ptr + len - 1) & !0xfff)
}

/// Copyin leaf predicate: present, user-accessible, writable and
/// NX (data/stack/extra shape). The RX code leaf fails, so a write
/// sourced from the code page is `-EFAULT`, never copied.
pub fn leaf_is_writable_user(entry: u64) -> bool {
    const PRESENT: u64 = 1 << 0;
    const WRITABLE: u64 = 1 << 1;
    const USER: u64 = 1 << 2;
    const NX: u64 = 1 << 63;
    entry & (PRESENT | WRITABLE | USER | NX) == (PRESENT | WRITABLE | USER | NX)
}

/// Saved CPL3 context: 15 GPRs plus rip/rsp/rflags. `rsp` is the
/// user stack pointer pushed by the CPL3->CPL0 transition; the
/// exception frame itself carries the other fields. Field order is
/// the guest entry trampoline's `repr(C)` layout contract.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UserFrame {
    pub rax: u64,
    pub rbx: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub rbp: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub rip: u64,
    pub rsp: u64,
    pub rflags: u64,
}

impl UserFrame {
    /// Fresh first-entry frame: zeroed GPRs except the defined
    /// arguments (rdi = pid, rsi = magic), rip at the code page,
    /// rsp at the stack top, sanitized RFLAGS. No kernel register
    /// value leaks into CPL3.
    pub const fn first_entry(pid: u64) -> Self {
        Self {
            rax: 0,
            rbx: 0,
            rcx: 0,
            rdx: 0,
            rsi: process_magic(pid),
            rdi: pid,
            rbp: 0,
            r8: 0,
            r9: 0,
            r10: 0,
            r11: 0,
            r12: 0,
            r13: 0,
            r14: 0,
            r15: 0,
            rip: CODE_VA,
            rsp: STACK_TOP,
            rflags: USER_RFLAGS,
        }
    }

    /// UM-02b first-entry frame: identical except IF=1.
    pub const fn first_entry_preempt(pid: u64) -> Self {
        let mut frame = Self::first_entry(pid);
        frame.rflags = USER_RFLAGS_PREEMPT;
        frame
    }
}

/// Hardware event evidence forwarded by the exception dispatcher:
/// every GPR plus the transition frame fields. The guest handler
/// authorizes conjunctively against the running PCB before acting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UserEvent {
    pub vector: u64,
    pub error_code: u64,
    pub frame: UserFrame,
    pub cs: u64,
    pub ss: u64,
    pub cr2: u64,
    pub observed_cr3: u64,
    pub frame_ptr: u64,
}

/// Armed expectations the guest installs before the dispatch loop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Expectations {
    pub user_cs: u64,
    pub user_ss: u64,
    pub probe_rip: u64,
    pub wx_rip: u64,
    pub entry_stack_base: u64,
    pub entry_stack_top: u64,
    /// UM-02b: saved user RFLAGS must have IF=1; UM-02a IF=0.
    pub expect_if: bool,
}

/// Conjunctive authorization of a user event against the running
/// PCB: exact RPL3 selectors, CR3 exactly the PCB root, rip in an
/// executable region of the user window (the blob code page or a
/// multi-page ELF text segment above the stack; never the data,
/// guard or stack pages -- the guest additionally walks the
/// caller's root and requires an executable user leaf at rip),
/// rsp inside the stack, IF as expected, and the hardware frame
/// on the dedicated entry stack. Any mismatch is a classed
/// retained failure in the guest, never a silent kill.
pub fn authorize_event(event: &UserEvent, expect: &Expectations, running_root_phys: u64) -> bool {
    (event.vector == SYSCALL_VECTOR
        || event.vector == FAULT_VECTOR
        || (expect.expect_if && event.vector == TIMER_VECTOR))
        && event.cs == expect.user_cs
        && event.cs & 0x3 == 0x3
        && event.ss == expect.user_ss
        && event.ss & 0x3 == 0x3
        && event.observed_cr3 == running_root_phys
        && event.frame.rip >= WINDOW_BASE
        && event.frame.rip < WINDOW_END
        && !(event.frame.rip >= DATA_VA && event.frame.rip < STACK_TOP)
        && event.frame.rsp > STACK_BASE
        && event.frame.rsp <= STACK_TOP
        && (event.frame.rflags & (1 << 9) != 0) == expect.expect_if
        && event.frame_ptr >= expect.entry_stack_base
        && event.frame_ptr < expect.entry_stack_top
}

/// Exact scripted-kill classification. B (pid 2) reads the A-only
/// extra page: error 5, cr2 = `EXTRA_VA`, rip at the probe site.
/// C (pid 3) writes its RX code page: error 7, cr2 = `CODE_VA`,
/// rip at the W^X site. Anything else is unauthorized.
pub fn is_authorized_kill(event: &UserEvent, expect: &Expectations, pid: u64) -> bool {
    if event.vector != FAULT_VECTOR {
        return false;
    }
    match pid {
        2 => {
            event.error_code == PROBE_ERROR
                && event.cr2 == EXTRA_VA
                && event.frame.rip == expect.probe_rip
        }
        3 => {
            event.error_code == WX_ERROR && event.cr2 == CODE_VA && event.frame.rip == expect.wx_rip
        }
        _ => false,
    }
}

/// GATE-02b production kill classification: any CPL3 fault from
/// init (pid 1) that already passed conjunctive `authorize_event`
/// kills init exactly once; the kernel survives, no restart.
pub fn is_authorized_production_kill(event: &UserEvent, pid: u64) -> bool {
    pid == 1 && event.vector == FAULT_VECTOR && event.cs & 0x3 == 0x3
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessState {
    New,
    Ready,
    Running,
    Blocked,
    Exited,
    Killed,
}

impl ProcessState {
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Exited | Self::Killed)
    }

    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Ready => "ready",
            Self::Running => "running",
            Self::Blocked => "blocked",
            Self::Exited => "exited",
            Self::Killed => "killed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessError {
    TableFull,
    DuplicatePid,
    DuplicateRoot,
    InvalidPid,
    InvalidRoot,
    UnknownPid,
    IllegalTransition,
    AlreadyRunning,
}

/// Tick classification for UM-02b, exactly one per tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub enum TickClass {
    UserQuantum,
    UserPreempt,
    UserSolo,
    Idle,
    Kernel,
}

/// Per-process counters, recomputed by the replay checker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProcessCounters {
    pub dispatches: u64,
    pub yields: u64,
    pub syscalls: u64,
    pub writes: u64,
    pub faults: u64,
    pub preemptions: u64,
    pub sleeps: u64,
    pub wakes: u64,
    pub sleep_requested: u64,
    pub sleep_observed: u64,
    pub sleep_slack_max: u64,
}

/// Process control block. The saved frame is the exact resume
/// context after any resumable syscall; terminal PCBs keep their
/// final frame as evidence and are never redispatched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pcb {
    pub pid: u64,
    pub state: ProcessState,
    pub exit_code: Option<u64>,
    pub root_phys: u64,
    pub frame: UserFrame,
    pub counters: ProcessCounters,
    pub wake_tick: u64,
    pub sleep_start_tick: u64,
    pub quantum_used: u64,
}

/// Bounded process table. Invariants: at most one Running, dispatch
/// only from Ready, Exited/Killed terminal, exit code recorded
/// exactly once, rejected operations leave the table unchanged.
pub struct ProcessTable {
    slots: [Option<Pcb>; PROCESS_CAPACITY],
    count: usize,
}

impl Default for ProcessTable {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessTable {
    pub const fn new() -> Self {
        Self {
            slots: [None; PROCESS_CAPACITY],
            count: 0,
        }
    }

    pub const fn count(&self) -> usize {
        self.count
    }

    pub fn pcb(&self, pid: u64) -> Option<&Pcb> {
        self.slots
            .iter()
            .filter_map(|slot| slot.as_ref())
            .find(|pcb| pcb.pid == pid)
    }

    pub(super) fn pcb_mut(&mut self, pid: u64) -> Option<&mut Pcb> {
        self.slots
            .iter_mut()
            .filter_map(|slot| slot.as_mut())
            .find(|pcb| pcb.pid == pid)
    }

    pub fn running_pid(&self) -> Option<u64> {
        self.slots
            .iter()
            .filter_map(|slot| slot.as_ref())
            .find(|pcb| pcb.state == ProcessState::Running)
            .map(|pcb| pcb.pid)
    }

    pub fn all_terminal(&self) -> bool {
        self.count > 0
            && self
                .slots
                .iter()
                .filter_map(|slot| slot.as_ref())
                .all(|pcb| pcb.state.is_terminal())
    }

    /// Create a process in `New`. Table-full, duplicate pid/root
    /// and invalid pid/root are rejected state-unchanged.
    pub fn create(
        &mut self,
        pid: u64,
        root_phys: u64,
        frame: UserFrame,
    ) -> Result<(), ProcessError> {
        if pid == 0 {
            return Err(ProcessError::InvalidPid);
        }
        if root_phys == 0 || root_phys & 0xfff != 0 {
            return Err(ProcessError::InvalidRoot);
        }
        if self.pcb(pid).is_some() {
            return Err(ProcessError::DuplicatePid);
        }
        if self
            .slots
            .iter()
            .filter_map(|slot| slot.as_ref())
            .any(|pcb| pcb.root_phys == root_phys)
        {
            return Err(ProcessError::DuplicateRoot);
        }
        let slot = match self.slots.iter_mut().find(|slot| slot.is_none()) {
            Some(slot) => slot,
            None => return Err(ProcessError::TableFull),
        };
        *slot = Some(Pcb {
            pid,
            state: ProcessState::New,
            exit_code: None,
            root_phys,
            frame,
            counters: ProcessCounters::default(),
            wake_tick: 0,
            sleep_start_tick: 0,
            quantum_used: 0,
        });
        self.count += 1;
        Ok(())
    }

    /// `New -> Ready`, exactly once.
    pub fn mark_ready(&mut self, pid: u64) -> Result<(), ProcessError> {
        let pcb = self.pcb_mut(pid).ok_or(ProcessError::UnknownPid)?;
        if pcb.state != ProcessState::New {
            return Err(ProcessError::IllegalTransition);
        }
        pcb.state = ProcessState::Ready;
        Ok(())
    }

    /// Next Ready pid in cyclic pid order after `last` (wrapping to
    /// the smallest Ready pid). Deterministic script order only;
    /// no scheduling-policy claim.
    pub fn next_ready_after(&self, last: Option<u64>) -> Option<u64> {
        let mut smallest: Option<u64> = None;
        let mut next: Option<u64> = None;
        for pcb in self.slots.iter().filter_map(|slot| slot.as_ref()) {
            if pcb.state != ProcessState::Ready {
                continue;
            }
            if smallest.map_or(true, |current| pcb.pid < current) {
                smallest = Some(pcb.pid);
            }
            if let Some(last) = last {
                if pcb.pid > last && next.map_or(true, |current| pcb.pid < current) {
                    next = Some(pcb.pid);
                }
            }
        }
        next.or(smallest)
    }

    /// `Ready -> Running`. Rejected if another process is Running
    /// or the target is not Ready (terminal never redispatched).
    pub fn dispatch(&mut self, pid: u64) -> Result<(), ProcessError> {
        if self.running_pid().is_some() {
            return Err(ProcessError::AlreadyRunning);
        }
        let pcb = self.pcb_mut(pid).ok_or(ProcessError::UnknownPid)?;
        if pcb.state != ProcessState::Ready {
            return Err(ProcessError::IllegalTransition);
        }
        pcb.state = ProcessState::Running;
        pcb.quantum_used = 0;
        pcb.counters.dispatches += 1;
        Ok(())
    }

    /// Shared Running-only completion: save the resume frame and
    /// move to `next`. Rejected state-unchanged otherwise, which
    /// makes double-exit and kill-after-exit impossible.
    fn complete(
        &mut self,
        pid: u64,
        frame: UserFrame,
        next: ProcessState,
    ) -> Result<(), ProcessError> {
        let pcb = self.pcb_mut(pid).ok_or(ProcessError::UnknownPid)?;
        if pcb.state != ProcessState::Running {
            return Err(ProcessError::IllegalTransition);
        }
        pcb.frame = frame;
        pcb.state = next;
        Ok(())
    }

    /// Yield syscall: Running -> Ready, resume after the gate.
    pub fn syscall_yield(&mut self, pid: u64, frame: UserFrame) -> Result<(), ProcessError> {
        self.complete(pid, frame, ProcessState::Ready)?;
        let pcb = self.pcb_mut(pid).expect("completed pid exists");
        pcb.counters.syscalls += 1;
        pcb.counters.yields += 1;
        Ok(())
    }

    /// Resumable non-yield syscall (write/getpid/unknown):
    /// Running -> Ready with the return value already in the saved
    /// frame's rax. `is_write` counts write attempts.
    pub fn syscall_resume(
        &mut self,
        pid: u64,
        frame: UserFrame,
        is_write: bool,
    ) -> Result<(), ProcessError> {
        self.complete(pid, frame, ProcessState::Ready)?;
        let pcb = self.pcb_mut(pid).expect("completed pid exists");
        pcb.counters.syscalls += 1;
        if is_write {
            pcb.counters.writes += 1;
        }
        Ok(())
    }

    /// Exit syscall: Running -> Exited, code recorded exactly once.
    pub fn syscall_exit(
        &mut self,
        pid: u64,
        frame: UserFrame,
        code: u64,
    ) -> Result<(), ProcessError> {
        let pcb = self.pcb_mut(pid).ok_or(ProcessError::UnknownPid)?;
        if pcb.state != ProcessState::Running || pcb.exit_code.is_some() {
            return Err(ProcessError::IllegalTransition);
        }
        pcb.frame = frame;
        pcb.exit_code = Some(code);
        pcb.state = ProcessState::Exited;
        pcb.counters.syscalls += 1;
        Ok(())
    }

    /// Authorized fault kill: Running -> Killed, never resumed.
    pub fn kill_fault(&mut self, pid: u64, frame: UserFrame) -> Result<(), ProcessError> {
        self.complete(pid, frame, ProcessState::Killed)?;
        let pcb = self.pcb_mut(pid).expect("completed pid exists");
        pcb.counters.faults += 1;
        Ok(())
    }

    #[allow(dead_code)]
    pub fn note_quantum_tick(&mut self, pid: u64) {
        if let Some(pcb) = self.pcb_mut(pid) {
            pcb.quantum_used = pcb.quantum_used.saturating_add(1).min(QUANTUM_TICKS);
        }
    }

    #[allow(dead_code)]
    pub fn reset_quantum(&mut self, pid: u64) {
        if let Some(pcb) = self.pcb_mut(pid) {
            pcb.quantum_used = 0;
        }
    }

    pub fn blocked_count(&self) -> u64 {
        self.slots
            .iter()
            .filter_map(|s| s.as_ref())
            .filter(|p| p.state == ProcessState::Blocked)
            .count() as u64
    }

    #[allow(dead_code)]
    pub fn ready_count(&self) -> u64 {
        self.slots
            .iter()
            .filter_map(|s| s.as_ref())
            .filter(|p| p.state == ProcessState::Ready)
            .count() as u64
    }

    /// Wake due sleepers in pid order, exactly once (state change
    /// is the once-guard). Returns number woken.
    pub fn wake_due(&mut self, now: u64) -> u64 {
        let mut pids = [0u64; PROCESS_CAPACITY];
        let mut n = 0usize;
        for pcb in self.slots.iter().filter_map(|s| s.as_ref()) {
            if pcb.state == ProcessState::Blocked && pcb.wake_tick <= now {
                pids[n] = pcb.pid;
                n += 1;
            }
        }
        // pid order (slots are creation order, but sort defensively)
        let mut i = 1;
        while i < n {
            let mut j = i;
            while j > 0 && pids[j - 1] > pids[j] {
                pids.swap(j - 1, j);
                j -= 1;
            }
            i += 1;
        }
        let mut woke = 0u64;
        for pid in pids.iter().take(n) {
            if let Some(pcb) = self.pcb_mut(*pid) {
                if pcb.state == ProcessState::Blocked {
                    let observed = now.saturating_sub(pcb.sleep_start_tick);
                    let requested = pcb.wake_tick.saturating_sub(pcb.sleep_start_tick);
                    pcb.counters.sleep_observed += observed;
                    let slack = observed.saturating_sub(requested);
                    if slack > pcb.counters.sleep_slack_max {
                        pcb.counters.sleep_slack_max = slack;
                    }
                    pcb.state = ProcessState::Ready;
                    pcb.wake_tick = 0;
                    pcb.counters.wakes += 1;
                    woke += 1;
                }
            }
        }
        woke
    }

    /// Sleep syscall: Running -> Blocked until now+ticks.
    /// Caller validated 1..=SLEEP_MAX_TICKS.
    pub fn syscall_sleep(
        &mut self,
        pid: u64,
        frame: UserFrame,
        now: u64,
        ticks: u64,
    ) -> Result<(), ProcessError> {
        if ticks == 0 || ticks > SLEEP_MAX_TICKS {
            return Err(ProcessError::IllegalTransition);
        }
        let pcb = self.pcb_mut(pid).ok_or(ProcessError::UnknownPid)?;
        if pcb.state != ProcessState::Running {
            return Err(ProcessError::IllegalTransition);
        }
        pcb.frame = frame;
        pcb.state = ProcessState::Blocked;
        pcb.sleep_start_tick = now;
        pcb.wake_tick = now.saturating_add(ticks);
        pcb.counters.syscalls += 1;
        pcb.counters.sleeps += 1;
        pcb.counters.sleep_requested += ticks;
        Ok(())
    }

    /// Timer preemption: Running -> Ready, frame saved bit-exact.
    pub fn preempt(&mut self, pid: u64, frame: UserFrame) -> Result<(), ProcessError> {
        self.complete(pid, frame, ProcessState::Ready)?;
        let pcb = self.pcb_mut(pid).expect("completed pid exists");
        pcb.counters.preemptions += 1;
        Ok(())
    }

    /// Sum of one counter across all PCBs, by selector index:
    /// 0 dispatches, 1 yields, 2 syscalls, 3 writes, 4 faults,
    /// 5 preemptions, 6 sleeps, 7 wakes.
    pub fn total(&self, selector: usize) -> u64 {
        self.slots
            .iter()
            .filter_map(|slot| slot.as_ref())
            .map(|pcb| match selector {
                0 => pcb.counters.dispatches,
                1 => pcb.counters.yields,
                2 => pcb.counters.syscalls,
                3 => pcb.counters.writes,
                4 => pcb.counters.faults,
                5 => pcb.counters.preemptions,
                6 => pcb.counters.sleeps,
                _ => pcb.counters.wakes,
            })
            .sum()
    }

    /// Structural invariants, checked by host tests after every
    /// scripted transition and by the guest before RESULT.
    pub fn invariants_hold(&self) -> bool {
        let mut running = 0usize;
        let mut seen = 0usize;
        for pcb in self.slots.iter().filter_map(|slot| slot.as_ref()) {
            seen += 1;
            if pcb.pid == 0 || pcb.root_phys == 0 || pcb.root_phys & 0xfff != 0 {
                return false;
            }
            if pcb.state == ProcessState::Running {
                running += 1;
            }
            // Exit code exists exactly for Exited.
            if (pcb.state == ProcessState::Exited) != pcb.exit_code.is_some() {
                return false;
            }
            if pcb.state == ProcessState::Blocked && pcb.wake_tick == 0 {
                return false;
            }
            if pcb.quantum_used > QUANTUM_TICKS {
                return false;
            }
            if self
                .slots
                .iter()
                .filter_map(|slot| slot.as_ref())
                .filter(|other| other.pid == pcb.pid || other.root_phys == pcb.root_phys)
                .count()
                != 1
            {
                return false;
            }
        }
        running <= 1 && seen == self.count
    }
}

/// Tick ownership model for UM-02b (mirrors KS-01b semantics):
/// arm once, each tick entry/EOI/cycle exactly once, spurious
/// counted never acknowledged, close only armed with eois==ticks.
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
        if vector != 0xff || matches!(self.state, OwnerState::Closed | OwnerState::Retained) {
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
    pub fn cycle(&mut self) -> Option<()> {
        if self.state != OwnerState::Acked {
            return self.retain();
        }
        if self.ticks < TICK_CAP {
            self.state = OwnerState::Armed;
            return Some(());
        }
        if self.eois != TICK_CAP || self.spurious != 0 {
            return self.retain();
        }
        self.state = OwnerState::Closed;
        Some(())
    }
    pub fn close(&mut self) -> Option<()> {
        if self.state != OwnerState::Armed || self.eois != self.ticks || self.spurious != 0 {
            return self.retain();
        }
        self.state = OwnerState::Closed;
        Some(())
    }
}

/// UM-02b engine snapshot handed to the transaction probe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreemptSnapshot {
    pub dispatches: u64,
    pub preemptions: u64,
    pub preempts: [u64; 3],
    pub preempt_min: u64,
    pub yields: u64,
    pub sleeps: u64,
    pub wakes: u64,
    pub sleep_requested: u64,
    pub sleep_observed: u64,
    pub sleep_slack_max: u64,
    pub exits: u64,
    pub kills: u64,
    pub syscalls: u64,
    pub resumes: u64,
    pub write_ok: u64,
    pub write_efault: u64,
    pub write_einval: u64,
    pub enosys: u64,
    pub getpid: u64,
    pub user_quantum_ticks: u64,
    pub user_preempt_ticks: u64,
    pub user_solo_ticks: u64,
    pub idle_ticks: u64,
    pub kernel_ticks: u64,
    pub idle_entries: u64,
    pub idle_dispatches: u64,
    pub first_runs: u64,
    pub cr3_switches: u64,
    pub frames_claimed: u64,
    pub frames_returned: u64,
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
    pub smep_advertised: u64,
    pub smap_advertised: u64,
    pub smep_enabled: u64,
    pub smap_enabled: u64,
    pub additions_removed: u64,
    pub switch_back_verified: u64,
    pub entry_watermark: u64,
    pub exit_code: u64,
    pub abort: u64,
}
