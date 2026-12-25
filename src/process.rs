// SPDX-License-Identifier: MIT OR Apache-2.0
//! UM-02a process abstraction + syscall ABI v0 model (ADR-081).
//!
//! Pure, allocation-free host model for the isolated `user-process`
//! profile: a bounded process table (capacity 4) whose PCBs carry a
//! pid, lifecycle state, exit code, root physical address, saved
//! user frame and counters. The guest adapter owns all hardware
//! access (CR3 loads, descriptor/gate installation, HHDM copyin);
//! this core only decides legality and accounting so it is
//! host-testable without pointers, standalone via `rustc --test`.
//!
//! Syscall ABI v0 (`int 0x80`, rax = number, rdi/rsi/rdx = args,
//! rax = return, negative = error; numbers append-only):
//! 0 = exit(code), 1 = write(ptr, len), 2 = yield, 3 = getpid.
//! Unknown numbers return `-ENOSYS` and the process continues.
//! Dispatch is cooperative and deterministic (cyclic pid order);
//! preemption of CPL3 code is UM-02b, not claimed here.

/// Expected readiness blocker mask: exactly the production NO-GO
/// blocker (bit 19), as audited by UM-01.
pub const EXPECTED_BLOCKER_MASK: u32 = 1 << 19;
/// Number of named readiness blockers audited in-boot.
#[allow(dead_code)]
pub const BLOCKER_COUNT: u32 = 21;
/// User window base, identical VA in every process root.
pub const WINDOW_BASE: u64 = 0x0000_0000_0040_0000;
/// Blob code page VA (RX, U/S) in every root.
pub const CODE_VA: u64 = WINDOW_BASE;
/// Blob data page VA (RW, NX, U/S) in every root.
pub const DATA_VA: u64 = WINDOW_BASE + 0x1000;
/// Non-present guard page VA below the user stack.
pub const GUARD_VA: u64 = WINDOW_BASE + 0x2000;
/// User stack base VA (4 pages, RW, NX, U/S).
pub const STACK_BASE: u64 = WINDOW_BASE + 0x3000;
/// User stack size in bytes.
pub const STACK_BYTES: u64 = 16 * 1024;
/// User stack top VA (initial user RSP).
pub const STACK_TOP: u64 = STACK_BASE + STACK_BYTES;
/// Extra data page VA (RW, NX, U/S) mapped only in process A's
/// root; present-but-supervisor in B/C so B's probe faults with
/// error 5 (present, read, user) rather than not-present.
pub const EXTRA_VA: u64 = WINDOW_BASE + 0x8000;
/// Exclusive end of the user window accepted by copyin validation.
pub const WINDOW_END: u64 = WINDOW_BASE + 0x9000;
/// Syscall gate vector (DPL3 interrupt gate).
pub const SYSCALL_VECTOR: u64 = 0x80;
/// Page-fault vector for the scripted isolation kills.
pub const FAULT_VECTOR: u64 = 14;
/// Sanitized user RFLAGS: reserved bit 1 only (IF=0, DF=0, IOPL=0).
pub const USER_RFLAGS: u64 = 0x2;
/// UM-02b user RFLAGS: reserved bit 1 + IF=1 (timer can preempt CPL3).
pub const USER_RFLAGS_PREEMPT: u64 = 0x202;
/// Timer IRQ vector (DPL0 interrupt gate, UM-02b).
pub const TIMER_VECTOR: u64 = 0x40;
/// Spurious IRQ vector.
#[allow(dead_code)]
pub const SPURIOUS_VECTOR: u64 = 0xff;
/// Quantum in ticks, reset on dispatch (KS-01b value).
pub const QUANTUM_TICKS: u64 = 4;
/// Tick cap for the UM-02b script (retained failure at cap).
pub const TICK_CAP: u64 = 1024;
/// Minimum preemptions per compute process (floor, not exact).
pub const PREEMPT_MIN: u64 = 4;
/// Data-page magic base; per-process magic is `DATA_MAGIC ^ pid`.
pub const DATA_MAGIC: u64 = 0x5a59_524f_5553_4552;

/// Syscall number: exit(rdi = code), never returns.
pub const SYS_EXIT: u64 = 0;
/// Syscall number: write(rdi = ptr, rsi = len) -> bytes or error.
pub const SYS_WRITE: u64 = 1;
/// Syscall number: yield() -> 0, resume later after the gate.
pub const SYS_YIELD: u64 = 2;
/// Syscall number: getpid() -> pid.
pub const SYS_GETPID: u64 = 3;
/// Syscall number (ABI v0.1 append): sleep(rdi = ticks) -> 0 on wake.
pub const SYS_SLEEP: u64 = 4;
/// Syscall number (ABI v0.2 append, NV-02): spawn(rdi = image_id)
/// -> child pid, or -ENOENT (unknown image) / -EAGAIN (process cap)
/// / -EPERM (caller is not init). Embedded image table only.
#[allow(dead_code)]
pub const SYS_SPAWN: u64 = 5;
/// Syscall number (ABI v0.2 append, NV-02): wait(rdi = pid) ->
/// exit status (exit code, or 256 + fault vector for a killed
/// child), blocking until the child is a zombie, then reaping it.
/// -ECHILD when pid is not an unreaped child of the caller.
#[allow(dead_code)]
pub const SYS_WAIT: u64 = 6;
/// Embedded image ids (NV-02): exit-7 child and fault child.
pub const IMAGE_EXIT7: u64 = 1;
pub const IMAGE_FAULT: u64 = 2;
/// Wait-status encoding base for a fault-killed child.
pub const WAIT_KILL_BASE: u64 = 256;
/// Maximum accepted sleep duration in ticks.
pub const SLEEP_MAX_TICKS: u64 = 4096;
/// Unknown syscall number error (returned negated in rax).
pub const ENOSYS: i64 = 38;
/// Bad user pointer/range error (returned negated in rax).
pub const EFAULT: i64 = 14;
/// Invalid argument error, e.g. write length 0 or > 256.
pub const EINVAL: i64 = 22;
/// Operation not permitted (spawn/wait by a non-init process).
#[allow(dead_code)]
pub const EPERM: i64 = 1;
/// No such embedded image (spawn).
#[allow(dead_code)]
pub const ENOENT: i64 = 2;
/// No such child (wait).
#[allow(dead_code)]
pub const ECHILD: i64 = 10;
/// Process cap reached (spawn).
#[allow(dead_code)]
pub const EAGAIN: i64 = 11;
/// NV-02 process cap: live + zombie user processes, init included.
pub const MAX_PROCESSES: usize = 8;
/// Maximum accepted write length in bytes.
pub const WRITE_MAX_LEN: u64 = 256;
/// Process table capacity.
pub const PROCESS_CAPACITY: usize = 4;
/// Scripted clean-exit code for process A.
pub const EXPECTED_EXIT_CODE: u64 = 42;
/// B probe fault error: present page, read, user mode.
pub const PROBE_ERROR: u64 = 0x05;
/// C W^X fault error: present page, write, user mode.
pub const WX_ERROR: u64 = 0x07;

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
/// PCB: exact RPL3 selectors, CR3 exactly the PCB root, rip inside
/// the code page, rsp inside the stack, IF clear, and the hardware
/// frame on the dedicated entry stack. Any mismatch is a classed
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
        && event.frame.rip >= CODE_VA
        && event.frame.rip < CODE_VA + 0x1000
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

    fn pcb_mut(&mut self, pid: u64) -> Option<&mut Pcb> {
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

/// NV-02 spawn/wait/reap process-table model (ADR-087). Pure and
/// allocation-free: slots are reused after reap, pids are monotonic
/// and never reused within a boot, a terminal child stays a zombie
/// (holding its slot and frames) until its parent waits, and wait
/// reaps exactly once. Only init (pid 1) may spawn or wait in v0.2;
/// children attempting either get -EPERM at the guest boundary.
/// Orphan rule: if a parent terminates with unreaped children, the
/// children are reparented to init (pid 1); if init itself
/// terminates with unreaped children that is a terminal failure of
/// the boot script, never a silent reap. Rejected operations leave
/// the table unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnState {
    Live,
    Zombie,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpawnEntry {
    pub pid: u64,
    pub parent: u64,
    pub image: u64,
    pub state: SpawnState,
    /// Exit code, or WAIT_KILL_BASE + fault vector when killed.
    pub status: u64,
    pub killed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnError {
    NoEnt,
    Again,
    NoChild,
    Illegal,
}

pub struct SpawnTable {
    entries: [Option<SpawnEntry>; MAX_PROCESSES],
    next_pid: u64,
    spawned: u64,
    reaped: u64,
    zombies: u64,
}

impl Default for SpawnTable {
    fn default() -> Self {
        Self::new()
    }
}

impl SpawnTable {
    /// Table holding only init (pid 1, image 0 = embedded init).
    pub const fn new() -> Self {
        let mut entries = [None; MAX_PROCESSES];
        entries[0] = Some(SpawnEntry {
            pid: 1,
            parent: 0,
            image: 0,
            state: SpawnState::Live,
            status: 0,
            killed: false,
        });
        Self {
            entries,
            next_pid: 2,
            spawned: 0,
            reaped: 0,
            zombies: 0,
        }
    }

    pub fn live_or_zombie(&self) -> usize {
        self.entries.iter().filter(|e| e.is_some()).count()
    }

    pub fn spawned(&self) -> u64 {
        self.spawned
    }

    pub fn reaped(&self) -> u64 {
        self.reaped
    }

    pub fn zombies(&self) -> u64 {
        self.zombies
    }

    pub fn entry(&self, pid: u64) -> Option<SpawnEntry> {
        self.entries
            .iter()
            .filter_map(|e| *e)
            .find(|e| e.pid == pid)
    }

    pub fn slot_of(&self, pid: u64) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| matches!(e, Some(entry) if entry.pid == pid))
    }

    /// Validate a spawn without mutating: image known, cap not
    /// reached. The guest constructs frames only after this passes,
    /// then calls `commit_spawn` with the same arguments.
    pub fn check_spawn(&self, image: u64) -> Result<(), SpawnError> {
        if image != IMAGE_EXIT7 && image != IMAGE_FAULT {
            return Err(SpawnError::NoEnt);
        }
        if self.live_or_zombie() >= MAX_PROCESSES {
            return Err(SpawnError::Again);
        }
        Ok(())
    }

    /// Insert a constructed child; returns (pid, slot). Slot is the
    /// lowest free slot, so a reaped child's slot is reused by the
    /// next spawn while pids keep increasing.
    pub fn commit_spawn(&mut self, parent: u64, image: u64) -> Result<(u64, usize), SpawnError> {
        self.check_spawn(image)?;
        let slot = self
            .entries
            .iter()
            .position(|e| e.is_none())
            .ok_or(SpawnError::Again)?;
        let pid = self.next_pid;
        self.next_pid += 1;
        self.entries[slot] = Some(SpawnEntry {
            pid,
            parent,
            image,
            state: SpawnState::Live,
            status: 0,
            killed: false,
        });
        self.spawned += 1;
        Ok((pid, slot))
    }

    /// Terminal transition: Live -> Zombie with exact status.
    /// Returns the parent pid (for waiter wakeup).
    pub fn terminate(&mut self, pid: u64, status: u64, killed: bool) -> Result<u64, SpawnError> {
        let slot = self.slot_of(pid).ok_or(SpawnError::NoChild)?;
        let entry = self.entries[slot].as_mut().ok_or(SpawnError::NoChild)?;
        if entry.state != SpawnState::Live {
            return Err(SpawnError::Illegal);
        }
        entry.state = SpawnState::Zombie;
        entry.status = status;
        entry.killed = killed;
        self.zombies += 1;
        Ok(entry.parent)
    }

    /// Wait classification for `parent` waiting on `pid`:
    /// Ok(Some(status)) zombie ready to reap, Ok(None) live child
    /// (caller blocks), Err(NoChild) not an unreaped child.
    pub fn wait_status(&self, parent: u64, pid: u64) -> Result<Option<u64>, SpawnError> {
        match self.entry(pid) {
            Some(entry) if entry.parent == parent && pid != parent => match entry.state {
                SpawnState::Zombie => Ok(Some(entry.status)),
                SpawnState::Live => Ok(None),
            },
            _ => Err(SpawnError::NoChild),
        }
    }

    /// Reap a zombie exactly once, freeing its slot. Returns
    /// (status, slot, killed).
    pub fn reap(&mut self, parent: u64, pid: u64) -> Result<(u64, usize, bool), SpawnError> {
        let slot = self.slot_of(pid).ok_or(SpawnError::NoChild)?;
        let entry = self.entries[slot].ok_or(SpawnError::NoChild)?;
        if entry.parent != parent || entry.state != SpawnState::Zombie {
            return Err(SpawnError::NoChild);
        }
        self.entries[slot] = None;
        self.reaped += 1;
        self.zombies -= 1;
        Ok((entry.status, slot, entry.killed))
    }

    /// Unreaped children of `parent` (live or zombie).
    pub fn unreaped_children(&self, parent: u64) -> u64 {
        self.entries
            .iter()
            .filter_map(|e| *e)
            .filter(|e| e.parent == parent)
            .count() as u64
    }

    /// Orphan rule: reparent every child of `parent` to init.
    /// Returns how many were reparented. Init's own children keep
    /// parent 1; the guest treats init terminating with unreaped
    /// children as terminal failure instead of calling this.
    pub fn reparent_to_init(&mut self, parent: u64) -> u64 {
        let mut count = 0;
        for slot in self.entries.iter_mut().flatten() {
            if slot.parent == parent && parent != 1 {
                slot.parent = 1;
                count += 1;
            }
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table3() -> ProcessTable {
        let mut table = ProcessTable::new();
        for pid in 1..=3u64 {
            table
                .create(pid, pid * 0x10000, UserFrame::first_entry(pid))
                .unwrap();
            table.mark_ready(pid).unwrap();
        }
        table
    }

    fn frame() -> UserFrame {
        UserFrame::first_entry(1)
    }

    #[test]
    fn abi_constants() {
        assert_eq!((SYS_EXIT, SYS_WRITE, SYS_YIELD, SYS_GETPID), (0, 1, 2, 3));
        assert_eq!((ENOSYS, EFAULT, EINVAL), (38, 14, 22));
        assert_eq!(STACK_TOP, 0x40_7000);
        assert_eq!(EXTRA_VA, 0x40_8000);
        assert_eq!(WINDOW_END, 0x40_9000);
        assert_ne!(process_magic(1), process_magic(2));
    }

    #[test]
    fn checksum_known_vectors() {
        assert_eq!(checksum_fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(checksum_fnv1a64(b"ZYROS-UPROC-A\n"), 0x9517_1147_83a2_833e);
        assert_ne!(checksum_fnv1a64(b"ZYROS-UPROC-B\n"), 0x9517_1147_83a2_833e);
    }

    #[test]
    fn write_range_validation() {
        assert_eq!(validate_write_range(DATA_VA + 64, 14), Ok(()));
        assert_eq!(validate_write_range(WINDOW_BASE, 256), Ok(()));
        assert_eq!(validate_write_range(WINDOW_END - 256, 256), Ok(()));
        // Length class -> EINVAL.
        assert_eq!(
            validate_write_range(DATA_VA, 0),
            Err(WriteRangeError::Invalid)
        );
        assert_eq!(
            validate_write_range(DATA_VA, 257),
            Err(WriteRangeError::Invalid)
        );
        // Overflow, kernel VA, below/above window -> EFAULT.
        assert_eq!(
            validate_write_range(u64::MAX - 7, 14),
            Err(WriteRangeError::Fault)
        );
        assert_eq!(
            validate_write_range(0xffff_ffff_8000_0000, 14),
            Err(WriteRangeError::Fault)
        );
        assert_eq!(
            validate_write_range(WINDOW_BASE - 1, 14),
            Err(WriteRangeError::Fault)
        );
        assert_eq!(
            validate_write_range(WINDOW_END - 8, 14),
            Err(WriteRangeError::Fault)
        );
        // Page-spanning range inside the window is range-valid; the
        // guest walk then decides per page.
        assert_eq!(validate_write_range(DATA_VA + 0xff0, 32), Ok(()));
        assert_eq!(write_page_span(DATA_VA + 0xff0, 32), (DATA_VA, GUARD_VA));
        assert_eq!(write_page_span(DATA_VA + 64, 14), (DATA_VA, DATA_VA));
    }

    #[test]
    fn leaf_predicate() {
        let data = 0x3000 | 0x7 | (1u64 << 63);
        let code = 0x2000 | 0x5;
        let supervisor = 0x4000 | 0x1 | (1u64 << 63);
        assert!(leaf_is_writable_user(data));
        assert!(!leaf_is_writable_user(code));
        assert!(!leaf_is_writable_user(supervisor));
        assert!(!leaf_is_writable_user(1 << 9)); // guard marker
        assert!(!leaf_is_writable_user(data & !(1 << 1))); // read-only
        assert!(!leaf_is_writable_user(data & !(1u64 << 63))); // executable
    }

    #[test]
    fn create_rejections_leave_table_unchanged() {
        let mut table = table3();
        assert_eq!(
            table.create(1, 0x90000, frame()),
            Err(ProcessError::DuplicatePid)
        );
        assert_eq!(
            table.create(4, 0x10000, frame()),
            Err(ProcessError::DuplicateRoot)
        );
        assert_eq!(
            table.create(0, 0x90000, frame()),
            Err(ProcessError::InvalidPid)
        );
        assert_eq!(
            table.create(4, 0x1234, frame()),
            Err(ProcessError::InvalidRoot)
        );
        assert_eq!(table.count(), 3);
        table.create(4, 0x40000, frame()).unwrap();
        assert_eq!(
            table.create(5, 0x50000, frame()),
            Err(ProcessError::TableFull)
        );
        assert_eq!(table.count(), 4);
        assert!(table.invariants_hold());
    }

    #[test]
    fn dispatch_only_ready_and_one_running() {
        let mut table = ProcessTable::new();
        table.create(1, 0x10000, frame()).unwrap();
        // New is not dispatchable.
        assert_eq!(table.dispatch(1), Err(ProcessError::IllegalTransition));
        table.mark_ready(1).unwrap();
        assert_eq!(table.mark_ready(1), Err(ProcessError::IllegalTransition));
        table.create(2, 0x20000, frame()).unwrap();
        table.mark_ready(2).unwrap();
        table.dispatch(1).unwrap();
        assert_eq!(table.running_pid(), Some(1));
        assert_eq!(table.dispatch(2), Err(ProcessError::AlreadyRunning));
        assert_eq!(table.pcb(2).unwrap().counters.dispatches, 0);
        assert!(table.invariants_hold());
    }

    #[test]
    fn terminal_never_redispatched_and_exit_once() {
        let mut table = table3();
        table.dispatch(1).unwrap();
        table.syscall_exit(1, frame(), EXPECTED_EXIT_CODE).unwrap();
        assert_eq!(table.pcb(1).unwrap().exit_code, Some(42));
        // Double exit rejected, state and code unchanged.
        assert_eq!(
            table.syscall_exit(1, frame(), 7),
            Err(ProcessError::IllegalTransition)
        );
        assert_eq!(table.pcb(1).unwrap().exit_code, Some(42));
        assert_eq!(table.dispatch(1), Err(ProcessError::IllegalTransition));
        table.dispatch(2).unwrap();
        table.kill_fault(2, frame()).unwrap();
        assert_eq!(table.dispatch(2), Err(ProcessError::IllegalTransition));
        assert_eq!(
            table.syscall_yield(2, frame()),
            Err(ProcessError::IllegalTransition)
        );
        assert!(table.invariants_hold());
    }

    #[test]
    fn cyclic_order_skips_terminal() {
        let mut table = table3();
        assert_eq!(table.next_ready_after(None), Some(1));
        assert_eq!(table.next_ready_after(Some(1)), Some(2));
        assert_eq!(table.next_ready_after(Some(3)), Some(1));
        table.dispatch(1).unwrap();
        table.syscall_exit(1, frame(), 42).unwrap();
        assert_eq!(table.next_ready_after(Some(1)), Some(2));
        assert_eq!(table.next_ready_after(Some(3)), Some(2));
        table.dispatch(2).unwrap();
        table.kill_fault(2, frame()).unwrap();
        assert_eq!(table.next_ready_after(Some(2)), Some(3));
        assert_eq!(table.next_ready_after(Some(3)), Some(3));
    }

    /// Replay the exact guest script shape: A getpid, 3 yields,
    /// 4 writes, enosys, yield, exit; B getpid, 10 yields, probe
    /// kill; C getpid, 12 yields, W^X kill. Cyclic dispatch must
    /// interleave so A exits before B's probe and C survives B.
    #[test]
    fn scripted_counts_and_order() {
        // Per-pid action queues: Y yield, R resume, X exit, K kill.
        let mut actions: [(u64, &[u8]); 3] = [
            (1, b"RYYYRRRRRYX"),
            (2, b"RYYYYYYYYYYK"),
            (3, b"RYYYYYYYYYYYYK"),
        ];
        let mut table = table3();
        let mut last = None;
        let mut order = [0u64; 64];
        let mut steps = 0usize;
        while !table.all_terminal() {
            let pid = table.next_ready_after(last).expect("ready process");
            table.dispatch(pid).unwrap();
            order[steps] = pid;
            steps += 1;
            last = Some(pid);
            let queue = &mut actions[(pid - 1) as usize].1;
            let action = queue[0];
            *queue = &queue[1..];
            match action {
                b'Y' => table.syscall_yield(pid, frame()).unwrap(),
                b'R' => table.syscall_resume(pid, frame(), pid == 1).unwrap(),
                b'X' => table.syscall_exit(pid, frame(), 42).unwrap(),
                b'K' => table.kill_fault(pid, frame()).unwrap(),
                _ => unreachable!(),
            }
            assert!(table.invariants_hold());
        }
        assert_eq!(steps, 37);
        // A exits on its 11th dispatch, before B's 12th (probe);
        // C still dispatches after B is killed.
        let pos = |pid: u64, nth: usize| {
            order[..steps]
                .iter()
                .enumerate()
                .filter(|(_, p)| **p == pid)
                .nth(nth - 1)
                .map(|(index, _)| index)
                .unwrap()
        };
        assert!(pos(1, 11) < pos(2, 12));
        assert!(pos(2, 12) < pos(3, 12));
        assert_eq!(table.total(0), 37); // dispatches
        assert_eq!(table.total(1), 26); // yields 4+10+12
        assert_eq!(table.total(2), 35); // syscalls
        assert_eq!(table.pcb(1).unwrap().counters.dispatches, 11);
        assert_eq!(table.pcb(2).unwrap().counters.dispatches, 12);
        assert_eq!(table.pcb(3).unwrap().counters.dispatches, 14);
        assert_eq!(table.total(4), 2); // faults
                                       // Identity: dispatches = yields + exits + kills + resumes.
        assert_eq!(37, 26 + 1 + 2 + 8);
    }

    fn expect() -> Expectations {
        Expectations {
            user_cs: 0x43,
            user_ss: 0x4b,
            probe_rip: CODE_VA + 0x80,
            wx_rip: CODE_VA + 0xa0,
            entry_stack_base: 0xffff_ffff_8010_0000,
            entry_stack_top: 0xffff_ffff_8010_4000,
            expect_if: false,
        }
    }

    fn event() -> UserEvent {
        let e = expect();
        UserEvent {
            vector: SYSCALL_VECTOR,
            error_code: 0,
            frame: UserFrame {
                rip: CODE_VA + 0x40,
                rsp: STACK_TOP,
                rflags: USER_RFLAGS,
                ..UserFrame::first_entry(1)
            },
            cs: e.user_cs,
            ss: e.user_ss,
            cr2: 0,
            observed_cr3: 0x10000,
            frame_ptr: e.entry_stack_top - 176,
        }
    }

    #[test]
    fn authorize_event_is_conjunctive() {
        let e = expect();
        assert!(authorize_event(&event(), &e, 0x10000));
        for mutate in [
            |ev: &mut UserEvent| ev.vector = 0x81,
            |ev: &mut UserEvent| ev.cs &= !0x3,
            |ev: &mut UserEvent| ev.ss = 0,
            |ev: &mut UserEvent| ev.observed_cr3 = 0x20000,
            |ev: &mut UserEvent| ev.frame.rip = DATA_VA,
            |ev: &mut UserEvent| ev.frame.rsp = STACK_BASE,
            |ev: &mut UserEvent| ev.frame.rflags |= 1 << 9,
            |ev: &mut UserEvent| ev.frame_ptr = 0,
        ] {
            let mut ev = event();
            mutate(&mut ev);
            assert!(!authorize_event(&ev, &e, 0x10000));
        }
        // Wrong running root (another process's root) rejects.
        assert!(!authorize_event(&event(), &e, 0x20000));
    }

    #[test]
    fn kill_classification_is_exact() {
        let e = expect();
        let mut probe = event();
        probe.vector = FAULT_VECTOR;
        probe.error_code = PROBE_ERROR;
        probe.cr2 = EXTRA_VA;
        probe.frame.rip = e.probe_rip;
        assert!(is_authorized_kill(&probe, &e, 2));
        assert!(!is_authorized_kill(&probe, &e, 1));
        assert!(!is_authorized_kill(&probe, &e, 3));
        let mut wx = event();
        wx.vector = FAULT_VECTOR;
        wx.error_code = WX_ERROR;
        wx.cr2 = CODE_VA;
        wx.frame.rip = e.wx_rip;
        assert!(is_authorized_kill(&wx, &e, 3));
        for mutate in [
            |ev: &mut UserEvent| ev.error_code = 0x04,
            |ev: &mut UserEvent| ev.cr2 = DATA_VA,
            |ev: &mut UserEvent| ev.frame.rip += 1,
            |ev: &mut UserEvent| ev.vector = SYSCALL_VECTOR,
        ] {
            let mut ev = probe;
            mutate(&mut ev);
            assert!(!is_authorized_kill(&ev, &e, 2));
        }
    }

    #[test]
    fn production_kill_classification_is_exact() {
        let mut fault = event();
        fault.vector = FAULT_VECTOR;
        assert!(is_authorized_production_kill(&fault, 1));
        assert!(!is_authorized_production_kill(&fault, 2));
        let mut syscall = fault;
        syscall.vector = SYSCALL_VECTOR;
        assert!(!is_authorized_production_kill(&syscall, 1));
        let mut kernel = fault;
        kernel.cs &= !0x3;
        assert!(!is_authorized_production_kill(&kernel, 1));
    }

    #[test]
    fn sleep_wake_exactly_once_and_bounds() {
        let mut table = table3();
        table.dispatch(1).unwrap();
        assert_eq!(
            table.syscall_sleep(1, frame(), 10, 0),
            Err(ProcessError::IllegalTransition)
        );
        assert_eq!(
            table.syscall_sleep(1, frame(), 10, SLEEP_MAX_TICKS + 1),
            Err(ProcessError::IllegalTransition)
        );
        table.syscall_sleep(1, frame(), 10, 32).unwrap();
        assert_eq!(table.blocked_count(), 1);
        assert_eq!(table.dispatch(1), Err(ProcessError::IllegalTransition));
        assert_eq!(table.wake_due(41), 0);
        assert_eq!(table.wake_due(42), 1);
        assert_eq!(table.wake_due(100), 0);
        let p = table.pcb(1).unwrap();
        assert_eq!((p.counters.sleeps, p.counters.wakes), (1, 1));
        assert_eq!(p.counters.sleep_requested, 32);
        assert!(p.counters.sleep_observed >= 32);
        assert!(table.invariants_hold());
    }

    #[test]
    fn preempt_and_quantum_reset() {
        let mut table = table3();
        table.dispatch(1).unwrap();
        table.pcb_mut(1).unwrap().quantum_used = QUANTUM_TICKS;
        table.preempt(1, frame()).unwrap();
        assert_eq!(table.total(5), 1);
        table.dispatch(2).unwrap();
        assert_eq!(table.pcb(2).unwrap().quantum_used, 0);
        assert!(table.invariants_hold());
    }

    #[test]
    fn authorize_preempt_event() {
        let mut e = expect();
        e.expect_if = true;
        let mut ev = event();
        ev.vector = TIMER_VECTOR;
        ev.frame.rflags = USER_RFLAGS_PREEMPT;
        assert!(authorize_event(&ev, &e, 0x10000));
        ev.frame.rflags = USER_RFLAGS;
        assert!(!authorize_event(&ev, &e, 0x10000));
        assert_eq!(SYS_SLEEP, 4);
        assert_eq!(UserFrame::first_entry_preempt(1).rflags, 0x202);
    }

    #[test]
    fn first_entry_frame() {
        let f = UserFrame::first_entry(2);
        assert_eq!(f.rdi, 2);
        assert_eq!(f.rsi, process_magic(2));
        assert_eq!((f.rip, f.rsp, f.rflags), (CODE_VA, STACK_TOP, 2));
        assert_eq!((f.rax, f.rbx, f.rcx, f.rdx, f.rbp), (0, 0, 0, 0, 0));
        assert_eq!((f.r8, f.r12, f.r15), (0, 0, 0));
    }
    #[test]
    fn spawn_wait_reap_lifecycle_and_slot_reuse() {
        let mut table = SpawnTable::new();
        assert_eq!(table.check_spawn(99), Err(SpawnError::NoEnt));
        let (pid, slot) = table.commit_spawn(1, IMAGE_EXIT7).unwrap();
        assert_eq!((pid, slot), (2, 1));
        assert_eq!(table.wait_status(1, pid), Ok(None));
        assert_eq!(table.reap(1, pid), Err(SpawnError::NoChild));
        assert_eq!(table.terminate(pid, 7, false), Ok(1));
        assert_eq!(table.terminate(pid, 7, false), Err(SpawnError::Illegal));
        assert_eq!(table.wait_status(1, pid), Ok(Some(7)));
        assert_eq!(table.reap(1, pid), Ok((7, 1, false)));
        assert_eq!(table.wait_status(1, pid), Err(SpawnError::NoChild));
        // Slot reused, pid monotonic.
        let (pid2, slot2) = table.commit_spawn(1, IMAGE_FAULT).unwrap();
        assert_eq!((pid2, slot2), (3, 1));
        table
            .terminate(pid2, WAIT_KILL_BASE + FAULT_VECTOR, true)
            .unwrap();
        assert_eq!(
            table.reap(1, pid2),
            Ok((WAIT_KILL_BASE + FAULT_VECTOR, 1, true))
        );
        assert_eq!(
            (table.spawned(), table.reaped(), table.zombies()),
            (2, 2, 0)
        );
    }

    #[test]
    fn spawn_cap_and_orphan_reparent() {
        let mut table = SpawnTable::new();
        for _ in 0..MAX_PROCESSES - 1 {
            table.commit_spawn(1, IMAGE_EXIT7).unwrap();
        }
        assert_eq!(table.check_spawn(IMAGE_EXIT7), Err(SpawnError::Again));
        assert_eq!(table.check_spawn(99), Err(SpawnError::NoEnt));
        assert_eq!(table.unreaped_children(1), 7);
        // Orphans of a non-init parent reparent to init.
        let mut table = SpawnTable::new();
        let (child, _) = table.commit_spawn(1, IMAGE_EXIT7).unwrap();
        let (grandchild, _) = table.commit_spawn(child, IMAGE_EXIT7).unwrap();
        assert_eq!(table.reparent_to_init(child), 1);
        assert_eq!(table.entry(grandchild).unwrap().parent, 1);
        assert_eq!(
            table.wait_status(child, grandchild),
            Err(SpawnError::NoChild)
        );
    }
}
