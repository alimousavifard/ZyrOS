// SPDX-License-Identifier: MIT OR Apache-2.0
//! Preemptive kernel-thread scheduling core (KS-01a, ADR-076).
//!
//! Pure scheduler state machine plus the guest execution engine. The
//! state machine is host-testable without pointers: fixed rotation of
//! [`WORKERS`] script workers, quantum of one tick, exactly-once
//! switch/preemption accounting, solo and tick-cap classification,
//! and the per-tick ownership cycle mirrored from TM-01. The guest
//! engine owns the dedicated Buddy zone, heap TCBs and worker stacks
//! and performs the actual context switches; the IRQ handler (in the
//! exceptions module) claims each tick, records ISR evidence, writes
//! exactly one EOI and only then calls [`on_tick`], so the outgoing
//! worker's saved stack pointer points into its own IRQ frame and
//! `iretq` later resumes the exact interrupted instruction.
//!
//! IF discipline: workers run with IF=1 (sched trampoline `sti`);
//! handler, schedule and switch run with IF=0 (interrupt gate); exit
//! clears IF before any state change. There is no run queue, blocked
//! state, yield, lock or heap use while the timer is armed: heap and
//! Buddy are touched only at setup/teardown with IF=0 (KH-02 is
//! KS-01b).

/// Script workers in the fixed rotation.
pub const WORKERS: u32 = 4;
/// Worker capacity including never-run capacity workers.
pub const CAPACITY: u32 = 8;
/// Quantum in ticks: every claimed tick preempts (or is solo/stop).
pub const QUANTUM_TICKS: u64 = 1;
/// Minimum preemptions each script worker must observe before exit.
pub const MIN_PREEMPTIONS: u64 = 4;
/// Exact work units each script worker completes before exit.
/// Sized so work itself spans many quanta: at 60_000 each worker
/// observed exactly MIN_PREEMPTIONS preemptions (zero margin, and
/// the last worker could exit short through the solo safeguard);
/// 6_000_000 gives roughly twenty-six preemptions per worker and
/// about 105 ticks in QEMU, far below TICK_CAP.
pub const WORK_UNITS: u64 = 6_000_000;
/// Tick cap: the handler stops the timer and aborts at this tick.
pub const TICK_CAP: u64 = 512;
/// Boot context id.
pub const BOOT_ID: u32 = 0;

/// Scheduler lifecycle states; discriminants mirror `thread.rs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum SchedState {
    New = 0,
    Ready = 1,
    Running = 2,
    Exited = 3,
    Reaped = 4,
    Retained = 5,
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
    NoRunnable,
}

/// Classification of one claimed tick. Every tick is exactly one of
/// these, so `ticks == preemptions + solo_ticks + stop_ticks`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickAction {
    Preempt { from: u32, to: u32 },
    Solo { id: u32 },
    Stop { id: u32 },
}

/// Fixed-rotation scheduler table: boot context plus up to
/// [`CAPACITY`] workers, of which the first [`WORKERS`] run.
/// Exactly one context is Running; boot runs only before the first
/// dispatch, between a worker exit and the next dispatch, and after
/// the last exit or a tick-cap abort.
#[derive(Clone, Debug)]
pub struct SchedTable {
    states: [SchedState; CAPACITY as usize + 1],
    preemptions: [u64; CAPACITY as usize + 1],
    runs: [u64; CAPACITY as usize + 1],
    created: usize,
    current: u32,
    cursor: u32,
    switches: u64,
    preempt_total: u64,
    solo_ticks: u64,
    stop_ticks: u64,
    exits: u64,
    boot_dispatches: u64,
    first_runs: u64,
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
            preemptions: [0; CAPACITY as usize + 1],
            runs: [0; CAPACITY as usize + 1],
            created: 0,
            current: BOOT_ID,
            cursor: BOOT_ID,
            switches: 0,
            preempt_total: 0,
            solo_ticks: 0,
            stop_ticks: 0,
            exits: 0,
            boot_dispatches: 0,
            first_runs: 0,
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

    pub fn preempt_total(&self) -> u64 {
        self.preempt_total
    }

    pub fn solo_ticks(&self) -> u64 {
        self.solo_ticks
    }

    pub fn stop_ticks(&self) -> u64 {
        self.stop_ticks
    }

    pub fn exits(&self) -> u64 {
        self.exits
    }

    pub fn boot_dispatches(&self) -> u64 {
        self.boot_dispatches
    }

    pub fn first_runs(&self) -> u64 {
        self.first_runs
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

    pub fn run_count(&self, id: u32) -> u64 {
        self.runs.get(id as usize).copied().unwrap_or(0)
    }

    /// Script workers that can still run (New, Ready or Running).
    pub fn runnable_count(&self) -> u32 {
        (1..=WORKERS)
            .filter(|&id| {
                matches!(
                    self.states[id as usize],
                    SchedState::New | SchedState::Ready | SchedState::Running
                )
            })
            .count() as u32
    }

    pub fn all_script_exited(&self) -> bool {
        (1..=WORKERS).all(|id| self.states[id as usize] == SchedState::Exited)
    }

    pub fn all_reaped(&self) -> bool {
        (1..=self.created).all(|id| self.states[id] == SchedState::Reaped)
    }

    /// Next script worker in fixed rotation after `from` that is New
    /// or Ready, skipping Exited workers. `from` may be boot (0).
    fn next_runnable_after(&self, from: u32) -> Option<u32> {
        (1..=WORKERS).find_map(|step| {
            let id = (from + step - 1) % WORKERS + 1;
            matches!(
                self.states[id as usize],
                SchedState::New | SchedState::Ready
            )
            .then_some(id)
        })
    }

    pub fn create(&mut self) -> Result<u32, SchedError> {
        if self.created >= CAPACITY as usize {
            return Err(SchedError::Capacity);
        }
        self.created += 1;
        let id = self.created as u32;
        self.states[id as usize] = SchedState::New;
        Ok(id)
    }

    /// Boot dispatches the next script worker in rotation. Used for
    /// the first worker and after each exit; counted separately from
    /// preemptions so the switch identity stays exact.
    pub fn boot_dispatch(&mut self) -> Result<u32, SchedError> {
        if self.current != BOOT_ID {
            return Err(SchedError::IllegalTransition);
        }
        let id = self
            .next_runnable_after(self.cursor)
            .ok_or(SchedError::NoRunnable)?;
        if self.states[id as usize] == SchedState::New {
            self.first_runs += 1;
        }
        self.states[BOOT_ID as usize] = SchedState::Ready;
        self.states[id as usize] = SchedState::Running;
        self.current = id;
        self.cursor = id;
        self.runs[id as usize] += 1;
        self.boot_dispatches += 1;
        self.switches += 1;
        Ok(id)
    }

    /// One claimed tick (quantum 1) against the Running worker:
    /// preempt to the next worker in rotation, or classify solo
    /// when it is the only runnable script worker left.
    pub fn on_tick(&mut self) -> Result<TickAction, SchedError> {
        let from = self.current;
        if from == BOOT_ID || self.states[from as usize] != SchedState::Running {
            return Err(SchedError::IllegalTransition);
        }
        if self.runnable_count() == 1 {
            self.solo_ticks += 1;
            return Ok(TickAction::Solo { id: from });
        }
        let to = self
            .next_runnable_after(from)
            .ok_or(SchedError::NoRunnable)?;
        if self.states[to as usize] == SchedState::New {
            self.first_runs += 1;
        }
        self.states[from as usize] = SchedState::Ready;
        self.states[to as usize] = SchedState::Running;
        self.current = to;
        self.cursor = to;
        self.preemptions[from as usize] += 1;
        self.preempt_total += 1;
        self.runs[to as usize] += 1;
        self.switches += 1;
        Ok(TickAction::Preempt { from, to })
    }

    /// Tick-cap stop tick: the Running worker is retained and boot
    /// regains control to report the classed failure. Counted as a
    /// stop tick and one switch, never as a preemption.
    pub fn on_stop_tick(&mut self) -> Result<TickAction, SchedError> {
        let id = self.current;
        if id == BOOT_ID || self.states[id as usize] != SchedState::Running {
            return Err(SchedError::IllegalTransition);
        }
        self.states[id as usize] = SchedState::Retained;
        self.states[BOOT_ID as usize] = SchedState::Running;
        self.current = BOOT_ID;
        self.cursor = id;
        self.stop_ticks += 1;
        self.switches += 1;
        Ok(TickAction::Stop { id })
    }

    /// Running worker exits to boot; never resumed. The one
    /// cooperative switch in KS-01a, counted as an exit.
    pub fn exit_current(&mut self, id: u32) -> Result<(), SchedError> {
        if id == BOOT_ID
            || self.current != id
            || self.states.get(id as usize) != Some(&SchedState::Running)
        {
            return Err(SchedError::IllegalTransition);
        }
        self.states[id as usize] = SchedState::Exited;
        self.states[BOOT_ID as usize] = SchedState::Running;
        self.current = BOOT_ID;
        self.cursor = id;
        self.exits += 1;
        self.switches += 1;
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
        SchedError, SchedState, SchedTable, TickAction, BOOT_ID, CAPACITY, MIN_PREEMPTIONS,
        WORKERS, WORK_UNITS,
    };
    use crate::arch;
    use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
    use crate::arch::x86_64::paging_inspect::PageTableInspector;
    use crate::arch::x86_64::serial;
    use crate::memory::heap::KernelHeap;
    use crate::memory::{
        BuddyFreeBlockSlot, BuddyZoneClass, ClaimedBuddyZoneManager, FrameSize, MemoryRegion,
        MemoryRegionKind, MemoryRegionSource, MemoryZoneClassPolicy, MemoryZonePlan,
        PhysicalFrameAllocator, PhysicalMemoryDomain, PhysicalMemoryDomainOwner, VirtualAddress,
    };
    use crate::thread::{
        context_switch, initial_frame, sched_trampoline_address, Tcb, ThreadState,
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
    struct SchedMemory([u8; BUFFER_BYTES]);

    // Dedicated profile-only backing for the scheduler Buddy zone:
    // a kernel-image BSS subrange reserved from the normal PMM by
    // the KernelImage reservation, claimed by a separate one-shot
    // owner exactly like the Buddy page-table experiment zone. The
    // APIC mapping lifetime (inside the publication transaction)
    // does not overlap the final Buddy manager that KT-01 used, so
    // KS-01a claims its arena and stacks from this zone instead;
    // allocation, return and accounting equality are the same
    // Buddy operations. Compiled out of every other profile.
    #[used]
    #[link_section = ".bss.zyros_kernel_sched"]
    static mut SCHED_MEMORY: SchedMemory = SchedMemory([0; BUFFER_BYTES]);

    static SCHED_DOMAIN_OWNER: PhysicalMemoryDomainOwner = PhysicalMemoryDomainOwner::new();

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
    // SAFETY: single BSP; exactly one context runs at a time (worker,
    // handler/schedule with IF clear, or boot), so every access is
    // serialized by the switch discipline itself.
    unsafe impl<T> Sync for SyncCell<T> {}

    static TABLE: SyncCell<SchedTable> = SyncCell(UnsafeCell::new(SchedTable::new()));
    static BOOT_TCB: SyncCell<Tcb> = SyncCell(UnsafeCell::new(Tcb::new(BOOT_ID)));
    static TCB_PTRS: SyncCell<[u64; CAPACITY as usize]> =
        SyncCell(UnsafeCell::new([0; CAPACITY as usize]));
    static CURRENT_TCB: AtomicU64 = AtomicU64::new(0);
    static ABORT: AtomicU32 = AtomicU32::new(0);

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

    /// Retained classed failure: log the snapshot, halt with IF
    /// clear, return nothing. Callable from worker, handler or boot
    /// context; the serial write is failure-only.
    fn fail(class: &str, detail: u64) -> ! {
        // SAFETY: clearing IF is always safe.
        unsafe {
            core::arch::asm!("cli", options(nomem, nostack));
        }
        let table = table();
        let (current, switches, preemptions, solo, exits) = (
            table.current(),
            table.switches(),
            table.preempt_total(),
            table.solo_ticks(),
            table.exits(),
        );
        table.retain_all();
        serial::write_str("[SCHED-FAIL] class=");
        serial::write_str(class);
        serial::write_str(" detail=");
        serial::write_dec_u64(detail);
        serial::write_str(" current=");
        serial::write_dec_u64(current as u64);
        serial::write_str(" switches=");
        serial::write_dec_u64(switches);
        serial::write_str(" preemptions=");
        serial::write_dec_u64(preemptions);
        serial::write_str(" solo_ticks=");
        serial::write_dec_u64(solo);
        serial::write_str(" exits=");
        serial::write_dec_u64(exits);
        serial::write_str(" retained=1\r\n");
        debugcon_write_str("[DEBUG] ZYROS_KERNEL_SCHED_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    /// Verify the dedicated backing buffer is physically contiguous,
    /// supervisor-writable through both its kernel alias and the
    /// HHDM, and return its physical base. Called by the APIC
    /// transaction adapter, which owns the page-table inspector.
    pub fn verify_buffer(active: &PageTableInspector<'_>, hhdm_offset: u64) -> Option<u64> {
        // SAFETY: only the raw address is obtained; no reference to
        // the mutable static is created.
        let virtual_base = unsafe { core::ptr::addr_of!(SCHED_MEMORY.0) as u64 };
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
        // owned Buddy order-2 claim whose HHDM coverage was verified
        // by verify_buffer; exactly one context accesses it at a time.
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
        // except the outgoing worker in schedule, which is suspended
        // in its IRQ frame with IF clear.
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

    /// Schedule one claimed tick after the handler's EOI. Returns
    /// true to resume through the IRQ exit path (`iretq`); a switch
    /// to another worker returns here only when this worker is
    /// dispatched again. `stop` is the tick-cap tick: abort and
    /// switch to boot, which reports the retained failure.
    pub fn on_tick(stop: bool) -> bool {
        if stop {
            ABORT.store(1, Ordering::SeqCst);
            match table().on_stop_tick() {
                Ok(TickAction::Stop { id }) => {
                    let tcb = tcb_ptr(id);
                    // SAFETY: outgoing worker TCB; boot saved_rsp
                    // names the boot dispatch switch call. IF clear.
                    unsafe {
                        (*tcb).state = SchedState::Retained.as_u32();
                        CURRENT_TCB.store(boot_tcb() as u64, Ordering::Relaxed);
                        context_switch(
                            core::ptr::addr_of_mut!((*tcb).saved_rsp),
                            (*boot_tcb()).saved_rsp,
                        );
                    }
                    fail("state", id as u64);
                }
                _ => return false,
            }
        }
        match table().on_tick() {
            Ok(TickAction::Solo { .. }) => true,
            Ok(TickAction::Preempt { from, to }) => {
                let from_tcb = tcb_ptr(from);
                let to_tcb = tcb_ptr(to);
                check_worker_tcb(to);
                // SAFETY: both TCBs exclusively owned; outgoing is
                // suspended in its IRQ frame, incoming is Ready/New
                // with a valid saved_rsp. IF clear throughout.
                unsafe {
                    if from_tcb.is_null() || !(*from_tcb).canary_intact() {
                        fail("canary", from as u64);
                    }
                    (*from_tcb).state = SchedState::Ready.as_u32();
                    core::ptr::write_volatile(
                        core::ptr::addr_of_mut!((*from_tcb).preempt_count),
                        (*from_tcb).preempt_count + 1,
                    );
                    (*to_tcb).state = SchedState::Running.as_u32();
                    (*to_tcb).run_count += 1;
                    CURRENT_TCB.store(to_tcb as u64, Ordering::Relaxed);
                    context_switch(
                        core::ptr::addr_of_mut!((*from_tcb).saved_rsp),
                        (*to_tcb).saved_rsp,
                    );
                }
                // Resumed by a later preemption or boot dispatch.
                if current_tcb() != from_tcb || table().current() != from {
                    fail("state", from as u64);
                }
                true
            }
            Ok(TickAction::Stop { .. }) => false,
            Err(SchedError::NoRunnable) => fail("no-runnable", table().current() as u64),
            Err(_) => false,
        }
    }

    /// Final handoff from a worker to boot; never returns. Called
    /// by the sched trampoline with IF already clear.
    #[no_mangle]
    extern "C" fn zyros_sched_thread_exit(tcb: *mut Tcb, result: u64) -> ! {
        // SAFETY: clearing IF is always safe; the trampoline
        // already cleared it before this call.
        unsafe {
            core::arch::asm!("cli", options(nomem, nostack));
        }
        // SAFETY: the trampoline passes this worker's TCB pointer
        // from its fabricated initial frame.
        let id = unsafe { (*tcb).id };
        if id == BOOT_ID || id > WORKERS || unsafe { !(*tcb).canary_intact() } {
            fail("canary", id as u64);
        }
        if table().exit_current(id).is_err() {
            fail("state", id as u64);
        }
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

    /// Scripted worker body: fixed countable work with per-thread
    /// stack pattern verification, then spin until preempted at
    /// least MIN_PREEMPTIONS times (or solo, which accounting then
    /// judges). Runs with IF=1; never logs, allocates or locks.
    extern "C" fn worker_entry(arg: u64) -> u64 {
        let id = arg;
        let tcb = current_tcb();
        let seed = 0x5a59_524f_5343_4800u64 ^ (id << 8) ^ id;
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
        while work < WORK_UNITS {
            for _ in 0..256 {
                mix = mix.rotate_left(7) ^ work.wrapping_mul(0x2545_f491_4f6c_dd1d);
                mix ^= mix >> 29;
                work += 1;
                if work >= WORK_UNITS {
                    break;
                }
            }
            core::hint::black_box(&pattern);
            if !verify(&pattern) {
                // SAFETY: current worker TCB.
                unsafe { (*tcb).pattern_errors += 1 };
                return 0;
            }
            // SAFETY: current worker TCB; boot reads work_count
            // only after exit.
            unsafe {
                core::ptr::write_volatile(core::ptr::addr_of_mut!((*tcb).work_count), work);
            }
            if ABORT.load(Ordering::Relaxed) != 0 {
                return 0;
            }
        }
        loop {
            core::hint::black_box(&pattern);
            if !verify(&pattern) {
                // SAFETY: current worker TCB.
                unsafe { (*tcb).pattern_errors += 1 };
                return 0;
            }
            // SAFETY: schedule writes preempt_count with IF clear
            // while this worker is suspended; volatile read here.
            let preemptions =
                unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*tcb).preempt_count)) };
            if preemptions >= MIN_PREEMPTIONS || table().runnable_count() <= 1 {
                break;
            }
            if ABORT.load(Ordering::Relaxed) != 0 {
                return 0;
            }
            core::hint::spin_loop();
        }
        core::hint::black_box(mix);
        (id << 32) | WORK_UNITS
    }

    /// Engine evidence returned to the APIC probe for identity
    /// checks and the RESULT record.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct EngineSnapshot {
        pub switches: u64,
        pub preemptions: u64,
        pub solo_ticks: u64,
        pub stop_ticks: u64,
        pub exits: u64,
        pub boot_dispatches: u64,
        pub first_runs: u64,
        pub current: u64,
        pub work_total: u64,
        pub preempt_min: u64,
        pub preempt_max: u64,
        pub preempts: [u64; WORKERS as usize],
        pub preempt_sum: u64,
        pub run_sum: u64,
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
        heap: crate::memory::heap::HeapAccounting,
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
            solo_ticks: table.solo_ticks(),
            stop_ticks: table.stop_ticks(),
            exits: table.exits(),
            boot_dispatches: table.boot_dispatches(),
            first_runs: table.first_runs(),
            current: table.current() as u64,
            work_total: sums.0,
            results_sum: sums.1,
            pattern_errors: sums.2,
            capacity_rejected: capacity_rejected as u64,
            misuse_rejected: misuse_rejected as u64,
            heap_allocs: heap.allocations,
            heap_frees: heap.frees,
            heap_live_blocks: heap.live_blocks,
            heap_live_bytes: heap.live_bytes,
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
            snap.run_sum += table.run_count(id);
        }
        snap
    }

    /// Run the KS-01a experiment. Setup (Buddy zone, heap, workers)
    /// happens with IF clear before `arm_timer` stages, loads and
    /// unmasks the periodic timer; boot then dispatches workers
    /// until all exit or the tick cap aborts; `close_timer` stops,
    /// masks and restores the timer and checks APIC baseline
    /// equality; teardown returns every claim. A false callback
    /// retains all resources and returns the snapshot for the
    /// probe's classed failure report. Engine-internal mismatches
    /// halt retained directly with a `[SCHED-FAIL]` record.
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
        // SAFETY: the source describes only the aligned subrange of
        // the dedicated BSS buffer verified by verify_buffer; the
        // KernelImage reservation excludes it from the normal PMM
        // and the one-shot owner excludes a second claim.
        let domain =
            match unsafe { PhysicalMemoryDomain::claim_exclusive(&SCHED_DOMAIN_OWNER, source) } {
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
        // verified, IF clear. Dropped before the claim is returned.
        let arena =
            unsafe { core::slice::from_raw_parts_mut(arena_virtual as *mut u8, ARENA_BYTES) };
        arena.fill(0);
        let mut heap = KernelHeap::new(arena);

        // Create workers up to capacity: TCB from the heap for all,
        // a painted Buddy stack for each script worker. Capacity
        // workers never run and are reaped from New.
        let mut tcb_offsets = [0usize; CAPACITY as usize];
        let mut stack_allocations: [Option<_>; WORKERS as usize] = [None, None, None, None];
        for slot in 0..CAPACITY as usize {
            let id = match table().create() {
                Ok(id) => id,
                Err(_) => fail("capacity", slot as u64),
            };
            let offset = match heap.allocate(256, 16) {
                Ok(offset) => offset,
                Err(error) => fail("tcb-alloc", error as u64),
            };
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
                    sched_trampoline_address(),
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
        // Misuse before arming: tick and exit with no Running
        // worker must reject without state change.
        let misuse_rejected = table().on_tick().is_err()
            && table().on_stop_tick().is_err()
            && table().exit_current(1).is_err()
            && table().switches() == 0;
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
                heap.accounting(),
                buddy_free_before,
                buddy_free_before,
                baseline.allocated_frames(),
                0,
                0,
            );
        }

        // Boot dispatch loop: dispatch the next worker in rotation,
        // regain control on its exit (or the tick-cap abort), repeat
        // until every script worker has exited. Preemption between
        // dispatches is entirely tick-driven.
        loop {
            if ABORT.load(Ordering::Relaxed) != 0 || table().all_script_exited() {
                break;
            }
            let id = match table().boot_dispatch() {
                Ok(id) => id,
                Err(_) => fail("no-runnable", table().current() as u64),
            };
            check_worker_tcb(id);
            let tcb = tcb_ptr(id);
            // SAFETY: heap TCB, worker Ready/New, IF clear in boot;
            // the trampoline or IRQ exit path restores IF=1 only
            // inside worker code.
            unsafe {
                (*tcb).state = SchedState::Running.as_u32();
                (*tcb).run_count += 1;
                CURRENT_TCB.store(tcb as u64, Ordering::Relaxed);
                context_switch(
                    core::ptr::addr_of_mut!((*boot_tcb()).saved_rsp),
                    (*tcb).saved_rsp,
                );
            }
            if ABORT.load(Ordering::Relaxed) != 0 {
                break;
            }
            if current_tcb() != boot_tcb() || table().current() != BOOT_ID {
                fail("state", id as u64 + 100);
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
                heap.accounting(),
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
                    || (*tcb).run_count != (*tcb).preempt_count + 1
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
        if table().exits() != WORKERS as u64
            || table().first_runs() != WORKERS as u64
            || table().switches()
                != table().preempt_total() + table().exits() + table().boot_dispatches()
        {
            fail("accounting", table().switches());
        }

        let sums = capture_sums();

        // Teardown: reap all, free TCBs, return stacks and arena,
        // exact heap-zero and Buddy equality.
        for slot in 0..CAPACITY as usize {
            let id = slot as u32 + 1;
            if table().reap(id).is_err() {
                fail("state", id as u64 + 400);
            }
            if heap.free(tcb_offsets[slot]).is_err() {
                fail("accounting", id as u64 + 100);
            }
        }
        if !table().all_reaped() {
            fail("state", 2);
        }
        let heap_accounting = heap.accounting();
        if heap_accounting.live_blocks != 0
            || heap_accounting.live_bytes != 0
            || heap_accounting.allocations != CAPACITY as u64
            || heap_accounting.frees != CAPACITY as u64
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
        drop(heap);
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
    fn state_discriminants_mirror_thread_tcb() {
        assert_eq!(SchedState::New.as_u32(), 0);
        assert_eq!(SchedState::Ready.as_u32(), 1);
        assert_eq!(SchedState::Running.as_u32(), 2);
        assert_eq!(SchedState::Exited.as_u32(), 3);
        assert_eq!(SchedState::Reaped.as_u32(), 4);
        assert_eq!(SchedState::Retained.as_u32(), 5);
        let mut table = SchedTable::new();
        table.create().unwrap();
        assert!(!table.all_reaped());
        table.retain_all();
        assert!(!table.all_reaped());
    }

    #[test]
    fn capacity_is_bounded_and_fail_closed() {
        let mut table = table_with_workers();
        assert_eq!(table.create(), Err(SchedError::Capacity));
        assert_eq!(table.created(), CAPACITY as usize);
        assert_eq!(table.current(), BOOT_ID);
        assert_eq!(table.switches(), 0);
    }

    #[test]
    fn rotation_order_and_first_runs() {
        let mut table = table_with_workers();
        assert_eq!(table.boot_dispatch(), Ok(1));
        // Quantum 1: every tick rotates 1 -> 2 -> 3 -> 4 -> 1.
        for (from, to) in [(1, 2), (2, 3), (3, 4), (4, 1), (1, 2)] {
            assert_eq!(table.on_tick(), Ok(TickAction::Preempt { from, to }));
            assert_eq!(table.current(), to);
        }
        assert_eq!(table.first_runs(), WORKERS as u64);
        assert_eq!(table.preempt_total(), 5);
        assert_eq!(table.boot_dispatches(), 1);
        assert_eq!(table.switches(), 6);
        assert_eq!(table.preempt_count(1), 2);
        assert_eq!(table.run_count(1), 2);
        assert_eq!(table.run_count(2), 2);
    }

    #[test]
    fn fast_workers_exit_after_min_preemptions() {
        // Work completes instantly; exit waits for MIN_PREEMPTIONS.
        // The last worker must already hold its preemptions when it
        // becomes solo, never spinning for a tick that cannot come.
        let mut table = table_with_workers();
        let mut ticks = 0u64;
        table.boot_dispatch().unwrap();
        loop {
            let current = table.current();
            if current == BOOT_ID {
                if table.all_script_exited() {
                    break;
                }
                table.boot_dispatch().unwrap();
                continue;
            }
            if table.preempt_count(current) >= MIN_PREEMPTIONS {
                table.exit_current(current).unwrap();
                continue;
            }
            assert!(
                table.runnable_count() > 1,
                "solo worker {current} short of preemptions"
            );
            table.on_tick().unwrap();
            ticks += 1;
            assert!(ticks <= TICK_CAP);
        }
        for id in 1..=WORKERS {
            assert!(table.preempt_count(id) >= MIN_PREEMPTIONS);
            assert_eq!(table.run_count(id), table.preempt_count(id) + 1);
            assert_eq!(table.state(id), Some(SchedState::Exited));
        }
        assert_eq!(ticks, table.preempt_total() + table.solo_ticks());
        assert_eq!(table.solo_ticks(), 0);
        assert_eq!(table.exits(), WORKERS as u64);
        assert_eq!(table.boot_dispatches(), WORKERS as u64);
        assert_eq!(table.first_runs(), WORKERS as u64);
        assert_eq!(
            table.switches(),
            table.preempt_total() + table.exits() + table.boot_dispatches()
        );
    }

    #[test]
    fn slow_workers_solo_tail_and_identities() {
        // Deterministic uneven work per run; the tail worker runs
        // solo and its ticks classify solo, never preempting itself.
        let mut table = table_with_workers();
        let mut work = [0u64; WORKERS as usize + 1];
        let mut ticks = 0u64;
        table.boot_dispatch().unwrap();
        loop {
            let current = table.current();
            if current == BOOT_ID {
                if table.all_script_exited() {
                    break;
                }
                table.boot_dispatch().unwrap();
                continue;
            }
            let chunk = 1 + (current as u64 * 7 + table.run_count(current) * 13) % 11;
            work[current as usize] = (work[current as usize] + chunk).min(50);
            if work[current as usize] >= 50
                && (table.preempt_count(current) >= MIN_PREEMPTIONS || table.runnable_count() == 1)
            {
                table.exit_current(current).unwrap();
                continue;
            }
            table.on_tick().unwrap();
            ticks += 1;
            assert!(ticks <= TICK_CAP, "simulation must stay under cap");
        }
        for id in 1..=WORKERS {
            assert_eq!(work[id as usize], 50);
            assert!(table.preempt_count(id) >= MIN_PREEMPTIONS);
            assert_eq!(table.run_count(id), table.preempt_count(id) + 1);
        }
        assert_eq!(
            ticks,
            table.preempt_total() + table.solo_ticks() + table.stop_ticks()
        );
        assert_eq!(
            table.switches(),
            table.preempt_total() + table.exits() + table.boot_dispatches()
        );
    }

    #[test]
    fn solo_tick_does_not_switch() {
        let mut table = table_with_workers();
        table.boot_dispatch().unwrap();
        // Exit workers 2..=4 by rotating to each in turn.
        for _ in 0..3 {
            table.on_tick().unwrap();
            let current = table.current();
            table.exit_current(current).unwrap();
            table.boot_dispatch().unwrap();
        }
        assert_eq!(table.runnable_count(), 1);
        let switches = table.switches();
        let current = table.current();
        assert_eq!(table.on_tick(), Ok(TickAction::Solo { id: current }));
        assert_eq!(table.current(), current);
        assert_eq!(table.switches(), switches);
        assert_eq!(table.solo_ticks(), 1);
    }

    #[test]
    fn stop_tick_retains_and_counts_once() {
        let mut table = table_with_workers();
        table.boot_dispatch().unwrap();
        table.on_tick().unwrap();
        assert_eq!(table.on_stop_tick(), Ok(TickAction::Stop { id: 2 }));
        assert_eq!(table.current(), BOOT_ID);
        assert_eq!(table.state(2), Some(SchedState::Retained));
        assert_eq!(table.stop_ticks(), 1);
        assert_eq!(
            table.switches(),
            table.preempt_total() + table.exits() + table.boot_dispatches() + table.stop_ticks()
        );
        // No further tick is legal against boot.
        assert_eq!(table.on_tick(), Err(SchedError::IllegalTransition));
        assert_eq!(table.on_stop_tick(), Err(SchedError::IllegalTransition));
    }

    #[test]
    fn illegal_transitions_change_nothing() {
        let mut table = table_with_workers();
        assert_eq!(table.on_tick(), Err(SchedError::IllegalTransition));
        assert_eq!(table.exit_current(1), Err(SchedError::IllegalTransition));
        assert_eq!(table.reap(99), Err(SchedError::UnknownThread));
        assert_eq!(table.switches(), 0);

        table.boot_dispatch().unwrap();
        // Dispatch while a worker runs, exit the wrong worker,
        // reap the running worker: all rejected.
        assert_eq!(table.boot_dispatch(), Err(SchedError::IllegalTransition));
        assert_eq!(table.exit_current(2), Err(SchedError::IllegalTransition));
        assert_eq!(table.reap(1), Err(SchedError::IllegalTransition));
        assert_eq!(table.current(), 1);

        table.exit_current(1).unwrap();
        // Double exit and dispatching past the exited worker.
        assert_eq!(table.exit_current(1), Err(SchedError::IllegalTransition));
        assert_eq!(table.boot_dispatch(), Ok(2));
        table.exit_current(2).unwrap();
        table.reap(1).unwrap();
        table.reap(2).unwrap();
        assert_eq!(table.reap(1), Err(SchedError::IllegalTransition));
        // Capacity workers reap from New once boot is current.
        for id in 5..=CAPACITY {
            table.reap(id).unwrap();
        }
    }

    #[test]
    fn retain_all_is_terminal() {
        let mut table = table_with_workers();
        table.boot_dispatch().unwrap();
        table.retain_all();
        assert_eq!(table.state(1), Some(SchedState::Retained));
        assert_eq!(table.on_tick(), Err(SchedError::IllegalTransition));
        assert_eq!(table.boot_dispatch(), Err(SchedError::NoRunnable));
        assert_eq!(table.reap(1), Err(SchedError::IllegalTransition));
    }

    #[test]
    fn ownership_cycles_and_cap_closure() {
        let mut owner = TickOwnership::new();
        assert!(owner.entry(0x40).is_none());
        assert_eq!(owner.state, OwnerState::Retained);

        let mut owner = TickOwnership::new();
        assert!(owner.arm().is_some());
        assert!(owner.eoi().is_none(), "EOI without entry retains");

        let mut owner = TickOwnership::new();
        assert!(owner.arm().is_some());
        assert!(owner.entry(0x41).is_none(), "wrong vector retains");
        assert_eq!(owner.ticks, 0);

        let mut owner = TickOwnership::new();
        assert!(owner.arm().is_some());
        assert!(owner.entry(0x40).is_some());
        assert!(owner.entry(0x40).is_none(), "duplicate entry retains");
        assert_eq!((owner.ticks, owner.eois), (1, 0));

        let mut owner = TickOwnership::new();
        assert!(owner.arm().is_some());
        assert!(owner.entry(0x40).is_some());
        assert!(owner.eoi().is_some());
        assert!(owner.eoi().is_none(), "double EOI retains");

        // Normal closure before the cap, spurious blocks it.
        let mut owner = TickOwnership::new();
        assert!(owner.arm().is_some());
        for _ in 0..20 {
            assert!(owner.entry(0x40).is_some());
            assert!(owner.eoi().is_some());
            assert!(owner.cycle().is_some());
        }
        assert!(owner.close().is_some());
        assert_eq!(owner.state, OwnerState::Closed);
        assert!(owner.entry(0x40).is_none(), "entry after Closed retains");

        let mut owner = TickOwnership::new();
        assert!(owner.arm().is_some());
        assert!(owner.spurious_entry(0xff).is_some());
        assert_eq!(owner.eois, 0, "spurious never acknowledges");
        assert!(owner.entry(0x40).is_some());
        assert!(owner.eoi().is_some());
        assert!(owner.cycle().is_some());
        assert!(owner.close().is_none(), "spurious blocks closure");

        // Cap closure: exactly TICK_CAP entry/EOI cycles.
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
