// SPDX-License-Identifier: MIT OR Apache-2.0
//! UM-02a process abstraction + syscall ABI v0 proof (ADR-081).
//!
//! Isolated `user-process` profile only. After the read-only
//! 21-blocker readiness audit (mask exactly the production NO-GO
//! blocker, 4-level paging), three processes run cooperatively at
//! CPL3 with IF=0, each under its own root at the same user window
//! VA: A (pid 1) uses the candidate root extended with 7 user
//! leaves (code RX, data RW/NX, 4-page stack RW/NX, A-only extra
//! data page) plus one guard; B (pid 2) and C (pid 3) use cloned
//! roots whose kernel half (PML4[256..512]) is copied byte-exact
//! from the candidate and whose user branch is built profile-locally
//! (6 user leaves + guard; the extra VA is present-but-supervisor
//! so B's cross-process probe faults with error 5). The dispatcher
//! in boot context picks Ready processes in cyclic pid order, loads
//! the process CR3 on every dispatch, and restores the saved user
//! frame; every syscall/fault returns to the dispatcher through the
//! handler, which authorizes conjunctively against the running PCB,
//! saves the resume frame and transitions state. A exercises
//! yield/write/getpid, the `-EFAULT`/`-ENOSYS` error paths and
//! exits 42; B probes A's extra page and is killed; C writes its
//! RX code page (W^X) and is killed; survivors keep dispatching
//! after each kill. Teardown restores the old root, CR4, gate,
//! descriptors, rsp0, candidate additions and frame accounting
//! exactly. Production activation remains NO-GO; no preemption of
//! CPL3 code is claimed (UM-02b).

#[cfg(any(
    feature = "qemu-cr3-rollback-test",
    feature = "qemu-kernel-heap-test",
    feature = "qemu-kernel-threads-test",
    feature = "qemu-kernel-sched-test",
    feature = "qemu-kernel-sched-policy-test",
    feature = "qemu-lapic-periodic-test",
    feature = "qemu-lapic-delivery-test",
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test",
    feature = "qemu-user-mode-test",
))]
compile_error!(
    "user-process profile is isolated from rollback/heap/thread/sched/timer/cr3/user-mode profiles"
);

#[cfg(all(feature = "qemu-user-preempt-test", feature = "qemu-user-process-test"))]
compile_error!("user-preempt profile is isolated from the cooperative user-process profile");

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicUsize, Ordering};

use super::debugcon_write_str;
use crate::arch;
use crate::arch::x86_64::{
    activation::{self, PagingCpuState},
    descriptor_tables, exceptions,
    paging_build::DetachedPageTable,
    paging_inspect::PageTableInspector,
    serial,
};
use crate::boot::orchestrator::activation_readiness::ActivationReadinessPhaseEvidence;
use crate::memory::{
    MemoryRegionSource, PageMapping, PagePermissions, PageSize, PhysicalAddress, PhysicalFrame,
    PhysicalFrameAllocator, VirtualAddress,
};
use crate::process::{
    authorize_event, checksum_fnv1a64, is_authorized_kill, is_authorized_production_kill,
    leaf_is_writable_user, process_magic, validate_write_range, write_page_span, Expectations,
    PreemptSnapshot, ProcessState, ProcessTable, UserEvent, UserFrame, WriteRangeError, CODE_VA,
    DATA_VA, EFAULT, EINVAL, ENOSYS, EXPECTED_BLOCKER_MASK, EXPECTED_EXIT_CODE, EXTRA_VA, GUARD_VA,
    PREEMPT_MIN, QUANTUM_TICKS, SLEEP_MAX_TICKS, STACK_BASE, STACK_TOP, SYS_EXIT, SYS_GETPID,
    SYS_SLEEP, SYS_WRITE, SYS_YIELD, WINDOW_END,
};

const PAGE_BYTES: u64 = 4096;
#[cfg(feature = "qemu-user-preempt-test")]
const PREFIX: &str = "[UPRE-";
#[cfg(not(feature = "qemu-user-preempt-test"))]
const PREFIX: &str = "[UPROC-";
const ENTRY_STACK_BYTES: usize = 16 * 1024;
const ENTRY_FILL: u8 = 0x5a;
const STACK_FILL: u8 = 0xa5;
const CANARY: u64 = 0x5a5a_a5a5_c3c3_3c3c;
const ADDR_MASK: u64 = 0x000f_ffff_ffff_f000;
const NX: u64 = 1 << 63;
/// Frames claimed in total: A 7 leaves + B 10 + C 10.
const FRAMES_CLAIMED: u64 = 27;
/// Exact scripted totals (see host-model replay test).
const EXPECTED_DISPATCHES: u64 = 37;
const EXPECTED_YIELDS: u64 = 26;
const EXPECTED_SYSCALLS: u64 = 35;
/// UM-02b compute iterations per process (C runs a quarter).
const COMPUTE_ITERS: u64 = 24_000_000;

// The window layout is UM-01's, shared verbatim.
const _: () = assert!(CODE_VA == crate::usermode::CODE_VA);
const _: () = assert!(DATA_VA == crate::usermode::DATA_VA);
const _: () = assert!(GUARD_VA == crate::usermode::GUARD_VA);
const _: () = assert!(STACK_TOP == crate::usermode::STACK_TOP);

#[repr(C, align(16))]
struct EntryStack([u8; ENTRY_STACK_BYTES]);

static mut ENTRY_STACK: EntryStack = EntryStack([0; ENTRY_STACK_BYTES]);

/// Boot-context save cells for the entry trampoline. Written before
/// every `iretq`, consumed by the handler's return-to-dispatcher
/// switch. Single BSP, IF=0, one dispatch at a time.
#[no_mangle]
static mut ZYROS_UPROC_BOOT_RSP: u64 = 0;
#[no_mangle]
static mut ZYROS_UPROC_SAVED_SEGS: u64 = 0;
#[no_mangle]
static mut ZYROS_UPROC_SAVED_SS: u64 = 0;

struct HandlerContext {
    table: ProcessTable,
    expect: Expectations,
    hhdm_offset: u64,
    write_ok: u64,
    write_efault: u64,
    write_einval: u64,
    enosys: u64,
    getpid_count: u64,
    user_quantum_ticks: u64,
    user_preempt_ticks: u64,
    user_solo_ticks: u64,
    idle_ticks: u64,
    kernel_ticks: u64,
    idle_entries: u64,
    idle_dispatches: u64,
    sleep_einval: u64,
    /// GATE-02b: production init mode (pid 1, exit 0 clean,
    /// fault kill terminal=kill, solo quantum preempts to the
    /// dispatcher so init is really switched out and back in).
    production: bool,
}

struct SyncCell(UnsafeCell<Option<HandlerContext>>);
// SAFETY: single BSP, IF=0 throughout the profile; the handler runs
// on the same CPU with interrupts clear and never re-enters.
unsafe impl Sync for SyncCell {}

static HANDLER: SyncCell = SyncCell(UnsafeCell::new(None));

fn handler() -> &'static mut HandlerContext {
    // SAFETY: see SyncCell; installed before the first dispatch and
    // removed after teardown, never aliased concurrently.
    unsafe {
        (*HANDLER.0.get())
            .as_mut()
            .expect("uproc handler installed")
    }
}

fn fail(class: &str, detail: u64) -> ! {
    // SAFETY: read-only mode check; handler cell is single-BSP.
    let production = unsafe { (*HANDLER.0.get()).as_ref() }
        .map(|ctx| ctx.production)
        .unwrap_or(false);
    if production {
        serial::write_str("[RT-FAIL] class=");
        serial::write_str(class);
        serial::write_str(" detail=");
        serial::write_dec_u64(detail);
        serial::write_str(" retained=1\r\n");
        debugcon_write_str("[DEBUG] ZYROS_RUNTIME_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    serial::write_str(PREFIX);
    serial::write_str("FAIL] class=");
    serial::write_str(class);
    serial::write_str(" detail=");
    serial::write_dec_u64(detail);
    serial::write_str(" retained=1\r\n");
    #[cfg(feature = "qemu-user-preempt-test")]
    debugcon_write_str("[DEBUG] ZYROS_USER_PREEMPT_FAILED\r\n");
    #[cfg(not(feature = "qemu-user-preempt-test"))]
    debugcon_write_str("[DEBUG] ZYROS_USER_PROCESS_FAILED\r\n");
    arch::x86_64::halt_forever();
}

extern "C" {
    fn zyros_uproc_blob_start();
    fn zyros_uproc_blob_probe();
    fn zyros_uproc_blob_wx();
    fn zyros_uproc_blob_end();
    #[cfg(feature = "qemu-user-preempt-test")]
    fn zyros_upreempt_blob_start();
    #[cfg(feature = "qemu-user-preempt-test")]
    fn zyros_upreempt_blob_probe();
    #[cfg(feature = "qemu-user-preempt-test")]
    fn zyros_upreempt_blob_wx();
    #[cfg(feature = "qemu-user-preempt-test")]
    fn zyros_upreempt_blob_end();
    #[cfg(not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    )))]
    fn zyros_init_blob_start();
    #[cfg(not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    )))]
    fn zyros_init_blob_end();
    fn zyros_uproc_enter(args: *const EnterArgs) -> u64;
    fn zyros_uproc_return_to_dispatcher() -> !;
}

/// Entry trampoline argument block. `UserFrame` field order is the
/// asm layout contract (rip 120, rsp 128, rflags 136, cs 144,
/// ss 152).
#[repr(C)]
struct EnterArgs {
    frame: UserFrame,
    user_cs: u64,
    user_ss: u64,
}

const _: () = assert!(core::mem::offset_of!(EnterArgs, user_cs) == 144);
const _: () = assert!(core::mem::offset_of!(EnterArgs, user_ss) == 152);
const _: () = assert!(core::mem::size_of::<EnterArgs>() == 160);

fn hhdm_read_u64(hhdm_offset: u64, physical: u64, offset: u64) -> u64 {
    // SAFETY: frame is allocator-claimed and HHDM-reachable; the
    // kernel never dereferences a user window VA at CPL0.
    unsafe { core::ptr::read_volatile((hhdm_offset + physical + offset) as *const u64) }
}

fn hhdm_write_u64(hhdm_offset: u64, physical: u64, offset: u64, value: u64) {
    // SAFETY: see hhdm_read_u64.
    unsafe {
        core::ptr::write_volatile((hhdm_offset + physical + offset) as *mut u64, value);
    }
}

/// Walk a 4-level root via HHDM and return the leaf entry for `va`
/// (a large-page entry at PDPT/PD level counts as the leaf).
/// `None` if any level is non-present. Never dereferences `va`.
fn walk_leaf(hhdm_offset: u64, root_phys: u64, va: u64) -> Option<u64> {
    let mut table = root_phys;
    for (level, shift) in [39u32, 30, 21, 12].into_iter().enumerate() {
        let index = (va >> shift) & 0x1ff;
        let entry = hhdm_read_u64(hhdm_offset, table, index * 8);
        if entry & 1 == 0 {
            return None;
        }
        if level == 3 || (level >= 1 && entry & (1 << 7) != 0) {
            return Some(entry);
        }
        table = entry & ADDR_MASK;
    }
    None
}

/// Bounded copyin for `write`: validate range, walk the caller's
/// root for every spanned page (present + U/S + writable + NX, so
/// the RX code page fails), copy via HHDM, checksum, and emit the
/// evidence record. Returns the rax value (bytes or negative
/// error). No user VA is ever dereferenced at CPL0, so there is no
/// copyin #PF path by construction.
fn syscall_write(ctx: &mut HandlerContext, pid: u64, root_phys: u64, ptr: u64, len: u64) -> i64 {
    match validate_write_range(ptr, len) {
        Err(WriteRangeError::Invalid) => {
            ctx.write_einval += 1;
            return -EINVAL;
        }
        Err(WriteRangeError::Fault) => {
            ctx.write_efault += 1;
            return -EFAULT;
        }
        Ok(()) => {}
    }
    let (first_page, last_page) = write_page_span(ptr, len);
    let mut buffer = [0u8; 256];
    let mut copied = 0u64;
    let mut page = first_page;
    loop {
        let entry = match walk_leaf(ctx.hhdm_offset, root_phys, page) {
            Some(entry) if leaf_is_writable_user(entry) => entry,
            _ => {
                ctx.write_efault += 1;
                return -EFAULT;
            }
        };
        let physical = entry & ADDR_MASK;
        let page_offset = if page == first_page { ptr - page } else { 0 };
        let chunk = core::cmp::min(PAGE_BYTES - page_offset, len - copied);
        for index in 0..chunk {
            // SAFETY: leaf audited present/U/S/writable above; the
            // byte is read through HHDM from the leaf's frame.
            buffer[(copied + index) as usize] = unsafe {
                core::ptr::read_volatile(
                    (ctx.hhdm_offset + physical + page_offset + index) as *const u8,
                )
            };
        }
        copied += chunk;
        if page == last_page {
            break;
        }
        page += PAGE_BYTES;
    }
    let checksum = checksum_fnv1a64(&buffer[..len as usize]);
    ctx.write_ok += 1;
    if ctx.production {
        serial::write_str("[RT-INIT-WRITE] pid=");
    } else {
        serial::write_str(PREFIX);
        serial::write_str("WRITE] pid=");
    }
    serial::write_dec_u64(pid);
    serial::write_str(" len=");
    serial::write_dec_u64(len);
    serial::write_str(" checksum=");
    serial::write_hex_u64(checksum);
    serial::write_str("\r\n");
    len as i64
}

/// Exception-dispatcher entry for the syscall gate and CPL3 faults.
/// Authorizes conjunctively against the running PCB, saves the
/// resume frame, transitions state, emits the record, and switches
/// back to the dispatcher; never returns. Any unauthorized user
/// event is a classed retained halt, never a silent kill.
pub(crate) fn dispatch_user_event(event: UserEvent) {
    // SAFETY: handler installed before the first dispatch; see
    // SyncCell. Absent handler falls through to the dispatcher's
    // non-returning diagnostic halt.
    let ctx = match unsafe { (*HANDLER.0.get()).as_mut() } {
        Some(ctx) => ctx,
        None => return,
    };
    let pid = match ctx.table.running_pid() {
        Some(pid) => pid,
        None => fail("auth", event.vector),
    };
    let root_phys = ctx.table.pcb(pid).expect("running pcb").root_phys;
    if !authorize_event(&event, &ctx.expect, root_phys) {
        fail("auth", event.vector);
    }
    let mut frame = event.frame;
    if event.vector == crate::process::SYSCALL_VECTOR {
        match frame.rax {
            SYS_EXIT => {
                let code = frame.rdi;
                if ctx.production {
                    if pid != 1 {
                        fail("exit", code);
                    }
                } else if pid != 1 || code != EXPECTED_EXIT_CODE {
                    fail("exit", code);
                }
                if ctx.table.syscall_exit(pid, frame, code).is_err() {
                    fail("state", pid);
                }
                let counters = ctx.table.pcb(pid).expect("exited pcb").counters;
                if ctx.production {
                    serial::write_str("[RT-INIT-EXIT] pid=");
                    serial::write_dec_u64(pid);
                    serial::write_str(" code=");
                    serial::write_dec_u64(code);
                    serial::write_str(" dispatches=");
                    serial::write_dec_u64(counters.dispatches);
                    serial::write_str(" syscalls=");
                    serial::write_dec_u64(counters.syscalls);
                    serial::write_str(" yields=");
                    serial::write_dec_u64(counters.yields);
                    serial::write_str(if code == 0 {
                        " terminal=clean\r\n"
                    } else {
                        " terminal=fail\r\n"
                    });
                    // SAFETY: dispatcher continuation saved by the
                    // entry trampoline; init is terminal, never
                    // resumed. Kernel stays alive (no restart).
                    unsafe { zyros_uproc_return_to_dispatcher() }
                }
                serial::write_str(PREFIX);
                serial::write_str("EXIT] pid=");
                serial::write_dec_u64(pid);
                serial::write_str(" code=");
                serial::write_dec_u64(code);
                serial::write_str(" dispatches=");
                serial::write_dec_u64(counters.dispatches);
                serial::write_str(" syscalls=");
                serial::write_dec_u64(counters.syscalls);
                serial::write_str(" yields=");
                serial::write_dec_u64(counters.yields);
                serial::write_str("\r\n");
            }
            SYS_WRITE => {
                let result = syscall_write(ctx, pid, root_phys, frame.rdi, frame.rsi);
                frame.rax = result as u64;
                if ctx.table.syscall_resume(pid, frame, true).is_err() {
                    fail("state", pid);
                }
            }
            SYS_YIELD => {
                frame.rax = 0;
                if ctx.table.syscall_yield(pid, frame).is_err() {
                    fail("state", pid);
                }
            }
            SYS_GETPID => {
                ctx.getpid_count += 1;
                frame.rax = pid;
                if ctx.table.syscall_resume(pid, frame, false).is_err() {
                    fail("state", pid);
                }
            }
            #[cfg(any(
                feature = "qemu-user-preempt-test",
                not(any(
                    feature = "qemu-buddy-page-table-test",
                    feature = "qemu-irq-entry-test",
                    feature = "qemu-pm-clock-test"
                ))
            ))]
            SYS_SLEEP => {
                let ticks = frame.rdi;
                if ticks == 0 || ticks > SLEEP_MAX_TICKS {
                    ctx.sleep_einval += 1;
                    frame.rax = (-EINVAL) as u64;
                    if ctx.table.syscall_resume(pid, frame, false).is_err() {
                        fail("state", pid);
                    }
                } else {
                    frame.rax = 0;
                    let now = u64::from(crate::arch::x86_64::exceptions::userpreempt::tick_cell());
                    if ctx.table.syscall_sleep(pid, frame, now, ticks).is_err() {
                        fail("state", pid);
                    }
                }
            }
            _ => {
                ctx.enosys += 1;
                frame.rax = (-ENOSYS) as u64;
                if ctx.table.syscall_resume(pid, frame, false).is_err() {
                    fail("state", pid);
                }
            }
        }
    } else if ctx.production && is_authorized_production_kill(&event, pid) {
        if ctx.table.kill_fault(pid, frame).is_err() {
            fail("state", pid);
        }
        let counters = ctx.table.pcb(pid).expect("killed pcb").counters;
        serial::write_str("[RT-INIT-KILL] pid=");
        serial::write_dec_u64(pid);
        serial::write_str(" vector=");
        serial::write_dec_u64(event.vector);
        serial::write_str(" error=");
        serial::write_dec_u64(event.error_code);
        serial::write_str(" cr2=");
        serial::write_hex_u64(event.cr2);
        serial::write_str(" rip=");
        serial::write_hex_u64(event.frame.rip);
        serial::write_str(" dispatches=");
        serial::write_dec_u64(counters.dispatches);
        serial::write_str(" syscalls=");
        serial::write_dec_u64(counters.syscalls);
        serial::write_str(" resumed=0 terminal=kill\r\n");
    } else if is_authorized_kill(&event, &ctx.expect, pid) {
        if ctx.table.kill_fault(pid, frame).is_err() {
            fail("state", pid);
        }
        let counters = ctx.table.pcb(pid).expect("killed pcb").counters;
        serial::write_str(PREFIX);
        serial::write_str("KILL] pid=");
        serial::write_dec_u64(pid);
        serial::write_str(" vector=14 error=");
        serial::write_dec_u64(event.error_code);
        serial::write_str(" cr2=");
        serial::write_hex_u64(event.cr2);
        serial::write_str(" rip=");
        serial::write_hex_u64(event.frame.rip);
        serial::write_str(" dispatches=");
        serial::write_dec_u64(counters.dispatches);
        serial::write_str(" syscalls=");
        serial::write_dec_u64(counters.syscalls);
        serial::write_str(" yields=");
        serial::write_dec_u64(counters.yields);
        serial::write_str(" resumed=0\r\n");
    } else {
        fail("fault", event.cr2);
    }
    // SAFETY: dispatcher rsp/callee-saved saved by the entry
    // trampoline for this dispatch; the user context is either
    // saved in its PCB (resumable) or terminal (never resumed).
    unsafe { zyros_uproc_return_to_dispatcher() }
}

/// UM-02b tick classification, called after exactly one EOI.
/// Wake-before-decision, then exactly one class. Returns true to
/// resume the interrupted frame via iretq (quantum/solo/idle/
/// kernel); preemption saves the frame and switches to the
/// dispatcher, never returning. Kernel code is never preempted:
/// a CPL0 non-idle tick only counts (asserted zero at RESULT).
#[cfg(any(
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
pub(crate) fn dispatch_timer_event(event: UserEvent, now: u64, stop: bool) -> bool {
    let ctx = match unsafe { (*HANDLER.0.get()).as_mut() } {
        Some(ctx) => ctx,
        None => return false,
    };
    crate::arch::x86_64::exceptions::userpreempt::clear_need_resched();
    if stop {
        fail("tick-cap", now);
    }
    // Wake due sleepers first, pid order, exactly once.
    ctx.table.wake_due(now);
    if event.cs & 0x3 != 0x3 {
        if ctx.table.running_pid().is_none() {
            ctx.idle_ticks += 1;
        } else {
            ctx.kernel_ticks += 1;
        }
        return true;
    }
    let pid = match ctx.table.running_pid() {
        Some(pid) => pid,
        None => {
            ctx.kernel_ticks += 1;
            return true;
        }
    };
    let root_phys = ctx.table.pcb(pid).expect("running pcb").root_phys;
    if !authorize_event(&event, &ctx.expect, root_phys) {
        fail("tick-auth", event.vector);
    }
    let quantum_used = {
        // quantum_used is reset on dispatch; count this tick.
        let pcb = ctx.table.pcb(pid).expect("running pcb");
        pcb.quantum_used + 1
    };
    if quantum_used < QUANTUM_TICKS {
        // Record consumption without a table transition.
        ctx.table.note_quantum_tick(pid);
        ctx.user_quantum_ticks += 1;
        return true;
    }
    if ctx.table.ready_count() == 0 && !ctx.production {
        ctx.table.reset_quantum(pid);
        ctx.user_solo_ticks += 1;
        return true;
    }
    // Production init is solo: quantum expiry still preempts to
    // the dispatcher (frame saved bit-exact, CR3 reloaded on the
    // next dispatch), so init is really switched out and back in
    // at least INIT_MIN_PREEMPTIONS times across its compute.
    // The dispatcher slice runs IF-clear and bounded, so no tick
    // lands in kernel code (kernel_ticks stays 0).
    ctx.user_preempt_ticks += 1;
    if ctx.table.preempt(pid, event.frame).is_err() {
        fail("state", pid);
    }
    // SAFETY: dispatcher continuation saved by entry trampoline;
    // frame saved bit-exact in PCB, EOI already sent.
    unsafe { zyros_uproc_return_to_dispatcher() }
}

pub(super) struct UserProcessInputs<'ctx, 'active_view, 'candidate_view, 'slots, 'allocator, S>
where
    S: MemoryRegionSource + 'ctx,
    'active_view: 'ctx,
    'candidate_view: 'ctx,
    'slots: 'ctx,
    'allocator: 'ctx,
    'allocator: 'slots,
{
    pub(super) frame_allocator: &'ctx mut PhysicalFrameAllocator<'allocator, S>,
    pub(super) handoff_claim_words: &'ctx [AtomicUsize],
    pub(super) cpu_paging_state: PagingCpuState,
    pub(super) readiness: ActivationReadinessPhaseEvidence,
    pub(super) critical_page_table:
        &'ctx mut DetachedPageTable<'candidate_view, 'slots, 'allocator>,
    pub(super) page_table_inspector: &'ctx PageTableInspector<'active_view>,
    pub(super) hhdm_offset: u64,
}

fn claim_frames<'a, S: MemoryRegionSource>(
    allocator: &mut PhysicalFrameAllocator<'a, S>,
    slots: &mut [Option<PhysicalFrame<'a>>],
) {
    for slot in slots.iter_mut() {
        match allocator.allocate_frame() {
            Ok(Some(frame)) => *slot = Some(frame),
            _ => fail("frame-claim", 0),
        }
    }
}

fn frame_phys(slots: &[Option<PhysicalFrame<'_>>], index: usize) -> u64 {
    slots[index]
        .as_ref()
        .map(|frame| frame.start_address())
        .unwrap_or(0)
}

/// Build one cloned root: copy the candidate kernel half
/// (PML4[256..512]) via HHDM with byte-exact readback (accessed
/// bit masked), zero the lower half except the user branch
/// (intermediates `phys|0x7`, code `phys|0x5`, data/stack
/// `phys|0x7|NX`, guard marker `1<<9`, extra VA present-but-
/// supervisor `a_extra|0x1|NX`). Slot layout: root, PDPT, PD, PT,
/// code, data, stack[4]. Returns kernel-half equality.
fn build_clone(
    hhdm_offset: u64,
    candidate_root: u64,
    slots: &[Option<PhysicalFrame<'_>>],
    a_extra_phys: u64,
) -> bool {
    let root = frame_phys(slots, 0);
    let pdpt = frame_phys(slots, 1);
    let pd = frame_phys(slots, 2);
    let pt = frame_phys(slots, 3);
    for index in 0..512u64 {
        let value = if index >= 256 {
            hhdm_read_u64(hhdm_offset, candidate_root, index * 8)
        } else {
            0
        };
        hhdm_write_u64(hhdm_offset, root, index * 8, value);
    }
    // User branch: PML4[0] -> PDPT[0] -> PD[2] -> PT (window VA
    // 0x40_0000: indices 0, 0, 2, then PT index = page in window).
    hhdm_write_u64(hhdm_offset, root, 0, pdpt | 0x7);
    hhdm_write_u64(hhdm_offset, pdpt, 0, pd | 0x7);
    hhdm_write_u64(hhdm_offset, pd, 2 * 8, pt | 0x7);
    hhdm_write_u64(hhdm_offset, pt, 0, frame_phys(slots, 4) | 0x5);
    hhdm_write_u64(hhdm_offset, pt, 8, frame_phys(slots, 5) | 0x7 | NX);
    hhdm_write_u64(hhdm_offset, pt, 2 * 8, 1 << 9);
    for page in 0..4u64 {
        hhdm_write_u64(
            hhdm_offset,
            pt,
            (3 + page) * 8,
            frame_phys(slots, 6 + page as usize) | 0x7 | NX,
        );
    }
    hhdm_write_u64(hhdm_offset, pt, 8 * 8, a_extra_phys | 0x1 | NX);
    // Kernel-half readback equality, accessed bit (5) masked: the
    // CPU may set it in the candidate once A has run under it.
    for index in 256..512u64 {
        let cloned = hhdm_read_u64(hhdm_offset, root, index * 8) & !(1 << 5);
        let candidate = hhdm_read_u64(hhdm_offset, candidate_root, index * 8) & !(1 << 5);
        if cloned != candidate {
            return false;
        }
    }
    true
}

/// Audit one cloned root by HHDM walk: exactly 6 user leaves in the
/// PT, exact branch shape, guard/probe leaves as built, and sampled
/// kernel translations present and supervisor-only.
fn audit_clone(
    hhdm_offset: u64,
    slots: &[Option<PhysicalFrame<'_>>],
    a_extra_phys: u64,
    kernel_samples: &[u64],
) {
    let root = frame_phys(slots, 0);
    let pt = frame_phys(slots, 3);
    let mut user_leaves = 0u64;
    let mut nonzero = 0u64;
    for index in 0..512u64 {
        let entry = hhdm_read_u64(hhdm_offset, pt, index * 8);
        if entry != 0 {
            nonzero += 1;
        }
        if entry & 0x5 == 0x5 {
            user_leaves += 1;
        }
    }
    // 6 user leaves + guard marker + supervisor probe leaf.
    if user_leaves != 6 || nonzero != 8 {
        fail("clone-audit", user_leaves);
    }
    // Lower PML4/PDPT/PD contain exactly the one user branch.
    for (table, expected_index) in [
        (root, 0u64),
        (frame_phys(slots, 1), 0),
        (frame_phys(slots, 2), 2),
    ] {
        for index in 0..256u64 {
            let entry = hhdm_read_u64(hhdm_offset, table, index * 8);
            if (index == expected_index) != (entry != 0) {
                fail("clone-audit", index);
            }
        }
    }
    let expect_leaf = |va: u64, physical: u64, flags: u64| match walk_leaf(hhdm_offset, root, va) {
        Some(entry) if entry == physical | flags => {}
        _ => fail("clone-audit", va),
    };
    expect_leaf(CODE_VA, frame_phys(slots, 4), 0x5);
    expect_leaf(DATA_VA, frame_phys(slots, 5), 0x7 | NX);
    for page in 0..4u64 {
        expect_leaf(
            STACK_BASE + page * PAGE_BYTES,
            frame_phys(slots, 6 + page as usize),
            0x7 | NX,
        );
    }
    expect_leaf(EXTRA_VA, a_extra_phys, 0x1 | NX);
    match walk_leaf(hhdm_offset, root, GUARD_VA) {
        None => {}
        _ => fail("clone-audit", GUARD_VA),
    }
    match walk_leaf(hhdm_offset, root, STACK_TOP) {
        None => {}
        _ => fail("clone-audit", STACK_TOP),
    }
    for va in kernel_samples {
        match walk_leaf(hhdm_offset, root, *va) {
            Some(entry) if entry & 1 != 0 && entry & 0x4 == 0 => {}
            _ => fail("kernel-audit", *va),
        }
    }
}

/// Run the process/syscall proof. Returns only on success, with the
/// original root, descriptors, gate and accounting restored exactly.
#[inline(never)]
pub(super) fn run<S: MemoryRegionSource>(inputs: UserProcessInputs<'_, '_, '_, '_, '_, S>) {
    let _ = run_inner(inputs, None);
}

/// UM-02b engine entry from the APIC transaction probe. The
/// one-shot context was installed by the orchestrator before the
/// transaction; arm/close drive the periodic timer.
#[cfg(feature = "qemu-user-preempt-test")]
pub(crate) fn execute_preempt(
    arm_timer: &mut dyn FnMut() -> bool,
    close_timer: &mut dyn FnMut() -> bool,
) -> PreemptSnapshot {
    let ctx = match preempt_context::take() {
        Some(ctx) => ctx,
        None => fail("context", 0),
    };
    (ctx.execute)(&ctx, arm_timer, close_timer)
}

/// GATE-02b production init snapshot returned to the runtime.
#[cfg(not(any(
    feature = "qemu-buddy-page-table-test",
    feature = "qemu-irq-entry-test",
    feature = "qemu-pm-clock-test"
)))]
#[derive(Clone, Copy, Default)]
pub(crate) struct InitSnapshot {
    pub(crate) terminal: u64, // 0 clean, 1 kill, 2 fail
    pub(crate) exit_code: u64,
    pub(crate) faults: u64,
    pub(crate) dispatches: u64,
    pub(crate) syscalls: u64,
    pub(crate) yields: u64,
    pub(crate) preemptions: u64,
    pub(crate) sleeps: u64,
    pub(crate) wakes: u64,
    pub(crate) sleep_observed: u64,
    pub(crate) sleep_slack_max: u64,
    pub(crate) write_ok: u64,
    pub(crate) write_efault: u64,
    pub(crate) write_einval: u64,
    pub(crate) enosys: u64,
    pub(crate) getpid_count: u64,
    pub(crate) sleep_einval: u64,
    pub(crate) quantum_ticks: u64,
    pub(crate) preempt_ticks: u64,
    pub(crate) solo_ticks: u64,
    pub(crate) idle_ticks: u64,
    pub(crate) kernel_ticks: u64,
    pub(crate) idle_entries: u64,
    pub(crate) root: u64,
    pub(crate) spin: u64,
    pub(crate) error_mask: u64,
}

/// GATE-02b: run embedded init (pid 1) in normal boot under the
/// live tick. `frames` are Buddy-claimed, zeroed, retained:
/// root, PDPT, PD, PT, code, data, stack[4]. The init root clones
/// the production kernel half byte-exact (APIC/stack windows
/// inherited through shared kernel tables); user window is the
/// UM-02 layout (code RX, data RW/NX, guard, 16 KiB stack RW/NX).
/// Descriptors, rsp0 entry stack and the DPL3 syscall gate are
/// permanent. `arm_timer` installs the user-preempt gates and
/// unmasks the timer; `close_timer` controlled-stops it. Returns
/// on clean exit, authorized kill, or non-zero exit; the caller
/// records the terminal state. Unauthorized events halt retained
/// inside the handler. Production CR3 is restored before return.
#[cfg(not(any(
    feature = "qemu-buddy-page-table-test",
    feature = "qemu-irq-entry-test",
    feature = "qemu-pm-clock-test"
)))]
#[inline(never)]
pub(crate) fn execute_production_init(
    frames: [u64; 10],
    hhdm_offset: u64,
    production_root: u64,
    arm_timer: &mut dyn FnMut() -> bool,
    close_timer: &mut dyn FnMut() -> bool,
) -> InitSnapshot {
    if activation::interrupts_enabled() {
        fail("init-audit", 0);
    }
    let [root, pdpt, pd, pt, code, data, stack0, stack1, stack2, stack3] = frames;
    let stacks = [stack0, stack1, stack2, stack3];
    for physical in frames {
        if physical == 0 || physical % PAGE_BYTES != 0 {
            fail("init-frame", physical);
        }
    }
    // Clone kernel half byte-exact (accessed bit masked on
    // readback: the CPU may set it in the production root).
    for index in 0..512u64 {
        let value = if index >= 256 {
            hhdm_read_u64(hhdm_offset, production_root, index * 8)
        } else {
            0
        };
        hhdm_write_u64(hhdm_offset, root, index * 8, value);
    }
    hhdm_write_u64(hhdm_offset, root, 0, pdpt | 0x7);
    hhdm_write_u64(hhdm_offset, pdpt, 0, pd | 0x7);
    hhdm_write_u64(hhdm_offset, pd, 2 * 8, pt | 0x7);
    hhdm_write_u64(hhdm_offset, pt, 0, code | 0x5);
    hhdm_write_u64(hhdm_offset, pt, 8, data | 0x7 | NX);
    hhdm_write_u64(hhdm_offset, pt, 2 * 8, 1 << 9);
    for (page, physical) in stacks.into_iter().enumerate() {
        hhdm_write_u64(hhdm_offset, pt, (3 + page) as u64 * 8, physical | 0x7 | NX);
    }
    for index in 256..512u64 {
        let cloned = hhdm_read_u64(hhdm_offset, root, index * 8) & !(1 << 5);
        let production = hhdm_read_u64(hhdm_offset, production_root, index * 8) & !(1 << 5);
        if cloned != production {
            fail("init-clone", index);
        }
    }
    // Audit user leaves exactly; guard and above-stack absent.
    let mut user_leaves = 0u64;
    let mut nonzero = 0u64;
    for index in 0..512u64 {
        let entry = hhdm_read_u64(hhdm_offset, pt, index * 8);
        if entry != 0 {
            nonzero += 1;
        }
        if entry & 0x5 == 0x5 {
            user_leaves += 1;
        }
    }
    if user_leaves != 6 || nonzero != 7 {
        fail("init-clone", user_leaves);
    }
    for (va, physical, flags) in [
        (CODE_VA, code, 0x5u64),
        (DATA_VA, data, 0x7 | NX),
        (STACK_BASE, stack0, 0x7 | NX),
        (STACK_TOP - PAGE_BYTES, stack3, 0x7 | NX),
    ] {
        match walk_leaf(hhdm_offset, root, va) {
            Some(entry) if entry == physical | flags => {}
            _ => fail("init-clone", va),
        }
    }
    if walk_leaf(hhdm_offset, root, GUARD_VA).is_some()
        || walk_leaf(hhdm_offset, root, STACK_TOP).is_some()
    {
        fail("init-clone", GUARD_VA);
    }

    // Blob copy + byte compare; data magic/banner; stack fill.
    let blob_start = zyros_init_blob_start as *const () as u64;
    let blob_end = zyros_init_blob_end as *const () as u64;
    if blob_end <= blob_start || blob_end - blob_start >= PAGE_BYTES {
        fail("init-blob", blob_end.wrapping_sub(blob_start));
    }
    let blob_len = (blob_end - blob_start) as usize;
    // SAFETY: blob is a kernel-text byte range; destinations are
    // claimed frames via HHDM, never writable via their user VAs.
    unsafe {
        core::ptr::copy_nonoverlapping(
            blob_start as *const u8,
            (hhdm_offset + code) as *mut u8,
            blob_len,
        );
        for offset in 0..blob_len {
            let byte = *((hhdm_offset + code) as *const u8).add(offset);
            if byte != *(blob_start as *const u8).add(offset) {
                fail("init-blob", offset as u64);
            }
        }
        core::ptr::copy_nonoverlapping(
            b"ZYROS-INIT\n".as_ptr(),
            (hhdm_offset + data + 64) as *mut u8,
            11,
        );
        for physical in stacks {
            core::ptr::write_bytes(
                (hhdm_offset + physical) as *mut u8,
                STACK_FILL,
                PAGE_BYTES as usize,
            );
        }
    }
    hhdm_write_u64(hhdm_offset, data, 0, process_magic(1));
    hhdm_write_u64(hhdm_offset, stack0, 0, CANARY);

    // Kernel samples must stay supervisor-only under the clone.
    let entry_stack_base = core::ptr::addr_of_mut!(ENTRY_STACK) as u64;
    let entry_stack_top = entry_stack_base + ENTRY_STACK_BYTES as u64;
    // SAFETY: profile-static entry stack, exclusively owned here;
    // retained permanently as rsp0 after install.
    unsafe {
        core::ptr::write_bytes(entry_stack_base as *mut u8, ENTRY_FILL, ENTRY_STACK_BYTES);
        core::ptr::write_volatile(entry_stack_base as *mut u64, CANARY);
    }
    let (tss_base, _) = descriptor_tables::tss_range();
    // SAFETY: reading descriptor-table registers at CPL0.
    let idtr = unsafe { activation::read_current_idtr() };
    // SAFETY: as above.
    let gdtr = unsafe { activation::read_current_gdtr() };
    for va in [
        idtr.base(),
        gdtr.base(),
        tss_base,
        entry_stack_base,
        entry_stack_top - PAGE_BYTES,
        blob_start,
        crate::arch::x86_64::interrupts::active_apic_mapping::APIC_MMIO_WINDOW_BASE,
    ] {
        match walk_leaf(hhdm_offset, root, va) {
            Some(entry) if entry & 1 != 0 && entry & 0x4 == 0 => {}
            _ => fail("init-kernel-audit", va),
        }
    }

    serial::write_str("[RT-INIT-BASE] pid=1 root=");
    serial::write_hex_u64(root);
    serial::write_str(" production_root=");
    serial::write_hex_u64(production_root);
    serial::write_str(" frames=10 user_leaves=6 guard=1 kernel_half_equal=1 retained=1 if=0\r\n");
    debugcon_write_str("[DEBUG] ZYROS_RUNTIME_INIT_BASE\r\n");

    // Permanent descriptors + rsp0 + DPL3 syscall gate.
    if !descriptor_tables::active_contract_valid() || !exceptions::user_exit_gate_vacant() {
        fail("init-descriptor", 0);
    }
    let (user_cs, user_ss) = match descriptor_tables::install_user_descriptors(entry_stack_top) {
        Some(selectors) => selectors,
        None => fail("init-descriptor", 1),
    };
    if !exceptions::install_user_exit_gate() {
        fail("init-gate", 0);
    }
    if !descriptor_tables::active_contract_valid() {
        fail("init-descriptor", 2);
    }
    let mut table = ProcessTable::new();
    if table
        .create(1, root, UserFrame::first_entry_preempt(1))
        .is_err()
        || table.mark_ready(1).is_err()
    {
        fail("init-state", 1);
    }
    // SAFETY: see SyncCell; installed before first dispatch and
    // retained (production handler stays armed for diagnosis).
    unsafe {
        *HANDLER.0.get() = Some(HandlerContext {
            table,
            expect: Expectations {
                user_cs: user_cs as u64,
                user_ss: user_ss as u64,
                probe_rip: 0,
                wx_rip: 0,
                entry_stack_base,
                entry_stack_top,
                expect_if: true,
            },
            hhdm_offset,
            write_ok: 0,
            write_efault: 0,
            write_einval: 0,
            enosys: 0,
            getpid_count: 0,
            user_quantum_ticks: 0,
            user_preempt_ticks: 0,
            user_solo_ticks: 0,
            idle_ticks: 0,
            kernel_ticks: 0,
            idle_entries: 0,
            idle_dispatches: 0,
            sleep_einval: 0,
            production: true,
        });
    }
    // SAFETY: clone kernel half is byte-exact shared tables;
    // SMEP/SMAP enabled only if advertised; kernel never
    // dereferences a user VA at CPL0.
    let _prior_cr4 = unsafe { activation::enable_smep_smap_if_advertised() };
    if !arm_timer() {
        fail("init-arm", 0);
    }

    let mut total_dispatches = 0u64;
    let mut idle_pending = false;
    loop {
        let pid = match handler().table.next_ready_after(None) {
            Some(pid) => pid,
            None => {
                if handler().table.all_terminal() {
                    break;
                }
                if handler().table.blocked_count() == 0 {
                    fail("init-state", 2);
                }
                handler().idle_entries += 1;
                idle_pending = true;
                // SAFETY: IF set only for the hlt wait; tick
                // handler runs IF-clear and returns here (idle
                // classification, wake-before-decision).
                unsafe {
                    core::arch::asm!("sti", "hlt", "cli", options(nomem, nostack));
                }
                if activation::interrupts_enabled() {
                    fail("init-idle", 0);
                }
                continue;
            }
        };
        if idle_pending {
            handler().idle_dispatches += 1;
            idle_pending = false;
        }
        if handler().table.dispatch(pid).is_err() {
            fail("init-state", pid);
        }
        let (dispatch_root, frame) = {
            let pcb = handler().table.pcb(pid).expect("dispatched pcb");
            (pcb.root_phys, pcb.frame)
        };
        total_dispatches += 1;
        if total_dispatches > 512 {
            fail("init-dispatch-bound", total_dispatches);
        }
        // SAFETY: audited clone root; no PCID, full flush per
        // dispatch as in UM-02.
        unsafe { activation::load_cr3_sustained(dispatch_root) };
        if activation::observed_cr3() != dispatch_root || activation::interrupts_enabled() {
            fail("init-switch", activation::observed_cr3());
        }
        let args = EnterArgs {
            frame,
            user_cs: user_cs as u64,
            user_ss: user_ss as u64,
        };
        // SAFETY: root active, descriptors/gate/rsp0 installed,
        // blob audited, handler armed; returns only via handler
        // switch back to this dispatcher continuation.
        unsafe { zyros_uproc_enter(&args) };
        if activation::observed_cr3() != dispatch_root || activation::interrupts_enabled() {
            fail("init-dispatch-return", activation::observed_cr3());
        }
    }
    if !close_timer() {
        fail("init-close", 0);
    }
    // Restore the production root before returning (IF clear,
    // tick stopped); init root/frames stay retained.
    // SAFETY: production root tables are retained and shared
    // kernel half is identical; full flush, no PCID.
    unsafe { activation::load_cr3_sustained(production_root) };
    if activation::observed_cr3() != production_root || activation::interrupts_enabled() {
        fail("init-restore", activation::observed_cr3());
    }

    let ctx = handler();
    if !ctx.table.all_terminal() || !ctx.table.invariants_hold() {
        fail("init-state", 3);
    }
    let pcb = ctx.table.pcb(1).expect("init pcb");
    let terminal = match pcb.state {
        ProcessState::Exited if pcb.exit_code == Some(0) => 0,
        ProcessState::Killed => 1,
        _ => 2,
    };
    let spin = hhdm_read_u64(hhdm_offset, data, 32);
    let error_mask = hhdm_read_u64(hhdm_offset, data, 24);
    if terminal == 0 {
        // Clean-exit evidence audit via HHDM (never user VA).
        if hhdm_read_u64(hhdm_offset, data, 0) != process_magic(1)
            || hhdm_read_u64(hhdm_offset, data, 8) != 1
            || hhdm_read_u64(hhdm_offset, data, 16) != 1
            || error_mask != 0x3
            || spin != COMPUTE_ITERS
            || hhdm_read_u64(hhdm_offset, data, 40) != 32
            || hhdm_read_u64(hhdm_offset, stack0, 0) != CANARY
        {
            fail("init-evidence", error_mask);
        }
    }
    InitSnapshot {
        terminal,
        exit_code: pcb.exit_code.unwrap_or(0),
        faults: pcb.counters.faults,
        dispatches: pcb.counters.dispatches,
        syscalls: pcb.counters.syscalls,
        yields: pcb.counters.yields,
        preemptions: pcb.counters.preemptions,
        sleeps: pcb.counters.sleeps,
        wakes: pcb.counters.wakes,
        sleep_observed: pcb.counters.sleep_observed,
        sleep_slack_max: pcb.counters.sleep_slack_max,
        write_ok: ctx.write_ok,
        write_efault: ctx.write_efault,
        write_einval: ctx.write_einval,
        enosys: ctx.enosys,
        getpid_count: ctx.getpid_count,
        sleep_einval: ctx.sleep_einval,
        quantum_ticks: ctx.user_quantum_ticks,
        preempt_ticks: ctx.user_preempt_ticks,
        solo_ticks: ctx.user_solo_ticks,
        idle_ticks: ctx.idle_ticks,
        kernel_ticks: ctx.kernel_ticks,
        idle_entries: ctx.idle_entries,
        root,
        spin,
        error_mask,
    }
}

#[inline(never)]
fn run_inner<S: MemoryRegionSource>(
    inputs: UserProcessInputs<'_, '_, '_, '_, '_, S>,
    timer: Option<(&mut dyn FnMut() -> bool, &mut dyn FnMut() -> bool)>,
) -> PreemptSnapshot {
    let preempt = timer.is_some();
    let mut timer = timer;
    let UserProcessInputs {
        frame_allocator,
        handoff_claim_words,
        cpu_paging_state,
        readiness,
        critical_page_table,
        page_table_inspector,
        hhdm_offset,
    } = inputs;

    // --- Baseline audit (old root, IF=0) -------------------------------
    if activation::interrupts_enabled() {
        fail("audit", 0);
    }
    if cpu_paging_state.paging_levels() != 4 {
        fail("audit", cpu_paging_state.paging_levels() as u64);
    }
    let mut blocker_mask: u32 = 0;
    for blocker in arch::x86_64::activation_readiness::ActivationBlocker::ALL {
        if readiness.report.has_blocker(blocker) {
            blocker_mask |= 1u32 << (blocker as u32);
        }
    }
    let user_leaves_before = match critical_page_table.count_user_mappings() {
        Ok(count) => count as u64,
        Err(_) => fail("audit", 1),
    };
    if blocker_mask != EXPECTED_BLOCKER_MASK
        || user_leaves_before != 0
        || !readiness.expected_no_go()
    {
        fail("blocker-mask", blocker_mask as u64);
    }
    let old_cr3 = cpu_paging_state.raw_cr3() & !(1u64 << 63);
    let candidate_cr3 = readiness.report.candidate_cr3_value();
    let candidate_root = critical_page_table.root_physical_address();
    let capacity = critical_page_table.table_frame_capacity() as u64;
    let used_before = critical_page_table.used_table_frames() as u64;
    let mappings_before = critical_page_table.mapping_count() as u64;
    let guards_before = critical_page_table.guard_count() as u64;
    if candidate_cr3 == 0
        || (candidate_cr3 & !0xfff) != candidate_root
        || candidate_root == cpu_paging_state.active_root_physical_address()
    {
        fail("audit", candidate_cr3);
    }
    let pmm_baseline = frame_allocator.accounting_snapshot();
    if !pmm_baseline.is_consistent()
        || capacity != 512
        || (!preempt && pmm_baseline.allocated_frames() != capacity)
        || (preempt && pmm_baseline.allocated_frames() < capacity)
    {
        fail("audit", pmm_baseline.allocated_frames());
    }
    if handoff_claim_words
        .iter()
        .any(|word| word.load(Ordering::Acquire) != 0)
    {
        fail("audit", 2);
    }
    if !descriptor_tables::active_contract_valid() || !exceptions::user_exit_gate_vacant() {
        fail("descriptor", 0);
    }
    // Window must be entirely unmapped in the candidate.
    for va in [
        CODE_VA,
        DATA_VA,
        GUARD_VA,
        STACK_BASE,
        STACK_TOP - PAGE_BYTES,
        STACK_TOP,
        EXTRA_VA,
    ] {
        match critical_page_table.translate(VirtualAddress::new(va)) {
            Ok(None) => {}
            _ => fail("window-mapped", va),
        }
    }
    let (smep_advertised, smap_advertised) = activation::smep_smap_advertised();

    serial::write_str(PREFIX);
    serial::write_str("BASE] blocker_mask=");
    serial::write_dec_u64(blocker_mask as u64);
    serial::write_str(" blockers=21 levels=4 candidate_capacity=");
    serial::write_dec_u64(capacity);
    serial::write_str(" candidate_used=");
    serial::write_dec_u64(used_before);
    serial::write_str(" mappings=");
    serial::write_dec_u64(mappings_before);
    serial::write_str(" guards=");
    serial::write_dec_u64(guards_before);
    serial::write_str(" user_leaves=0 pmm_allocated=");
    serial::write_dec_u64(pmm_baseline.allocated_frames());
    serial::write_str(" smep_advertised=");
    serial::write_dec_u64(smep_advertised as u64);
    serial::write_str(" smap_advertised=");
    serial::write_dec_u64(smap_advertised as u64);
    serial::write_str(" production_no_go=1\r\n");
    #[cfg(feature = "qemu-user-preempt-test")]
    debugcon_write_str("[DEBUG] ZYROS_USER_PREEMPT_BASE\r\n");
    #[cfg(not(feature = "qemu-user-preempt-test"))]
    debugcon_write_str("[DEBUG] ZYROS_USER_PROCESS_BASE\r\n");

    // --- Claim 27 frames: A 7 leaves, B/C root+3 tables+6 leaves -------
    let mut a_frames: [Option<PhysicalFrame<'_>>; 7] = [None, None, None, None, None, None, None];
    let mut b_frames: [Option<PhysicalFrame<'_>>; 10] =
        [None, None, None, None, None, None, None, None, None, None];
    let mut c_frames: [Option<PhysicalFrame<'_>>; 10] =
        [None, None, None, None, None, None, None, None, None, None];
    claim_frames(frame_allocator, &mut a_frames);
    claim_frames(frame_allocator, &mut b_frames);
    claim_frames(frame_allocator, &mut c_frames);
    for slots in [&a_frames[..], &b_frames[..], &c_frames[..]] {
        for (index, slot) in slots.iter().enumerate() {
            let physical = slot.as_ref().map(|f| f.start_address()).unwrap_or(0);
            if physical == 0 || physical % PAGE_BYTES != 0 {
                fail("frame-claim", index as u64);
            }
            // Zero via HHDM before any mapping is live.
            // SAFETY: claimed frame, HHDM-reachable, exclusively owned.
            unsafe {
                core::ptr::write_bytes((hhdm_offset + physical) as *mut u8, 0, PAGE_BYTES as usize);
            }
        }
    }
    if frame_allocator.accounting_snapshot().allocated_frames()
        != pmm_baseline.allocated_frames() + FRAMES_CLAIMED
    {
        fail("frame-claim", FRAMES_CLAIMED);
    }

    // Blob copied into each code frame and byte-compared.
    #[cfg(feature = "qemu-user-preempt-test")]
    let (blob_start, blob_probe, blob_wx, blob_end) = (
        zyros_upreempt_blob_start as *const () as u64,
        zyros_upreempt_blob_probe as *const () as u64,
        zyros_upreempt_blob_wx as *const () as u64,
        zyros_upreempt_blob_end as *const () as u64,
    );
    #[cfg(not(feature = "qemu-user-preempt-test"))]
    let (blob_start, blob_probe, blob_wx, blob_end) = (
        zyros_uproc_blob_start as *const () as u64,
        zyros_uproc_blob_probe as *const () as u64,
        zyros_uproc_blob_wx as *const () as u64,
        zyros_uproc_blob_end as *const () as u64,
    );
    if blob_end <= blob_start || blob_end - blob_start >= PAGE_BYTES {
        fail("blob", blob_end.wrapping_sub(blob_start));
    }
    let blob_len = (blob_end - blob_start) as usize;
    let probe_rip = CODE_VA + (blob_probe - blob_start);
    let wx_rip = CODE_VA + (blob_wx - blob_start);
    for code_physical in [
        frame_phys(&a_frames, 0),
        frame_phys(&b_frames, 4),
        frame_phys(&c_frames, 4),
    ] {
        // SAFETY: blob is a kernel-text byte range; destination is
        // the claimed code frame via HHDM, never writable via its
        // user VA.
        unsafe {
            core::ptr::copy_nonoverlapping(
                blob_start as *const u8,
                (hhdm_offset + code_physical) as *mut u8,
                blob_len,
            );
            for offset in 0..blob_len {
                let byte = *((hhdm_offset + code_physical) as *const u8).add(offset);
                if byte != *(blob_start as *const u8).add(offset) {
                    fail("blob", offset as u64);
                }
            }
        }
    }
    // Data pages: per-pid magic at 0, string at +64; pid/counter/
    // mask slots (+8/+16/+24) are blob-written evidence.
    #[cfg(feature = "qemu-user-preempt-test")]
    let strings: [&[u8]; 3] = [b"ZYROS-UPRE-A\n", b"ZYROS-UPRE-B\n", b"ZYROS-UPRE-C\n"];
    #[cfg(not(feature = "qemu-user-preempt-test"))]
    let strings: [&[u8]; 3] = [b"ZYROS-UPROC-A\n", b"ZYROS-UPROC-B\n", b"ZYROS-UPROC-C\n"];
    let data_phys = [
        frame_phys(&a_frames, 1),
        frame_phys(&b_frames, 5),
        frame_phys(&c_frames, 5),
    ];
    for (index, physical) in data_phys.into_iter().enumerate() {
        let pid = index as u64 + 1;
        hhdm_write_u64(hhdm_offset, physical, 0, process_magic(pid));
        // SAFETY: claimed data frame via HHDM.
        unsafe {
            core::ptr::copy_nonoverlapping(
                strings[index].as_ptr(),
                (hhdm_offset + physical + 64) as *mut u8,
                strings[index].len(),
            );
        }
    }
    // A-only extra page: A's magic, readable only under A's root.
    let a_extra_phys = frame_phys(&a_frames, 6);
    hhdm_write_u64(hhdm_offset, a_extra_phys, 0, process_magic(1));
    hhdm_write_u64(hhdm_offset, a_extra_phys, 8, 1);
    // User stacks: fill + bottom canary (KT-01 pattern).
    for stack_frames in [
        [&a_frames[2], &a_frames[3], &a_frames[4], &a_frames[5]],
        [&b_frames[6], &b_frames[7], &b_frames[8], &b_frames[9]],
        [&c_frames[6], &c_frames[7], &c_frames[8], &c_frames[9]],
    ] {
        for slot in stack_frames {
            let physical = slot.as_ref().map(|f| f.start_address()).unwrap_or(0);
            // SAFETY: claimed stack frame via HHDM.
            unsafe {
                core::ptr::write_bytes(
                    (hhdm_offset + physical) as *mut u8,
                    STACK_FILL,
                    PAGE_BYTES as usize,
                );
            }
        }
        let bottom = stack_frames[0]
            .as_ref()
            .map(|f| f.start_address())
            .unwrap_or(0);
        hhdm_write_u64(hhdm_offset, bottom, 0, CANARY);
    }

    // --- Extend the candidate for A (7 leaves + guard) ------------------
    let page_size = match PageSize::new(PAGE_BYTES) {
        Ok(size) => size,
        Err(_) => fail("extend", 0),
    };
    let code_perms = match PagePermissions::new(true, false, true) {
        Ok(perms) => perms,
        Err(_) => fail("extend", 1),
    };
    let data_perms = match PagePermissions::new(true, true, false) {
        Ok(perms) => perms,
        Err(_) => fail("extend", 2),
    };
    let a_window = [
        (CODE_VA, 0usize, code_perms),
        (DATA_VA, 1, data_perms),
        (STACK_BASE, 2, data_perms),
        (STACK_BASE + PAGE_BYTES, 3, data_perms),
        (STACK_BASE + 2 * PAGE_BYTES, 4, data_perms),
        (STACK_BASE + 3 * PAGE_BYTES, 5, data_perms),
        (EXTRA_VA, 6, data_perms),
    ];
    for (va, index, perms) in a_window {
        let mapping = match PageMapping::new(
            VirtualAddress::new(va),
            PhysicalAddress::new(frame_phys(&a_frames, index)),
            page_size,
            perms,
        ) {
            Ok(mapping) => mapping,
            Err(_) => fail("extend", va),
        };
        let frame = a_frames[index].as_ref().expect("claimed");
        if critical_page_table.map_user_4k(mapping, frame).is_err() {
            fail("extend", va);
        }
    }
    if critical_page_table
        .reserve_guard_4k(VirtualAddress::new(GUARD_VA))
        .is_err()
    {
        fail("extend", GUARD_VA);
    }

    // UM-02b: mirror the published APIC alias into the candidate
    // before cloning, so every process root inherits it through
    // the byte-exact kernel half. Exact-UC alias audit as CR3-02.
    let mut apic_phys = 0u64;
    let mut apic_aliases = 0u64;
    #[cfg(feature = "qemu-user-preempt-test")]
    {
        use crate::arch::x86_64::cpu::CpuInfo;
        use crate::arch::x86_64::interrupts::active_apic_mapping::APIC_MMIO_WINDOW_BASE;
        use crate::arch::x86_64::paging_inspect::PageTableLeafRecord;
        use crate::arch::x86_64::pat::PatSnapshot;
        let active =
            match page_table_inspector.translate(VirtualAddress::new(APIC_MMIO_WINDOW_BASE)) {
                Ok(Some(t)) => t,
                _ => fail("apic-alias", 0),
            };
        apic_phys = active.physical_address().value();
        if apic_phys == 0
            || apic_phys % PAGE_BYTES != 0
            || !active.permissions().is_writable()
            || active.permissions().is_user_accessible()
            || active.permissions().is_executable()
        {
            fail("apic-alias", apic_phys);
        }
        // 8 slots: published alias + HHDM at most in this profile;
        // overflow fails the audit closed. Small array keeps the
        // engine frame inside the stack headroom gate.
        let mut aliases = [PageTableLeafRecord::EMPTY; 8];
        let alias_count = match page_table_inspector.collect_physical_aliases(
            apic_phys,
            PAGE_BYTES,
            &mut aliases,
        ) {
            Ok(count) if count >= 1 => count,
            _ => fail("apic-alias", 1),
        };
        // SAFETY: CPL0 CPUID snapshot; PAT not written in profile.
        let pat = match unsafe { PatSnapshot::capture(CpuInfo::detect().features()) } {
            Ok(pat) => pat,
            Err(_) => fail("apic-alias", 2),
        };
        // SAFETY: complete active-root alias inventory just collected.
        let audit = match unsafe { pat.audit_mmio_page_aliases(apic_phys, &aliases[..alias_count]) }
        {
            Ok(audit) => audit,
            Err(_) => fail("apic-alias", 3),
        };
        if audit.pat_index().value() != active.pat_index() {
            fail("apic-alias", audit.pat_index().value() as u64);
        }
        let permissions = match PagePermissions::new(true, true, false) {
            Ok(perms) => perms,
            Err(_) => fail("apic-alias", 4),
        };
        let mapping = match PageMapping::new(
            VirtualAddress::new(APIC_MMIO_WINDOW_BASE),
            PhysicalAddress::new(apic_phys),
            page_size,
            permissions,
        ) {
            Ok(mapping) => mapping,
            Err(_) => fail("apic-alias", 5),
        };
        // SAFETY: published local-APIC MMIO page, exact-UC audit,
        // exclusively reserved VA; removed after switch-back,
        // before the transaction unmaps the active alias.
        if unsafe { critical_page_table.map_mmio_4k(mapping, &pat, &audit) }.is_err() {
            fail("apic-alias", 6);
        }
        apic_aliases = alias_count as u64 + 1;
    }
    #[cfg(not(feature = "qemu-user-preempt-test"))]
    let _ = page_table_inspector;
    let mappings_after = critical_page_table.mapping_count() as u64;
    let used_after = critical_page_table.used_table_frames() as u64;
    let guards_after = critical_page_table.guard_count() as u64;
    let user_leaves_after = match critical_page_table.count_user_mappings() {
        Ok(count) => count as u64,
        Err(_) => fail("extend", 3),
    };
    if mappings_after - mappings_before != if preempt { 8 } else { 7 }
        || guards_after - guards_before != 1
        || user_leaves_after != 7
    {
        fail("extend", user_leaves_after);
    }
    for (va, index, perms) in a_window {
        match critical_page_table.translate(VirtualAddress::new(va)) {
            Ok(Some(t))
                if t.physical_address().value() == frame_phys(&a_frames, index)
                    && t.is_user_accessible()
                    && t.is_writable() == perms.is_writable()
                    && t.is_executable() == perms.is_executable() => {}
            _ => fail("leaf-audit", va),
        }
    }
    match critical_page_table.translate(VirtualAddress::new(GUARD_VA)) {
        Err(_) => {}
        _ => fail("leaf-audit", GUARD_VA),
    }
    match critical_page_table.translate(VirtualAddress::new(STACK_TOP)) {
        Ok(None) => {}
        _ => fail("leaf-audit", STACK_TOP),
    }

    // --- Build and audit cloned roots for B and C -------------------------
    let entry_stack_base = core::ptr::addr_of_mut!(ENTRY_STACK) as u64;
    let entry_stack_top = entry_stack_base + ENTRY_STACK_BYTES as u64;
    let (tss_base, _) = descriptor_tables::tss_range();
    let idtr = unsafe { activation::read_current_idtr() };
    let gdtr = unsafe { activation::read_current_gdtr() };
    let kernel_samples = [
        idtr.base(),
        gdtr.base(),
        tss_base,
        entry_stack_base,
        entry_stack_top - PAGE_BYTES,
        blob_start,
    ];
    for va in kernel_samples {
        match critical_page_table.translate(VirtualAddress::new(va)) {
            Ok(Some(t)) if !t.is_user_accessible() => {}
            _ => fail("kernel-audit", va),
        }
    }
    let b_equal = build_clone(hhdm_offset, candidate_root, &b_frames, a_extra_phys);
    let c_equal = build_clone(hhdm_offset, candidate_root, &c_frames, a_extra_phys);
    if !b_equal || !c_equal {
        fail("clone-audit", 0);
    }
    audit_clone(hhdm_offset, &b_frames, a_extra_phys, &kernel_samples);
    audit_clone(hhdm_offset, &c_frames, a_extra_phys, &kernel_samples);
    let roots = [
        candidate_root,
        frame_phys(&b_frames, 0),
        frame_phys(&c_frames, 0),
    ];
    for (index, root) in roots.into_iter().enumerate() {
        serial::write_str(PREFIX);
        serial::write_str("LOAD] pid=");
        serial::write_dec_u64(index as u64 + 1);
        serial::write_str(" root=");
        serial::write_hex_u64(root);
        serial::write_str(" user_leaves=");
        serial::write_dec_u64(if index == 0 { 7 } else { 6 });
        serial::write_str(" guard=1 frames=");
        serial::write_dec_u64(if index == 0 { 7 } else { 10 });
        serial::write_str(" kernel_half_equal=1 probe_supervisor=");
        serial::write_dec_u64((index != 0) as u64);
        serial::write_str("\r\n");
    }
    #[cfg(feature = "qemu-user-preempt-test")]
    debugcon_write_str("[DEBUG] ZYROS_USER_PREEMPT_LOAD\r\n");
    #[cfg(not(feature = "qemu-user-preempt-test"))]
    debugcon_write_str("[DEBUG] ZYROS_USER_PROCESS_LOAD\r\n");
    let _ = WINDOW_END;

    // --- Install descriptors, gate, entry stack, handler -----------------
    // SAFETY: profile-only static, exclusively owned by this run.
    unsafe {
        core::ptr::write_bytes(entry_stack_base as *mut u8, ENTRY_FILL, ENTRY_STACK_BYTES);
        core::ptr::write_volatile(entry_stack_base as *mut u64, CANARY);
    }
    let (user_cs, user_ss) = match descriptor_tables::install_user_descriptors(entry_stack_top) {
        Some(selectors) => selectors,
        None => fail("descriptor", 1),
    };
    if !exceptions::install_user_exit_gate() {
        fail("gate", 0);
    }
    if !descriptor_tables::active_contract_valid() {
        fail("descriptor", 2);
    }
    let mut table = ProcessTable::new();
    for (index, root) in roots.into_iter().enumerate() {
        let pid = index as u64 + 1;
        let frame = if preempt {
            UserFrame::first_entry_preempt(pid)
        } else {
            UserFrame::first_entry(pid)
        };
        if table.create(pid, root, frame).is_err() || table.mark_ready(pid).is_err() {
            fail("state", pid);
        }
    }
    // SAFETY: see SyncCell.
    unsafe {
        *HANDLER.0.get() = Some(HandlerContext {
            table,
            expect: Expectations {
                user_cs: user_cs as u64,
                user_ss: user_ss as u64,
                probe_rip,
                wx_rip,
                entry_stack_base,
                entry_stack_top,
                expect_if: preempt,
            },
            hhdm_offset,
            write_ok: 0,
            write_efault: 0,
            write_einval: 0,
            enosys: 0,
            getpid_count: 0,
            user_quantum_ticks: 0,
            user_preempt_ticks: 0,
            user_solo_ticks: 0,
            idle_ticks: 0,
            kernel_ticks: 0,
            idle_entries: 0,
            idle_dispatches: 0,
            sleep_einval: 0,
            production: false,
        });
    }

    // --- Cooperative dispatch loop (IF=0 throughout) ---------------------
    // SAFETY: audits above prove every root preserves kernel
    // text/data/stack/descriptors/IDT/HHDM/serial (shared kernel
    // half, sampled); single BSP. SMEP/SMAP enabled only if
    // advertised; the kernel never dereferences a user VA at CPL0.
    let prior_cr4 = unsafe { activation::enable_smep_smap_if_advertised() };
    let cr4_under = activation::current_cr4();
    let mut last: Option<u64> = None;
    let mut total_dispatches = 0u64;
    let mut cr3_switches = 0u64;
    if let Some((arm_timer, _)) = timer.as_mut() {
        if !arm_timer() {
            fail("arm", 0);
        }
    }
    let mut idle_pending = false;
    loop {
        let pid = match handler().table.next_ready_after(last) {
            Some(pid) => pid,
            None => {
                if handler().table.all_terminal() {
                    break;
                }
                if !preempt || handler().table.blocked_count() == 0 {
                    fail("state", 1);
                }
                handler().idle_entries += 1;
                idle_pending = true;
                // SAFETY: IF set only for the hlt wait on the
                // current root (kernel half/APIC alias shared);
                // tick handler runs IF-clear and returns here.
                unsafe {
                    core::arch::asm!("sti", "hlt", "cli", options(nomem, nostack));
                }
                if activation::interrupts_enabled() {
                    fail("idle", 0);
                }
                continue;
            }
        };
        if idle_pending {
            handler().idle_dispatches += 1;
            idle_pending = false;
        }
        if handler().table.dispatch(pid).is_err() {
            fail("state", pid);
        }
        let (root, frame, dispatches) = {
            let pcb = handler().table.pcb(pid).expect("dispatched pcb");
            (pcb.root_phys, pcb.frame, pcb.counters.dispatches)
        };
        total_dispatches += 1;
        if total_dispatches > if preempt { 512 } else { 64 } {
            fail("dispatch-bound", total_dispatches);
        }
        if !preempt {
            serial::write_str("[UPROC-DISPATCH] pid=");
            serial::write_dec_u64(pid);
            serial::write_str(" root=");
            serial::write_hex_u64(root);
            serial::write_str(" dispatches=");
            serial::write_dec_u64(dispatches);
            serial::write_str(" total_dispatches=");
            serial::write_dec_u64(total_dispatches);
            serial::write_str("\r\n");
        }
        // SAFETY: see above; flush policy matches the readiness TLB
        // plan (no PCID: full flush per dispatch, counted).
        unsafe { activation::load_cr3_sustained(root) };
        cr3_switches += 1;
        if activation::observed_cr3() != root || activation::interrupts_enabled() {
            fail("switch", activation::observed_cr3());
        }
        let args = EnterArgs {
            frame,
            user_cs: user_cs as u64,
            user_ss: user_ss as u64,
        };
        // SAFETY: root active, descriptors/gate/rsp0 installed,
        // blob copied and audited, handler armed. Returns only via
        // the handler's switch back to this dispatcher continuation.
        unsafe { zyros_uproc_enter(&args) };
        if activation::observed_cr3() != root || activation::interrupts_enabled() {
            fail("dispatch-return", activation::observed_cr3());
        }
        last = Some(pid);
    }

    if let Some((_, close_timer)) = timer.as_mut() {
        if !close_timer() {
            fail("close", 0);
        }
    }

    // --- Exact outcome audit under the last process root ------------------
    let ctx = handler();
    if !ctx.table.all_terminal() || !ctx.table.invariants_hold() {
        fail("state", 0);
    }
    let (write_ok, write_efault, write_einval, enosys, getpid_count) = (
        ctx.write_ok,
        ctx.write_efault,
        ctx.write_einval,
        ctx.enosys,
        ctx.getpid_count,
    );
    let mut per_proc = [(0u64, 0u64, 0u64, 0u64); 3]; // dispatches, yields, syscalls, faults
    for pid in 1..=3u64 {
        let pcb = ctx.table.pcb(pid).expect("pcb");
        per_proc[(pid - 1) as usize] = (
            pcb.counters.dispatches,
            pcb.counters.yields,
            pcb.counters.syscalls,
            pcb.counters.faults,
        );
    }
    let exit_code = ctx.table.pcb(1).expect("pcb").exit_code.unwrap_or(0);
    let states_ok = ctx.table.pcb(1).expect("pcb").state == ProcessState::Exited
        && ctx.table.pcb(2).expect("pcb").state == ProcessState::Killed
        && ctx.table.pcb(3).expect("pcb").state == ProcessState::Killed;
    if !states_ok || exit_code != EXPECTED_EXIT_CODE {
        fail("accounting", total_dispatches);
    }
    if preempt {
        let preempts = [
            ctx.table.pcb(1).expect("pcb").counters.preemptions,
            ctx.table.pcb(2).expect("pcb").counters.preemptions,
            ctx.table.pcb(3).expect("pcb").counters.preemptions,
        ];
        if preempts[0] < PREEMPT_MIN
            || preempts[1] < PREEMPT_MIN
            || ctx.table.total(5) != ctx.user_preempt_ticks
            || ctx.table.total(6) != 3
            || ctx.table.total(7) != 3
            || ctx.table.total(4) != 2
            || ctx.kernel_ticks != 0
            || ctx.idle_ticks == 0
            || ctx.idle_entries == 0
            || ctx.idle_dispatches == 0
            || write_ok != 1
            || write_efault != 1
            || enosys != 1
            || getpid_count != 3
            || ctx.sleep_einval != 1
        {
            fail("accounting", total_dispatches);
        }
    } else if total_dispatches != EXPECTED_DISPATCHES
        || ctx.table.total(0) != EXPECTED_DISPATCHES
        || ctx.table.total(1) != EXPECTED_YIELDS
        || ctx.table.total(2) != EXPECTED_SYSCALLS
        || ctx.table.total(3) != 4
        || ctx.table.total(4) != 2
        || per_proc != [(11, 4, 11, 0), (12, 10, 11, 1), (14, 12, 13, 1)]
        || write_ok != 1
        || write_efault != 3
        || write_einval != 0
        || enosys != 1
        || getpid_count != 3
    {
        fail("accounting", total_dispatches);
    }
    if !preempt && EXPECTED_DISPATCHES != EXPECTED_YIELDS + 1 + 2 + (getpid_count + 4 + enosys) {
        fail("accounting", 1);
    }
    // Blob evidence via HHDM (never the user VA at CPL0): magic,
    // pid slot, yield counter progression, A's error-path mask.
    let expected_counters = if preempt { [1u64, 1, 1] } else { [4, 10, 12] };
    let mut error_mask = 0u64;
    for (index, physical) in data_phys.into_iter().enumerate() {
        let pid = index as u64 + 1;
        if hhdm_read_u64(hhdm_offset, physical, 0) != process_magic(pid)
            || hhdm_read_u64(hhdm_offset, physical, 8) != pid
            || hhdm_read_u64(hhdm_offset, physical, 16) != expected_counters[index]
        {
            fail("evidence", pid);
        }
        if index == 0 {
            error_mask = hhdm_read_u64(hhdm_offset, physical, 24);
        }
    }
    if error_mask != if preempt { 0x0f } else { 0x3f } {
        fail("evidence", error_mask);
    }
    if preempt {
        // Spin counters reached their targets; sleep evidence slots
        // hold the requested durations.
        let spin_targets = [COMPUTE_ITERS, COMPUTE_ITERS, COMPUTE_ITERS / 4];
        let sleep_targets = [32u64, 64, 96];
        for (index, physical) in data_phys.into_iter().enumerate() {
            if hhdm_read_u64(hhdm_offset, physical, 32) != spin_targets[index]
                || hhdm_read_u64(hhdm_offset, physical, 40) != sleep_targets[index]
            {
                fail("evidence", index as u64 + 1);
            }
        }
    }
    for bottom in [
        frame_phys(&a_frames, 2),
        frame_phys(&b_frames, 6),
        frame_phys(&c_frames, 6),
    ] {
        if hhdm_read_u64(hhdm_offset, bottom, 0) != CANARY {
            fail("user-stack", bottom);
        }
    }
    // Entry-stack canary + watermark.
    // SAFETY: entry stack exclusively owned; read-only observation.
    let entry_canary = unsafe { core::ptr::read_volatile(entry_stack_base as *const u64) };
    let mut watermark = 0u64;
    for offset in (8..ENTRY_STACK_BYTES).step_by(8) {
        // SAFETY: inside the entry stack range.
        let word =
            unsafe { core::ptr::read_volatile((entry_stack_base + offset as u64) as *const u64) };
        if word != u64::from_ne_bytes([ENTRY_FILL; 8]) {
            watermark = ENTRY_STACK_BYTES as u64 - offset as u64;
            break;
        }
    }
    if entry_canary != CANARY || watermark == 0 || watermark >= ENTRY_STACK_BYTES as u64 {
        fail("entry-stack", watermark);
    }

    // --- Switch back and restore -------------------------------------------
    // SAFETY: rollback root audited reachable; IF=0; exact old CR3.
    // All cloned roots are dead (all processes terminal) before any
    // shared kernel-half frame can be reclaimed below.
    unsafe { activation::load_cr3_sustained(old_cr3) };
    cr3_switches += 1;
    // SAFETY: prior_cr4 came from enable_smep_smap_if_advertised.
    unsafe { activation::restore_cr4(prior_cr4) };
    if activation::observed_cr3() != old_cr3
        || activation::interrupts_enabled()
        || activation::current_cr4() != prior_cr4
        || cr3_switches != total_dispatches + 1
    {
        fail("switch-back", activation::observed_cr3());
    }
    if !exceptions::remove_user_exit_gate() {
        fail("gate", 1);
    }
    if !descriptor_tables::remove_user_descriptors() {
        fail("descriptor", 3);
    }
    if descriptor_tables::rsp0() != descriptor_tables::bootstrap_rsp0()
        || !descriptor_tables::active_contract_valid()
    {
        fail("descriptor", 4);
    }
    // Remove A's candidate additions; counts back to baseline.
    for (va, _, _) in a_window {
        match critical_page_table.unmap_4k(VirtualAddress::new(va)) {
            Ok(Some(t)) if t.is_user_accessible() => {}
            _ => fail("remove", va),
        }
    }
    #[cfg(feature = "qemu-user-preempt-test")]
    {
        use crate::arch::x86_64::interrupts::active_apic_mapping::APIC_MMIO_WINDOW_BASE;
        match critical_page_table.unmap_4k(VirtualAddress::new(APIC_MMIO_WINDOW_BASE)) {
            Ok(Some(t)) if !t.is_user_accessible() => {}
            _ => fail("remove", APIC_MMIO_WINDOW_BASE),
        }
    }
    match critical_page_table.release_guard_4k(VirtualAddress::new(GUARD_VA)) {
        Ok(true) => {}
        _ => fail("remove", GUARD_VA),
    }
    let mappings_final = critical_page_table.mapping_count() as u64;
    let guards_final = critical_page_table.guard_count() as u64;
    let used_final = critical_page_table.used_table_frames() as u64;
    let user_leaves_final = match critical_page_table.count_user_mappings() {
        Ok(count) => count as u64,
        Err(_) => fail("remove", 0),
    };
    if mappings_final != mappings_before
        || guards_final != guards_before
        || used_final != used_before
        || user_leaves_final != 0
    {
        fail("baseline", mappings_final);
    }
    // Return all 27 frames with exact accounting.
    let mut frames_returned = 0u64;
    for slots in [&mut a_frames[..], &mut b_frames[..], &mut c_frames[..]] {
        for slot in slots.iter_mut() {
            let frame = slot.take().expect("claimed frame");
            if frame_allocator.free_frame(frame).is_err() {
                fail("frame-return", frames_returned);
            }
            frames_returned += 1;
        }
    }
    let pmm_after = frame_allocator.accounting_snapshot();
    if frames_returned != FRAMES_CLAIMED
        || !pmm_after.is_consistent()
        || pmm_after.allocated_frames() != pmm_baseline.allocated_frames()
        || handoff_claim_words
            .iter()
            .any(|word| word.load(Ordering::Acquire) != 0)
    {
        fail("baseline", pmm_after.allocated_frames());
    }
    // Build the UM-02b snapshot before clearing the handler.
    let snapshot = {
        let ctx = handler();
        let counters = |pid: u64| ctx.table.pcb(pid).expect("pcb").counters;
        PreemptSnapshot {
            dispatches: total_dispatches,
            preemptions: ctx.table.total(5),
            preempts: [
                counters(1).preemptions,
                counters(2).preemptions,
                counters(3).preemptions,
            ],
            preempt_min: counters(1).preemptions.min(counters(2).preemptions),
            yields: ctx.table.total(1),
            sleeps: ctx.table.total(6),
            wakes: ctx.table.total(7),
            sleep_requested: counters(1).sleep_requested
                + counters(2).sleep_requested
                + counters(3).sleep_requested,
            sleep_observed: counters(1).sleep_observed
                + counters(2).sleep_observed
                + counters(3).sleep_observed,
            sleep_slack_max: counters(1)
                .sleep_slack_max
                .max(counters(2).sleep_slack_max)
                .max(counters(3).sleep_slack_max),
            exits: 1,
            kills: 2,
            syscalls: ctx.table.total(2),
            resumes: getpid_count + write_ok + write_efault + ctx.sleep_einval + enosys,
            write_ok,
            write_efault,
            write_einval: ctx.sleep_einval,
            enosys,
            getpid: getpid_count,
            user_quantum_ticks: ctx.user_quantum_ticks,
            user_preempt_ticks: ctx.user_preempt_ticks,
            user_solo_ticks: ctx.user_solo_ticks,
            idle_ticks: ctx.idle_ticks,
            kernel_ticks: ctx.kernel_ticks,
            idle_entries: ctx.idle_entries,
            idle_dispatches: ctx.idle_dispatches,
            first_runs: 3,
            cr3_switches,
            frames_claimed: FRAMES_CLAIMED,
            frames_returned,
            blocker_mask: blocker_mask as u64,
            old_cr3,
            candidate_cr3,
            mappings_before,
            mappings_after,
            mappings_final,
            guards_before,
            guards_after,
            guards_final,
            used_before,
            used_after,
            used_final,
            candidate_capacity: capacity,
            apic_phys,
            apic_aliases,
            smep_advertised: smep_advertised as u64,
            smap_advertised: smap_advertised as u64,
            smep_enabled: (cr4_under & (1 << 20) != 0) as u64,
            smap_enabled: (cr4_under & (1 << 21) != 0) as u64,
            additions_removed: 1,
            switch_back_verified: 1,
            entry_watermark: watermark,
            exit_code,
            abort: 0,
        }
    };
    // SAFETY: handler no longer reachable (gate removed, all user
    // contexts terminal); clear the cell.
    unsafe {
        *HANDLER.0.get() = None;
    }
    if preempt {
        // Probe prints [UPRE-RESULT] from the snapshot.
        return snapshot;
    }

    serial::write_str("[UPROC-RESULT] processes=3 entries=");
    serial::write_dec_u64(total_dispatches);
    serial::write_str(" dispatches=");
    serial::write_dec_u64(total_dispatches);
    serial::write_str(" syscalls=");
    serial::write_dec_u64(EXPECTED_SYSCALLS);
    serial::write_str(" yields=");
    serial::write_dec_u64(EXPECTED_YIELDS);
    serial::write_str(" exits=1 kills=2 faults=2 resumes=8 getpid=");
    serial::write_dec_u64(getpid_count);
    serial::write_str(" write_ok=");
    serial::write_dec_u64(write_ok);
    serial::write_str(" write_efault=");
    serial::write_dec_u64(write_efault);
    serial::write_str(" write_einval=");
    serial::write_dec_u64(write_einval);
    serial::write_str(" enosys=");
    serial::write_dec_u64(enosys);
    serial::write_str(" cr3_switches=");
    serial::write_dec_u64(cr3_switches);
    serial::write_str(" frames_claimed=");
    serial::write_dec_u64(FRAMES_CLAIMED);
    serial::write_str(" frames_returned=");
    serial::write_dec_u64(frames_returned);
    serial::write_str(" kernel_half_equal=1 mappings=");
    serial::write_dec_u64(mappings_final);
    serial::write_str(" guards=");
    serial::write_dec_u64(guards_final);
    serial::write_str(" user_leaves=0 pmm_allocated=");
    serial::write_dec_u64(pmm_after.allocated_frames());
    serial::write_str(" candidate_capacity=");
    serial::write_dec_u64(capacity);
    serial::write_str(" entry_watermark=");
    serial::write_dec_u64(watermark);
    serial::write_str(" smep_enabled=");
    serial::write_dec_u64((cr4_under & (1 << 20) != 0) as u64);
    serial::write_str(" smap_enabled=");
    serial::write_dec_u64((cr4_under & (1 << 21) != 0) as u64);
    serial::write_str(" p1_state=exited p1_exit_code=");
    serial::write_dec_u64(exit_code);
    serial::write_str(" p1_dispatches=");
    serial::write_dec_u64(per_proc[0].0);
    serial::write_str(" p1_yields=");
    serial::write_dec_u64(per_proc[0].1);
    serial::write_str(" p1_syscalls=");
    serial::write_dec_u64(per_proc[0].2);
    serial::write_str(" p1_counter=");
    serial::write_dec_u64(expected_counters[0]);
    serial::write_str(" p1_error_mask=");
    serial::write_dec_u64(error_mask);
    serial::write_str(" p2_state=killed p2_dispatches=");
    serial::write_dec_u64(per_proc[1].0);
    serial::write_str(" p2_yields=");
    serial::write_dec_u64(per_proc[1].1);
    serial::write_str(" p2_syscalls=");
    serial::write_dec_u64(per_proc[1].2);
    serial::write_str(" p2_counter=");
    serial::write_dec_u64(expected_counters[1]);
    serial::write_str(" p2_faults=");
    serial::write_dec_u64(per_proc[1].3);
    serial::write_str(" p3_state=killed p3_dispatches=");
    serial::write_dec_u64(per_proc[2].0);
    serial::write_str(" p3_yields=");
    serial::write_dec_u64(per_proc[2].1);
    serial::write_str(" p3_syscalls=");
    serial::write_dec_u64(per_proc[2].2);
    serial::write_str(" p3_counter=");
    serial::write_dec_u64(expected_counters[2]);
    serial::write_str(" p3_faults=");
    serial::write_dec_u64(per_proc[2].3);
    serial::write_str(
        " old_root_restored=1 descriptors_removed=1 rsp0_restored=1 gate_removed=1 \
         reclaim_pending=1 production_no_go=1 retained=0\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_USER_PROCESS_PASSED\r\n");
    snapshot
}

/// UM-02b one-shot context: orchestrator installs erased pointers
/// to its frame locals before the APIC transaction and clears/
/// verifies after; the probe engine consumes it exactly once.
/// The execute fn pointer carries the allocator source type.
#[cfg(feature = "qemu-user-preempt-test")]
pub(crate) mod preempt_context {
    use super::*;
    use core::sync::atomic::{AtomicU8, Ordering};

    pub(crate) struct Context {
        pub(crate) execute:
            fn(&Context, &mut dyn FnMut() -> bool, &mut dyn FnMut() -> bool) -> PreemptSnapshot,
        pub(crate) frame_allocator: u64,
        pub(crate) handoff_words: u64,
        pub(crate) handoff_len: u64,
        pub(crate) cpu_paging_state: PagingCpuState,
        pub(crate) readiness: ActivationReadinessPhaseEvidence,
        pub(crate) critical_page_table: u64,
        pub(crate) page_table_inspector: u64,
        pub(crate) hhdm_offset: u64,
    }

    const IDLE: u8 = 0;
    const INSTALLED: u8 = 1;
    const CONSUMED: u8 = 2;
    const CLEARED: u8 = 3;
    static STATE: AtomicU8 = AtomicU8::new(IDLE);
    static mut CELL: Option<Context> = None;

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn install_typed<S: MemoryRegionSource>(
        frame_allocator: &mut PhysicalFrameAllocator<'_, S>,
        handoff_claim_words: &[AtomicUsize],
        cpu_paging_state: PagingCpuState,
        readiness: ActivationReadinessPhaseEvidence,
        critical_page_table: &mut DetachedPageTable<'_, '_, '_>,
        page_table_inspector: &PageTableInspector<'_>,
        hhdm_offset: u64,
    ) -> bool {
        install(Context {
            execute: execute_erased::<S>,
            frame_allocator: frame_allocator as *mut _ as u64,
            handoff_words: handoff_claim_words.as_ptr() as u64,
            handoff_len: handoff_claim_words.len() as u64,
            cpu_paging_state,
            readiness,
            critical_page_table: critical_page_table as *mut _ as u64,
            page_table_inspector: page_table_inspector as *const _ as u64,
            hhdm_offset,
        })
    }

    pub(crate) fn install(ctx: Context) -> bool {
        if ctx.frame_allocator == 0 || ctx.critical_page_table == 0 {
            return false;
        }
        if STATE
            .compare_exchange(IDLE, INSTALLED, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return false;
        }
        // SAFETY: single BSP, IF clear, state transition above is
        // the exactly-once guard.
        unsafe {
            CELL = Some(ctx);
        }
        true
    }

    pub(crate) fn take() -> Option<Context> {
        if STATE
            .compare_exchange(INSTALLED, CONSUMED, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return None;
        }
        // SAFETY: see install; consumed exactly once.
        unsafe { CELL.take() }
    }

    pub(crate) fn clear_verify() -> bool {
        STATE
            .compare_exchange(CONSUMED, CLEARED, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }

    /// Generic trampoline: reconstructs inputs from erased
    /// pointers. Orchestrator frame stays alive for the whole
    /// transaction window (install..clear_verify).
    pub(crate) fn execute_erased<S: MemoryRegionSource>(
        ctx: &Context,
        arm_timer: &mut dyn FnMut() -> bool,
        close_timer: &mut dyn FnMut() -> bool,
    ) -> PreemptSnapshot {
        // SAFETY: one-shot context contract above; pointers name
        // orchestrator locals of exactly these types.
        let inputs = unsafe {
            UserProcessInputs {
                frame_allocator: &mut *(ctx.frame_allocator
                    as *mut PhysicalFrameAllocator<'static, S>),
                handoff_claim_words: core::slice::from_raw_parts(
                    ctx.handoff_words as *const AtomicUsize,
                    ctx.handoff_len as usize,
                ),
                cpu_paging_state: ctx.cpu_paging_state,
                readiness: ctx.readiness,
                critical_page_table: &mut *(ctx.critical_page_table
                    as *mut DetachedPageTable<'static, 'static, 'static>),
                page_table_inspector: &*(ctx.page_table_inspector
                    as *const PageTableInspector<'static>),
                hhdm_offset: ctx.hhdm_offset,
            }
        };
        run_inner(inputs, Some((arm_timer, close_timer)))
    }
}

// Blob + trampoline. One position-independent blob copied to each
// code frame, executed only at CPL3 through its user VA; it
// branches on pid (rdi) with magic in rsi. Data page layout: +0
// magic, +8 pid evidence, +16 yield counter, +24 A error mask,
// +64 write string. Every syscall returns to the dispatcher and
// the blob verifies resume state (counter, magic, rax) each time.
core::arch::global_asm!(
    r#"
    .section .text.zyros_uproc_blob,"ax"
    .global zyros_uproc_blob_start
    .type zyros_uproc_blob_start, @function
zyros_uproc_blob_start:
        mov r12d, 0x401000
        mov rbx, rsi
        mov r13, rdi
        cmp qword ptr [r12], rbx
        jne zyros_uproc_blob_bad
        mov qword ptr [r12 + 8], rdi
        // getpid must return our own pid.
        mov eax, 3
        int 0x80
        cmp rax, r13
        jne zyros_uproc_blob_bad
        cmp r13, 1
        je zyros_uproc_blob_a
        cmp r13, 2
        je zyros_uproc_blob_b
        cmp r13, 3
        je zyros_uproc_blob_c
        ud2
zyros_uproc_blob_a:
        mov r15, 3
        call zyros_uproc_blob_yield_until
        xor r15d, r15d
        // Valid write of the data-page string: expect 14.
        mov eax, 1
        mov edi, 0x401040
        mov esi, 14
        int 0x80
        cmp rax, 14
        jne zyros_uproc_blob_bad
        or r15, 1
        // Write from a kernel VA: expect -EFAULT (-14).
        mov eax, 1
        mov rdi, 0xffffffff80000000
        mov esi, 14
        int 0x80
        cmp rax, -14
        jne zyros_uproc_blob_bad
        or r15, 2
        // Write with overflowing ptr+len: expect -EFAULT.
        mov eax, 1
        mov rdi, -8
        mov esi, 14
        int 0x80
        cmp rax, -14
        jne zyros_uproc_blob_bad
        or r15, 4
        // Write sourced from the RX code page: expect -EFAULT.
        mov eax, 1
        mov edi, 0x400000
        mov esi, 14
        int 0x80
        cmp rax, -14
        jne zyros_uproc_blob_bad
        or r15, 8
        // Unknown syscall 99: expect -ENOSYS (-38), continue.
        mov eax, 99
        int 0x80
        cmp rax, -38
        jne zyros_uproc_blob_bad
        or r15, 16
        // A-only extra page is readable under A's root.
        mov eax, 0x408000
        cmp qword ptr [rax], rbx
        jne zyros_uproc_blob_bad
        or r15, 32
        mov qword ptr [r12 + 24], r15
        cmp qword ptr [r12], rbx
        jne zyros_uproc_blob_bad
        mov r15, 4
        call zyros_uproc_blob_yield_until
        xor eax, eax
        mov edi, 42
        int 0x80
        ud2
zyros_uproc_blob_b:
        mov r15, 10
        call zyros_uproc_blob_yield_until
        mov eax, 0x408000
        .global zyros_uproc_blob_probe
zyros_uproc_blob_probe:
        mov rax, qword ptr [rax]
        ud2
zyros_uproc_blob_c:
        mov r15, 12
        call zyros_uproc_blob_yield_until
        mov eax, 0x400000
        .global zyros_uproc_blob_wx
zyros_uproc_blob_wx:
        mov byte ptr [rax], 1
        ud2
// Yield until the data-page counter reaches r15. The counter is
// incremented before each yield and verified after every resume,
// together with the 0 return value.
zyros_uproc_blob_yield_until:
        inc qword ptr [r12 + 16]
        mov rax, qword ptr [r12 + 16]
        cmp rax, r15
        ja zyros_uproc_blob_bad
        mov eax, 2
        int 0x80
        test rax, rax
        jne zyros_uproc_blob_bad
        mov rax, qword ptr [r12 + 16]
        cmp rax, r15
        jne zyros_uproc_blob_yield_until
        ret
zyros_uproc_blob_bad:
        ud2
    .global zyros_uproc_blob_end
zyros_uproc_blob_end:
    .size zyros_uproc_blob_start, .-zyros_uproc_blob_start
    .previous

    .section .text.zyros_uproc_enter,"ax"
    .global zyros_uproc_enter
    .type zyros_uproc_enter, @function
zyros_uproc_enter:
        push rbx
        push rbp
        push r12
        push r13
        push r14
        push r15
        lea rax, [rip + ZYROS_UPROC_BOOT_RSP]
        mov qword ptr [rax], rsp
        // Save DS/ES/FS/GS selectors for exact restore on return.
        xor eax, eax
        mov ax, ds
        mov r10, rax
        mov ax, es
        shl rax, 16
        or r10, rax
        mov ax, fs
        shl rax, 32
        or r10, rax
        mov ax, gs
        shl rax, 48
        or r10, rax
        lea rax, [rip + ZYROS_UPROC_SAVED_SEGS]
        mov qword ptr [rax], r10
        // CPL transition nulls SS; save the kernel SS for restore.
        xor eax, eax
        mov ax, ss
        lea r10, [rip + ZYROS_UPROC_SAVED_SS]
        mov qword ptr [r10], rax
        // iretq frame from the saved user frame: SS, RSP, RFLAGS,
        // CS, RIP (EnterArgs offsets 152, 128, 136, 144, 120).
        mov rax, rdi
        push qword ptr [rax + 152]
        push qword ptr [rax + 128]
        push qword ptr [rax + 136]
        push qword ptr [rax + 144]
        push qword ptr [rax + 120]
        // Segments: DS/ES = user data, FS/GS = null.
        mov ax, word ptr [rax + 152]
        mov ds, ax
        mov es, ax
        xor eax, eax
        mov fs, ax
        mov gs, ax
        // Restore the exact saved GPR set; rax (args base) last.
        mov rax, rdi
        mov rbx, qword ptr [rax + 8]
        mov rcx, qword ptr [rax + 16]
        mov rdx, qword ptr [rax + 24]
        mov rsi, qword ptr [rax + 32]
        mov rbp, qword ptr [rax + 48]
        mov r8, qword ptr [rax + 56]
        mov r9, qword ptr [rax + 64]
        mov r10, qword ptr [rax + 72]
        mov r11, qword ptr [rax + 80]
        mov r12, qword ptr [rax + 88]
        mov r13, qword ptr [rax + 96]
        mov r14, qword ptr [rax + 104]
        mov r15, qword ptr [rax + 112]
        mov rdi, qword ptr [rax + 40]
        mov rax, qword ptr [rax]
        iretq
    .size zyros_uproc_enter, .-zyros_uproc_enter

    .global zyros_uproc_return_to_dispatcher
    .type zyros_uproc_return_to_dispatcher, @function
zyros_uproc_return_to_dispatcher:
        lea rax, [rip + ZYROS_UPROC_SAVED_SEGS]
        mov r10, qword ptr [rax]
        mov rax, r10
        mov ds, ax
        shr rax, 16
        mov es, ax
        shr rax, 16
        mov fs, ax
        shr rax, 16
        mov gs, ax
        lea rax, [rip + ZYROS_UPROC_BOOT_RSP]
        mov rsp, qword ptr [rax]
        lea rax, [rip + ZYROS_UPROC_SAVED_SS]
        mov ax, word ptr [rax]
        mov ss, ax
        pop r15
        pop r14
        pop r13
        pop r12
        pop rbp
        pop rbx
        xor eax, eax
        ret
    .size zyros_uproc_return_to_dispatcher, .-zyros_uproc_return_to_dispatcher
    .previous
    "#
);

// UM-02b blob: compute with register canary + spin counter,
// sleep, kill phases under the live timer. Data slots: +0 magic,
// +8 pid, +16 yield counter, +24 A error mask, +32 spin counter,
// +40 sleep requested, +64 write string.
#[cfg(feature = "qemu-user-preempt-test")]
core::arch::global_asm!(
    r#"
    .section .text.zyros_upreempt_blob,"ax"
    .global zyros_upreempt_blob_start
    .type zyros_upreempt_blob_start, @function
zyros_upreempt_blob_start:
        mov r12d, 0x401000
        mov rbx, rsi
        mov r13, rdi
        mov r14, rsi
        mov rax, 0xc0ffee123456789a
        xor r14, rax
        cmp qword ptr [r12], rbx
        jne zyros_upreempt_blob_bad
        mov qword ptr [r12 + 8], rdi
        mov eax, 3
        int 0x80
        cmp rax, r13
        jne zyros_upreempt_blob_bad
        // one yield, verified resume
        inc qword ptr [r12 + 16]
        mov eax, 2
        int 0x80
        test rax, rax
        jne zyros_upreempt_blob_bad
        cmp r13, 1
        je zyros_upreempt_blob_a
        cmp r13, 2
        je zyros_upreempt_blob_b
        cmp r13, 3
        je zyros_upreempt_blob_c
        ud2
zyros_upreempt_blob_a:
        mov r15, 24000000
        call zyros_upreempt_blob_compute
        mov edi, 32
        call zyros_upreempt_blob_sleep
        xor r15d, r15d
        mov eax, 1
        mov edi, 0x401040
        mov esi, 14
        int 0x80
        cmp rax, 14
        jne zyros_upreempt_blob_bad
        or r15, 1
        mov eax, 1
        mov rdi, 0xffffffff80000000
        mov esi, 14
        int 0x80
        cmp rax, -14
        jne zyros_upreempt_blob_bad
        or r15, 2
        mov eax, 99
        int 0x80
        cmp rax, -38
        jne zyros_upreempt_blob_bad
        or r15, 4
        mov eax, 4
        xor edi, edi
        int 0x80
        cmp rax, -22
        jne zyros_upreempt_blob_bad
        or r15, 8
        mov qword ptr [r12 + 24], r15
        xor eax, eax
        mov edi, 42
        int 0x80
        ud2
zyros_upreempt_blob_b:
        mov r15, 24000000
        call zyros_upreempt_blob_compute
        mov edi, 64
        call zyros_upreempt_blob_sleep
        mov eax, 0x408000
        .global zyros_upreempt_blob_probe
zyros_upreempt_blob_probe:
        mov rax, qword ptr [rax]
        ud2
zyros_upreempt_blob_c:
        mov r15, 6000000
        call zyros_upreempt_blob_compute
        mov edi, 96
        call zyros_upreempt_blob_sleep
        mov eax, 0x400000
        .global zyros_upreempt_blob_wx
zyros_upreempt_blob_wx:
        mov byte ptr [rax], 1
        ud2
// Compute r15 iterations in chunks; spin counter at +32 counts
// iterations, magic/canary verified every chunk (after resumes).
zyros_upreempt_blob_compute:
        mov rcx, r15
zyros_upreempt_blob_chunk:
        mov rdx, 65536
        cmp rcx, rdx
        jae zyros_upreempt_blob_inner
        mov rdx, rcx
zyros_upreempt_blob_inner:
        sub rcx, rdx
        add qword ptr [r12 + 32], rdx
zyros_upreempt_blob_spin:
        dec rdx
        jne zyros_upreempt_blob_spin
        cmp qword ptr [r12], rbx
        jne zyros_upreempt_blob_bad
        mov rax, rbx
        mov rdx, 0xc0ffee123456789a
        xor rax, rdx
        cmp rax, r14
        jne zyros_upreempt_blob_bad
        test rcx, rcx
        jne zyros_upreempt_blob_chunk
        ret
// Sleep edi ticks; record requested at +40, expect 0 on wake.
zyros_upreempt_blob_sleep:
        mov qword ptr [r12 + 40], rdi
        mov eax, 4
        int 0x80
        test rax, rax
        jne zyros_upreempt_blob_bad
        cmp qword ptr [r12], rbx
        jne zyros_upreempt_blob_bad
        ret
zyros_upreempt_blob_bad:
        ud2
    .global zyros_upreempt_blob_end
zyros_upreempt_blob_end:
    .size zyros_upreempt_blob_start, .-zyros_upreempt_blob_start
    .previous
    "#
);

// GATE-02b embedded init blob (pid 1): getpid, write banner,
// compute with register canary + spin counter across preemptions,
// sleep(32), yield, -EFAULT and -ENOSYS probes, exit(0). Data
// slots: +0 magic, +8 pid, +16 yield counter, +24 error mask,
// +32 spin counter, +40 sleep requested, +64 banner.
#[cfg(not(any(
    feature = "qemu-buddy-page-table-test",
    feature = "qemu-irq-entry-test",
    feature = "qemu-pm-clock-test"
)))]
core::arch::global_asm!(
    r#"
    .section .text.zyros_init_blob,"ax"
    .global zyros_init_blob_start
    .type zyros_init_blob_start, @function
zyros_init_blob_start:
        mov r12d, 0x401000
        mov rbx, rsi
        mov r13, rdi
        mov r14, rsi
        mov rax, 0xc0ffee123456789a
        xor r14, rax
        cmp qword ptr [r12], rbx
        jne zyros_init_blob_bad
        mov qword ptr [r12 + 8], rdi
        cmp r13, 1
        jne zyros_init_blob_bad
        // getpid must return 1.
        mov eax, 3
        int 0x80
        cmp rax, 1
        jne zyros_init_blob_bad
        // write banner (11 bytes at data+64).
        mov eax, 1
        mov edi, 0x401040
        mov esi, 11
        int 0x80
        cmp rax, 11
        jne zyros_init_blob_bad
        // compute 24M iterations across preemptions.
        mov r15, 24000000
        call zyros_init_blob_compute
        // sleep 32 ticks, expect 0 on wake.
        mov qword ptr [r12 + 40], 32
        mov eax, 4
        mov edi, 32
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
        cmp qword ptr [r12], rbx
        jne zyros_init_blob_bad
        // yield once, verified resume.
        inc qword ptr [r12 + 16]
        mov eax, 2
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
        cmp qword ptr [r12 + 16], 1
        jne zyros_init_blob_bad
        // -EFAULT bad-pointer write, must return and continue.
        xor r15d, r15d
        mov eax, 1
        mov rdi, 0xffffffff80000000
        mov esi, 11
        int 0x80
        cmp rax, -14
        jne zyros_init_blob_bad
        or r15, 1
        // -ENOSYS unknown syscall, must return and continue.
        mov eax, 99
        int 0x80
        cmp rax, -38
        jne zyros_init_blob_bad
        or r15, 2
        mov qword ptr [r12 + 24], r15
        cmp qword ptr [r12], rbx
        jne zyros_init_blob_bad
        // exit(0) clean.
        xor eax, eax
        xor edi, edi
        int 0x80
        ud2
zyros_init_blob_compute:
        mov rcx, r15
zyros_init_blob_chunk:
        mov rdx, 65536
        cmp rcx, rdx
        jae zyros_init_blob_inner
        mov rdx, rcx
zyros_init_blob_inner:
        sub rcx, rdx
        add qword ptr [r12 + 32], rdx
zyros_init_blob_spin:
        dec rdx
        jne zyros_init_blob_spin
        cmp qword ptr [r12], rbx
        jne zyros_init_blob_bad
        mov rax, rbx
        mov rdx, 0xc0ffee123456789a
        xor rax, rdx
        cmp rax, r14
        jne zyros_init_blob_bad
        test rcx, rcx
        jne zyros_init_blob_chunk
        ret
zyros_init_blob_bad:
        ud2
    .global zyros_init_blob_end
zyros_init_blob_end:
    .size zyros_init_blob_start, .-zyros_init_blob_start
    .previous
    "#
);
