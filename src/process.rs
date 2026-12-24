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
/// Unknown syscall number error (returned negated in rax).
pub const ENOSYS: i64 = 38;
/// Bad user pointer/range error (returned negated in rax).
pub const EFAULT: i64 = 14;
/// Invalid argument error, e.g. write length 0 or > 256.
pub const EINVAL: i64 = 22;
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
}

/// Conjunctive authorization of a user event against the running
/// PCB: exact RPL3 selectors, CR3 exactly the PCB root, rip inside
/// the code page, rsp inside the stack, IF clear, and the hardware
/// frame on the dedicated entry stack. Any mismatch is a classed
/// retained failure in the guest, never a silent kill.
pub fn authorize_event(event: &UserEvent, expect: &Expectations, running_root_phys: u64) -> bool {
    (event.vector == SYSCALL_VECTOR || event.vector == FAULT_VECTOR)
        && event.cs == expect.user_cs
        && event.cs & 0x3 == 0x3
        && event.ss == expect.user_ss
        && event.ss & 0x3 == 0x3
        && event.observed_cr3 == running_root_phys
        && event.frame.rip >= CODE_VA
        && event.frame.rip < CODE_VA + 0x1000
        && event.frame.rsp > STACK_BASE
        && event.frame.rsp <= STACK_TOP
        && event.frame.rflags & (1 << 9) == 0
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessState {
    New,
    Ready,
    Running,
    Exited,
    Killed,
}

impl ProcessState {
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Exited | Self::Killed)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Ready => "ready",
            Self::Running => "running",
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

/// Per-process counters, recomputed by the replay checker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProcessCounters {
    pub dispatches: u64,
    pub yields: u64,
    pub syscalls: u64,
    pub writes: u64,
    pub faults: u64,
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

    /// Sum of one counter across all PCBs, by selector index:
    /// 0 dispatches, 1 yields, 2 syscalls, 3 writes, 4 faults.
    pub fn total(&self, selector: usize) -> u64 {
        self.slots
            .iter()
            .filter_map(|slot| slot.as_ref())
            .map(|pcb| match selector {
                0 => pcb.counters.dispatches,
                1 => pcb.counters.yields,
                2 => pcb.counters.syscalls,
                3 => pcb.counters.writes,
                _ => pcb.counters.faults,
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
    fn first_entry_frame() {
        let f = UserFrame::first_entry(2);
        assert_eq!(f.rdi, 2);
        assert_eq!(f.rsi, process_magic(2));
        assert_eq!((f.rip, f.rsp, f.rflags), (CODE_VA, STACK_TOP, 2));
        assert_eq!((f.rax, f.rbx, f.rcx, f.rdx, f.rbp), (0, 0, 0, 0, 0));
        assert_eq!((f.r8, f.r12, f.r15), (0, 0, 0));
    }
}
