// SPDX-License-Identifier: MIT OR Apache-2.0
//! Cooperative kernel threads core (KT-01, ADR-074).
//!
//! Pure thread state machine plus the guest context-switch routine.
//! The state machine is host-testable without pointers: it owns thread
//! identity, capacity, legal transitions and exactly-once handoff
//! accounting. The kernel adapter owns TCB/stack allocation and calls
//! the switch only after the state machine accepts a transition.
//!
//! Switch contract: cooperative handoff at a normal call boundary on
//! the single BSP with IF=0 and DF=0 (KS-01a reuses the same switch
//! from the IRQ exit path, where the full interrupted frame is on
//! the worker stack and IF is clear in the handler). Only
//! callee-saved registers
//! (rbx, rbp, r12-r15) and rsp are saved; rip is the return address
//! on each stack. FPU/SSE state is neither saved nor permitted in
//! kernel threads until a future package adds that discipline.

/// Maximum worker threads. The boot context (id 0) is separate.
pub const MAX_THREADS: usize = 8;
/// Worker stack size: one Buddy order-2 claim.
pub const STACK_BYTES: usize = 16 * 1024;
/// Buddy order of a worker stack claim.
pub const STACK_ORDER: u8 = 2;
/// Reserved bottom canary zone of every worker stack, mirroring the
/// bootstrap stack diagnostic.
pub const STACK_CANARY_BYTES: usize = 256;
/// Minimum untouched headroom above the canary zone.
pub const MIN_STACK_HEADROOM_BYTES: usize = 2048;
/// Fill pattern painted over worker stacks before first run.
pub const STACK_FILL_PATTERN: u64 = 0xA55A_A55A_A55A_A55A;
/// Per-TCB canary magic ("ZYROSTCB").
pub const TCB_CANARY: u64 = 0x5a59_524f_5354_4342;
/// Boot context thread id.
pub const BOOT_ID: u32 = 0;
/// Words in a fabricated initial stack frame: six callee-saved slots,
/// the trampoline return address, and tcb/entry/arg slots.
pub const INITIAL_FRAME_WORDS: usize = 10;

/// Thread lifecycle states. `Retained` is terminal failure ownership;
/// `Reaped` is terminal clean teardown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum ThreadState {
    New = 0,
    Ready = 1,
    Running = 2,
    Exited = 3,
    Reaped = 4,
    Retained = 5,
}

impl ThreadState {
    pub const fn as_u32(self) -> u32 {
        self as u32
    }
}

/// Why a thread operation was rejected. Every variant is fail-closed:
/// table state is unchanged when an error is returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadError {
    /// Worker capacity (`MAX_THREADS`) already reached.
    Capacity,
    /// Unknown thread id.
    UnknownThread,
    /// Transition not legal from the current state / current thread.
    IllegalTransition,
}

impl ThreadError {
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Capacity => "capacity",
            Self::UnknownThread => "unknown-thread",
            Self::IllegalTransition => "illegal-transition",
        }
    }
}

/// Thread control block. Heap-allocated by the kernel adapter (one
/// 256-byte heap class block); all fields are plain integers so no
/// reference or lifetime crosses a context switch.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct Tcb {
    pub id: u32,
    pub state: u32,
    pub stack_order: u8,
    pub _pad: [u8; 3],
    pub saved_rsp: u64,
    pub stack_base: u64,
    pub stack_top: u64,
    pub entry: u64,
    pub arg: u64,
    pub yield_count: u64,
    pub run_count: u64,
    /// KS-01a: tick preemptions of this worker (schedule-written).
    pub preempt_count: u64,
    /// KS-01a: completed work units (worker-written).
    pub work_count: u64,
    pub canary_word: u64,
    pub result: u64,
    pub pattern_errors: u64,
}

const _: () = assert!(core::mem::size_of::<Tcb>() <= 256);
const _: () = assert!(core::mem::align_of::<Tcb>() <= 16);

impl Tcb {
    pub const fn new(id: u32) -> Self {
        Self {
            id,
            state: ThreadState::New.as_u32(),
            stack_order: STACK_ORDER,
            _pad: [0; 3],
            saved_rsp: 0,
            stack_base: 0,
            stack_top: 0,
            entry: 0,
            arg: 0,
            yield_count: 0,
            run_count: 0,
            preempt_count: 0,
            work_count: 0,
            canary_word: TCB_CANARY ^ id as u64,
            result: 0,
            pattern_errors: 0,
        }
    }

    pub fn canary_intact(&self) -> bool {
        self.canary_word == TCB_CANARY ^ self.id as u64
    }

    /// `saved_rsp` must stay inside the usable stack above the canary
    /// zone for every non-running worker.
    pub fn saved_rsp_in_bounds(&self) -> bool {
        self.saved_rsp >= self.stack_base + STACK_CANARY_BYTES as u64
            && self.saved_rsp < self.stack_top
    }
}

/// Fabricated initial frame for a fresh worker stack, as
/// (byte offset from stack base, word) pairs plus the initial
/// `saved_rsp`. Memory layout low to high: r15, r14, r13, r12, rbx,
/// rbp slots (the switch routine's pop order), trampoline return
/// address, then tcb/entry/arg slots the trampoline reads. The stack
/// top must be 16-byte aligned; after the pops and `ret` the
/// trampoline sees rsp = stack_top - 24.
pub fn initial_frame(
    stack_base: u64,
    trampoline: u64,
    tcb: u64,
    entry: u64,
    arg: u64,
) -> (u64, [(usize, u64); INITIAL_FRAME_WORDS]) {
    let top = stack_base + STACK_BYTES as u64;
    let frame_base = top - (INITIAL_FRAME_WORDS * 8) as u64;
    let offset = (frame_base - stack_base) as usize;
    let words = [
        (offset, 0),      // r15
        (offset + 8, 0),  // r14
        (offset + 16, 0), // r13
        (offset + 24, 0), // r12
        (offset + 32, 0), // rbx
        (offset + 40, 0), // rbp
        (offset + 48, trampoline),
        (offset + 56, tcb),
        (offset + 64, entry),
        (offset + 72, arg),
    ];
    (frame_base, words)
}

/// Bounded thread table: boot context plus up to `MAX_THREADS`
/// workers. Exactly one thread is Running at all times; the boot
/// context is Running whenever no worker is. Handoff is scripted:
/// boot starts/resumes a worker, the worker yields or exits back to
/// boot. There is no run queue and no policy here (KS-01 owns that).
#[derive(Clone, Debug)]
pub struct ThreadTable {
    states: [ThreadState; MAX_THREADS + 1],
    yields: [u64; MAX_THREADS + 1],
    runs: [u64; MAX_THREADS + 1],
    created: usize,
    current: u32,
    switches: u64,
}

impl Default for ThreadTable {
    fn default() -> Self {
        Self::new()
    }
}

impl ThreadTable {
    pub const fn new() -> Self {
        let mut states = [ThreadState::Reaped; MAX_THREADS + 1];
        states[BOOT_ID as usize] = ThreadState::Running;
        Self {
            states,
            yields: [0; MAX_THREADS + 1],
            runs: [0; MAX_THREADS + 1],
            created: 0,
            current: BOOT_ID,
            switches: 0,
        }
    }

    pub fn created(&self) -> usize {
        self.created
    }

    pub fn current(&self) -> u32 {
        self.current
    }

    pub fn switches(&self) -> u64 {
        self.switches
    }

    pub fn state(&self, id: u32) -> Option<ThreadState> {
        if id == BOOT_ID || (id as usize) <= self.created {
            Some(self.states[id as usize])
        } else {
            None
        }
    }

    pub fn yield_count(&self, id: u32) -> u64 {
        self.yields.get(id as usize).copied().unwrap_or(0)
    }

    pub fn run_count(&self, id: u32) -> u64 {
        self.runs.get(id as usize).copied().unwrap_or(0)
    }

    pub fn total_yields(&self) -> u64 {
        self.yields.iter().sum()
    }

    pub fn total_runs(&self) -> u64 {
        self.runs.iter().sum()
    }

    /// Create a worker in `New`. The (MAX_THREADS+1)th create fails
    /// closed with `Capacity` and changes nothing.
    pub fn create(&mut self) -> Result<u32, ThreadError> {
        if self.created >= MAX_THREADS {
            return Err(ThreadError::Capacity);
        }
        self.created += 1;
        let id = self.created as u32;
        self.states[id as usize] = ThreadState::New;
        Ok(id)
    }

    /// Boot hands off to a New/Ready worker: worker -> Running,
    /// boot -> Ready. Exactly-once: the worker resumes once per call.
    pub fn begin_run(&mut self, id: u32) -> Result<(), ThreadError> {
        let state = self.state(id).ok_or(ThreadError::UnknownThread)?;
        if id == BOOT_ID
            || self.current != BOOT_ID
            || !matches!(state, ThreadState::New | ThreadState::Ready)
        {
            return Err(ThreadError::IllegalTransition);
        }
        self.states[BOOT_ID as usize] = ThreadState::Ready;
        self.states[id as usize] = ThreadState::Running;
        self.current = id;
        self.runs[id as usize] += 1;
        self.switches += 1;
        Ok(())
    }

    /// Running worker voluntarily hands back to boot: worker ->
    /// Ready, boot -> Running. Yield after exit, double yield and
    /// yield from boot are illegal and change nothing.
    pub fn yield_to_boot(&mut self, id: u32) -> Result<(), ThreadError> {
        let state = self.state(id).ok_or(ThreadError::UnknownThread)?;
        if id == BOOT_ID || self.current != id || state != ThreadState::Running {
            return Err(ThreadError::IllegalTransition);
        }
        self.states[id as usize] = ThreadState::Ready;
        self.states[BOOT_ID as usize] = ThreadState::Running;
        self.current = BOOT_ID;
        self.yields[id as usize] += 1;
        self.switches += 1;
        Ok(())
    }

    /// Running worker exits: worker -> Exited, boot -> Running. The
    /// worker is never resumed; a second exit is illegal.
    pub fn exit_to_boot(&mut self, id: u32) -> Result<(), ThreadError> {
        let state = self.state(id).ok_or(ThreadError::UnknownThread)?;
        if id == BOOT_ID || self.current != id || state != ThreadState::Running {
            return Err(ThreadError::IllegalTransition);
        }
        self.states[id as usize] = ThreadState::Exited;
        self.states[BOOT_ID as usize] = ThreadState::Running;
        self.current = BOOT_ID;
        self.switches += 1;
        Ok(())
    }

    /// Boot reaps an Exited worker, or a New worker that never ran
    /// (capacity-phase teardown). Running/Ready workers cannot be
    /// reaped; reaping twice is illegal.
    pub fn reap(&mut self, id: u32) -> Result<(), ThreadError> {
        let state = self.state(id).ok_or(ThreadError::UnknownThread)?;
        if id == BOOT_ID
            || self.current != BOOT_ID
            || !matches!(state, ThreadState::Exited | ThreadState::New)
        {
            return Err(ThreadError::IllegalTransition);
        }
        self.states[id as usize] = ThreadState::Reaped;
        Ok(())
    }

    /// Mark every created worker Retained on failure. Terminal: no
    /// further transition is legal except inspection.
    pub fn retain_all(&mut self) {
        for id in 1..=self.created {
            self.states[id] = ThreadState::Retained;
        }
        self.states[BOOT_ID as usize] = ThreadState::Retained;
        self.current = BOOT_ID;
    }

    pub fn all_reaped(&self) -> bool {
        (1..=self.created).all(|id| self.states[id] == ThreadState::Reaped)
    }
}

#[cfg(not(test))]
mod guest {
    extern "C" {
        /// Save callee-saved registers and rsp into `*prev_saved_rsp`,
        /// load rsp from `next_saved_rsp`, restore callee-saved
        /// registers and `ret` into the next thread (or its
        /// trampoline on first run).
        pub fn zyros_context_switch(prev_saved_rsp: *mut u64, next_saved_rsp: u64);
        /// First return address on a fresh worker stack. Reads
        /// tcb/entry/arg slots, calls entry(arg), then calls
        /// `zyros_thread_exit(tcb, result)`; never returns.
        #[cfg(feature = "qemu-kernel-threads-test")]
        pub fn zyros_thread_trampoline();
        /// KS-01a first-run trampoline: like the KT-01 trampoline
        /// but `sti` immediately before `entry(arg)` so the worker
        /// runs with IF=1, and `cli` before the exit call.
        #[cfg(feature = "qemu-kernel-sched-test")]
        pub fn zyros_sched_trampoline();
        /// KS-01b first-run trampoline: like the KS-01a
        /// trampoline but exits through the policy engine.
        #[cfg(feature = "qemu-kernel-sched-policy-test")]
        pub fn zyros_schedpol_trampoline();
        /// NV-01 first-run trampoline: KS-01b contract, unified
        /// dispatcher exit path (isolated profile and, since
        /// NV-01b, normal boot).
        #[cfg(any(
            feature = "qemu-unified-sched-test",
            not(any(
                feature = "qemu-buddy-page-table-test",
                feature = "qemu-irq-entry-test",
                feature = "qemu-pm-clock-test"
            ))
        ))]
        pub fn zyros_unified_trampoline();
    }

    core::arch::global_asm!(
        r#"
        .globl zyros_context_switch
        .type zyros_context_switch, @function
    zyros_context_switch:
        push rbp
        push rbx
        push r12
        push r13
        push r14
        push r15
        mov [rdi], rsp
        mov rsp, rsi
        pop r15
        pop r14
        pop r13
        pop r12
        pop rbx
        pop rbp
        ret
        .size zyros_context_switch, . - zyros_context_switch
        "#
    );

    // KT-01 first-run trampoline; KS-01a uses its own below so the
    // sched image carries no reference to the cooperative exit path.
    #[cfg(feature = "qemu-kernel-threads-test")]
    core::arch::global_asm!(
        r#"
        .globl zyros_thread_trampoline
        .type zyros_thread_trampoline, @function
    zyros_thread_trampoline:
        cli
        cld
        mov r12, [rsp]
        mov rax, [rsp + 8]
        mov rdi, [rsp + 16]
        add rsp, 8
        call rax
        mov rdi, r12
        mov rsi, rax
        call zyros_thread_exit
        cli
    2:
        hlt
        jmp 2b
        .size zyros_thread_trampoline, . - zyros_thread_trampoline
        "#
    );

    // KS-01a (ADR-076): first dispatch still arrives through
    // zyros_context_switch with IF clear; the trampoline enables
    // interrupts only for worker code itself. Exit re-clears IF
    // before any scheduler state change.
    #[cfg(feature = "qemu-kernel-sched-test")]
    core::arch::global_asm!(
        r#"
        .globl zyros_sched_trampoline
        .type zyros_sched_trampoline, @function
    zyros_sched_trampoline:
        cld
        mov r12, [rsp]
        mov rax, [rsp + 8]
        mov rdi, [rsp + 16]
        add rsp, 8
        sti
        call rax
        cli
        mov rdi, r12
        mov rsi, rax
        call zyros_sched_thread_exit
        cli
    3:
        hlt
        jmp 3b
        .size zyros_sched_trampoline, . - zyros_sched_trampoline
        "#
    );

    /// Opaque switch call. `#[inline(never)]` keeps a real call
    /// boundary so the compiler treats caller-saved registers as
    /// clobbered, exactly as the ABI requires.
    ///
    /// # Safety
    /// `prev_saved_rsp` must point at the outgoing TCB's saved_rsp
    /// field; `next_saved_rsp` must be a valid stack pointer inside
    /// the incoming thread's stack (or its fabricated initial frame)
    /// whose top word is a return address. IF and DF must be clear.
    #[inline(never)]
    pub unsafe fn context_switch(prev_saved_rsp: *mut u64, next_saved_rsp: u64) {
        unsafe { zyros_context_switch(prev_saved_rsp, next_saved_rsp) }
    }

    #[cfg(feature = "qemu-kernel-threads-test")]
    pub fn trampoline_address() -> u64 {
        zyros_thread_trampoline as *const () as usize as u64
    }

    #[cfg(feature = "qemu-kernel-sched-test")]
    pub fn sched_trampoline_address() -> u64 {
        zyros_sched_trampoline as *const () as usize as u64
    }

    // KS-01b (ADR-077): same first-run contract as KS-01a --
    // interrupts enabled only for worker code itself, cleared
    // before the exit call into the policy engine.
    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    core::arch::global_asm!(
        r#"
        .globl zyros_schedpol_trampoline
        .type zyros_schedpol_trampoline, @function
    zyros_schedpol_trampoline:
        cld
        mov r12, [rsp]
        mov rax, [rsp + 8]
        mov rdi, [rsp + 16]
        add rsp, 8
        sti
        call rax
        cli
        mov rdi, r12
        mov rsi, rax
        call zyros_schedpol_thread_exit
        cli
    4:
        hlt
        jmp 4b
        .size zyros_schedpol_trampoline, . - zyros_schedpol_trampoline
        "#
    );

    #[cfg(feature = "qemu-kernel-sched-policy-test")]
    pub fn schedpol_trampoline_address() -> u64 {
        zyros_schedpol_trampoline as *const () as usize as u64
    }

    // NV-01 (ADR-086): same first-run contract as KS-01b, but the
    // exit path is the unified dispatcher's, so neither the
    // unified nor the production image carries a reference to
    // the schedpol exit.
    #[cfg(any(
        feature = "qemu-unified-sched-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    core::arch::global_asm!(
        r#"
        .globl zyros_unified_trampoline
        .type zyros_unified_trampoline, @function
    zyros_unified_trampoline:
        cld
        mov r12, [rsp]
        mov rax, [rsp + 8]
        mov rdi, [rsp + 16]
        add rsp, 8
        sti
        call rax
        cli
        mov rdi, r12
        mov rsi, rax
        call zyros_unified_thread_exit
        cli
    5:
        hlt
        jmp 5b
        .size zyros_unified_trampoline, . - zyros_unified_trampoline
        "#
    );

    #[cfg(any(
        feature = "qemu-unified-sched-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    pub fn unified_trampoline_address() -> u64 {
        zyros_unified_trampoline as *const () as usize as u64
    }
}

#[cfg(not(test))]
pub use guest::context_switch;
#[cfg(all(not(test), feature = "qemu-kernel-sched-test"))]
pub use guest::sched_trampoline_address;
#[cfg(all(not(test), feature = "qemu-kernel-sched-policy-test"))]
pub use guest::schedpol_trampoline_address;
#[cfg(feature = "qemu-kernel-threads-test")]
pub use guest::trampoline_address;
#[cfg(all(
    not(test),
    any(
        feature = "qemu-unified-sched-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    )
))]
pub use guest::unified_trampoline_address;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capacity_is_bounded_and_fail_closed() {
        let mut table = ThreadTable::new();
        for expected in 1..=MAX_THREADS as u32 {
            assert_eq!(table.create(), Ok(expected));
        }
        assert_eq!(table.create(), Err(ThreadError::Capacity));
        assert_eq!(table.created(), MAX_THREADS);
        assert_eq!(table.current(), BOOT_ID);
        assert_eq!(table.switches(), 0);
    }

    #[test]
    fn scripted_round_robin_exact_totals() {
        // Mirror the guest script: 4 workers x 64 yields, then exit.
        let mut table = ThreadTable::new();
        let workers: Vec<u32> = (0..4).map(|_| table.create().unwrap()).collect();
        for _round in 0..64 {
            for &id in &workers {
                table.begin_run(id).unwrap();
                assert_eq!(table.current(), id);
                table.yield_to_boot(id).unwrap();
                assert_eq!(table.current(), BOOT_ID);
            }
        }
        for &id in &workers {
            table.begin_run(id).unwrap();
            table.exit_to_boot(id).unwrap();
            assert_eq!(table.state(id), Some(ThreadState::Exited));
            assert_eq!(table.yield_count(id), 64);
            assert_eq!(table.run_count(id), 65);
            table.reap(id).unwrap();
        }
        assert_eq!(table.switches(), 520);
        assert_eq!(table.total_yields(), 256);
        assert_eq!(table.total_runs(), 260);
        assert!(table.all_reaped());
    }

    #[test]
    fn illegal_transitions_change_nothing() {
        let mut table = ThreadTable::new();
        let id = table.create().unwrap();
        // Yield/exit before first run, boot self-handoff, unknown id.
        assert_eq!(table.yield_to_boot(id), Err(ThreadError::IllegalTransition));
        assert_eq!(table.exit_to_boot(id), Err(ThreadError::IllegalTransition));
        assert_eq!(
            table.begin_run(BOOT_ID),
            Err(ThreadError::IllegalTransition)
        );
        assert_eq!(table.begin_run(99), Err(ThreadError::UnknownThread));
        assert_eq!(table.state(id), Some(ThreadState::New));
        assert_eq!(table.switches(), 0);

        table.begin_run(id).unwrap();
        // Double begin, reap while running, wrong-thread yield.
        assert_eq!(table.begin_run(id), Err(ThreadError::IllegalTransition));
        assert_eq!(table.reap(id), Err(ThreadError::IllegalTransition));
        assert_eq!(
            table.yield_to_boot(BOOT_ID),
            Err(ThreadError::IllegalTransition)
        );
        assert_eq!(table.current(), id);

        table.exit_to_boot(id).unwrap();
        // Yield after exit, double exit, resume after exit.
        assert_eq!(table.yield_to_boot(id), Err(ThreadError::IllegalTransition));
        assert_eq!(table.exit_to_boot(id), Err(ThreadError::IllegalTransition));
        assert_eq!(table.begin_run(id), Err(ThreadError::IllegalTransition));
        table.reap(id).unwrap();
        assert_eq!(table.reap(id), Err(ThreadError::IllegalTransition));
        assert_eq!(table.switches(), 2);
    }

    #[test]
    fn never_run_worker_can_be_reaped() {
        let mut table = ThreadTable::new();
        let id = table.create().unwrap();
        table.reap(id).unwrap();
        assert_eq!(table.state(id), Some(ThreadState::Reaped));
        assert!(table.all_reaped());
    }

    #[test]
    fn retain_all_is_terminal() {
        let mut table = ThreadTable::new();
        let id = table.create().unwrap();
        table.begin_run(id).unwrap();
        table.retain_all();
        assert_eq!(table.state(id), Some(ThreadState::Retained));
        assert_eq!(table.yield_to_boot(id), Err(ThreadError::IllegalTransition));
        assert_eq!(table.begin_run(id), Err(ThreadError::IllegalTransition));
        assert_eq!(table.reap(id), Err(ThreadError::IllegalTransition));
    }

    #[test]
    fn tcb_layout_and_canary() {
        assert!(core::mem::size_of::<Tcb>() <= 256);
        let mut tcb = Tcb::new(3);
        assert!(tcb.canary_intact());
        tcb.canary_word ^= 1;
        assert!(!tcb.canary_intact());
        tcb.stack_base = 0x10_0000;
        tcb.stack_top = tcb.stack_base + STACK_BYTES as u64;
        tcb.saved_rsp = tcb.stack_top - 80;
        assert!(tcb.saved_rsp_in_bounds());
        tcb.saved_rsp = tcb.stack_base + 8;
        assert!(!tcb.saved_rsp_in_bounds());
        tcb.saved_rsp = tcb.stack_top;
        assert!(!tcb.saved_rsp_in_bounds());
    }

    #[test]
    fn initial_frame_layout() {
        let base = 0x20_0000u64;
        let (saved_rsp, words) = initial_frame(base, 0xdead, 0xbeef, 0xcafe, 7);
        assert_eq!(saved_rsp, base + STACK_BYTES as u64 - 80);
        assert_eq!(saved_rsp % 16, 0);
        // Pop order slots are zeroed; trampoline is the return address.
        for &(offset, word) in &words[..6] {
            assert_eq!(word, 0);
            assert!(offset >= STACK_BYTES - 80);
        }
        assert_eq!(words[6].1, 0xdead);
        assert_eq!(words[7].1, 0xbeef);
        assert_eq!(words[8].1, 0xcafe);
        assert_eq!(words[9].1, 7);
        // After six pops and ret, trampoline rsp = top - 24.
        assert_eq!(saved_rsp + 56, base + STACK_BYTES as u64 - 24);
    }
}
