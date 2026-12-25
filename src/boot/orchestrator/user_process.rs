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

// NV-01a (ADR-086) deliberately composes the schedpol engine with
// this one in a single image, so the unified feature is exempt.
#[cfg(all(
    not(feature = "qemu-unified-sched-test"),
    any(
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
    )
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
    authorize_event, checksum_fnv1a64, elf_image_bytes, format_health_line, is_authorized_kill,
    is_authorized_production_kill, leaf_is_writable_user, net_status_word, parse_elf,
    parse_operator_command, process_magic, validate_frame_range, validate_write_range,
    write_page_span, Expectations, IpcError, IpcTable, LineDiscipline, LineEvent, OperatorState,
    PreemptSnapshot, ProcessState, ProcessTable, ServiceAction, ServiceError, SpawnError,
    SpawnState, SpawnTable, Supervisor, UserEvent, UserFrame, WriteRangeError, CHAN_CONSOLE_IN,
    CHAN_CONSOLE_OUT, CODE_VA, CONSOLE_INJECTED, DATA_VA, EAGAIN, EBUSY, ECHILD, EFAULT, EINVAL,
    ENOENT, ENOSYS, EPERM, EPIPE, ESRCH, EXPECTED_BLOCKER_MASK, EXPECTED_EXIT_CODE, EXTRA_VA,
    GRANT_NET, GUARD_VA, IMAGE_CONSOLE, IMAGE_PING, IMAGE_PONG, IMAGE_WAITER, IPC_MSG_BYTES,
    KILL_SIGNAL, POWER_REBOOT, POWER_SHUTDOWN, PREEMPT_MIN, QUANTUM_TICKS, SLEEP_MAX_TICKS,
    STACK_BASE, STACK_TOP, STORE_READ_NOTE, STORE_WRITE_NOTE, SYS_EXIT, SYS_GETPID, SYS_KILL,
    SYS_NET_RECV, SYS_NET_SEND, SYS_NET_STATUS, SYS_NODE, SYS_OPCMD, SYS_POWER, SYS_RECV, SYS_SEND,
    SYS_SLEEP, SYS_SPAWN, SYS_STORE, SYS_SVC_STATUS, SYS_WAIT, SYS_WRITE, SYS_YIELD,
    WAIT_KILL_BASE, WINDOW_END,
};

const PAGE_BYTES: u64 = 4096;
#[cfg(feature = "qemu-unified-sched-test")]
const PREFIX: &str = "[USCHED-";
#[cfg(all(
    feature = "qemu-user-preempt-test",
    not(feature = "qemu-unified-sched-test")
))]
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
    // Normal boot (no isolated test feature; every such feature
    // implies one of the three below): every failure in this
    // module is a production runtime failure, retained.
    #[cfg(not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    )))]
    {
        serial::write_str("[RT-FAIL] class=");
        serial::write_str(class);
        serial::write_str(" detail=");
        serial::write_dec_u64(detail);
        serial::write_str(" retained=1\r\n");
        debugcon_write_str("[DEBUG] ZYROS_RUNTIME_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    #[cfg(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))]
    {
        serial::write_str(PREFIX);
        serial::write_str("FAIL] class=");
        serial::write_str(class);
        serial::write_str(" detail=");
        serial::write_dec_u64(detail);
        serial::write_str(" retained=1\r\n");
        #[cfg(feature = "qemu-unified-sched-test")]
        debugcon_write_str("[DEBUG] ZYROS_UNIFIED_SCHED_FAILED\r\n");
        #[cfg(all(
            feature = "qemu-user-preempt-test",
            not(feature = "qemu-unified-sched-test")
        ))]
        debugcon_write_str("[DEBUG] ZYROS_USER_PREEMPT_FAILED\r\n");
        #[cfg(not(feature = "qemu-user-preempt-test"))]
        debugcon_write_str("[DEBUG] ZYROS_USER_PROCESS_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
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
    #[cfg(feature = "qemu-unified-sched-test")]
    fn zyros_unified_blob_start();
    #[cfg(feature = "qemu-unified-sched-test")]
    fn zyros_unified_blob_end();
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
    fn zyros_child_exit7_blob_start();
    #[cfg(not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    )))]
    fn zyros_child_exit7_blob_end();
    #[cfg(not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    )))]
    fn zyros_child_fault_blob_start();
    #[cfg(not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    )))]
    fn zyros_child_fault_blob_end();
    fn zyros_console_blob_start();
    fn zyros_console_blob_end();
    fn zyros_ping_blob_start();
    fn zyros_ping_blob_end();
    fn zyros_pong_blob_start();
    fn zyros_pong_blob_end();
    #[cfg(not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    )))]
    fn zyros_svc_ok_blob_start();
    #[cfg(not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    )))]
    fn zyros_svc_ok_blob_end();
    #[cfg(not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    )))]
    fn zyros_waiter_blob_start();
    #[cfg(not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    )))]
    fn zyros_waiter_blob_end();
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
enum WriteOutcome {
    Ok,
    Efault,
    Einval,
}

/// Bounded copyin core shared by the UM-02 handler and the
/// NV-01b production init write: validate range, walk the
/// caller's root for every spanned page (present + U/S +
/// writable + NX, so the RX code page fails), copy via HHDM,
/// checksum, emit the evidence record (`[RT-INIT-WRITE]` in
/// production, profile-prefixed otherwise). Returns the rax
/// value (bytes or negative error) and the outcome class. No
/// user VA is ever dereferenced at CPL0, so there is no copyin
/// #PF path by construction.
fn syscall_write_core(
    hhdm_offset: u64,
    pid: u64,
    root_phys: u64,
    ptr: u64,
    len: u64,
    production: bool,
) -> (i64, WriteOutcome) {
    match validate_write_range(ptr, len) {
        Err(WriteRangeError::Invalid) => return (-EINVAL, WriteOutcome::Einval),
        Err(WriteRangeError::Fault) => return (-EFAULT, WriteOutcome::Efault),
        Ok(()) => {}
    }
    let (first_page, last_page) = write_page_span(ptr, len);
    let mut buffer = [0u8; 256];
    let mut copied = 0u64;
    let mut page = first_page;
    loop {
        let entry = match walk_leaf(hhdm_offset, root_phys, page) {
            Some(entry) if leaf_is_writable_user(entry) => entry,
            _ => return (-EFAULT, WriteOutcome::Efault),
        };
        let physical = entry & ADDR_MASK;
        let page_offset = if page == first_page { ptr - page } else { 0 };
        let chunk = core::cmp::min(PAGE_BYTES - page_offset, len - copied);
        for index in 0..chunk {
            // SAFETY: leaf audited present/U/S/writable above; the
            // byte is read through HHDM from the leaf's frame.
            buffer[(copied + index) as usize] = unsafe {
                core::ptr::read_volatile(
                    (hhdm_offset + physical + page_offset + index) as *const u8,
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
    if production {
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
    (len as i64, WriteOutcome::Ok)
}

fn syscall_write(ctx: &mut HandlerContext, pid: u64, root_phys: u64, ptr: u64, len: u64) -> i64 {
    let (result, outcome) = syscall_write_core(ctx.hhdm_offset, pid, root_phys, ptr, len, false);
    match outcome {
        WriteOutcome::Ok => ctx.write_ok += 1,
        WriteOutcome::Efault => ctx.write_efault += 1,
        WriteOutcome::Einval => ctx.write_einval += 1,
    }
    result
}

/// Exception-dispatcher entry for the syscall gate and CPL3 faults.
/// Authorizes conjunctively against the running PCB, saves the
/// resume frame, transitions state, emits the record, and switches
/// back to the dispatcher; never returns. Any unauthorized user
/// event is a classed retained halt, never a silent kill.
pub(crate) fn dispatch_user_event(event: UserEvent) {
    // NV-01: the unified dispatcher owns CPL3 events whenever
    // its context is installed (isolated unified-sched profile
    // and, since NV-01b, normal boot); the UM-02 handler cell
    // is never installed in those runs.
    #[cfg(any(
        feature = "qemu-unified-sched-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    if unified_guest::is_installed() {
        unified_guest::on_user_event(event);
        return;
    }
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
                if pid != 1 || code != EXPECTED_EXIT_CODE {
                    fail("exit", code);
                }
                if ctx.table.syscall_exit(pid, frame, code).is_err() {
                    fail("state", pid);
                }
                let counters = ctx.table.pcb(pid).expect("exited pcb").counters;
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
    // NV-01: unified tick classification (worker/user/idle)
    // whenever the unified context is installed.
    #[cfg(any(
        feature = "qemu-unified-sched-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    if unified_guest::is_installed() {
        return unified_guest::on_timer(event, now, stop);
    }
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
    if ctx.table.ready_count() == 0 {
        ctx.table.reset_quantum(pid);
        ctx.user_solo_ticks += 1;
        return true;
    }
    // Quantum expiry preempts to the dispatcher (frame saved
    // bit-exact, CR3 reloaded on the next dispatch). The
    // dispatcher slice runs IF-clear and bounded, so no tick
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
    a_extra_phys: Option<u64>,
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
    // NV-01a clones carry no supervisor probe leaf (no kill
    // script); UM-02 clones keep the exact present-but-supervisor
    // extra leaf.
    if let Some(extra) = a_extra_phys {
        hhdm_write_u64(hhdm_offset, pt, 8 * 8, extra | 0x1 | NX);
    }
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
    a_extra_phys: Option<u64>,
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
    // 6 user leaves + guard marker (+ supervisor probe leaf in
    // UM-02; NV-01a has none).
    if user_leaves != 6 || nonzero != if a_extra_phys.is_some() { 8 } else { 7 } {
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
    if let Some(extra) = a_extra_phys {
        expect_leaf(EXTRA_VA, extra, 0x1 | NX);
    } else {
        match walk_leaf(hhdm_offset, root, EXTRA_VA) {
            None => {}
            _ => fail("clone-audit", EXTRA_VA),
        }
    }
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

/// NV-01a engine entry from the APIC transaction probe.
#[cfg(feature = "qemu-unified-sched-test")]
pub(crate) fn execute_unified(
    buffer_physical_base: u64,
    arm_timer: &mut dyn FnMut() -> bool,
    close_timer: &mut dyn FnMut() -> bool,
) -> crate::unified::UnifiedSnapshot {
    let ctx = match preempt_context::take() {
        Some(ctx) => ctx,
        None => fail("context", 0),
    };
    (ctx.execute_unified)(&ctx, buffer_physical_base, arm_timer, close_timer)
}

/// NV-01b production unified engine entry from the runtime:
/// workers + init concurrent in one queue on the production
/// root, single arming, controlled stop, all retained.
#[cfg(not(any(
    feature = "qemu-buddy-page-table-test",
    feature = "qemu-irq-entry-test",
    feature = "qemu-pm-clock-test"
)))]
#[inline(never)]
pub(crate) fn execute_production_unified<S: MemoryRegionSource>(
    manager: &mut crate::memory::ClaimedBuddyZoneManager<'_, '_, '_, '_, '_, S>,
    hhdm_offset: u64,
    arena_virtual: u64,
    arena_bytes: usize,
    stack_window_base: u64,
    publish_stacks: &mut dyn FnMut(&[u64; 4]) -> bool,
    init_frames: [u64; 10],
    production_root: u64,
    arm_timer: &mut dyn FnMut() -> bool,
    close_timer: &mut dyn FnMut() -> bool,
) -> crate::unified::ProdSnapshot {
    unified_guest::run_production(
        manager,
        hhdm_offset,
        arena_virtual,
        arena_bytes,
        stack_window_base,
        publish_stacks,
        init_frames,
        production_root,
        arm_timer,
        close_timer,
    )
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
    let b_equal = build_clone(hhdm_offset, candidate_root, &b_frames, Some(a_extra_phys));
    let c_equal = build_clone(hhdm_offset, candidate_root, &c_frames, Some(a_extra_phys));
    if !b_equal || !c_equal {
        fail("clone-audit", 0);
    }
    audit_clone(hhdm_offset, &b_frames, Some(a_extra_phys), &kernel_samples);
    audit_clone(hhdm_offset, &c_frames, Some(a_extra_phys), &kernel_samples);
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

/// NV-01 (ADR-086) unified dispatcher guest engine, shared by
/// the isolated `unified-sched` profile (NV-01a: 2 workers +
/// 2 users on an extended candidate root, fully restored) and
/// normal boot (NV-01b: 4 schedpol workers + embedded init
/// pid 1 on the production root, everything retained).
///
/// One FIFO run queue holds kernel workers (guarded stacks,
/// compute/yield/sleep/heap-lock script) and user processes
/// (own cloned roots); boot is the idle context. The boot
/// dispatcher owns every dispatch: workers are context-switched,
/// users are entered through the UM-02 trampoline, and every
/// dispatch ends exactly once (preemption, yield, sleep,
/// syscall resume or exit) back in boot. Quantum expiry always
/// preempts to boot, even solo, so the switch identity is
/// exact. CR3 is loaded only on a root-class transition
/// (kernel root vs each cloned user root), plus idle-entry and
/// setup/teardown loads, all recomputed by the checker from
/// the transition matrix. The kernel root carries zero user
/// leaves; user roots inherit its kernel half byte-exact.
#[cfg(any(
    feature = "qemu-unified-sched-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
mod unified_guest {
    use super::*;
    use crate::arch::x86_64::interrupts::active_apic_mapping::APIC_MMIO_WINDOW_BASE;
    #[cfg(feature = "qemu-unified-sched-test")]
    use crate::arch::x86_64::{
        borrowed_frame::BorrowedPhysicalFrame, cpu::CpuInfo, paging_build::PageTableBuildError,
        paging_inspect::PageTableLeafRecord, pat::PatSnapshot,
    };
    use crate::memory::heap::KernelHeap;
    use crate::memory::ClaimedBuddyZoneManager;
    #[cfg(feature = "qemu-unified-sched-test")]
    use crate::memory::{
        BuddyFreeBlockSlot, BuddyZoneClass, FrameSize, MemoryRegion, MemoryRegionKind,
        MemoryZoneClassPolicy, MemoryZonePlan, PhysicalMemoryDomain, PhysicalMemoryDomainOwner,
    };
    use crate::schedpol::{heap_block_bytes, IrqLock};
    use crate::thread::{
        context_switch, initial_frame, unified_trampoline_address, Tcb, ThreadState,
        MIN_STACK_HEADROOM_BYTES, STACK_BYTES, STACK_CANARY_BYTES, STACK_FILL_PATTERN, STACK_ORDER,
    };
    use crate::unified as um;
    use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

    #[cfg(feature = "qemu-unified-sched-test")]
    const ZONE_FRAMES: u64 = 32;
    #[cfg(feature = "qemu-unified-sched-test")]
    const ZONE_ORDER: u8 = 5;
    #[cfg(feature = "qemu-unified-sched-test")]
    const ZONE_BYTES: u64 = PAGE_BYTES * ZONE_FRAMES;
    #[cfg(feature = "qemu-unified-sched-test")]
    const BUFFER_BYTES: u64 = 256 * 1024;
    #[cfg(feature = "qemu-unified-sched-test")]
    const ARENA_ORDER: u8 = 3;
    #[cfg(feature = "qemu-unified-sched-test")]
    const ARENA_FRAMES: u64 = 1 << ARENA_ORDER;
    #[cfg(feature = "qemu-unified-sched-test")]
    const ARENA_BYTES: usize = (ARENA_FRAMES * PAGE_BYTES) as usize;
    #[cfg(feature = "qemu-unified-sched-test")]
    const FREE_BLOCK_SLOTS: usize = 32;
    /// Same candidate-only window as CR3-02: guard + 16 KiB stack
    /// per worker, trailing guard, supervisor RW/NX leaves.
    const STACK_WINDOW_BASE: u64 = 0xffff_fe02_0000_0000;
    const SLOT_STRIDE: u64 = 20 * 1024;
    #[cfg(feature = "qemu-unified-sched-test")]
    const MAPPING_ADDITIONS: u64 = 9; // APIC alias + 8 stack pages
    #[cfg(feature = "qemu-unified-sched-test")]
    const GUARD_ADDITIONS: u64 = 3; // 2 slot guards + trailing
    #[cfg(feature = "qemu-unified-sched-test")]
    const FRAMES_CLAIMED: u64 = 20; // 2 clones x (root+3 tables+6 leaves)

    const fn guard_base(id: u64) -> u64 {
        STACK_WINDOW_BASE + (id - 1) * SLOT_STRIDE
    }
    const fn stack_base(id: u64) -> u64 {
        guard_base(id) + PAGE_BYTES
    }
    const fn stack_top(id: u64) -> u64 {
        stack_base(id) + STACK_BYTES as u64
    }
    #[cfg(feature = "qemu-unified-sched-test")]
    const fn trailing_guard_base() -> u64 {
        STACK_WINDOW_BASE + um::WORKERS * SLOT_STRIDE
    }

    #[cfg(feature = "qemu-unified-sched-test")]
    #[derive(Clone, Copy)]
    struct DedicatedRegion {
        region: MemoryRegion,
    }

    #[cfg(feature = "qemu-unified-sched-test")]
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

    /// Dispatcher-service request recorded by the syscall
    /// handler (IF clear, entry stack) and executed by the boot
    /// dispatcher before the next dispatch, where the Buddy
    /// manager and child allocation tokens live (NV-02).
    #[derive(Clone, Copy)]
    enum Pending {
        Spawn {
            image: u64,
            grants: u64,
            service: u64,
        },
        Reap {
            pid: u64,
            slot: usize,
            status: u64,
        },
    }

    /// NV-07 guest storage adapter (ADR-092): PCI config-space
    /// discovery via 0xCF8/0xCFC (bounded bus-0 scan) and a
    /// legacy virtio-blk driver over the I/O BAR, polling
    /// completion with interrupts suppressed. DMA buffers are
    /// Buddy frames claimed and retained by `run_production`
    /// (order-2 virtqueue + one bounce frame, exact delta in
    /// the `[RT-STORE-BASE]` record); the device-writable
    /// ranges are exactly those frames, audited by physical
    /// address before the queue PFN is published. Modern-only
    /// virtio (device 0x1042) is rejected classed: the harness
    /// presents the transitional legacy device
    /// (`disable-modern=on`), and MMIO capability negotiation
    /// is not claimed.
    #[derive(Clone, Copy)]
    struct VirtioBlk {
        io_base: u16,
        pci_device: u64,
        capacity_sectors: u64,
        queue_size: u16,
        queue_phys: u64,
        bounce_phys: u64,
        hhdm_offset: u64,
        avail_idx: u16,
        used_idx: u16,
        flush_supported: bool,
    }

    impl VirtioBlk {
        const fn absent() -> Self {
            Self {
                io_base: 0,
                pci_device: 0,
                capacity_sectors: 0,
                queue_size: 0,
                queue_phys: 0,
                bounce_phys: 0,
                hhdm_offset: 0,
                avail_idx: 0,
                used_idx: 0,
                flush_supported: false,
            }
        }

        fn present(&self) -> bool {
            self.io_base != 0 && self.queue_size != 0
        }

        fn avail_offset(&self) -> u64 {
            u64::from(self.queue_size) * 16
        }

        fn used_offset(&self) -> u64 {
            let after_avail = self.avail_offset() + 6 + u64::from(self.queue_size) * 2;
            (after_avail + PAGE_BYTES - 1) & !(PAGE_BYTES - 1)
        }
    }

    fn port_out8(port: u16, value: u8) {
        // SAFETY: CPL0 port I/O to the audited PCI/virtio ports
        // named by the caller; IF clear in every storage path.
        unsafe {
            core::arch::asm!("out dx, al", in("dx") port, in("al") value,
                options(nomem, nostack, preserves_flags));
        }
    }

    fn port_in8(port: u16) -> u8 {
        let value: u8;
        // SAFETY: as port_out8, read side.
        unsafe {
            core::arch::asm!("in al, dx", in("dx") port, out("al") value,
                options(nomem, nostack, preserves_flags));
        }
        value
    }

    fn port_out16(port: u16, value: u16) {
        // SAFETY: as port_out8.
        unsafe {
            core::arch::asm!("out dx, ax", in("dx") port, in("ax") value,
                options(nomem, nostack, preserves_flags));
        }
    }

    fn port_in16(port: u16) -> u16 {
        let value: u16;
        // SAFETY: as port_out8, read side.
        unsafe {
            core::arch::asm!("in ax, dx", in("dx") port, out("ax") value,
                options(nomem, nostack, preserves_flags));
        }
        value
    }

    fn port_out32(port: u16, value: u32) {
        // SAFETY: as port_out8.
        unsafe {
            core::arch::asm!("out dx, eax", in("dx") port, in("eax") value,
                options(nomem, nostack, preserves_flags));
        }
    }

    fn port_in32(port: u16) -> u32 {
        let value: u32;
        // SAFETY: as port_out8, read side.
        unsafe {
            core::arch::asm!("in eax, dx", in("dx") port, out("eax") value,
                options(nomem, nostack, preserves_flags));
        }
        value
    }

    /// PCI configuration mechanism #1 read (0xCF8/0xCFC),
    /// bus 0 only, dword-aligned offsets.
    fn pci_read(device: u64, function: u64, offset: u64) -> u32 {
        let address = 0x8000_0000u32
            | ((device as u32) << 11)
            | ((function as u32) << 8)
            | (offset as u32 & 0xfc);
        port_out32(0xcf8, address);
        port_in32(0xcfc)
    }

    fn pci_write(device: u64, function: u64, offset: u64, value: u32) {
        let address = 0x8000_0000u32
            | ((device as u32) << 11)
            | ((function as u32) << 8)
            | (offset as u32 & 0xfc);
        port_out32(0xcf8, address);
        port_out32(0xcfc, value);
    }

    /// Bounded scan for one legacy virtio function
    /// (vendor 0x1af4, `wanted` legacy device id,
    /// `modern` modern-only id). Returns the device
    /// number and I/O BAR base with I/O space, bus mastering
    /// and INTx-disable set and read back. `Err(detail)`
    /// classes absence (0), modern-only (`modern`) and a bad
    /// BAR/command readback (device number).
    fn pci_find_virtio(wanted: u32, modern: u32) -> Result<(u64, u16), u64> {
        let mut modern_only = false;
        for device in 0..32u64 {
            let id = pci_read(device, 0, 0);
            if id == 0xffff_ffff {
                continue;
            }
            let header_type = (pci_read(device, 0, 0x0c) >> 16) & 0xff;
            let functions = if header_type & 0x80 != 0 { 8 } else { 1 };
            for function in 0..functions {
                let id = pci_read(device, function, 0);
                let vendor = id & 0xffff;
                let device_id = id >> 16;
                if vendor != 0x1af4 {
                    continue;
                }
                if device_id == modern {
                    modern_only = true;
                    continue;
                }
                if device_id != wanted {
                    continue;
                }
                let bar0 = pci_read(device, function, 0x10);
                if bar0 & 1 == 0 || bar0 & !3 == 0 {
                    return Err(device);
                }
                let io_base = (bar0 & !3) as u16;
                // Command: I/O space + bus master + INTx
                // disable; memory space stays off (legacy
                // I/O interface only).
                let command = pci_read(device, function, 0x04);
                let wanted = (command & 0xffff_0000) | 0x0405;
                pci_write(device, function, 0x04, wanted);
                let readback = pci_read(device, function, 0x04) & 0xffff;
                if readback & 0x0405 != 0x0405 || readback & 0x0002 != 0 {
                    return Err(device);
                }
                return Ok((device, io_base));
            }
        }
        Err(if modern_only { u64::from(modern) } else { 0 })
    }

    fn pci_find_virtio_blk() -> Result<(u64, u16), u64> {
        pci_find_virtio(0x1001, 0x1042)
    }

    fn dma_write16(hhdm_offset: u64, physical: u64, value: u16) {
        // SAFETY: physical names an exclusively claimed,
        // retained DMA frame covered by the audited HHDM.
        unsafe {
            core::ptr::write_volatile((hhdm_offset + physical) as *mut u16, value);
        }
    }

    fn dma_read16(hhdm_offset: u64, physical: u64) -> u16 {
        // SAFETY: as dma_write16, read side.
        unsafe { core::ptr::read_volatile((hhdm_offset + physical) as *const u16) }
    }

    fn dma_write32(hhdm_offset: u64, physical: u64, value: u32) {
        // SAFETY: as dma_write16.
        unsafe {
            core::ptr::write_volatile((hhdm_offset + physical) as *mut u32, value);
        }
    }

    fn dma_write64(hhdm_offset: u64, physical: u64, value: u64) {
        // SAFETY: as dma_write16.
        unsafe {
            core::ptr::write_volatile((hhdm_offset + physical) as *mut u64, value);
        }
    }

    /// Legacy virtio initialization: reset, ACKNOWLEDGE +
    /// DRIVER, feature negotiation (only VIRTIO_BLK_F_FLUSH
    /// is accepted), queue 0 setup over the retained DMA
    /// frames, capacity read, DRIVER_OK. Every bound is
    /// checked before the queue PFN is published.
    fn virtio_blk_init(
        pci_device: u64,
        io_base: u16,
        queue_phys: u64,
        bounce_phys: u64,
        hhdm_offset: u64,
    ) -> Result<VirtioBlk, u64> {
        if queue_phys % PAGE_BYTES != 0
            || bounce_phys % PAGE_BYTES != 0
            || queue_phys >= 0x1_0000_0000
            || bounce_phys >= 0x1_0000_0000
        {
            return Err(queue_phys);
        }
        // Reset, then ACKNOWLEDGE | DRIVER.
        port_out8(io_base + 0x12, 0);
        for _ in 0..100_000 {
            if port_in8(io_base + 0x12) == 0 {
                break;
            }
        }
        if port_in8(io_base + 0x12) != 0 {
            return Err(1);
        }
        port_out8(io_base + 0x12, 0x03);
        let host_features = port_in32(io_base);
        let flush_supported = host_features & (1 << 9) != 0;
        port_out32(io_base + 0x04, if flush_supported { 1 << 9 } else { 0 });
        // Queue 0: size is device-provided in legacy mode.
        port_out16(io_base + 0x0e, 0);
        let queue_size = port_in16(io_base + 0x0c);
        if !(8..=256).contains(&queue_size) || !queue_size.is_power_of_two() {
            return Err(u64::from(queue_size));
        }
        let mut dev = VirtioBlk {
            io_base,
            pci_device,
            capacity_sectors: 0,
            queue_size,
            queue_phys,
            bounce_phys,
            hhdm_offset,
            avail_idx: 0,
            used_idx: 0,
            flush_supported,
        };
        let used_end = dev.used_offset() + 6 + u64::from(queue_size) * 8;
        if used_end > 4 * PAGE_BYTES {
            return Err(used_end);
        }
        // Zero the queue and bounce frames through the HHDM
        // before the device can see them; suppress used-ring
        // interrupts (polling completion, IOAPIC untouched).
        // SAFETY: exclusively claimed retained DMA frames.
        unsafe {
            core::ptr::write_bytes(
                (hhdm_offset + queue_phys) as *mut u8,
                0,
                (4 * PAGE_BYTES) as usize,
            );
            core::ptr::write_bytes(
                (hhdm_offset + bounce_phys) as *mut u8,
                0,
                PAGE_BYTES as usize,
            );
        }
        dma_write16(hhdm_offset, queue_phys + dev.avail_offset(), 1);
        core::sync::atomic::fence(Ordering::SeqCst);
        port_out32(io_base + 0x08, (queue_phys >> 12) as u32);
        let capacity_lo = u64::from(port_in32(io_base + 0x14));
        let capacity_hi = u64::from(port_in32(io_base + 0x18));
        dev.capacity_sectors = capacity_lo | (capacity_hi << 32);
        if dev.capacity_sectors < crate::storage::SLOT_COUNT as u64 {
            return Err(dev.capacity_sectors);
        }
        // DRIVER_OK.
        port_out8(io_base + 0x12, 0x07);
        if port_in8(io_base + 0x12) & 0x07 != 0x07 {
            return Err(2);
        }
        Ok(dev)
    }

    /// Execute one block request synchronously: build the
    /// descriptor chain in the bounce frame (header, data
    /// sector, status byte), publish it on the avail ring,
    /// notify, and poll the used ring with a bounded spin.
    /// The status byte must report success and the used
    /// element must name descriptor 0.
    fn virtio_blk_execute(
        dev: &mut VirtioBlk,
        op: crate::storage::BlockOp,
        sector: u64,
        write_data: Option<&[u8; crate::storage::SECTOR_BYTES]>,
        read_out: Option<&mut [u8; crate::storage::SECTOR_BYTES]>,
    ) -> bool {
        use crate::storage::BlockOp;
        if !dev.present() || sector >= dev.capacity_sectors && op != BlockOp::Flush {
            return false;
        }
        let hhdm = dev.hhdm_offset;
        let bounce = dev.bounce_phys;
        let request_type: u32 = match op {
            BlockOp::Read => 0,
            BlockOp::Write => 1,
            BlockOp::Flush => 4,
        };
        // Header at bounce+0, data at bounce+512, status at
        // bounce+1024 (preset to a non-success sentinel).
        dma_write32(hhdm, bounce, request_type);
        dma_write32(hhdm, bounce + 4, 0);
        dma_write64(hhdm, bounce + 8, sector);
        if let Some(data) = write_data {
            // SAFETY: bounce frame via HHDM, exclusively owned.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    data.as_ptr(),
                    (hhdm + bounce + 512) as *mut u8,
                    crate::storage::SECTOR_BYTES,
                );
            }
        }
        // SAFETY: as above.
        unsafe {
            core::ptr::write_volatile((hhdm + bounce + 1024) as *mut u8, 0xff);
        }
        // Descriptor chain: 0 header (device-readable),
        // 1 data (writable only for reads), 2 status
        // (device-writable). Flush chains header -> status.
        let desc = dev.queue_phys;
        let write_desc = |index: u64, addr: u64, len: u32, flags: u16, next: u16| {
            dma_write64(hhdm, desc + index * 16, addr);
            dma_write32(hhdm, desc + index * 16 + 8, len);
            dma_write16(hhdm, desc + index * 16 + 12, flags);
            dma_write16(hhdm, desc + index * 16 + 14, next);
        };
        match op {
            BlockOp::Flush => {
                write_desc(0, bounce, 16, 1, 1);
                write_desc(1, bounce + 1024, 1, 2, 0);
            }
            BlockOp::Read => {
                write_desc(0, bounce, 16, 1, 1);
                write_desc(1, bounce + 512, 512, 1 | 2, 2);
                write_desc(2, bounce + 1024, 1, 2, 0);
            }
            BlockOp::Write => {
                write_desc(0, bounce, 16, 1, 1);
                write_desc(1, bounce + 512, 512, 1, 2);
                write_desc(2, bounce + 1024, 1, 2, 0);
            }
        }
        // Publish descriptor 0 on the avail ring.
        let avail = dev.queue_phys + dev.avail_offset();
        let slot = u64::from(dev.avail_idx % dev.queue_size);
        dma_write16(hhdm, avail + 4 + slot * 2, 0);
        core::sync::atomic::fence(Ordering::SeqCst);
        dev.avail_idx = dev.avail_idx.wrapping_add(1);
        dma_write16(hhdm, avail + 2, dev.avail_idx);
        core::sync::atomic::fence(Ordering::SeqCst);
        port_out16(dev.io_base + 0x10, 0);
        // Poll the used ring (bounded; a timeout is a classed
        // failure at the caller, never an unbounded wait).
        let used = dev.queue_phys + dev.used_offset();
        let mut completed = false;
        for _ in 0..10_000_000u64 {
            if dma_read16(hhdm, used + 2) != dev.used_idx {
                completed = true;
                break;
            }
            core::hint::spin_loop();
        }
        if !completed {
            return false;
        }
        let used_slot = u64::from(dev.used_idx % dev.queue_size);
        // SAFETY: used ring in the retained queue frame.
        let used_id =
            unsafe { core::ptr::read_volatile((hhdm + used + 4 + used_slot * 8) as *const u32) };
        dev.used_idx = dev.used_idx.wrapping_add(1);
        // Acknowledge any ISR state even though interrupts
        // are suppressed and INTx is disabled.
        let _isr = port_in8(dev.io_base + 0x13);
        // SAFETY: status byte in the bounce frame.
        let status = unsafe { core::ptr::read_volatile((hhdm + bounce + 1024) as *const u8) };
        if used_id != 0 || status != 0 {
            return false;
        }
        if let Some(out) = read_out {
            // SAFETY: bounce data sector via HHDM.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    (hhdm + bounce + 512) as *const u8,
                    out.as_mut_ptr(),
                    crate::storage::SECTOR_BYTES,
                );
            }
        }
        true
    }

    /// Run one request through the bounded model queue and
    /// the device, with exact submit/complete accounting.
    fn store_execute(
        dev: &mut VirtioBlk,
        queue: &mut crate::storage::RequestQueue,
        op: crate::storage::BlockOp,
        sector: u64,
        write_data: Option<&[u8; crate::storage::SECTOR_BYTES]>,
        read_out: Option<&mut [u8; crate::storage::SECTOR_BYTES]>,
    ) -> bool {
        let request = crate::storage::BlockRequest { op, sector };
        if !queue.submit(request) || queue.head() != Some(request) {
            return false;
        }
        // A flush without the negotiated feature is still a
        // counted queue request; durability then rests on the
        // harness write-through cache, recorded in the base
        // record (`flush=virtio|writethrough`).
        let ok = if op == crate::storage::BlockOp::Flush && !dev.flush_supported {
            true
        } else {
            virtio_blk_execute(dev, op, sector, write_data, read_out)
        };
        if queue.complete() != Some(request) {
            return false;
        }
        ok
    }

    /// Append one record to the next slot and flush; commit
    /// it as last-good only after both succeed.
    fn store_append(
        dev: &mut VirtioBlk,
        queue: &mut crate::storage::RequestQueue,
        state: &mut crate::storage::StoreState,
        record: crate::storage::Record,
    ) -> bool {
        let sector = crate::storage::encode_record(&record);
        let slot = state.next_slot as u64;
        if !store_execute(
            dev,
            queue,
            crate::storage::BlockOp::Write,
            slot,
            Some(&sector),
            None,
        ) {
            return false;
        }
        if !store_execute(dev, queue, crate::storage::BlockOp::Flush, 0, None, None) {
            return false;
        }
        state.flushes += 1;
        state.commit_append(record);
        true
    }

    /// NW-02 guest net adapter (ADR-095): legacy virtio-net
    /// over the I/O BAR, polling, exactly the NV-07
    /// virtio-blk pattern with a second device class and
    /// two queues (RX 0, TX 1). The kernel owns the device
    /// and the DMA pool; the protocol stack stays in the
    /// future ring-3 net service, which will reach frames
    /// only through the grant-gated ABI v0.8 frame pipe.
    /// DMA frames are Buddy claims retained by
    /// `run_production` (order-2 RX queue + order-2 TX
    /// queue + 8 packet-buffer frames = 16, exact delta in
    /// `[RT-NET-BASE]`); the device-writable ranges are
    /// exactly the RX buffers and both used rings, the
    /// device-readable ranges the TX buffers and both
    /// descriptor/avail rings, audited by physical address
    /// before either queue PFN is published. Only
    /// VIRTIO_NET_F_MAC is negotiated: no checksum/TSO/GSO
    /// offload, no mergeable RX buffers, no control queue.
    /// Buffer ownership transitions go through the NW-01
    /// `BufferPool` model, so double-post and
    /// use-after-complete are rejected by construction.
    #[derive(Clone, Copy)]
    struct VirtioNet {
        io_base: u16,
        pci_device: u64,
        mac: crate::net::Mac,
        rx_queue_size: u16,
        tx_queue_size: u16,
        rx_queue_phys: u64,
        tx_queue_phys: u64,
        buffers_phys: u64,
        hhdm_offset: u64,
        rx_avail_idx: u16,
        tx_avail_idx: u16,
        rx_used_idx: u16,
        tx_used_idx: u16,
        pool: crate::net::BufferPool,
        /// Completed TX frames (reaped from the used ring).
        tx_frames: u64,
        /// RX frames copied out to a caller (self-test or
        /// the frame pipe); classed drops are separate.
        rx_frames: u64,
        /// Classed drops: runt/oversize RX completions and
        /// TX submissions refused with every buffer owned.
        drops: u64,
        /// Frame-pipe calls refused for lack of GRANT_NET.
        eperm: u64,
        /// Init `net_status` queries.
        status_queries: u64,
    }

    impl VirtioNet {
        const fn absent() -> Self {
            Self {
                io_base: 0,
                pci_device: 0,
                mac: [0; 6],
                rx_queue_size: 0,
                tx_queue_size: 0,
                rx_queue_phys: 0,
                tx_queue_phys: 0,
                buffers_phys: 0,
                hhdm_offset: 0,
                rx_avail_idx: 0,
                tx_avail_idx: 0,
                rx_used_idx: 0,
                tx_used_idx: 0,
                pool: crate::net::BufferPool::new(),
                tx_frames: 0,
                rx_frames: 0,
                drops: 0,
                eperm: 0,
                status_queries: 0,
            }
        }

        fn present(&self) -> bool {
            self.io_base != 0 && self.rx_queue_size != 0
        }

        /// RX buffer `index` physical address (2 per frame).
        fn rx_buffer_phys(&self, index: usize) -> u64 {
            self.buffers_phys + (index as u64) * crate::net::BUFFER_BYTES as u64
        }

        /// TX buffer `index` physical address, after the
        /// 4 RX buffer frames.
        fn tx_buffer_phys(&self, index: usize) -> u64 {
            self.buffers_phys
                + (crate::net::RX_BUFFERS as u64 + index as u64) * crate::net::BUFFER_BYTES as u64
        }
    }

    fn net_avail_offset(queue_size: u16) -> u64 {
        u64::from(queue_size) * 16
    }

    fn net_used_offset(queue_size: u16) -> u64 {
        let after_avail = net_avail_offset(queue_size) + 6 + u64::from(queue_size) * 2;
        (after_avail + PAGE_BYTES - 1) & !(PAGE_BYTES - 1)
    }

    fn net_write_desc(
        hhdm_offset: u64,
        queue_phys: u64,
        index: u64,
        addr: u64,
        len: u32,
        flags: u16,
    ) {
        dma_write64(hhdm_offset, queue_phys + index * 16, addr);
        dma_write32(hhdm_offset, queue_phys + index * 16 + 8, len);
        dma_write16(hhdm_offset, queue_phys + index * 16 + 12, flags);
        dma_write16(hhdm_offset, queue_phys + index * 16 + 14, 0);
    }

    /// Publish descriptor `index` on one avail ring and
    /// notify the queue. The caller has already written
    /// the descriptor and the buffer contents.
    fn net_publish(
        io_base: u16,
        hhdm_offset: u64,
        queue_phys: u64,
        queue_size: u16,
        queue_index: u16,
        avail_idx: &mut u16,
        index: u64,
    ) {
        let avail = queue_phys + net_avail_offset(queue_size);
        let slot = u64::from(*avail_idx % queue_size);
        dma_write16(hhdm_offset, avail + 4 + slot * 2, index as u16);
        core::sync::atomic::fence(Ordering::SeqCst);
        *avail_idx = avail_idx.wrapping_add(1);
        dma_write16(hhdm_offset, avail + 2, *avail_idx);
        core::sync::atomic::fence(Ordering::SeqCst);
        port_out16(io_base + 0x10, queue_index);
    }

    /// Post (or repost) RX buffer `index` to the device:
    /// model transition first, then descriptor + avail.
    fn net_post_rx(dev: &mut VirtioNet, index: usize) -> bool {
        if dev.pool.post_rx(index).is_err() {
            return false;
        }
        let buffer = dev.rx_buffer_phys(index);
        net_write_desc(
            dev.hhdm_offset,
            dev.rx_queue_phys,
            index as u64,
            buffer,
            crate::net::BUFFER_BYTES as u32,
            2, // VIRTQ_DESC_F_WRITE
        );
        let (io_base, hhdm, queue_phys, queue_size) = (
            dev.io_base,
            dev.hhdm_offset,
            dev.rx_queue_phys,
            dev.rx_queue_size,
        );
        net_publish(
            io_base,
            hhdm,
            queue_phys,
            queue_size,
            0,
            &mut dev.rx_avail_idx,
            index as u64,
        );
        true
    }

    /// Legacy virtio-net initialization: reset, ACKNOWLEDGE
    /// + DRIVER, feature negotiation (only VIRTIO_NET_F_MAC
    /// accepted, and required so the MAC is authoritative),
    /// RX/TX queue setup over the retained DMA frames, MAC
    /// read from config space, DRIVER_OK, then all 8 RX
    /// buffers posted. Every bound is checked before a
    /// queue PFN is published.
    fn virtio_net_init(
        pci_device: u64,
        io_base: u16,
        rx_queue_phys: u64,
        tx_queue_phys: u64,
        buffers_phys: u64,
        hhdm_offset: u64,
    ) -> Result<VirtioNet, u64> {
        for physical in [rx_queue_phys, tx_queue_phys, buffers_phys] {
            if physical % PAGE_BYTES != 0 || physical >= 0x1_0000_0000 {
                return Err(physical);
            }
        }
        port_out8(io_base + 0x12, 0);
        for _ in 0..100_000 {
            if port_in8(io_base + 0x12) == 0 {
                break;
            }
        }
        if port_in8(io_base + 0x12) != 0 {
            return Err(1);
        }
        port_out8(io_base + 0x12, 0x03);
        let host_features = port_in32(io_base);
        if host_features & crate::net::VIRTIO_NET_F_MAC == 0 {
            return Err(u64::from(host_features));
        }
        port_out32(io_base + 0x04, crate::net::VIRTIO_NET_F_MAC);
        let mut dev = VirtioNet::absent();
        dev.io_base = io_base;
        dev.pci_device = pci_device;
        dev.rx_queue_phys = rx_queue_phys;
        dev.tx_queue_phys = tx_queue_phys;
        dev.buffers_phys = buffers_phys;
        dev.hhdm_offset = hhdm_offset;
        // Zero both queue blocks and the buffer frames
        // through the HHDM before the device can see them.
        // SAFETY: exclusively claimed retained DMA frames.
        unsafe {
            core::ptr::write_bytes(
                (hhdm_offset + rx_queue_phys) as *mut u8,
                0,
                (4 * PAGE_BYTES) as usize,
            );
            core::ptr::write_bytes(
                (hhdm_offset + tx_queue_phys) as *mut u8,
                0,
                (4 * PAGE_BYTES) as usize,
            );
            core::ptr::write_bytes(
                (hhdm_offset + buffers_phys) as *mut u8,
                0,
                (crate::net::BUFFER_FRAMES * PAGE_BYTES) as usize,
            );
        }
        for (queue_index, queue_phys) in [(0u16, rx_queue_phys), (1u16, tx_queue_phys)] {
            port_out16(io_base + 0x0e, queue_index);
            let queue_size = port_in16(io_base + 0x0c);
            if !(8..=256).contains(&queue_size) || !queue_size.is_power_of_two() {
                return Err(u64::from(queue_size));
            }
            let used_end = net_used_offset(queue_size) + 6 + u64::from(queue_size) * 8;
            if used_end > 4 * PAGE_BYTES {
                return Err(used_end);
            }
            // Suppress used-ring interrupts (polling, IOAPIC
            // untouched), then publish the queue PFN.
            dma_write16(hhdm_offset, queue_phys + net_avail_offset(queue_size), 1);
            core::sync::atomic::fence(Ordering::SeqCst);
            port_out32(io_base + 0x08, (queue_phys >> 12) as u32);
            if queue_index == 0 {
                dev.rx_queue_size = queue_size;
            } else {
                dev.tx_queue_size = queue_size;
            }
        }
        // MAC from device config space (offset 0x14 in the
        // legacy I/O layout); must be a unicast address.
        for (index, byte) in dev.mac.iter_mut().enumerate() {
            *byte = port_in8(io_base + 0x14 + index as u16);
        }
        if dev.mac == [0; 6] || dev.mac[0] & 1 != 0 {
            return Err(2);
        }
        // DRIVER_OK, then post the whole RX ring.
        port_out8(io_base + 0x12, 0x07);
        if port_in8(io_base + 0x12) & 0x07 != 0x07 {
            return Err(3);
        }
        for index in 0..crate::net::RX_BUFFERS {
            if !net_post_rx(&mut dev, index) {
                return Err(4);
            }
        }
        Ok(dev)
    }

    /// Reap completed TX buffers from the used ring
    /// (non-blocking); returns how many completed.
    fn net_reap_tx(dev: &mut VirtioNet) -> u64 {
        let mut reaped = 0u64;
        let used = dev.tx_queue_phys + net_used_offset(dev.tx_queue_size);
        while dma_read16(dev.hhdm_offset, used + 2) != dev.tx_used_idx {
            let slot = u64::from(dev.tx_used_idx % dev.tx_queue_size);
            // SAFETY: used ring in the retained queue frame.
            let used_id = unsafe {
                core::ptr::read_volatile((dev.hhdm_offset + used + 4 + slot * 8) as *const u32)
            };
            dev.tx_used_idx = dev.tx_used_idx.wrapping_add(1);
            if used_id >= crate::net::TX_BUFFERS as u32
                || dev.pool.complete_tx(used_id as usize).is_err()
            {
                // Device completed a buffer we never
                // submitted: classed drop, state preserved.
                dev.drops += 1;
                continue;
            }
            dev.tx_frames += 1;
            reaped += 1;
        }
        if reaped > 0 {
            let _isr = port_in8(dev.io_base + 0x13);
        }
        reaped
    }

    /// Submit one raw frame for transmission. `Err(())` is
    /// the caller's -EAGAIN: every TX buffer is
    /// device-owned even after reaping completions.
    fn net_tx(dev: &mut VirtioNet, frame: &[u8]) -> Result<(), ()> {
        net_reap_tx(dev);
        let Some(index) = dev.pool.next_free_tx() else {
            dev.drops += 1;
            return Err(());
        };
        if dev.pool.claim_tx(index).is_err() || dev.pool.submit_tx(index, frame.len()).is_err() {
            dev.drops += 1;
            return Err(());
        }
        let buffer = dev.tx_buffer_phys(index);
        // SAFETY: TX buffer frame via HHDM, exclusively
        // owned and not yet device-owned at copy time.
        unsafe {
            core::ptr::write_bytes(
                (dev.hhdm_offset + buffer) as *mut u8,
                0,
                crate::net::VIRTIO_NET_HEADER_BYTES,
            );
            core::ptr::copy_nonoverlapping(
                frame.as_ptr(),
                (dev.hhdm_offset + buffer + crate::net::VIRTIO_NET_HEADER_BYTES as u64) as *mut u8,
                frame.len(),
            );
        }
        net_write_desc(
            dev.hhdm_offset,
            dev.tx_queue_phys,
            index as u64,
            buffer,
            (crate::net::VIRTIO_NET_HEADER_BYTES + frame.len()) as u32,
            0,
        );
        let (io_base, hhdm, queue_phys, queue_size) = (
            dev.io_base,
            dev.hhdm_offset,
            dev.tx_queue_phys,
            dev.tx_queue_size,
        );
        net_publish(
            io_base,
            hhdm,
            queue_phys,
            queue_size,
            1,
            &mut dev.tx_avail_idx,
            index as u64,
        );
        Ok(())
    }

    /// Poll one completed RX frame into `out` (bounded:
    /// at most one full ring of completions per call,
    /// classed drops counted and reposted, never a spin).
    /// `Err(())` is the caller's -EAGAIN.
    fn net_rx(
        dev: &mut VirtioNet,
        out: &mut [u8; crate::net::MAX_FRAME_BYTES],
    ) -> Result<usize, ()> {
        let used = dev.rx_queue_phys + net_used_offset(dev.rx_queue_size);
        for _ in 0..crate::net::RX_BUFFERS {
            if dma_read16(dev.hhdm_offset, used + 2) == dev.rx_used_idx {
                return Err(());
            }
            let slot = u64::from(dev.rx_used_idx % dev.rx_queue_size);
            // SAFETY: used ring in the retained queue frame.
            let (used_id, used_len) = unsafe {
                (
                    core::ptr::read_volatile((dev.hhdm_offset + used + 4 + slot * 8) as *const u32),
                    core::ptr::read_volatile(
                        (dev.hhdm_offset + used + 4 + slot * 8 + 4) as *const u32,
                    ),
                )
            };
            dev.rx_used_idx = dev.rx_used_idx.wrapping_add(1);
            let _isr = port_in8(dev.io_base + 0x13);
            if used_id >= crate::net::RX_BUFFERS as u32 {
                dev.drops += 1;
                continue;
            }
            let index = used_id as usize;
            let frame_len = (used_len as usize)
                .checked_sub(crate::net::VIRTIO_NET_HEADER_BYTES)
                .unwrap_or(0);
            match dev.pool.complete_rx(index, frame_len) {
                Ok(None) => {}
                Ok(Some(_class)) => {
                    // Runt/oversize: classed drop, repost.
                    dev.drops += 1;
                    let _ = net_post_rx(dev, index);
                    continue;
                }
                Err(_) => {
                    dev.drops += 1;
                    continue;
                }
            }
            let buffer = dev.rx_buffer_phys(index);
            // SAFETY: filled RX buffer via HHDM; length was
            // class-checked by the ownership model above.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    (dev.hhdm_offset + buffer + crate::net::VIRTIO_NET_HEADER_BYTES as u64)
                        as *const u8,
                    out.as_mut_ptr(),
                    frame_len,
                );
            }
            if dev.pool.copy_out_rx(index).is_err() || dev.pool.release_rx(index).is_err() {
                dev.drops += 1;
                continue;
            }
            dev.rx_frames += 1;
            let _ = net_post_rx(dev, index);
            return Ok(frame_len);
        }
        Err(())
    }

    fn write_mac(mac: &crate::net::Mac) {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        for (index, byte) in mac.iter().enumerate() {
            if index > 0 {
                serial::write_str(":");
            }
            serial::write_bytes(&[HEX[usize::from(byte >> 4)], HEX[usize::from(byte & 0xf)]]);
        }
    }

    /// NW-02 raw-frame proof, run once before first
    /// dispatch when a NIC is present: ARP-request the
    /// slirp gateway (10.0.2.2) from the static node
    /// address through the same `net_tx`/`net_rx` pipe
    /// the frame-pipe syscalls use, and require the exact
    /// ARP reply back. Bounded polls only; any other
    /// frame, drop or timeout is a classed failure detail
    /// for the caller's retained fail, never a hang and
    /// never a silent pass. Returns (gateway MAC, rx_len).
    fn net_selftest(dev: &mut VirtioNet) -> Result<(crate::net::Mac, u64), u64> {
        let request = crate::net::ArpPacket {
            opcode: crate::net::ARP_OP_REQUEST,
            sender_mac: dev.mac,
            sender_ip: crate::net::DEFAULT_IP,
            target_mac: [0; 6],
            target_ip: crate::net::GATEWAY_IP,
        };
        let mut frame = [0u8; crate::net::MAX_FRAME_BYTES];
        let built = crate::net::build_arp_frame(&crate::net::BROADCAST_MAC, &request, &mut frame)
            .map_err(|_| 1u64)?;
        // Pad to the 60-byte Ethernet minimum (FCS excluded);
        // ARP parsing ignores the padding.
        let tx_len = built.max(60);
        net_tx(dev, &frame[..tx_len]).map_err(|_| 2u64)?;
        // Wait for the TX completion (bounded spin, the
        // virtio-blk completion discipline).
        let mut completed = false;
        for _ in 0..10_000_000u64 {
            if net_reap_tx(dev) > 0 {
                completed = true;
                break;
            }
            core::hint::spin_loop();
        }
        if !completed || dev.tx_frames != 1 {
            return Err(3);
        }
        // Poll for the ARP reply (bounded; slirp answers
        // internally, no host network is involved).
        let mut reply = [0u8; crate::net::MAX_FRAME_BYTES];
        for _ in 0..50_000_000u64 {
            match net_rx(dev, &mut reply) {
                Ok(len) => {
                    let parsed =
                        crate::net::parse_frame(&reply[..len], &dev.mac, &crate::net::DEFAULT_IP)
                            .map_err(|_| 4u64)?;
                    return match parsed {
                        crate::net::ParsedFrame::Arp { packet, .. }
                            if packet.opcode == crate::net::ARP_OP_REPLY
                                && packet.sender_ip == crate::net::GATEWAY_IP
                                && packet.target_ip == crate::net::DEFAULT_IP
                                && packet.target_mac == dev.mac =>
                        {
                            Ok((packet.sender_mac, len as u64))
                        }
                        _ => Err(5),
                    };
                }
                Err(()) => core::hint::spin_loop(),
            }
        }
        Err(6)
    }

    struct UnifiedContext {
        table: um::UnifiedTable,
        lock: IrqLock,
        expect: Expectations,
        user_frames: [UserFrame; 8],
        user_roots: [u64; 8],
        slot_pid: [u64; 8],
        spawn: SpawnTable,
        /// NV-05 supervisor accounting (production only).
        supervisor: Supervisor,
        pending: Option<Pending>,
        waiting_for: u64,
        /// NV-03 IPC channels + console input state.
        ipc: IpcTable,
        /// Parked recv buffer VA per user slot (0 = not parked).
        recv_ptr: [u64; 8],
        recv_chan: [u64; 8],
        ipc_send_efault: u64,
        ipc_recv_efault: u64,
        ipc_recv_einval: u64,
        write_epipe: u64,
        console_out_msgs: u64,
        console_out_bytes: u64,
        elf_loads: u64,
        elf_rejects: u64,
        line: LineDiscipline,
        input_armed: bool,
        injected_index: usize,
        injected_bytes: u64,
        serial_bytes: u64,
        console_polls: u64,
        console_line_len: u64,
        console_lines: u64,
        ack_received: bool,
        /// NV-06 operator phase: command/power accounting,
        /// parked `opcmd` buffer VA (0 = not parked; console
        /// input is consumed only while parked), deferred
        /// kill target (0 = none) and kill probe counters.
        operator: OperatorState,
        opcmd_ptr: u64,
        /// NV-07 storage: mounted tiny-filesystem state, the
        /// legacy virtio-blk device and the bounded request
        /// queue. Absent in the isolated profile.
        store: crate::storage::StoreState,
        store_dev: VirtioBlk,
        store_queue: crate::storage::RequestQueue,
        /// NW-02 net device + frame-pipe counters. Absent
        /// (present()=false) in the isolated profile and
        /// when no NIC is attached; probes still count.
        net_dev: VirtioNet,
        /// NV-08 inventory/health accounting: Buddy RAM
        /// frames discovered at mount and health queries.
        ram_frames: u64,
        node_health_queries: u64,
        kill_pending: u64,
        kill_esrch: u64,
        kill_eperm: u64,
        init_syscalls: u64,
        init_getpid: u64,
        spawn_ok: u64,
        spawn_enoent: u64,
        spawn_eagain: u64,
        wait_ok: u64,
        wait_echild: u64,
        reaps: u64,
        child_exits: u64,
        child_kills: u64,
        reap_cr3_loads: u64,
        kernel_root: u64,
        /// Production mode (NV-01b): init syscall script,
        /// [RT-INIT-*] records, kill/fail terminals. Isolated
        /// mode keeps the NV-01a exact-exit script.
        production: bool,
        hhdm_offset: u64,
        getpid: u64,
        syscalls: u64,
        enosys: u64,
        write_ok: u64,
        write_efault: u64,
        write_einval: u64,
        sleep_einval: u64,
        /// 0 clean, 1 kill, 2 fail (production only).
        terminal: u64,
        init_faults: u64,
        actual_cr3_loads: u64,
        setup_loads: u64,
        worker_heap_allocs: u64,
        worker_heap_frees: u64,
    }

    struct SyncCell<T>(UnsafeCell<T>);
    // SAFETY: single BSP; exactly one context runs at a time
    // (worker, user handler, tick handler with IF clear, or boot
    // dispatcher/idle), so every access is serialized by the
    // switch discipline itself.
    unsafe impl<T> Sync for SyncCell<T> {}

    static CONTEXT: SyncCell<Option<UnifiedContext>> = SyncCell(UnsafeCell::new(None));
    static BOOT_TCB: SyncCell<Tcb> = SyncCell(UnsafeCell::new(Tcb::new(0)));
    static WORKER_TCBS: SyncCell<[Tcb; 4]> = SyncCell(UnsafeCell::new([
        Tcb::new(1),
        Tcb::new(2),
        Tcb::new(3),
        Tcb::new(4),
    ]));
    static HEAP: SyncCell<Option<KernelHeap<'static>>> = SyncCell(UnsafeCell::new(None));
    static ARENA_BASE: AtomicU64 = AtomicU64::new(0);
    static CURRENT_TCB: AtomicU64 = AtomicU64::new(0);
    static IN_HANDLER: AtomicBool = AtomicBool::new(false);
    static ABORT: AtomicU32 = AtomicU32::new(0);
    #[cfg(feature = "qemu-unified-sched-test")]
    static DOMAIN_OWNER: PhysicalMemoryDomainOwner = PhysicalMemoryDomainOwner::new();

    pub(super) fn is_installed() -> bool {
        // SAFETY: see SyncCell note; read-only presence check.
        unsafe { (*CONTEXT.0.get()).is_some() }
    }

    fn ctx() -> &'static mut UnifiedContext {
        // SAFETY: see SyncCell note; installed before the first
        // dispatch and removed after teardown.
        unsafe { (*CONTEXT.0.get()).as_mut().expect("unified context") }
    }

    fn boot_tcb() -> *mut Tcb {
        BOOT_TCB.0.get()
    }

    fn worker_tcb(id: u64) -> *mut Tcb {
        // SAFETY: see SyncCell note; id is a worker id (1..=4)
        // by construction in both geometries.
        unsafe { WORKER_TCBS.0.get().cast::<Tcb>().add((id - 1) as usize) }
    }

    fn heap() -> &'static mut KernelHeap<'static> {
        // SAFETY: see SyncCell note.
        unsafe { (*HEAP.0.get()).as_mut().expect("heap installed") }
    }

    fn cli() {
        // SAFETY: clearing IF is always safe.
        unsafe { core::arch::asm!("cli", options(nomem, nostack)) }
    }

    fn sti() {
        // SAFETY: callers restore IF only in worker code, where a
        // tick delivery is handled by design.
        unsafe { core::arch::asm!("sti", options(nomem, nostack)) }
    }

    fn if_enabled() -> bool {
        let flags: u64;
        // SAFETY: pushfq/pop reads RFLAGS without side effects.
        unsafe {
            core::arch::asm!("pushfq", "pop {}", out(reg) flags, options(nomem));
        }
        flags & (1 << 9) != 0
    }

    fn check_queue() {
        if !ctx().table.validate() {
            fail("queue", ctx().table.queue_len() as u64);
        }
    }

    /// Switch the running worker back to the boot dispatcher. The
    /// model transition (yield/sleep/exit/preempt/deferred) has
    /// already happened, so boot regains control with no current
    /// entity. Resumable workers return here when redispatched.
    fn switch_worker_to_boot(id: u64, class: &str) {
        let tcb = worker_tcb(id);
        // SAFETY: outgoing worker TCB, IF clear, exclusively owned.
        unsafe {
            (*tcb).state = match ctx().table.state(id) {
                Some(um::EntityState::Ready) => ThreadState::Ready.as_u32(),
                Some(um::EntityState::Exited) => ThreadState::Exited.as_u32(),
                _ => ThreadState::Retained.as_u32(),
            };
            CURRENT_TCB.store(boot_tcb() as u64, Ordering::Relaxed);
            context_switch(
                core::ptr::addr_of_mut!((*tcb).saved_rsp),
                (*boot_tcb()).saved_rsp,
            );
        }
        if CURRENT_TCB.load(Ordering::Relaxed) != tcb as u64 || ctx().table.current() != Some(id) {
            fail(class, id);
        }
    }

    struct LockGuard {
        saved_if: bool,
    }

    fn lock_acquire() -> LockGuard {
        let saved_if = if_enabled();
        cli();
        match ctx().lock.acquire(saved_if) {
            Ok(saved) => LockGuard { saved_if: saved },
            Err(_) => fail("irq-alloc", 1),
        }
    }

    fn lock_release(guard: LockGuard) {
        let restored = match ctx().lock.release(guard.saved_if) {
            Ok(restored) => restored,
            Err(_) => fail("lock", 2),
        };
        if restored {
            sti();
            maybe_deferred_preempt();
        } else {
            cli();
        }
    }

    /// Deferred preemption at unlock (KH-02 discipline). Normally
    /// finds nothing: the tick handler acts at expiry itself and
    /// IF is clear inside the lock. Counted when it fires; the
    /// snapshot reports the observed count honestly.
    fn maybe_deferred_preempt() {
        let Some(id) = ctx().table.current() else {
            return;
        };
        if ctx().table.kind(id) != Some(um::EntityKind::KernelWorker) {
            return;
        }
        cli();
        let Some(from) = ctx().table.deferred_preempt() else {
            sti();
            return;
        };
        check_queue();
        exceptions::userpreempt::clear_need_resched();
        write_preempt_count(from);
        switch_worker_to_boot(from, "quantum");
        sti();
    }

    fn write_preempt_count(id: u64) {
        let tcb = worker_tcb(id);
        // SAFETY: worker suspended with IF clear; volatile write
        // for the safeguard spin read.
        unsafe {
            core::ptr::write_volatile(
                core::ptr::addr_of_mut!((*tcb).preempt_count),
                ctx().table.entity_preemptions(id),
            );
        }
    }

    fn locked_alloc(size: usize, align: usize) -> usize {
        let guard = lock_acquire();
        if ctx().lock.check_heap_entry().is_err() {
            fail("irq-alloc", 2);
        }
        let offset = match heap().allocate(size, align) {
            Ok(offset) => offset,
            Err(error) => fail("heap-alloc", error as u64),
        };
        lock_release(guard);
        offset
    }

    fn locked_free(offset: usize) {
        let guard = lock_acquire();
        if ctx().lock.check_heap_entry().is_err() {
            fail("irq-alloc", 3);
        }
        if heap().free(offset).is_err() {
            fail("accounting", offset as u64);
        }
        lock_release(guard);
    }

    fn block_pattern(id: u64, block: usize, index: usize) -> u8 {
        (id as usize * 37 + block * 11 + index) as u8
    }

    fn worker_heap_alloc(id: u64, block: usize) -> usize {
        let size = heap_block_bytes(id as u32);
        let offset = locked_alloc(size, 16);
        let base = ARENA_BASE.load(Ordering::Relaxed);
        // SAFETY: live block of `size` bytes, exclusively owned.
        let payload =
            unsafe { core::slice::from_raw_parts_mut((base + offset as u64) as *mut u8, size) };
        for (index, byte) in payload.iter_mut().enumerate() {
            *byte = block_pattern(id, block, index);
        }
        ctx().worker_heap_allocs += 1;
        offset
    }

    fn worker_heap_free(id: u64, block: usize, offset: usize) -> bool {
        let size = heap_block_bytes(id as u32);
        let base = ARENA_BASE.load(Ordering::Relaxed);
        // SAFETY: as in worker_heap_alloc; still exclusively owned.
        let payload =
            unsafe { core::slice::from_raw_parts((base + offset as u64) as *const u8, size) };
        let intact = payload
            .iter()
            .enumerate()
            .all(|(index, &byte)| byte == block_pattern(id, block, index));
        if !intact {
            return false;
        }
        locked_free(offset);
        ctx().worker_heap_frees += 1;
        true
    }

    fn yield_now(id: u64) {
        cli();
        if ctx().lock.check_switch().is_err() {
            fail("lock", id);
        }
        if ctx().table.yield_current(id).is_err() {
            fail("yield", id);
        }
        check_queue();
        exceptions::userpreempt::clear_need_resched();
        switch_worker_to_boot(id, "yield");
        sti();
    }

    fn sleep_now(id: u64, duration: u64) {
        cli();
        if ctx().lock.check_switch().is_err() {
            fail("lock", id);
        }
        let now = u64::from(exceptions::userpreempt::tick_cell());
        if ctx().table.sleep_current(id, now, duration).is_err() {
            fail("sleep", id);
        }
        check_queue();
        exceptions::userpreempt::clear_need_resched();
        switch_worker_to_boot(id, "wake");
        sti();
    }

    /// Final handoff from a worker to boot; never returns.
    #[no_mangle]
    extern "C" fn zyros_unified_thread_exit(tcb: *mut Tcb, result: u64) -> ! {
        cli();
        // SAFETY: trampoline passes this worker's TCB pointer.
        let id = u64::from(unsafe { (*tcb).id });
        if !(1..=ctx().table.workers()).contains(&id) || unsafe { !(*tcb).canary_intact() } {
            fail("canary", id);
        }
        if ctx().table.exit_current(id, result).is_err() {
            fail("state", id);
        }
        check_queue();
        exceptions::userpreempt::clear_need_resched();
        // SAFETY: as above; never resumed.
        unsafe {
            (*tcb).result = result;
        }
        switch_worker_to_boot(id, "state");
        fail("state", id + 100);
    }

    /// Scripted worker body: initial staggered sleep (forces the
    /// all-blocked idle window with the other entities), compute
    /// with locked heap blocks interleaved, preemption safeguard
    /// spin, exactly four yields freeing the remaining blocks,
    /// second sleep, exit. Runs with IF=1; never logs.
    extern "C" fn worker_entry(arg: u64) -> u64 {
        let id = arg;
        let tcb = worker_tcb(id);
        sleep_now(id, um::initial_sleep_ticks(id));
        let seed = 0x5a59_524f_5355_4e49u64 ^ (id << 8) ^ id;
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
        let mut blocks = [usize::MAX; um::WORKER_HEAP_BLOCKS as usize];
        let rounds = um::WORKER_HEAP_BLOCKS;
        let chunk = um::WORKER_WORK_UNITS / rounds;
        for round in 0..rounds {
            let target = chunk * (round + 1);
            while work < target {
                for _ in 0..256 {
                    mix = mix.rotate_left(7) ^ work.wrapping_mul(0x2545_f491_4f6c_dd1d);
                    mix ^= mix >> 29;
                    work += 1;
                    if work >= target {
                        break;
                    }
                }
                core::hint::black_box(&pattern);
                if !verify(&pattern) {
                    // SAFETY: current worker TCB.
                    unsafe { (*tcb).pattern_errors += 1 };
                    return 0;
                }
                if ABORT.load(Ordering::Relaxed) != 0 {
                    return 0;
                }
            }
            // SAFETY: current worker TCB.
            unsafe {
                core::ptr::write_volatile(core::ptr::addr_of_mut!((*tcb).work_count), work);
            }
            blocks[round as usize] = worker_heap_alloc(id, round as usize);
            if round >= 4
                && !worker_heap_free(id, (round - 4) as usize, blocks[(round - 4) as usize])
            {
                // SAFETY: current worker TCB.
                unsafe { (*tcb).pattern_errors += 1 };
                return 0;
            }
        }
        loop {
            // SAFETY: schedule writes preempt_count with IF clear
            // while this worker is suspended; volatile read here.
            let preemptions =
                unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*tcb).preempt_count)) };
            if preemptions >= um::MIN_PREEMPTIONS || ABORT.load(Ordering::Relaxed) != 0 {
                break;
            }
            core::hint::spin_loop();
        }
        for step in 0..um::WORKER_YIELDS {
            for _ in 0..8192 {
                mix = mix.rotate_left(7) ^ mix.wrapping_mul(0x2545_f491_4f6c_dd1d);
                mix ^= mix >> 29;
            }
            core::hint::black_box(&pattern);
            if !verify(&pattern) {
                // SAFETY: current worker TCB.
                unsafe { (*tcb).pattern_errors += 1 };
                return 0;
            }
            let block = 4 + step as usize;
            if !worker_heap_free(id, block, blocks[block]) {
                // SAFETY: current worker TCB.
                unsafe { (*tcb).pattern_errors += 1 };
                return 0;
            }
            if ABORT.load(Ordering::Relaxed) != 0 {
                return 0;
            }
            yield_now(id);
        }
        sleep_now(id, um::worker_second_sleep_ticks(id));
        core::hint::black_box(mix);
        (id << 32) | um::WORKER_WORK_UNITS
    }

    /// Production worker body (NV-01b): the GATE-02a schedpol
    /// script verbatim — 6M work units over 16 rounds with a
    /// locked heap block per round (free lag 8), preemption
    /// safeguard spin, exactly 8 yields freeing blocks 8..12,
    /// sleep(4*id), free blocks 12..16, sleep(4*id), exit.
    /// Runs with IF=1 on its guarded stack; never logs. The
    /// safeguard spin is sound under the unified dispatcher
    /// even solo: quantum expiry always preempts to boot.
    extern "C" fn prod_worker_entry(arg: u64) -> u64 {
        let id = arg;
        let tcb = worker_tcb(id);
        let seed = 0x5a59_524f_5350_4f4cu64 ^ (id << 8) ^ id;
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
        let mut blocks = [usize::MAX; um::PROD_WORKER_HEAP_BLOCKS as usize];
        let rounds = um::PROD_WORKER_HEAP_BLOCKS;
        let chunk = um::PROD_WORKER_WORK_UNITS / rounds;
        for round in 0..rounds {
            let target = chunk * (round + 1);
            while work < target {
                for _ in 0..256 {
                    mix = mix.rotate_left(7) ^ work.wrapping_mul(0x2545_f491_4f6c_dd1d);
                    mix ^= mix >> 29;
                    work += 1;
                    if work >= target {
                        break;
                    }
                }
                core::hint::black_box(&pattern);
                if !verify(&pattern) {
                    // SAFETY: current worker TCB.
                    unsafe { (*tcb).pattern_errors += 1 };
                    return 0;
                }
                if ABORT.load(Ordering::Relaxed) != 0 {
                    return 0;
                }
            }
            // SAFETY: current worker TCB.
            unsafe {
                core::ptr::write_volatile(core::ptr::addr_of_mut!((*tcb).work_count), work);
            }
            blocks[round as usize] = worker_heap_alloc(id, round as usize);
            if round >= 8
                && !worker_heap_free(id, (round - 8) as usize, blocks[(round - 8) as usize])
            {
                // SAFETY: current worker TCB.
                unsafe { (*tcb).pattern_errors += 1 };
                return 0;
            }
        }
        loop {
            // SAFETY: dispatcher writes preempt_count with IF
            // clear while this worker is suspended; volatile
            // read here.
            let preemptions =
                unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*tcb).preempt_count)) };
            if preemptions >= um::MIN_PREEMPTIONS || ABORT.load(Ordering::Relaxed) != 0 {
                break;
            }
            core::hint::spin_loop();
        }
        for step in 0..um::PROD_WORKER_YIELDS {
            for _ in 0..8192 {
                mix = mix.rotate_left(7) ^ mix.wrapping_mul(0x2545_f491_4f6c_dd1d);
                mix ^= mix >> 29;
            }
            core::hint::black_box(&pattern);
            if !verify(&pattern) {
                // SAFETY: current worker TCB.
                unsafe { (*tcb).pattern_errors += 1 };
                return 0;
            }
            if step < 4 {
                let block = 8 + step as usize;
                if !worker_heap_free(id, block, blocks[block]) {
                    // SAFETY: current worker TCB.
                    unsafe { (*tcb).pattern_errors += 1 };
                    return 0;
                }
            }
            if ABORT.load(Ordering::Relaxed) != 0 {
                return 0;
            }
            yield_now(id);
        }
        sleep_now(id, um::prod_worker_sleep_ticks(id));
        for block in 12..um::PROD_WORKER_HEAP_BLOCKS as usize {
            if !worker_heap_free(id, block, blocks[block]) {
                // SAFETY: current worker TCB.
                unsafe { (*tcb).pattern_errors += 1 };
                return 0;
            }
        }
        if ABORT.load(Ordering::Relaxed) != 0 {
            return 0;
        }
        sleep_now(id, um::prod_worker_sleep_ticks(id));
        core::hint::black_box(mix);
        (id << 32) | um::PROD_WORKER_WORK_UNITS
    }

    /// CPL3 syscall/fault entry. Authorizes conjunctively against
    /// the running user entity, transitions the unified table,
    /// saves the resume frame and switches back to the boot
    /// dispatcher; never returns. Isolated mode: exact exit
    /// codes, any fault is a classed retained halt (NV-01a has
    /// no kill script). Production mode (GATE-02b init
    /// semantics): write evidence, exit(0) terminal=clean,
    /// non-zero exit terminal=fail, authorized CPL3 fault
    /// terminal=kill with no restart; workers keep dispatching
    /// after a kill/fail until every entity is terminal.
    /// If init is wait-blocked on `pid`, reap the zombie in the
    /// spawn table, deliver the status into init's saved frame,
    /// wake it exactly once, and queue the frame reap for the
    /// dispatcher service.

    /// NV-05 supervision records. Init drives the restart loop
    /// (spawn/wait/sleep-backoff); the supervisor model decides
    /// policy/budget/backoff and these records are its exact
    /// evidence. A failed service never stops the node.
    fn record_svc_exit(context: &mut UnifiedContext, pid: u64, status: u64, killed: bool) {
        if !context.production {
            return;
        }
        let now = u64::from(exceptions::userpreempt::tick_cell());
        let Some((def, action, restarts, ready_tick)) =
            context.supervisor.terminate(pid, status, killed, now)
        else {
            return;
        };
        serial::write_str("[RT-SVC-EXIT] svc=");
        serial::write_dec_u64(def.id);
        serial::write_str(" name=");
        serial::write_str(def.name);
        serial::write_str(" pid=");
        serial::write_dec_u64(pid);
        serial::write_str(" status=");
        serial::write_dec_u64(status);
        serial::write_str(if killed || status != 0 {
            " class=failure"
        } else {
            " class=success"
        });
        serial::write_str(" action=");
        serial::write_str(action.as_str());
        serial::write_str(" restarts=");
        serial::write_dec_u64(restarts);
        serial::write_str(" ready_tick=");
        serial::write_dec_u64(ready_tick);
        serial::write_str("\r\n");
        if action == ServiceAction::Failed {
            serial::write_str("[RT-SVC-FAILED] svc=");
            serial::write_dec_u64(def.id);
            serial::write_str(" name=");
            serial::write_str(def.name);
            serial::write_str(" starts=");
            serial::write_dec_u64(restarts + 1);
            serial::write_str(" restarts=");
            serial::write_dec_u64(restarts);
            serial::write_str(" class=budget-exhausted node=up\r\n");
        }
    }

    fn record_svc_heartbeat(context: &mut UnifiedContext, pid: u64) {
        let Some((id, count)) = context.supervisor.heartbeat(pid) else {
            fail("svc-heartbeat", pid);
        };
        let def = Supervisor::def(id).unwrap_or_else(|| fail("svc-heartbeat", id));
        serial::write_str("[RT-SVC-HEARTBEAT] svc=");
        serial::write_dec_u64(id);
        serial::write_str(" name=");
        serial::write_str(def.name);
        serial::write_str(" pid=");
        serial::write_dec_u64(pid);
        serial::write_str(" count=");
        serial::write_dec_u64(count);
        serial::write_str("\r\n");
    }

    fn wake_waiting_parent(context: &mut UnifiedContext, pid: u64, status: u64) {
        if context.waiting_for != pid {
            return;
        }
        context.waiting_for = 0;
        match context.spawn.reap(1, pid) {
            Ok((reaped_status, slot, _)) if reaped_status == status => {
                context.wait_ok += 1;
                context.reaps += 1;
                context.user_frames[0].rax = status;
                context.pending = Some(Pending::Reap { pid, slot, status });
                let init_id = context.table.workers() + 1;
                if context.table.wake_waiter(init_id).is_err() {
                    fail("state", init_id);
                }
            }
            _ => fail("state", pid),
        }
    }

    /// Bounded copyin for send/write payloads (<=128 bytes in
    /// production): same range + leaf discipline as write.
    fn copyin128(
        context: &UnifiedContext,
        root: u64,
        ptr: u64,
        len: u64,
    ) -> Option<[u8; IPC_MSG_BYTES]> {
        if len == 0 || len > IPC_MSG_BYTES as u64 {
            return None;
        }
        validate_write_range(ptr, len).ok()?;
        let (first_page, last_page) = write_page_span(ptr, len);
        let mut buffer = [0u8; IPC_MSG_BYTES];
        let mut copied = 0u64;
        let mut page = first_page;
        loop {
            let entry = walk_leaf(context.hhdm_offset, root, page)?;
            if !leaf_is_writable_user(entry) {
                return None;
            }
            let physical = entry & ADDR_MASK;
            let page_offset = if page == first_page { ptr - page } else { 0 };
            let chunk = core::cmp::min(PAGE_BYTES - page_offset, len - copied);
            for index in 0..chunk {
                // SAFETY: leaf audited present/U/S/writable;
                // byte read through HHDM from the leaf frame.
                buffer[(copied + index) as usize] = unsafe {
                    core::ptr::read_volatile(
                        (context.hhdm_offset + physical + page_offset + index) as *const u8,
                    )
                };
            }
            copied += chunk;
            if page == last_page {
                break;
            }
            page += PAGE_BYTES;
        }
        Some(buffer)
    }

    /// Validate a recv buffer (fixed 128-byte frame) without
    /// copying: range + writable-user leaf on every page.
    fn recv_buffer_valid(context: &UnifiedContext, root: u64, ptr: u64) -> bool {
        if validate_write_range(ptr, IPC_MSG_BYTES as u64).is_err() {
            return false;
        }
        let (first_page, last_page) = write_page_span(ptr, IPC_MSG_BYTES as u64);
        let mut page = first_page;
        loop {
            match walk_leaf(context.hhdm_offset, root, page) {
                Some(entry) if leaf_is_writable_user(entry) => {}
                _ => return false,
            }
            if page == last_page {
                return true;
            }
            page += PAGE_BYTES;
        }
    }

    /// Bounded copyin for one raw net frame (<=1514
    /// bytes): same range + leaf discipline as copyin128
    /// with the frame bound.
    fn copyin_frame(
        context: &UnifiedContext,
        root: u64,
        ptr: u64,
        len: u64,
    ) -> Option<[u8; crate::net::MAX_FRAME_BYTES]> {
        validate_frame_range(ptr, len).ok()?;
        let (first_page, last_page) = write_page_span(ptr, len);
        let mut buffer = [0u8; crate::net::MAX_FRAME_BYTES];
        let mut copied = 0u64;
        let mut page = first_page;
        loop {
            let entry = walk_leaf(context.hhdm_offset, root, page)?;
            if !leaf_is_writable_user(entry) {
                return None;
            }
            let physical = entry & ADDR_MASK;
            let page_offset = if page == first_page { ptr - page } else { 0 };
            let chunk = core::cmp::min(PAGE_BYTES - page_offset, len - copied);
            for index in 0..chunk {
                // SAFETY: leaf audited present/U/S/writable;
                // byte read through HHDM from the leaf frame.
                buffer[(copied + index) as usize] = unsafe {
                    core::ptr::read_volatile(
                        (context.hhdm_offset + physical + page_offset + index) as *const u8,
                    )
                };
            }
            copied += chunk;
            if page == last_page {
                break;
            }
            page += PAGE_BYTES;
        }
        Some(buffer)
    }

    /// Validate a net_recv buffer (1514-byte frame cap)
    /// without copying: range + writable-user leaf on
    /// every spanned page.
    fn frame_buffer_valid(context: &UnifiedContext, root: u64, ptr: u64) -> bool {
        let cap = crate::net::MAX_FRAME_BYTES as u64;
        if validate_frame_range(ptr, cap).is_err() {
            return false;
        }
        let (first_page, last_page) = write_page_span(ptr, cap);
        let mut page = first_page;
        loop {
            match walk_leaf(context.hhdm_offset, root, page) {
                Some(entry) if leaf_is_writable_user(entry) => {}
                _ => return false,
            }
            if page == last_page {
                return true;
            }
            page += PAGE_BYTES;
        }
    }

    /// Copy a delivered message into the receiver's buffer
    /// through HHDM. The buffer was validated when recv was
    /// issued; the receiver cannot run (or unmap) meanwhile.
    fn copyout(context: &UnifiedContext, root: u64, ptr: u64, bytes: &[u8]) {
        let (first_page, _) = write_page_span(ptr, bytes.len() as u64);
        let mut copied = 0u64;
        let mut page = first_page;
        while copied < bytes.len() as u64 {
            let entry = match walk_leaf(context.hhdm_offset, root, page) {
                Some(entry) if leaf_is_writable_user(entry) => entry,
                _ => fail("ipc-copyout", ptr),
            };
            let physical = entry & ADDR_MASK;
            let page_offset = if page == first_page { ptr - page } else { 0 };
            let chunk = core::cmp::min(PAGE_BYTES - page_offset, bytes.len() as u64 - copied);
            for index in 0..chunk {
                // SAFETY: leaf audited above; write via HHDM.
                unsafe {
                    core::ptr::write_volatile(
                        (context.hhdm_offset + physical + page_offset + index) as *mut u8,
                        bytes[(copied + index) as usize],
                    );
                }
            }
            copied += chunk;
            page += PAGE_BYTES;
        }
    }

    fn record_ipc_send(pid: u64, channel: u64, bytes: &[u8], via: &str) {
        serial::write_str("[RT-IPC-SEND] pid=");
        serial::write_dec_u64(pid);
        serial::write_str(" chan=");
        serial::write_dec_u64(channel);
        serial::write_str(" len=");
        serial::write_dec_u64(bytes.len() as u64);
        serial::write_str(" checksum=");
        serial::write_hex_u64(checksum_fnv1a64(bytes));
        serial::write_str(" via=");
        serial::write_str(via);
        serial::write_str("\r\n");
    }

    fn record_ipc_recv(pid: u64, channel: u64, sender: u64, bytes: &[u8]) {
        serial::write_str("[RT-IPC-RECV] pid=");
        serial::write_dec_u64(pid);
        serial::write_str(" chan=");
        serial::write_dec_u64(channel);
        serial::write_str(" len=");
        serial::write_dec_u64(bytes.len() as u64);
        serial::write_str(" checksum=");
        serial::write_hex_u64(checksum_fnv1a64(bytes));
        serial::write_str(" sender=");
        serial::write_dec_u64(sender);
        serial::write_str("\r\n");
    }

    /// Deliver the head message on `channel` to its parked
    /// receiver, if a send just woke one: copyout, set the
    /// saved rax to the message length, wake exactly once.
    fn deliver_woken(context: &mut UnifiedContext, channel: u64, wake_pid: u64) {
        if wake_pid == 0 {
            return;
        }
        let Some((pid, message)) = context.ipc.deliver_blocked(channel) else {
            fail("ipc-deliver", channel);
        };
        if pid != wake_pid {
            fail("ipc-deliver", pid);
        }
        let slot = match context.slot_pid.iter().position(|&p| p == pid) {
            Some(slot) => slot,
            None => fail("ipc-deliver", pid),
        };
        let ptr = context.recv_ptr[slot];
        if ptr == 0 || context.recv_chan[slot] != channel {
            fail("ipc-deliver", pid);
        }
        copyout(
            context,
            context.user_roots[slot],
            ptr,
            &message.bytes[..message.len],
        );
        context.user_frames[slot].rax = message.len as u64;
        context.recv_ptr[slot] = 0;
        record_ipc_recv(pid, channel, message.sender, &message.bytes[..message.len]);
        if pid == 1 && channel == CHAN_CONSOLE_IN && !context.ack_received {
            context.ack_received = true;
        }
        let entity = context.table.workers() + 1 + slot as u64;
        if context.table.wake_ipc(entity).is_err() {
            fail("ipc-wake", entity);
        }
    }

    /// Operator kill delivery (NV-06): terminate a blocked
    /// child as a zombie with status 256 + 9, exactly like a
    /// fault kill but classed as operator action. The caller
    /// (init) reaps it with wait; a supervised target goes
    /// through the supervisor termination decision as well.
    fn deliver_operator_kill(context: &mut UnifiedContext, pid: u64, mode: &str) {
        let status = WAIT_KILL_BASE + KILL_SIGNAL;
        if context.spawn.terminate(pid, status, true).is_err() {
            fail("kill", pid);
        }
        context.ipc.terminate(pid);
        context.child_kills += 1;
        context.operator.note_kill();
        serial::write_str("[RT-KILL] pid=");
        serial::write_dec_u64(pid);
        serial::write_str(" parent=1 signal=");
        serial::write_dec_u64(KILL_SIGNAL);
        serial::write_str(" status=");
        serial::write_dec_u64(status);
        serial::write_str(" mode=");
        serial::write_str(mode);
        serial::write_str(" zombie=1\r\n");
        record_svc_exit(context, pid, status, true);
        let slot = match context.slot_pid.iter().position(|&p| p == pid) {
            Some(slot) => slot,
            None => fail("kill", pid),
        };
        context.recv_ptr[slot] = 0;
        let entity = context.table.workers() + 1 + slot as u64;
        if context.table.kill_entity(entity).is_err() {
            fail("kill", entity);
        }
    }

    /// Deferred kill delivery: the target just blocked
    /// (recv/sleep/wait), so a pending operator kill lands
    /// now and the blocked caller (init) wakes with 0.
    fn maybe_deliver_pending_kill(context: &mut UnifiedContext, pid: u64) {
        if context.kill_pending != pid {
            return;
        }
        context.kill_pending = 0;
        deliver_operator_kill(context, pid, "deferred");
        context.user_frames[0].rax = 0;
        let init_id = context.table.workers() + 1;
        if context.table.wake_waiter(init_id).is_err() {
            fail("kill", init_id);
        }
    }

    /// Console input step, run by the boot dispatcher before
    /// each dispatch (production only): poll COM1 (counted);
    /// consume one byte only while init is parked waiting for
    /// that line -- the NV-03 first-line recv, then each
    /// NV-06 `opcmd` prompt -- and the console-out queue is
    /// empty (echo can never overflow). A real serial byte is
    /// preferred; otherwise one deterministic injected byte,
    /// labelled as such. Echo goes through IPC to the console
    /// service; the first completed line goes to init on
    /// channel 1, later lines are copied into the parked
    /// opcmd buffer, parsed, recorded and returned as a
    /// command code (ack-based script, never sleep-based).
    fn poll_console_input(context: &mut UnifiedContext) {
        if !context.production {
            return;
        }
        context.console_polls += 1;
        let ready = serial::data_ready();
        let waiting_for_line = if context.console_lines == 0 {
            context.input_armed
        } else {
            context.opcmd_ptr != 0
        };
        if !waiting_for_line {
            return;
        }
        if context.ipc.queue_len(CHAN_CONSOLE_OUT) != 0 {
            return;
        }
        let byte = if ready {
            match serial::read_byte_nonblocking() {
                Some(byte) => {
                    context.serial_bytes += 1;
                    byte
                }
                None => return,
            }
        } else if context.injected_index < CONSOLE_INJECTED.len() {
            let byte = CONSOLE_INJECTED[context.injected_index];
            context.injected_index += 1;
            context.injected_bytes += 1;
            byte
        } else {
            return;
        };
        match context.line.feed(byte) {
            LineEvent::Ignored => {}
            LineEvent::Echo(bytes, len) => {
                let wake = match context.ipc.kernel_send(CHAN_CONSOLE_OUT, &bytes[..len]) {
                    Ok(wake) => wake,
                    Err(_) => fail("console-echo", byte as u64),
                };
                record_ipc_send(0, CHAN_CONSOLE_OUT, &bytes[..len], "input");
                deliver_woken(context, CHAN_CONSOLE_OUT, wake);
            }
            LineEvent::Complete => {
                let wake = match context.ipc.kernel_send(CHAN_CONSOLE_OUT, b"\r\n") {
                    Ok(wake) => wake,
                    Err(_) => fail("console-echo", byte as u64),
                };
                record_ipc_send(0, CHAN_CONSOLE_OUT, b"\r\n", "input");
                deliver_woken(context, CHAN_CONSOLE_OUT, wake);
                let mut line_bytes = [0u8; IPC_MSG_BYTES];
                let line_len = context.line.line().len();
                line_bytes[..line_len].copy_from_slice(context.line.line());
                context.line.reset();
                context.console_line_len = line_len as u64;
                context.console_lines += 1;
                serial::write_str("[RT-CONSOLE-LINE] seq=");
                serial::write_dec_u64(context.console_lines);
                serial::write_str(" len=");
                serial::write_dec_u64(line_len as u64);
                serial::write_str(" checksum=");
                serial::write_hex_u64(checksum_fnv1a64(&line_bytes[..line_len]));
                serial::write_str(" source=");
                serial::write_str(if context.serial_bytes == 0 {
                    "injected"
                } else if context.injected_bytes == 0 {
                    "serial"
                } else {
                    "mixed"
                });
                serial::write_str(" injected_bytes=");
                serial::write_dec_u64(context.injected_bytes);
                serial::write_str(" serial_bytes=");
                serial::write_dec_u64(context.serial_bytes);
                serial::write_str("\r\n");
                if context.console_lines == 1 {
                    // NV-03 first line: IPC to init on
                    // channel 1, exactly as before.
                    if line_len > 0 {
                        let wake = match context
                            .ipc
                            .kernel_send(CHAN_CONSOLE_IN, &line_bytes[..line_len])
                        {
                            Ok(wake) => wake,
                            Err(_) => fail("console-line", line_len as u64),
                        };
                        record_ipc_send(0, CHAN_CONSOLE_IN, &line_bytes[..line_len], "input");
                        deliver_woken(context, CHAN_CONSOLE_IN, wake);
                    }
                } else {
                    // NV-06 operator line: copy into the
                    // parked opcmd buffer, parse with the
                    // pure model, record, wake init with the
                    // command code (or -EINVAL unknown/empty).
                    let ptr = context.opcmd_ptr;
                    if ptr == 0 {
                        fail("opcmd", line_len as u64);
                    }
                    context.opcmd_ptr = 0;
                    // Zero-padded full frame: init scans for
                    // the NUL terminator to size `write note`
                    // text (NV-07).
                    copyout(context, context.user_roots[0], ptr, &line_bytes);
                    let command = parse_operator_command(&line_bytes[..line_len]);
                    if !context.operator.note_command(command) {
                        fail("opcmd", command.code());
                    }
                    serial::write_str("[RT-OP-CMD] seq=");
                    serial::write_dec_u64(context.operator.commands());
                    serial::write_str(" cmd=");
                    serial::write_str(command.as_str());
                    serial::write_str(" len=");
                    serial::write_dec_u64(line_len as u64);
                    serial::write_str(" checksum=");
                    serial::write_hex_u64(checksum_fnv1a64(&line_bytes[..line_len]));
                    serial::write_str(" result=");
                    if command.is_known() {
                        serial::write_dec_u64(command.code());
                    } else {
                        serial::write_str("einval");
                    }
                    serial::write_str("\r\n");
                    context.user_frames[0].rax = if command.is_known() {
                        command.code()
                    } else {
                        (-EINVAL) as u64
                    };
                    let init_id = context.table.workers() + 1;
                    if context.table.wake_ipc(init_id).is_err() {
                        fail("opcmd", init_id);
                    }
                }
            }
        }
    }

    pub(super) fn on_user_event(event: UserEvent) {
        let context = ctx();
        let id = match context.table.current() {
            Some(id) if context.table.kind(id) == Some(um::EntityKind::UserProcess) => id,
            _ => fail("auth", event.vector),
        };
        let slot = (id - context.table.workers() - 1) as usize;
        let pid = context.slot_pid[slot];
        if pid == 0 {
            fail("auth", id);
        }
        let root = context.user_roots[slot];
        if !authorize_event(&event, &context.expect, root) {
            fail("auth", event.vector);
        }
        if event.vector != crate::process::SYSCALL_VECTOR {
            // NV-02: a child fault kills only the child; it
            // becomes a zombie, init is woken if waiting, and
            // the dispatcher reaps its frames before redispatch.
            if context.production && pid != 1 {
                let status = WAIT_KILL_BASE + event.vector;
                if context.spawn.terminate(pid, status, true).is_err() {
                    fail("state", pid);
                }
                context.ipc.terminate(pid);
                context.child_kills += 1;
                serial::write_str("[RT-CHILD-KILL] pid=");
                serial::write_dec_u64(pid);
                serial::write_str(" parent=1 vector=");
                serial::write_dec_u64(event.vector);
                serial::write_str(" error=");
                serial::write_dec_u64(event.error_code);
                serial::write_str(" cr2=");
                serial::write_hex_u64(event.cr2);
                serial::write_str(" status=");
                serial::write_dec_u64(status);
                serial::write_str(" resumed=0 zombie=1\r\n");
                record_svc_exit(context, pid, status, true);
                if context.table.kill_current(id).is_err() {
                    fail("state", id);
                }
                wake_waiting_parent(context, pid, status);
                check_queue();
                exceptions::userpreempt::clear_need_resched();
                // SAFETY: dispatcher continuation saved by the
                // entry trampoline; child is terminal.
                unsafe { zyros_uproc_return_to_dispatcher() }
            }
            if context.production && is_authorized_production_kill(&event, pid) {
                context.terminal = 1;
                context.init_faults += 1;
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
                serial::write_dec_u64(context.table.entity_dispatches(id));
                serial::write_str(" syscalls=");
                serial::write_dec_u64(context.syscalls);
                serial::write_str(" resumed=0 terminal=kill\r\n");
                if context.table.kill_current(id).is_err() {
                    fail("state", id);
                }
                check_queue();
                exceptions::userpreempt::clear_need_resched();
                // SAFETY: dispatcher continuation saved by the
                // entry trampoline; init is terminal, never
                // resumed. Kernel stays alive (no restart).
                unsafe { zyros_uproc_return_to_dispatcher() }
            }
            fail("fault", event.cr2);
        }
        context.syscalls += 1;
        if pid == 1 {
            context.init_syscalls += 1;
        }
        let mut frame = event.frame;
        match frame.rax {
            SYS_EXIT => {
                let code = frame.rdi;
                if context.production && pid != 1 {
                    // Child exit: zombie until init waits/reaps.
                    if context.spawn.terminate(pid, code, false).is_err() {
                        fail("state", pid);
                    }
                    context.ipc.terminate(pid);
                    context.child_exits += 1;
                    context.user_frames[slot] = frame;
                    if context.table.exit_current(id, code).is_err() {
                        fail("state", id);
                    }
                    serial::write_str("[RT-CHILD-EXIT] pid=");
                    serial::write_dec_u64(pid);
                    serial::write_str(" parent=1 code=");
                    serial::write_dec_u64(code);
                    serial::write_str(" status=");
                    serial::write_dec_u64(code);
                    serial::write_str(" zombie=1\r\n");
                    record_svc_exit(context, pid, code, false);
                    wake_waiting_parent(context, pid, code);
                } else {
                    if context.production {
                        context.terminal = if code == 0 && context.spawn.unreaped_children(1) == 0 {
                            0
                        } else {
                            2
                        };
                    } else if code != um::USER_EXIT_CODES[slot] {
                        fail("exit", code);
                    }
                    context.user_frames[slot] = frame;
                    if context.table.exit_current(id, code).is_err() {
                        fail("state", id);
                    }
                    if context.production {
                        serial::write_str("[RT-INIT-EXIT] pid=");
                        serial::write_dec_u64(pid);
                        serial::write_str(" code=");
                        serial::write_dec_u64(code);
                        serial::write_str(" dispatches=");
                        serial::write_dec_u64(context.table.entity_dispatches(id));
                        serial::write_str(" syscalls=");
                        serial::write_dec_u64(context.syscalls);
                        serial::write_str(" yields=");
                        serial::write_dec_u64(context.table.entity_yields(id));
                        serial::write_str(if context.terminal == 0 {
                            " terminal=clean\r\n"
                        } else {
                            " terminal=fail\r\n"
                        });
                    }
                }
            }
            SYS_WRITE if context.production => {
                // NV-03: write is IPC to the console service,
                // except the console service itself, whose
                // write is the serial output path it owns.
                let len = frame.rsi;
                let grants = context.spawn.grants_of(pid);
                let is_console = context.ipc.receiver_live(CHAN_CONSOLE_OUT)
                    && context.ipc.receiver(CHAN_CONSOLE_OUT) == pid;
                if len == 0 || len > IPC_MSG_BYTES as u64 {
                    context.write_einval += 1;
                    frame.rax = (-EINVAL) as u64;
                } else if let Some(buffer) = copyin128(context, root, frame.rdi, len) {
                    let bytes = &buffer[..len as usize];
                    if is_console {
                        serial::write_bytes(bytes);
                        serial::write_str("[RT-CONSOLE-OUT] pid=");
                        serial::write_dec_u64(pid);
                        serial::write_str(" len=");
                        serial::write_dec_u64(len);
                        serial::write_str(" checksum=");
                        serial::write_hex_u64(checksum_fnv1a64(bytes));
                        serial::write_str("\r\n");
                        context.console_out_msgs += 1;
                        context.console_out_bytes += len;
                        frame.rax = len;
                    } else {
                        match context.ipc.console_write(pid, grants, bytes) {
                            Ok(wake) => {
                                record_ipc_send(pid, CHAN_CONSOLE_OUT, bytes, "write");
                                if pid == 1 {
                                    serial::write_str("[RT-INIT-WRITE] pid=1 len=");
                                    serial::write_dec_u64(len);
                                    serial::write_str(" checksum=");
                                    serial::write_hex_u64(checksum_fnv1a64(bytes));
                                    serial::write_str("\r\n");
                                    context.write_ok += 1;
                                }
                                frame.rax = len;
                                context.user_frames[slot] = frame;
                                deliver_woken(context, CHAN_CONSOLE_OUT, wake);
                                frame = context.user_frames[slot];
                            }
                            Err(IpcError::Pipe) => {
                                context.write_epipe += 1;
                                frame.rax = (-EPIPE) as u64;
                            }
                            Err(IpcError::Perm) => frame.rax = (-EPERM) as u64,
                            Err(IpcError::Again) => frame.rax = (-EAGAIN) as u64,
                            Err(_) => {
                                context.write_einval += 1;
                                frame.rax = (-EINVAL) as u64;
                            }
                        }
                    }
                } else {
                    context.write_efault += 1;
                    frame.rax = (-EFAULT) as u64;
                }
                context.user_frames[slot] = frame;
                if context.table.syscall_resume(id).is_err() {
                    fail("state", id);
                }
            }
            SYS_YIELD => {
                frame.rax = 0;
                context.user_frames[slot] = frame;
                if context.table.yield_current(id).is_err() {
                    fail("state", id);
                }
            }
            SYS_GETPID => {
                context.getpid += 1;
                if pid == 1 {
                    context.init_getpid += 1;
                }
                frame.rax = pid;
                context.user_frames[slot] = frame;
                if context.table.syscall_resume(id).is_err() {
                    fail("state", id);
                }
            }
            SYS_SLEEP => {
                let ticks = frame.rdi;
                if ticks == 0 || ticks > um::SLEEP_MAX_TICKS {
                    if !context.production {
                        fail("sleep", ticks);
                    }
                    context.sleep_einval += 1;
                    frame.rax = (-EINVAL) as u64;
                    context.user_frames[slot] = frame;
                    if context.table.syscall_resume(id).is_err() {
                        fail("state", id);
                    }
                } else {
                    frame.rax = 0;
                    context.user_frames[slot] = frame;
                    let now = u64::from(exceptions::userpreempt::tick_cell());
                    if context.table.sleep_current(id, now, ticks).is_err() {
                        fail("state", id);
                    }
                    maybe_deliver_pending_kill(context, pid);
                }
            }
            SYS_SPAWN if context.production => {
                if pid != 1 {
                    frame.rax = (-EPERM) as u64;
                } else if frame.rdx != 0
                    && context
                        .supervisor
                        .check_start(
                            frame.rdx,
                            frame.rdi,
                            frame.rsi,
                            u64::from(exceptions::userpreempt::tick_cell()),
                        )
                        .is_err()
                {
                    // NV-05: supervised start refused by policy,
                    // budget, backoff, order or table mismatch.
                    // Classed record, no frames claimed, init
                    // survives; errno distinguishes the class.
                    let error = context
                        .supervisor
                        .check_start(
                            frame.rdx,
                            frame.rdi,
                            frame.rsi,
                            u64::from(exceptions::userpreempt::tick_cell()),
                        )
                        .unwrap_err();
                    context.supervisor.note_reject();
                    let errno = match error {
                        ServiceError::NoEnt => EINVAL,
                        ServiceError::Policy => EPERM,
                        ServiceError::Budget
                        | ServiceError::Backoff
                        | ServiceError::Busy
                        | ServiceError::Order => EAGAIN,
                    };
                    if errno == EAGAIN {
                        context.spawn_eagain += 1;
                    }
                    serial::write_str("[RT-SVC-REJECT] svc=");
                    serial::write_dec_u64(frame.rdx);
                    serial::write_str(" name=");
                    serial::write_str(Supervisor::def(frame.rdx).map_or("unknown", |def| def.name));
                    serial::write_str(" class=");
                    serial::write_str(error.as_str());
                    serial::write_str(" errno=");
                    serial::write_dec_u64(errno as u64);
                    serial::write_str(" frames=0\r\n");
                    frame.rax = (-errno) as u64;
                } else {
                    match context.spawn.check_spawn(frame.rdi, frame.rsi) {
                        Ok(()) => {
                            if context.pending.is_some() {
                                fail("state", pid);
                            }
                            context.pending = Some(Pending::Spawn {
                                image: frame.rdi,
                                grants: frame.rsi,
                                service: frame.rdx,
                            });
                            frame.rax = 0;
                        }
                        Err(SpawnError::NoEnt) => {
                            context.spawn_enoent += 1;
                            frame.rax = (-ENOENT) as u64;
                        }
                        Err(SpawnError::Again) => {
                            context.spawn_eagain += 1;
                            frame.rax = (-EAGAIN) as u64;
                        }
                        Err(SpawnError::InvalidGrant) => {
                            frame.rax = (-EINVAL) as u64;
                        }
                        Err(SpawnError::ReceiverBusy) => {
                            frame.rax = (-EBUSY) as u64;
                        }
                        Err(_) => fail("state", pid),
                    }
                }
                context.user_frames[slot] = frame;
                if context.table.syscall_resume(id).is_err() {
                    fail("state", id);
                }
            }
            SYS_WAIT if context.production => {
                if pid != 1 {
                    frame.rax = (-EPERM) as u64;
                    context.user_frames[slot] = frame;
                    if context.table.syscall_resume(id).is_err() {
                        fail("state", id);
                    }
                } else {
                    match context.spawn.wait_status(1, frame.rdi) {
                        Err(_) => {
                            context.wait_echild += 1;
                            frame.rax = (-ECHILD) as u64;
                            context.user_frames[slot] = frame;
                            if context.table.syscall_resume(id).is_err() {
                                fail("state", id);
                            }
                        }
                        Ok(Some(status)) => {
                            match context.spawn.reap(1, frame.rdi) {
                                Ok((reaped, child_slot, _)) if reaped == status => {
                                    context.wait_ok += 1;
                                    context.reaps += 1;
                                    if context.pending.is_some() {
                                        fail("state", pid);
                                    }
                                    context.pending = Some(Pending::Reap {
                                        pid: frame.rdi,
                                        slot: child_slot,
                                        status,
                                    });
                                }
                                _ => fail("state", frame.rdi),
                            }
                            frame.rax = status;
                            context.user_frames[slot] = frame;
                            if context.table.syscall_resume(id).is_err() {
                                fail("state", id);
                            }
                        }
                        Ok(None) => {
                            context.waiting_for = frame.rdi;
                            context.user_frames[slot] = frame;
                            if context.table.wait_current(id).is_err() {
                                fail("state", id);
                            }
                            maybe_deliver_pending_kill(context, pid);
                        }
                    }
                }
            }
            SYS_SEND if context.production => {
                let channel = frame.rdi;
                let len = frame.rdx;
                let grants = context.spawn.grants_of(pid);
                if channel >= 4 || len == 0 || len > IPC_MSG_BYTES as u64 {
                    let _ = context.ipc.send(pid, grants, channel, b"");
                    frame.rax = (-EINVAL) as u64;
                } else if let Some(buffer) = copyin128(context, root, frame.rsi, len) {
                    match context
                        .ipc
                        .send(pid, grants, channel, &buffer[..len as usize])
                    {
                        Ok(wake) => {
                            record_ipc_send(pid, channel, &buffer[..len as usize], "send");
                            if channel == CHAN_CONSOLE_IN && buffer[0] == 0xb0 {
                                record_svc_heartbeat(context, pid);
                            }
                            frame.rax = len;
                            context.user_frames[slot] = frame;
                            deliver_woken(context, channel, wake);
                            frame = context.user_frames[slot];
                        }
                        Err(IpcError::Perm) => frame.rax = (-EPERM) as u64,
                        Err(IpcError::Again) => frame.rax = (-EAGAIN) as u64,
                        Err(IpcError::Pipe) => frame.rax = (-EPIPE) as u64,
                        Err(_) => frame.rax = (-EINVAL) as u64,
                    }
                } else {
                    context.ipc_send_efault += 1;
                    frame.rax = (-EFAULT) as u64;
                }
                context.user_frames[slot] = frame;
                if context.table.syscall_resume(id).is_err() {
                    fail("state", id);
                }
            }
            SYS_RECV if context.production => {
                let channel = frame.rdi;
                let grants = context.spawn.grants_of(pid);
                if channel >= 4 || frame.rdx != IPC_MSG_BYTES as u64 {
                    context.ipc_recv_einval += 1;
                    frame.rax = (-EINVAL) as u64;
                    context.user_frames[slot] = frame;
                    if context.table.syscall_resume(id).is_err() {
                        fail("state", id);
                    }
                } else if !recv_buffer_valid(context, root, frame.rsi) {
                    context.ipc_recv_efault += 1;
                    frame.rax = (-EFAULT) as u64;
                    context.user_frames[slot] = frame;
                    if context.table.syscall_resume(id).is_err() {
                        fail("state", id);
                    }
                } else {
                    match context.ipc.recv(pid, grants, channel) {
                        Ok(message) => {
                            copyout(context, root, frame.rsi, &message.bytes[..message.len]);
                            record_ipc_recv(
                                pid,
                                channel,
                                message.sender,
                                &message.bytes[..message.len],
                            );
                            if pid == 1 && channel == CHAN_CONSOLE_IN && !context.ack_received {
                                context.ack_received = true;
                            }
                            frame.rax = message.len as u64;
                            context.user_frames[slot] = frame;
                            if context.table.syscall_resume(id).is_err() {
                                fail("state", id);
                            }
                        }
                        Err(IpcError::Block) => {
                            context.recv_ptr[slot] = frame.rsi;
                            context.recv_chan[slot] = channel;
                            context.ipc.note_blocked(pid, channel);
                            if pid == 1 && channel == CHAN_CONSOLE_IN && context.ack_received {
                                context.input_armed = true;
                            }
                            context.user_frames[slot] = frame;
                            if context.table.ipc_current(id).is_err() {
                                fail("state", id);
                            }
                            maybe_deliver_pending_kill(context, pid);
                        }
                        Err(IpcError::Perm) => {
                            frame.rax = (-EPERM) as u64;
                            context.user_frames[slot] = frame;
                            if context.table.syscall_resume(id).is_err() {
                                fail("state", id);
                            }
                        }
                        Err(_) => {
                            context.ipc_recv_einval += 1;
                            frame.rax = (-EINVAL) as u64;
                            context.user_frames[slot] = frame;
                            if context.table.syscall_resume(id).is_err() {
                                fail("state", id);
                            }
                        }
                    }
                }
            }
            SYS_SVC_STATUS if context.production => {
                // NV-05 status data source: init only, packed
                // state/restarts/starts/heartbeats/last_status.
                if pid != 1 {
                    frame.rax = (-EPERM) as u64;
                } else {
                    match context.supervisor.status_word(frame.rdi) {
                        Some(word) => {
                            let def = Supervisor::def(frame.rdi)
                                .unwrap_or_else(|| fail("svc-status", frame.rdi));
                            serial::write_str("[RT-SVC-STATUS] svc=");
                            serial::write_dec_u64(def.id);
                            serial::write_str(" name=");
                            serial::write_str(def.name);
                            serial::write_str(" state=");
                            serial::write_str(match word & 0xff {
                                0 => "idle",
                                1 => "running",
                                2 => "backoff",
                                3 => "stopped",
                                _ => "failed",
                            });
                            for (key, value) in [
                                (" starts=", (word >> 16) & 0xff),
                                (" restarts=", (word >> 8) & 0xff),
                                (" heartbeats=", (word >> 24) & 0xff),
                                (" last_status=", word >> 32),
                            ] {
                                serial::write_str(key);
                                serial::write_dec_u64(value);
                            }
                            serial::write_str("\r\n");
                            frame.rax = word;
                        }
                        None => frame.rax = (-ENOENT) as u64,
                    }
                }
                context.user_frames[slot] = frame;
                if context.table.syscall_resume(id).is_err() {
                    fail("state", id);
                }
            }
            SYS_OPCMD if context.production => {
                // NV-06 operator prompt: init parks until the
                // console line discipline completes a line;
                // poll_console_input copies, parses, records
                // and wakes it with the command code.
                if pid != 1 {
                    frame.rax = (-EPERM) as u64;
                    context.user_frames[slot] = frame;
                    if context.table.syscall_resume(id).is_err() {
                        fail("state", id);
                    }
                } else if frame.rsi != IPC_MSG_BYTES as u64 {
                    frame.rax = (-EINVAL) as u64;
                    context.user_frames[slot] = frame;
                    if context.table.syscall_resume(id).is_err() {
                        fail("state", id);
                    }
                } else if !recv_buffer_valid(context, root, frame.rdi) {
                    frame.rax = (-EFAULT) as u64;
                    context.user_frames[slot] = frame;
                    if context.table.syscall_resume(id).is_err() {
                        fail("state", id);
                    }
                } else if context.operator.power().is_some() || context.opcmd_ptr != 0 {
                    frame.rax = (-EAGAIN) as u64;
                    context.user_frames[slot] = frame;
                    if context.table.syscall_resume(id).is_err() {
                        fail("state", id);
                    }
                } else {
                    context.opcmd_ptr = frame.rdi;
                    context.user_frames[slot] = frame;
                    if context.table.ipc_current(id).is_err() {
                        fail("state", id);
                    }
                }
            }
            SYS_KILL if context.production => {
                // NV-06 operator kill: init-only, live child
                // only. Blocked target terminates now; a
                // Ready target defers delivery to its next
                // block and init wait-blocks until then, so
                // the target syscall accounting stays exact.
                let target = frame.rdi;
                if pid != 1 || target == 1 {
                    context.kill_eperm += 1;
                    frame.rax = (-EPERM) as u64;
                    context.user_frames[slot] = frame;
                    if context.table.syscall_resume(id).is_err() {
                        fail("state", id);
                    }
                } else if !matches!(
                    context.spawn.entry(target),
                    Some(entry) if entry.parent == 1 && entry.state == SpawnState::Live
                ) {
                    context.kill_esrch += 1;
                    frame.rax = (-ESRCH) as u64;
                    context.user_frames[slot] = frame;
                    if context.table.syscall_resume(id).is_err() {
                        fail("state", id);
                    }
                } else {
                    let target_slot = match context.slot_pid.iter().position(|&p| p == target) {
                        Some(target_slot) => target_slot,
                        None => fail("kill", target),
                    };
                    let target_entity = context.table.workers() + 1 + target_slot as u64;
                    if context.table.state(target_entity) == Some(um::EntityState::Blocked) {
                        deliver_operator_kill(context, target, "immediate");
                        frame.rax = 0;
                        context.user_frames[slot] = frame;
                        if context.table.syscall_resume(id).is_err() {
                            fail("state", id);
                        }
                    } else {
                        if context.kill_pending != 0 {
                            fail("kill", target);
                        }
                        context.kill_pending = target;
                        context.user_frames[slot] = frame;
                        if context.table.wait_current(id).is_err() {
                            fail("state", id);
                        }
                    }
                }
            }
            SYS_POWER if context.production => {
                // NV-06 power request: record the request and
                // the reverse-order service stop; init then
                // stops the console service and exits clean,
                // and the mechanism runs in finalize after
                // the controlled tick stop (debug-exit for
                // shutdown, keyboard reset pulse for reboot).
                if pid != 1 {
                    frame.rax = (-EPERM) as u64;
                } else if frame.rdi != POWER_SHUTDOWN && frame.rdi != POWER_REBOOT {
                    frame.rax = (-EINVAL) as u64;
                } else if !context.supervisor.all_terminal() {
                    frame.rax = (-EBUSY) as u64;
                } else if !context.operator.note_power(frame.rdi) {
                    frame.rax = (-EAGAIN) as u64;
                } else {
                    serial::write_str("[RT-POWER] request=");
                    serial::write_str(if frame.rdi == POWER_SHUTDOWN {
                        "shutdown mechanism=debug-exit port=0x501"
                    } else {
                        "reboot mechanism=keyboard-reset port=0x64"
                    });
                    serial::write_str(" deferred=finalize\r\n");
                    // Stop services in reverse start order:
                    // supervised services are already terminal
                    // (checked above); the console service is
                    // stopped next by init over IPC.
                    for (step, svc) in [(1u64, 4u64), (2, 3), (3, 2), (4, 1)] {
                        let def = Supervisor::def(svc).unwrap_or_else(|| fail("power", svc));
                        serial::write_str("[RT-POWER-STOP] step=");
                        serial::write_dec_u64(step);
                        serial::write_str(" svc=");
                        serial::write_dec_u64(svc);
                        serial::write_str(" name=");
                        serial::write_str(def.name);
                        serial::write_str(" state=");
                        serial::write_str(
                            context
                                .supervisor
                                .state(svc)
                                .map_or("unknown", |state| state.as_str()),
                        );
                        serial::write_str(" class=already-terminal\r\n");
                    }
                    // NV-07: flush storage in the stop
                    // sequence, after the supervised services
                    // and before the console stop.
                    if !store_execute(
                        &mut context.store_dev,
                        &mut context.store_queue,
                        crate::storage::BlockOp::Flush,
                        0,
                        None,
                        None,
                    ) {
                        fail("store-flush", context.store.record.seq);
                    }
                    context.store.flushes += 1;
                    serial::write_str("[RT-STORE-FLUSH] seq=");
                    serial::write_dec_u64(context.store.record.seq);
                    serial::write_str(" boot_count=");
                    serial::write_dec_u64(context.store.record.boot_count);
                    serial::write_str(" class=power-stop\r\n");
                    serial::write_str("[RT-POWER-STOP] step=6 svc=0 name=console pid=");
                    serial::write_dec_u64(context.ipc.receiver(CHAN_CONSOLE_OUT));
                    serial::write_str(" state=running class=stop-next\r\n");
                    frame.rax = 0;
                }
                context.user_frames[slot] = frame;
                if context.table.syscall_resume(id).is_err() {
                    fail("state", id);
                }
            }
            SYS_STORE if context.production => {
                // NV-07 note storage: init-only. Write copies
                // the note in, appends a CRC record to the
                // next slot and flushes before returning;
                // read copies the mounted note out (loaded
                // from disk at boot, updated on write) or
                // -ENOENT when no note is stored.
                let op = frame.rdi;
                if pid != 1 {
                    frame.rax = (-EPERM) as u64;
                } else if op == STORE_WRITE_NOTE {
                    let len = frame.rdx;
                    if len == 0 || len > crate::storage::NOTE_MAX_BYTES as u64 {
                        frame.rax = (-EINVAL) as u64;
                        context.user_frames[slot] = frame;
                        if context.table.syscall_resume(id).is_err() {
                            fail("state", id);
                        }
                        check_queue();
                        exceptions::userpreempt::clear_need_resched();
                        // SAFETY: dispatcher continuation, as
                        // at the end of this handler.
                        unsafe { zyros_uproc_return_to_dispatcher() }
                    }
                    match copyin128(context, root, frame.rsi, len) {
                        Some(buffer) if crate::storage::note_is_valid(&buffer[..len as usize]) => {
                            let note = &buffer[..len as usize];
                            let Some(record) = context.store.note_record(note) else {
                                fail("store-note", len);
                            };
                            // Split the context borrow: the
                            // device, queue and state are
                            // disjoint fields.
                            let UnifiedContext {
                                store_dev,
                                store_queue,
                                store,
                                ..
                            } = &mut *context;
                            if !store_append(store_dev, store_queue, store, record) {
                                fail("store-write", record.seq);
                            }
                            context.store.writes += 1;
                            serial::write_str("[RT-STORE-WRITE] seq=");
                            serial::write_dec_u64(context.store.record.seq);
                            serial::write_str(" boot_count=");
                            serial::write_dec_u64(context.store.record.boot_count);
                            serial::write_str(" note_len=");
                            serial::write_dec_u64(len);
                            serial::write_str(" checksum=");
                            serial::write_hex_u64(checksum_fnv1a64(note));
                            serial::write_str(" flushed=1\r\n");
                            frame.rax = len;
                        }
                        Some(_) => frame.rax = (-EINVAL) as u64,
                        None => frame.rax = (-EFAULT) as u64,
                    }
                } else if op == STORE_READ_NOTE {
                    if frame.rdx != crate::storage::NOTE_MAX_BYTES as u64 {
                        frame.rax = (-EINVAL) as u64;
                    } else if !recv_buffer_valid(context, root, frame.rsi) {
                        frame.rax = (-EFAULT) as u64;
                    } else {
                        context.store.reads += 1;
                        let note_len = context.store.record.note_len;
                        if note_len == 0 {
                            serial::write_str("[RT-STORE-READ] result=empty seq=");
                            serial::write_dec_u64(context.store.record.seq);
                            serial::write_str(" boot_count=");
                            serial::write_dec_u64(context.store.record.boot_count);
                            serial::write_str(" note_len=0\r\n");
                            frame.rax = (-ENOENT) as u64;
                        } else {
                            let mut note = [0u8; crate::storage::NOTE_MAX_BYTES];
                            note[..note_len].copy_from_slice(context.store.record.note_bytes());
                            copyout(context, root, frame.rsi, &note[..note_len]);
                            serial::write_str("[RT-STORE-READ] result=ok seq=");
                            serial::write_dec_u64(context.store.record.seq);
                            serial::write_str(" boot_count=");
                            serial::write_dec_u64(context.store.record.boot_count);
                            serial::write_str(" note_len=");
                            serial::write_dec_u64(note_len as u64);
                            serial::write_str(" checksum=");
                            serial::write_hex_u64(checksum_fnv1a64(&note[..note_len]));
                            serial::write_str("\r\n");
                            frame.rax = note_len as u64;
                        }
                    }
                } else {
                    frame.rax = (-EINVAL) as u64;
                }
                context.user_frames[slot] = frame;
                if context.table.syscall_resume(id).is_err() {
                    fail("state", id);
                }
            }
            SYS_NODE if context.production => {
                // NV-08 health: init-only. Sample the tick
                // once; the record and the console line carry
                // the same stamp, so freshness age is 0 by
                // construction at the sample instant.
                if pid != 1 {
                    frame.rax = (-EPERM) as u64;
                } else if frame.rsi != IPC_MSG_BYTES as u64 {
                    frame.rax = (-EINVAL) as u64;
                } else if !recv_buffer_valid(context, root, frame.rdi) {
                    frame.rax = (-EFAULT) as u64;
                } else {
                    let now = u64::from(exceptions::userpreempt::tick_cell());
                    let mut services = [(crate::process::ServiceState::Idle, 0u64); 4];
                    for (index, svc) in services.iter_mut().enumerate() {
                        let (state, _starts, restarts) = context
                            .supervisor
                            .service_health(index as u64 + 1)
                            .unwrap_or_else(|| fail("node-health", index as u64));
                        *svc = (state, restarts);
                    }
                    let (line, len) = format_health_line(
                        context.store.record.node_id,
                        context.store.record.boot_count,
                        now,
                        services,
                        context.ram_frames,
                    );
                    copyout(context, root, frame.rdi, &line[..len]);
                    context.node_health_queries += 1;
                    serial::write_str("[RT-HEALTH] id=");
                    serial::write_hex_u64(context.store.record.node_id);
                    serial::write_str(" boot_count=");
                    serial::write_dec_u64(context.store.record.boot_count);
                    serial::write_str(" uptime_ticks=");
                    serial::write_dec_u64(now);
                    serial::write_str(" sampled_tick=");
                    serial::write_dec_u64(now);
                    serial::write_str(" age_ticks=0 svc=");
                    for (index, (state, restarts)) in services.iter().enumerate() {
                        if index > 0 {
                            serial::write_str(",");
                        }
                        serial::write_str(state.as_str());
                        serial::write_str("/");
                        serial::write_dec_u64(*restarts);
                    }
                    serial::write_str(" cpu=1 ram_frames=");
                    serial::write_dec_u64(context.ram_frames);
                    serial::write_str(" dev=blk,com1,lapic\r\n");
                    frame.rax = len as u64;
                }
                context.user_frames[slot] = frame;
                if context.table.syscall_resume(id).is_err() {
                    fail("state", id);
                }
            }
            SYS_NET_SEND if context.production => {
                // NW-02 frame pipe TX: only the GRANT_NET
                // holder (the future net service) may send;
                // init and every other process get -EPERM,
                // probed in the script. Grant is checked
                // before any argument validation.
                let grants = context.spawn.grants_of(pid);
                if grants & GRANT_NET == 0 {
                    context.net_dev.eperm += 1;
                    frame.rax = (-EPERM) as u64;
                } else if !context.net_dev.present() {
                    frame.rax = (-ENOENT) as u64;
                } else if frame.rsi < crate::net::ETH_HEADER_BYTES as u64
                    || frame.rsi > crate::net::MAX_FRAME_BYTES as u64
                {
                    frame.rax = (-EINVAL) as u64;
                } else if let Some(buffer) = copyin_frame(context, root, frame.rdi, frame.rsi) {
                    let len = frame.rsi;
                    frame.rax = match net_tx(&mut context.net_dev, &buffer[..len as usize]) {
                        Ok(()) => len,
                        Err(()) => (-EAGAIN) as u64,
                    };
                } else {
                    frame.rax = (-EFAULT) as u64;
                }
                context.user_frames[slot] = frame;
                if context.table.syscall_resume(id).is_err() {
                    fail("state", id);
                }
            }
            SYS_NET_RECV if context.production => {
                // NW-02 frame pipe RX: grant-gated like TX,
                // non-blocking (-EAGAIN when no completed
                // frame; the service polls/yields).
                let grants = context.spawn.grants_of(pid);
                if grants & GRANT_NET == 0 {
                    context.net_dev.eperm += 1;
                    frame.rax = (-EPERM) as u64;
                    if context.net_dev.eperm == 2 {
                        // Scripted probe pair complete
                        // (init net_send + net_recv without
                        // the grant): one exact record.
                        serial::write_str("[RT-NET-PROBE] status_word=");
                        serial::write_hex_u64(net_status_word(
                            context.net_dev.present(),
                            context.net_dev.tx_frames,
                            context.net_dev.rx_frames,
                            context.net_dev.drops,
                        ));
                        serial::write_str(" net_send_eperm=1 net_recv_eperm=1 grant=none\r\n");
                    }
                } else if !context.net_dev.present() {
                    frame.rax = (-ENOENT) as u64;
                } else if frame.rsi != crate::net::MAX_FRAME_BYTES as u64 {
                    frame.rax = (-EINVAL) as u64;
                } else if !frame_buffer_valid(context, root, frame.rdi) {
                    frame.rax = (-EFAULT) as u64;
                } else {
                    let mut buffer = [0u8; crate::net::MAX_FRAME_BYTES];
                    match net_rx(&mut context.net_dev, &mut buffer) {
                        Ok(len) => {
                            copyout(context, root, frame.rdi, &buffer[..len]);
                            frame.rax = len as u64;
                        }
                        Err(()) => frame.rax = (-EAGAIN) as u64,
                    }
                }
                context.user_frames[slot] = frame;
                if context.table.syscall_resume(id).is_err() {
                    fail("state", id);
                }
            }
            SYS_NET_STATUS if context.production => {
                // NW-02 status: init-only packed counters;
                // absent NIC packs present=0, never an
                // error, so the demo passes without a NIC.
                if pid != 1 {
                    frame.rax = (-EPERM) as u64;
                } else {
                    context.net_dev.status_queries += 1;
                    frame.rax = net_status_word(
                        context.net_dev.present(),
                        context.net_dev.tx_frames,
                        context.net_dev.rx_frames,
                        context.net_dev.drops,
                    );
                }
                context.user_frames[slot] = frame;
                if context.table.syscall_resume(id).is_err() {
                    fail("state", id);
                }
            }
            _ => {
                context.enosys += 1;
                frame.rax = (-ENOSYS) as u64;
                context.user_frames[slot] = frame;
                if context.table.syscall_resume(id).is_err() {
                    fail("state", id);
                }
            }
        }
        check_queue();
        exceptions::userpreempt::clear_need_resched();
        // SAFETY: dispatcher continuation saved by the entry
        // trampoline for this dispatch; frame saved above or
        // terminal. EOI discipline is the tick path's, untouched.
        unsafe { zyros_uproc_return_to_dispatcher() }
    }

    /// Tick classification, called after exactly one EOI (the
    /// UM-02b gate handler owns ownership, ISR evidence, cap stop
    /// and EOI). Wake-before-decision inside the model, then
    /// exactly one class. Returns true to resume the interrupted
    /// frame via iretq; preemption switches to boot (worker stack
    /// switch, or user frame save + dispatcher return) and this
    /// handler resumes only when the entity is redispatched.
    pub(super) fn on_timer(event: UserEvent, now: u64, stop: bool) -> bool {
        exceptions::userpreempt::clear_need_resched();
        if stop {
            ABORT.store(1, Ordering::SeqCst);
            if ctx().production {
                // NV-05 watchdog: the bounded supervised phase
                // did not finish inside the tick cap. Recorded
                // as terminal=watchdog, a checker failure for
                // the demo script, never clean.
                serial::write_str("[RT-RESULT] terminal=watchdog ticks=");
                serial::write_dec_u64(now);
                serial::write_str(" tick_cap=1024 class=tick-cap retained=1\r\n");
            }
            fail("tick-cap", now);
        }
        if IN_HANDLER.swap(true, Ordering::SeqCst) {
            ctx().table.note_irq_tick();
            fail("irq-tick", now);
        }
        let context = ctx();
        // Authorize the interrupted context before classification.
        match context.table.current() {
            Some(id) if context.table.kind(id) == Some(um::EntityKind::UserProcess) => {
                let slot = (id - context.table.workers() - 1) as usize;
                let root = context.user_roots[slot];
                if event.cs & 0x3 != 0x3 || !authorize_event(&event, &context.expect, root) {
                    fail("tick-auth", event.vector);
                }
            }
            Some(id) => {
                if event.cs & 0x3 != 0
                    || event.observed_cr3 != context.kernel_root
                    || event.frame_ptr < stack_base(id)
                    || event.frame_ptr + 160 > stack_top(id)
                    || event.frame.rip < 0xffff_8000_0000_0000
                {
                    fail("tick-auth", event.vector);
                }
                context.lock.set_in_irq(true);
            }
            None => {
                if event.cs & 0x3 != 0 || event.observed_cr3 != context.kernel_root {
                    fail("tick-auth", event.vector);
                }
            }
        }
        let action = context.table.on_tick(now);
        context.lock.set_in_irq(false);
        match action {
            um::TickAction::Resume { .. } | um::TickAction::Idle { .. } => {
                IN_HANDLER.store(false, Ordering::SeqCst);
                true
            }
            um::TickAction::Dispatcher => fail("dispatcher-tick", now),
            um::TickAction::PreemptToBoot { id } => {
                check_queue();
                IN_HANDLER.store(false, Ordering::SeqCst);
                if event.cs & 0x3 == 0x3 {
                    let slot = (id - context.table.workers() - 1) as usize;
                    context.user_frames[slot] = event.frame;
                    // SAFETY: frame saved bit-exact, EOI sent,
                    // dispatcher continuation saved by trampoline.
                    unsafe { zyros_uproc_return_to_dispatcher() }
                }
                write_preempt_count(id);
                switch_worker_to_boot(id, "quantum");
                // Redispatched: resume the interrupted worker frame
                // through the IRQ exit path.
                true
            }
        }
    }

    fn stack_words(base: u64) -> &'static mut [u64] {
        // SAFETY: kernel-alias base of an exclusively owned Buddy
        // order-2 claim; exactly one context accesses it at a time.
        unsafe { core::slice::from_raw_parts_mut(base as *mut u64, STACK_BYTES / 8) }
    }

    /// Boot dispatcher loop shared by both geometries: pop the
    /// FIFO head, load CR3 only on a required root transition,
    /// context-switch workers / enter users, idle (`sti;hlt`
    /// on the kernel root) when every live entity is blocked.
    /// Returns when every entity is terminal, IF clear, on
    /// whichever root the last dispatch/idle left active.
    fn dispatch_loop(
        kernel_root: u64,
        kernel_cr3: u64,
        user_cs: u16,
        user_ss: u16,
        service: &mut dyn FnMut() -> bool,
    ) {
        loop {
            // NV-02 dispatcher service: execute a pending
            // spawn/reap (Buddy claim/free + root construction)
            // before any further dispatch, IF clear.
            if ctx().pending.is_some() && !service() {
                fail("spawn-service", 0);
            }
            poll_console_input(ctx());
            if ABORT.load(Ordering::Relaxed) != 0 {
                fail("tick-cap", u64::from(exceptions::userpreempt::tick_cell()));
            }
            if ctx().table.all_exited() {
                break;
            }
            let dispatch = match ctx().table.dispatch_next() {
                Ok(dispatch) => dispatch,
                Err(_) => fail("state", 1),
            };
            match dispatch {
                None => {
                    // All live entities blocked: idle on kernel root.
                    let cr3_load = match ctx().table.begin_idle() {
                        Ok(load) => load,
                        Err(_) => fail("idle", 0),
                    };
                    if cr3_load {
                        // SAFETY: kernel root audited; IF=0.
                        unsafe { activation::load_cr3_sustained(kernel_cr3) };
                        ctx().actual_cr3_loads += 1;
                    }
                    if activation::observed_cr3() != kernel_root || activation::interrupts_enabled()
                    {
                        fail("idle", activation::observed_cr3());
                    }
                    check_queue();
                    // SAFETY: sti;hlt architected pair; tick handler
                    // wakes due sleepers and iretq returns here.
                    unsafe {
                        core::arch::asm!("sti", "hlt", "cli", options(nomem, nostack));
                    }
                    if activation::interrupts_enabled() || ctx().table.end_idle().is_err() {
                        fail("idle", 1);
                    }
                }
                Some(dispatch) => {
                    check_queue();
                    if ctx().table.dispatches() > 1024 {
                        fail("dispatch-bound", ctx().table.dispatches());
                    }
                    let root = match dispatch.kind {
                        um::EntityKind::KernelWorker => kernel_root,
                        um::EntityKind::UserProcess => {
                            ctx().user_roots[(dispatch.id - ctx().table.workers() - 1) as usize]
                        }
                    };
                    if dispatch.cr3_load {
                        // SAFETY: root audited; IF=0; no PCID.
                        unsafe { activation::load_cr3_sustained(root) };
                        ctx().actual_cr3_loads += 1;
                    }
                    if activation::observed_cr3() != root || activation::interrupts_enabled() {
                        fail("switch", activation::observed_cr3());
                    }
                    match dispatch.kind {
                        um::EntityKind::KernelWorker => {
                            let tcb = worker_tcb(dispatch.id);
                            // SAFETY: Ready worker TCB, IF clear.
                            unsafe {
                                if !(*tcb).canary_intact() || !(*tcb).saved_rsp_in_bounds() {
                                    fail("canary", dispatch.id);
                                }
                                (*tcb).state = ThreadState::Running.as_u32();
                                (*tcb).run_count += 1;
                                CURRENT_TCB.store(tcb as u64, Ordering::Relaxed);
                                context_switch(
                                    core::ptr::addr_of_mut!((*boot_tcb()).saved_rsp),
                                    (*tcb).saved_rsp,
                                );
                            }
                            CURRENT_TCB.store(boot_tcb() as u64, Ordering::Relaxed);
                            if ctx().table.current().is_some()
                                || activation::observed_cr3() != kernel_root
                                || activation::interrupts_enabled()
                            {
                                fail("dispatch-return", dispatch.id);
                            }
                        }
                        um::EntityKind::UserProcess => {
                            let slot = (dispatch.id - ctx().table.workers() - 1) as usize;
                            let args = EnterArgs {
                                frame: ctx().user_frames[slot],
                                user_cs: u64::from(user_cs),
                                user_ss: u64::from(user_ss),
                            };
                            // SAFETY: root active, descriptors/gate/
                            // rsp0 installed, blob audited, handler
                            // armed. Returns via handler switch back.
                            unsafe { zyros_uproc_enter(&args) };
                            if ctx().table.current().is_some()
                                || activation::observed_cr3() != root
                                || activation::interrupts_enabled()
                            {
                                fail("dispatch-return", dispatch.id);
                            }
                        }
                    }
                }
            }
        }
    }

    /// Run the NV-01a experiment. Returns only on success, with
    /// the original root, descriptors, gate, candidate additions,
    /// frames, heap and Buddy accounting restored exactly.
    #[cfg(feature = "qemu-unified-sched-test")]
    #[inline(never)]
    pub(super) fn run_unified<S: MemoryRegionSource>(
        inputs: UserProcessInputs<'_, '_, '_, '_, '_, S>,
        buffer_physical_base: u64,
        arm_timer: &mut dyn FnMut() -> bool,
        close_timer: &mut dyn FnMut() -> bool,
    ) -> um::UnifiedSnapshot {
        let UserProcessInputs {
            frame_allocator,
            handoff_claim_words,
            cpu_paging_state,
            readiness,
            critical_page_table,
            page_table_inspector,
            hhdm_offset,
        } = inputs;

        // --- Baseline audit (old root, IF=0) -----------------------
        if activation::interrupts_enabled() {
            fail("audit", 0);
        }
        if cpu_paging_state.paging_levels() != 4 {
            fail("audit", u64::from(cpu_paging_state.paging_levels()));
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
            fail("blocker-mask", u64::from(blocker_mask));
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
            || pmm_baseline.allocated_frames() < capacity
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
        for va in [
            CODE_VA,
            DATA_VA,
            GUARD_VA,
            STACK_BASE,
            STACK_TOP - PAGE_BYTES,
            STACK_TOP,
            EXTRA_VA,
            APIC_MMIO_WINDOW_BASE,
        ] {
            match critical_page_table.translate(VirtualAddress::new(va)) {
                Ok(None) => {}
                _ => fail("window-mapped", va),
            }
        }
        // Stack window entirely unmapped in both roots.
        let window_pages = um::WORKERS * 5 + 1;
        for page in 0..window_pages {
            let va = STACK_WINDOW_BASE + page * PAGE_BYTES;
            match page_table_inspector.translate(VirtualAddress::new(va)) {
                Ok(None) => {}
                _ => fail("candidate-audit", va),
            }
            match critical_page_table.translate(VirtualAddress::new(va)) {
                Ok(None) => {}
                _ => fail("candidate-audit", va),
            }
        }
        let (smep_advertised, smap_advertised) = activation::smep_smap_advertised();

        serial::write_str("[USCHED-BASE] blocker_mask=");
        serial::write_dec_u64(u64::from(blocker_mask));
        serial::write_str(" blockers=21 levels=4 workers=2 users=2 quantum=4 tick_cap=1024");
        for (key, value) in [
            (" candidate_capacity=", capacity),
            (" candidate_used=", used_before),
            (" mappings=", mappings_before),
            (" guards=", guards_before),
            (" user_leaves=", 0),
            (" pmm_allocated=", pmm_baseline.allocated_frames()),
            (" smep_advertised=", u64::from(smep_advertised)),
            (" smap_advertised=", u64::from(smap_advertised)),
        ] {
            serial::write_str(key);
            serial::write_dec_u64(value);
        }
        serial::write_str(" production_no_go=1\r\n");
        debugcon_write_str("[DEBUG] ZYROS_UNIFIED_SCHED_BASE\r\n");

        // --- Buddy zone from the schedpol buffer -------------------
        let zone_base = buffer_physical_base
            .checked_add(ZONE_BYTES - 1)
            .map(|value| value & !(ZONE_BYTES - 1))
            .unwrap_or(0);
        if zone_base == 0
            || zone_base < buffer_physical_base
            || zone_base - buffer_physical_base + ZONE_BYTES > BUFFER_BYTES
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
        // SAFETY: aligned subrange of the dedicated BSS buffer
        // verified by the probe adapter; KernelImage reservation
        // excludes it from the normal PMM, one-shot owner excludes
        // a second claim.
        let domain = match unsafe { PhysicalMemoryDomain::claim_exclusive(&DOMAIN_OWNER, source) } {
            Ok(domain) => domain,
            Err(_) => fail("arena-claim", 2),
        };
        let mut pmm_reuse = [0u64; 1];
        let pmm = match PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse) {
            Ok(pmm) => pmm,
            Err(_) => fail("arena-claim", 3),
        };
        // SAFETY: quiescent, dedicated pool only.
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
        let buddy_baseline = match manager.audit() {
            Ok(accounting) => accounting,
            Err(_) => fail("audit", 0),
        };
        if buddy_baseline.total_frames() != ZONE_FRAMES
            || buddy_baseline.free_frames() != ZONE_FRAMES
            || buddy_baseline.allocated_frames() != 0
            || !buddy_baseline.is_quiescent()
            || buddy_baseline.largest_free_order() != Some(ZONE_ORDER)
        {
            fail("audit", buddy_baseline.free_frames());
        }
        let buddy_free_before = buddy_baseline.free_frames();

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
        let buffer_virtual = crate::schedpol::buffer_virtual_base();
        let zone_virtual = buffer_virtual + (zone_base - buffer_physical_base);
        let arena_virtual = zone_virtual + (arena_allocation.physical_start() - zone_base);
        // SAFETY: exclusively owned Buddy claim, kernel-alias
        // coverage verified; slice handed to the static heap for
        // exactly the engine lifetime.
        let arena: &'static mut [u8] =
            unsafe { core::slice::from_raw_parts_mut(arena_virtual as *mut u8, ARENA_BYTES) };
        arena.fill(0);
        ARENA_BASE.store(arena_virtual, Ordering::Relaxed);
        // SAFETY: see SyncCell note.
        unsafe { *HEAP.0.get() = Some(KernelHeap::new(arena)) };

        // Worker stacks: Buddy order-2 claims, painted via the
        // kernel alias, run on the guarded window VA.
        let mut stack_allocations: [Option<_>; 2] = [None, None];
        let mut stack_kernel_bases = [0u64; 2];
        for id in 1..=um::WORKERS {
            let allocation = match manager.allocate(STACK_ORDER, None) {
                Ok(Some(allocation)) => allocation,
                Ok(None) => fail("stack-claim", id),
                Err(_) => fail("stack-claim", id + 100),
            };
            if allocation.frame_count() != (1u64 << STACK_ORDER)
                || allocation.physical_start() % STACK_BYTES as u64 != 0
            {
                fail("stack-claim", allocation.physical_start());
            }
            let stack_kernel = zone_virtual + (allocation.physical_start() - zone_base);
            stack_kernel_bases[(id - 1) as usize] = stack_kernel;
            stack_words(stack_kernel).fill(STACK_FILL_PATTERN);
            let tcb = worker_tcb(id);
            let (saved_rsp, words) = initial_frame(
                stack_base(id),
                unified_trampoline_address(),
                tcb as u64,
                worker_entry as *const () as usize as u64,
                id,
            );
            for (byte_offset, word) in words {
                stack_words(stack_kernel)[byte_offset / 8] = word;
            }
            // SAFETY: static TCB, not running yet.
            unsafe {
                (*tcb).saved_rsp = saved_rsp;
                (*tcb).stack_base = stack_base(id);
                (*tcb).stack_top = stack_top(id);
                (*tcb).entry = worker_entry as *const () as usize as u64;
                (*tcb).arg = id;
                (*tcb).state = ThreadState::Ready.as_u32();
                if !(*tcb).canary_intact() || !(*tcb).saved_rsp_in_bounds() {
                    fail("canary", id);
                }
            }
            stack_allocations[(id - 1) as usize] = Some(allocation);
        }

        // --- Claim user frames, copy blob, seed data/stacks --------
        let mut user_frames: [[Option<PhysicalFrame<'_>>; 10]; 2] = [
            [None, None, None, None, None, None, None, None, None, None],
            [None, None, None, None, None, None, None, None, None, None],
        ];
        for slots in user_frames.iter_mut() {
            claim_frames(frame_allocator, slots);
            for (index, slot) in slots.iter().enumerate() {
                let physical = slot.as_ref().map(|f| f.start_address()).unwrap_or(0);
                if physical == 0 || physical % PAGE_BYTES != 0 {
                    fail("frame-claim", index as u64);
                }
                // SAFETY: claimed frame via HHDM, exclusively owned.
                unsafe {
                    core::ptr::write_bytes(
                        (hhdm_offset + physical) as *mut u8,
                        0,
                        PAGE_BYTES as usize,
                    );
                }
            }
        }
        if frame_allocator.accounting_snapshot().allocated_frames()
            != pmm_baseline.allocated_frames() + FRAMES_CLAIMED
        {
            fail("frame-claim", FRAMES_CLAIMED);
        }
        let blob_start = zyros_unified_blob_start as *const () as u64;
        let blob_end = zyros_unified_blob_end as *const () as u64;
        if blob_end <= blob_start || blob_end - blob_start >= PAGE_BYTES {
            fail("blob", blob_end.wrapping_sub(blob_start));
        }
        let blob_len = (blob_end - blob_start) as usize;
        let strings: [&[u8]; 2] = [b"ZYROS-USCHED-A\n", b"ZYROS-USCHED-B\n"];
        let mut data_phys = [0u64; 2];
        for (index, slots) in user_frames.iter().enumerate() {
            let pid = index as u64 + 1;
            let code_physical = frame_phys(slots, 4);
            // SAFETY: blob is a kernel-text byte range; destination
            // is the claimed code frame via HHDM.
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
            let data = frame_phys(slots, 5);
            data_phys[index] = data;
            hhdm_write_u64(hhdm_offset, data, 0, process_magic(pid));
            // SAFETY: claimed data frame via HHDM.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    strings[index].as_ptr(),
                    (hhdm_offset + data + 64) as *mut u8,
                    strings[index].len(),
                );
            }
            for page in 0..4usize {
                let physical = frame_phys(slots, 6 + page);
                // SAFETY: claimed stack frame via HHDM.
                unsafe {
                    core::ptr::write_bytes(
                        (hhdm_offset + physical) as *mut u8,
                        STACK_FILL,
                        PAGE_BYTES as usize,
                    );
                }
            }
            hhdm_write_u64(hhdm_offset, frame_phys(slots, 6), 0, CANARY);
        }

        // --- Extend candidate: APIC alias + guarded stack window ---
        let page_size = match PageSize::new(PAGE_BYTES) {
            Ok(size) => size,
            Err(_) => fail("extend", 0),
        };
        let permissions = match PagePermissions::new(true, true, false) {
            Ok(perms) => perms,
            Err(_) => fail("extend", 1),
        };
        let apic_active =
            match page_table_inspector.translate(VirtualAddress::new(APIC_MMIO_WINDOW_BASE)) {
                Ok(Some(t)) => t,
                _ => fail("apic-alias", 0),
            };
        let apic_phys = apic_active.physical_address().value();
        if apic_phys == 0
            || apic_phys % PAGE_BYTES != 0
            || !apic_active.permissions().is_writable()
            || apic_active.permissions().is_user_accessible()
            || apic_active.permissions().is_executable()
        {
            fail("apic-alias", apic_phys);
        }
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
        if audit.pat_index().value() != apic_active.pat_index() {
            fail("apic-alias", u64::from(audit.pat_index().value()));
        }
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
        // exclusively reserved VA; removed after switch-back.
        if unsafe { critical_page_table.map_mmio_4k(mapping, &pat, &audit) }.is_err() {
            fail("apic-alias", 6);
        }
        let apic_aliases = alias_count as u64 + 1;
        for id in 1..=um::WORKERS {
            if critical_page_table
                .reserve_guard_4k(VirtualAddress::new(guard_base(id)))
                .is_err()
            {
                fail("candidate-audit", id);
            }
            for page in 0..4u64 {
                let source_va = stack_kernel_bases[(id - 1) as usize] + page * PAGE_BYTES;
                let borrowed = match BorrowedPhysicalFrame::from_active_mapping(
                    page_table_inspector,
                    VirtualAddress::new(source_va),
                ) {
                    Ok(borrowed) => borrowed,
                    Err(_) => fail("candidate-audit", source_va),
                };
                let mapping = match PageMapping::new(
                    VirtualAddress::new(stack_base(id) + page * PAGE_BYTES),
                    borrowed.physical_start(),
                    page_size,
                    permissions,
                ) {
                    Ok(mapping) => mapping,
                    Err(_) => fail("candidate-audit", id + 100),
                };
                // SAFETY: exclusively owned Buddy stack claim in
                // the kernel-image reservation, ordinary RAM,
                // supervisor RW/NX; leaf removed after switch-back
                // before the claim is returned.
                if unsafe { critical_page_table.map_borrowed_4k(mapping, &borrowed) }.is_err() {
                    fail("candidate-audit", id + 200);
                }
            }
        }
        if critical_page_table
            .reserve_guard_4k(VirtualAddress::new(trailing_guard_base()))
            .is_err()
        {
            fail("candidate-audit", 300);
        }
        let mappings_after = critical_page_table.mapping_count() as u64;
        let guards_after = critical_page_table.guard_count() as u64;
        let used_after = critical_page_table.used_table_frames() as u64;
        let user_leaves_after = match critical_page_table.count_user_mappings() {
            Ok(count) => count as u64,
            Err(_) => fail("extend", 3),
        };
        if mappings_after - mappings_before != MAPPING_ADDITIONS
            || guards_after - guards_before != GUARD_ADDITIONS
            || user_leaves_after != 0
        {
            fail("extend", mappings_after);
        }
        for id in 1..=um::WORKERS {
            for page in [0u64, 3] {
                let va = stack_base(id) + page * PAGE_BYTES;
                let source_va = stack_kernel_bases[(id - 1) as usize] + page * PAGE_BYTES;
                let expected = match page_table_inspector.translate(VirtualAddress::new(source_va))
                {
                    Ok(Some(t)) => t.physical_address().value(),
                    _ => fail("candidate-audit", source_va),
                };
                match critical_page_table.translate(VirtualAddress::new(va)) {
                    Ok(Some(t))
                        if t.physical_address().value() == expected
                            && t.is_writable()
                            && !t.is_executable()
                            && !t.is_user_accessible() => {}
                    _ => fail("candidate-audit", va),
                }
            }
            match critical_page_table.translate(VirtualAddress::new(guard_base(id))) {
                Err(PageTableBuildError::GuardPageEncountered) => {}
                _ => fail("guard-mapped", guard_base(id)),
            }
        }
        match critical_page_table.translate(VirtualAddress::new(trailing_guard_base())) {
            Err(PageTableBuildError::GuardPageEncountered) => {}
            _ => fail("guard-mapped", trailing_guard_base()),
        }
        match critical_page_table.translate(VirtualAddress::new(APIC_MMIO_WINDOW_BASE)) {
            Ok(Some(t))
                if t.physical_address().value() == apic_phys
                    && t.pat_index() == audit.pat_index().value()
                    && t.is_writable()
                    && !t.is_executable()
                    && !t.is_user_accessible() => {}
            _ => fail("apic-alias", 8),
        }

        // --- Build and audit cloned user roots ----------------------
        let entry_stack_base = core::ptr::addr_of_mut!(ENTRY_STACK) as u64;
        let entry_stack_top = entry_stack_base + ENTRY_STACK_BYTES as u64;
        let (tss_base, _) = descriptor_tables::tss_range();
        // SAFETY: read-only descriptor observations at CPL0.
        let idtr = unsafe { activation::read_current_idtr() };
        let gdtr = unsafe { activation::read_current_gdtr() };
        let rsp = unsafe { activation::read_current_stack_pointer() };
        let kernel_samples = [
            idtr.base(),
            gdtr.base(),
            tss_base,
            entry_stack_base,
            entry_stack_top - PAGE_BYTES,
            blob_start,
            zone_virtual,
            arena_virtual,
            stack_base(1),
            stack_base(2),
            APIC_MMIO_WINDOW_BASE,
            rsp & !(PAGE_BYTES - 1),
        ];
        for va in kernel_samples {
            match critical_page_table.translate(VirtualAddress::new(va)) {
                Ok(Some(t)) if !t.is_user_accessible() => {}
                _ => fail("kernel-audit", va),
            }
        }
        let mut user_roots = [0u64; 2];
        for (index, slots) in user_frames.iter().enumerate() {
            if !build_clone(hhdm_offset, candidate_root, slots, None) {
                fail("clone-audit", 0);
            }
            audit_clone(hhdm_offset, slots, None, &kernel_samples);
            user_roots[index] = frame_phys(slots, 0);
        }
        for id in 1..=um::WORKERS {
            serial::write_str("[USCHED-LOAD] id=");
            serial::write_dec_u64(id);
            serial::write_str(" kind=kernel_worker stack=");
            serial::write_hex_u64(stack_base(id));
            serial::write_str(" guard=1 frames=4 heap_blocks=8\r\n");
        }
        for (index, root) in user_roots.into_iter().enumerate() {
            serial::write_str("[USCHED-LOAD] id=");
            serial::write_dec_u64(index as u64 + 3);
            serial::write_str(" kind=user_process pid=");
            serial::write_dec_u64(index as u64 + 1);
            serial::write_str(" root=");
            serial::write_hex_u64(root);
            serial::write_str(" user_leaves=6 guard=1 frames=10 kernel_half_equal=1\r\n");
        }
        debugcon_write_str("[DEBUG] ZYROS_UNIFIED_SCHED_LOAD\r\n");

        // --- Descriptors, gate, entry stack, context ----------------
        // SAFETY: profile-only static, exclusively owned by this run.
        unsafe {
            core::ptr::write_bytes(entry_stack_base as *mut u8, ENTRY_FILL, ENTRY_STACK_BYTES);
            core::ptr::write_volatile(entry_stack_base as *mut u64, CANARY);
        }
        let (user_cs, user_ss) = match descriptor_tables::install_user_descriptors(entry_stack_top)
        {
            Some(selectors) => selectors,
            None => fail("descriptor", 1),
        };
        if !exceptions::install_user_exit_gate() {
            fail("gate", 0);
        }
        if !descriptor_tables::active_contract_valid() {
            fail("descriptor", 2);
        }
        let mut table = um::UnifiedTable::new();
        for kind in [
            um::EntityKind::KernelWorker,
            um::EntityKind::KernelWorker,
            um::EntityKind::UserProcess,
            um::EntityKind::UserProcess,
        ] {
            if table.create(kind).is_err() {
                fail("capacity", table.created() as u64);
            }
        }
        if table.create(um::EntityKind::KernelWorker).is_ok() || !table.validate() {
            fail("capacity", 5);
        }
        // SAFETY: see SyncCell note.
        unsafe {
            *CONTEXT.0.get() = Some(UnifiedContext {
                table,
                lock: IrqLock::new(),
                expect: Expectations {
                    user_cs: u64::from(user_cs),
                    user_ss: u64::from(user_ss),
                    probe_rip: CODE_VA,
                    wx_rip: CODE_VA,
                    entry_stack_base,
                    entry_stack_top,
                    expect_if: true,
                },
                user_frames: [
                    UserFrame::first_entry_preempt(1),
                    UserFrame::first_entry_preempt(2),
                    UserFrame::default(),
                    UserFrame::default(),
                    UserFrame::default(),
                    UserFrame::default(),
                    UserFrame::default(),
                    UserFrame::default(),
                ],
                user_roots: [user_roots[0], user_roots[1], 0, 0, 0, 0, 0, 0],
                slot_pid: [1, 2, 0, 0, 0, 0, 0, 0],
                spawn: SpawnTable::new(),
                supervisor: Supervisor::new(),
                pending: None,
                waiting_for: 0,
                ipc: IpcTable::new(),
                recv_ptr: [0; 8],
                recv_chan: [0; 8],
                ipc_send_efault: 0,
                ipc_recv_efault: 0,
                ipc_recv_einval: 0,
                write_epipe: 0,
                console_out_msgs: 0,
                console_out_bytes: 0,
                elf_loads: 0,
                elf_rejects: 0,
                line: LineDiscipline::new(),
                input_armed: false,
                injected_index: 0,
                injected_bytes: 0,
                serial_bytes: 0,
                console_polls: 0,
                console_line_len: 0,
                console_lines: 0,
                ack_received: false,
                operator: OperatorState::new(),
                opcmd_ptr: 0,
                store: crate::storage::StoreState::mount(&crate::storage::MountScan {
                    best: None,
                    valid_slots: 0,
                    empty_slots: 0,
                    corrupt_slots: 0,
                }),
                store_dev: VirtioBlk::absent(),
                net_dev: VirtioNet::absent(),
                store_queue: crate::storage::RequestQueue::new(),
                ram_frames: 0,
                node_health_queries: 0,
                kill_pending: 0,
                kill_esrch: 0,
                kill_eperm: 0,
                init_syscalls: 0,
                init_getpid: 0,
                spawn_ok: 0,
                spawn_enoent: 0,
                spawn_eagain: 0,
                wait_ok: 0,
                wait_echild: 0,
                reaps: 0,
                child_exits: 0,
                child_kills: 0,
                reap_cr3_loads: 0,
                kernel_root: candidate_root,
                production: false,
                hhdm_offset,
                getpid: 0,
                syscalls: 0,
                enosys: 0,
                write_ok: 0,
                write_efault: 0,
                write_einval: 0,
                sleep_einval: 0,
                terminal: 0,
                init_faults: 0,
                actual_cr3_loads: 0,
                setup_loads: 0,
                worker_heap_allocs: 0,
                worker_heap_frees: 0,
            });
            (*boot_tcb()).state = ThreadState::Running.as_u32();
        }
        CURRENT_TCB.store(boot_tcb() as u64, Ordering::Relaxed);

        // --- Switch to kernel root, arm, dispatch loop --------------
        // SAFETY: audits prove every root preserves kernel
        // text/data/stack/descriptors/IDT/HHDM/serial; SMEP/SMAP
        // only if advertised; kernel never dereferences a user VA.
        let prior_cr4 = unsafe { activation::enable_smep_smap_if_advertised() };
        let cr4_under = activation::current_cr4();
        // SAFETY: extended candidate audited above; IF=0; timer
        // still masked.
        unsafe { activation::load_cr3_sustained(candidate_cr3) };
        ctx().actual_cr3_loads += 1;
        ctx().setup_loads += 1;
        if activation::observed_cr3() != candidate_root || activation::interrupts_enabled() {
            fail("switch", activation::observed_cr3());
        }
        // LVTT readback through the candidate APIC alias: masked.
        // SAFETY: exact-UC alias audited; aligned LVTT, read-only.
        let lvtt = unsafe {
            core::ptr::read_volatile(core::ptr::without_provenance::<u32>(
                (APIC_MMIO_WINDOW_BASE + 0x320) as usize,
            ))
        };
        if lvtt & (1 << 16) == 0 {
            fail("switch", u64::from(lvtt));
        }
        if !arm_timer() {
            fail("arm", 0);
        }
        dispatch_loop(candidate_root, candidate_cr3, user_cs, user_ss, &mut || {
            true
        });
        if !close_timer() {
            fail("close", 0);
        }

        // --- Exact outcome audit -------------------------------------
        let ticks = u64::from(exceptions::userpreempt::tick_cell());
        {
            let context = ctx();
            if !context.table.is_clean(ticks)
                || context.getpid != um::GETPID_TOTAL
                || context.syscalls != um::USER_SYSCALLS_TOTAL
                || context.enosys != 0
                || context.worker_heap_allocs != um::WORKERS * um::WORKER_HEAP_BLOCKS
                || context.worker_heap_frees != um::WORKERS * um::WORKER_HEAP_BLOCKS
                || context.lock.depth() != 0
                || context.lock.acquisitions() != context.lock.releases()
                || context.lock.max_depth() != 1
            {
                fail("accounting", context.table.dispatches());
            }
            for id in 1..=4u64 {
                let (yields, sleeps) = if id <= um::WORKERS {
                    (um::WORKER_YIELDS, um::WORKER_SLEEPS)
                } else {
                    (um::USER_YIELDS, um::USER_SLEEPS)
                };
                if context.table.entity_yields(id) != yields
                    || context.table.entity_sleeps(id) != sleeps
                    || context.table.entity_wakes(id) != sleeps
                    || context.table.entity_preemptions(id) < um::MIN_PREEMPTIONS
                    || context.table.entity_dispatches(id)
                        != context.table.entity_preemptions(id)
                            + yields
                            + sleeps
                            + u64::from(id > um::WORKERS)
                            + 1
                {
                    fail("accounting", id + 100);
                }
            }
            if context.table.entity_exit_code(3) != um::USER_EXIT_CODES[0]
                || context.table.entity_exit_code(4) != um::USER_EXIT_CODES[1]
            {
                fail("accounting", 200);
            }
        }
        let mut worker_watermark_max = 0u64;
        let mut worker_headroom_min = STACK_BYTES as u64;
        let mut work_total = 0u64;
        let mut results_sum = 0u64;
        for id in 1..=um::WORKERS {
            let tcb = worker_tcb(id);
            // SAFETY: exited worker TCB, not running, IF clear.
            unsafe {
                if !(*tcb).canary_intact()
                    || (*tcb).pattern_errors != 0
                    || (*tcb).work_count != um::WORKER_WORK_UNITS
                    || (*tcb).result != (id << 32) | um::WORKER_WORK_UNITS
                    || (*tcb).preempt_count != ctx().table.entity_preemptions(id)
                    || (*tcb).run_count != ctx().table.entity_dispatches(id)
                {
                    fail("accounting", id + 300);
                }
                work_total += (*tcb).work_count;
                results_sum += (*tcb).result;
            }
            let words = stack_words(stack_kernel_bases[(id - 1) as usize]);
            if words[..STACK_CANARY_BYTES / 8]
                .iter()
                .any(|&word| word != STACK_FILL_PATTERN)
            {
                fail("canary", id + 100);
            }
            let first_changed = words
                .iter()
                .position(|&word| word != STACK_FILL_PATTERN)
                .unwrap_or(words.len());
            let headroom = (first_changed * 8) as u64;
            let watermark = STACK_BYTES as u64 - headroom;
            if watermark == 0
                || watermark >= (STACK_BYTES - STACK_CANARY_BYTES) as u64
                || headroom < (STACK_CANARY_BYTES + MIN_STACK_HEADROOM_BYTES) as u64
            {
                fail("headroom", headroom);
            }
            worker_watermark_max = worker_watermark_max.max(watermark);
            worker_headroom_min = worker_headroom_min.min(headroom);
        }
        for (index, physical) in data_phys.into_iter().enumerate() {
            let pid = index as u64 + 1;
            if hhdm_read_u64(hhdm_offset, physical, 0) != process_magic(pid)
                || hhdm_read_u64(hhdm_offset, physical, 8) != pid
                || hhdm_read_u64(hhdm_offset, physical, 16) != um::USER_YIELDS
                || hhdm_read_u64(hhdm_offset, physical, 32) != um::USER_COMPUTE_ITERS
                || hhdm_read_u64(hhdm_offset, physical, 40)
                    != um::initial_sleep_ticks(pid + um::WORKERS)
            {
                fail("evidence", pid);
            }
            if hhdm_read_u64(hhdm_offset, frame_phys(&user_frames[index], 6), 0) != CANARY {
                fail("user-stack", pid);
            }
        }
        // SAFETY: entry stack exclusively owned; read-only.
        let entry_canary = unsafe { core::ptr::read_volatile(entry_stack_base as *const u64) };
        let mut entry_watermark = 0u64;
        for offset in (8..ENTRY_STACK_BYTES).step_by(8) {
            // SAFETY: inside the entry stack range.
            let word = unsafe {
                core::ptr::read_volatile((entry_stack_base + offset as u64) as *const u64)
            };
            if word != u64::from_ne_bytes([ENTRY_FILL; 8]) {
                entry_watermark = ENTRY_STACK_BYTES as u64 - offset as u64;
                break;
            }
        }
        if entry_canary != CANARY
            || entry_watermark == 0
            || entry_watermark >= ENTRY_STACK_BYTES as u64
        {
            fail("entry-stack", entry_watermark);
        }
        let heap_accounting = heap().accounting();
        if heap_accounting.live_blocks != 0
            || heap_accounting.live_bytes != 0
            || heap_accounting.allocations != um::WORKERS * um::WORKER_HEAP_BLOCKS
            || heap_accounting.frees != um::WORKERS * um::WORKER_HEAP_BLOCKS
        {
            fail("accounting", heap_accounting.live_blocks);
        }

        // --- Switch back and restore ---------------------------------
        // SAFETY: rollback root audited reachable; IF=0; all user
        // roots dead before shared kernel-half frames reclaim.
        unsafe { activation::load_cr3_sustained(old_cr3) };
        ctx().actual_cr3_loads += 1;
        ctx().setup_loads += 1;
        // SAFETY: prior_cr4 captured before SMEP/SMAP enable.
        unsafe { activation::restore_cr4(prior_cr4) };
        if activation::observed_cr3() != old_cr3
            || activation::interrupts_enabled()
            || activation::current_cr4() != prior_cr4
            || ctx().actual_cr3_loads
                != ctx().table.cr3_loads() + ctx().table.idle_cr3_loads() + ctx().setup_loads
            || ctx().setup_loads != 2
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
        match critical_page_table.unmap_4k(VirtualAddress::new(APIC_MMIO_WINDOW_BASE)) {
            Ok(Some(t)) if !t.is_user_accessible() => {}
            _ => fail("remove", APIC_MMIO_WINDOW_BASE),
        }
        for id in 1..=um::WORKERS {
            for page in 0..4u64 {
                match critical_page_table
                    .unmap_4k(VirtualAddress::new(stack_base(id) + page * PAGE_BYTES))
                {
                    Ok(Some(t)) if !t.is_user_accessible() => {}
                    _ => fail("remove", stack_base(id) + page * PAGE_BYTES),
                }
            }
            match critical_page_table.release_guard_4k(VirtualAddress::new(guard_base(id))) {
                Ok(true) => {}
                _ => fail("remove", guard_base(id)),
            }
        }
        match critical_page_table.release_guard_4k(VirtualAddress::new(trailing_guard_base())) {
            Ok(true) => {}
            _ => fail("remove", trailing_guard_base()),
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
        let mut frames_returned = 0u64;
        for slots in user_frames.iter_mut() {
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
        // Buddy teardown: stacks then arena, exact equality.
        for slot in stack_allocations.iter_mut() {
            let allocation = match slot.take() {
                Some(allocation) => allocation,
                None => fail("accounting", 400),
            };
            if manager.free(allocation).is_err() {
                fail("accounting", 401);
            }
        }
        // SAFETY: drop heap before its arena claim is returned.
        unsafe { *HEAP.0.get() = None };
        if manager.free(arena_allocation).is_err() {
            fail("accounting", 402);
        }
        let buddy_after = match manager.audit() {
            Ok(accounting) => accounting,
            Err(_) => fail("audit", 1),
        };
        if buddy_after.free_frames() != buddy_free_before
            || buddy_after.allocated_frames() != 0
            || !buddy_after.is_quiescent()
            || buddy_after.largest_free_order() != buddy_baseline.largest_free_order()
        {
            fail("accounting", buddy_after.free_frames());
        }

        let snapshot = {
            let context = ctx();
            let table = &context.table;
            let preempts = [
                table.entity_preemptions(1),
                table.entity_preemptions(2),
                table.entity_preemptions(3),
                table.entity_preemptions(4),
            ];
            um::UnifiedSnapshot {
                dispatches: table.dispatches(),
                switches: 2 * table.dispatches(),
                preemptions: table.preemptions(),
                deferred_preemptions: table.deferred_preemptions(),
                preempts,
                preempt_min: preempts.iter().copied().min().unwrap_or(0),
                yields: table.yields(),
                sleeps: table.sleeps_total(),
                wakes: table.wakes_total(),
                sleep_requested: table.sleep_requested_total(),
                sleep_observed: table.sleep_observed_total(),
                sleep_slack_max: table.sleep_slack_max(),
                exits: table.exits(),
                exit_code1: table.entity_exit_code(3),
                exit_code2: table.entity_exit_code(4),
                syscalls: context.syscalls,
                resumes: table.resumes(),
                getpid: context.getpid,
                kernel_worker_ticks: table.kernel_worker_ticks(),
                user_quantum_ticks: table.user_quantum_ticks(),
                user_preempt_ticks: table.user_preempt_ticks(),
                idle_ticks: table.idle_ticks(),
                dispatcher_ticks: table.dispatcher_ticks(),
                irq_ticks: table.irq_ticks(),
                idle_entries: table.idle_entries(),
                idle_dispatches: table.idle_dispatches(),
                first_runs: table.first_runs(),
                queue_max_len: table.queue_max_len() as u64,
                queue_final_len: table.queue_final_len(),
                transitions: table.transitions(),
                cr3_loads: table.cr3_loads(),
                idle_cr3_loads: table.idle_cr3_loads(),
                cr3_setup_loads: context.setup_loads,
                cr3_total_loads: context.actual_cr3_loads,
                worker_heap_allocs: context.worker_heap_allocs,
                worker_heap_frees: context.worker_heap_frees,
                heap_allocs: heap_accounting.allocations,
                heap_frees: heap_accounting.frees,
                heap_live_blocks: heap_accounting.live_blocks,
                heap_live_bytes: heap_accounting.live_bytes,
                lock_acquisitions: context.lock.acquisitions(),
                lock_releases: context.lock.releases(),
                lock_max_depth: u64::from(context.lock.max_depth()),
                lock_final_depth: u64::from(context.lock.depth()),
                buddy_free_before,
                buddy_free_after: buddy_after.free_frames(),
                buddy_alloc_after: buddy_after.allocated_frames(),
                frames_claimed: FRAMES_CLAIMED,
                frames_returned,
                blocker_mask: u64::from(blocker_mask),
                old_cr3,
                kernel_cr3: candidate_cr3,
                user_root1: user_roots[0],
                user_root2: user_roots[1],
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
                smep_advertised: u64::from(smep_advertised),
                smap_advertised: u64::from(smap_advertised),
                smep_enabled: u64::from(cr4_under & (1 << 20) != 0),
                smap_enabled: u64::from(cr4_under & (1 << 21) != 0),
                additions_removed: 1,
                switch_back_verified: 1,
                entry_watermark,
                worker_watermark_max,
                worker_headroom_min,
                work_total,
                results_sum,
                abort: 0,
            }
        };
        // SAFETY: handler unreachable (gate removed, all entities
        // exited); clear the cell.
        unsafe { *CONTEXT.0.get() = None };
        snapshot
    }
    /// NV-01b production engine: four schedpol workers and
    /// embedded init (pid 1) concurrent in one FIFO queue on
    /// the GATE-01 production root from the first dispatch.
    /// Ownership is retained throughout: heap arena and init
    /// frames were claimed by the caller, worker stacks are
    /// claimed here and forgotten, the guarded stack window
    /// was published by the caller's callback, descriptors,
    /// syscall gate and this context stay installed. The timer
    /// is armed exactly once by the caller's callback (single
    /// gate set, no swap) and controlled-stopped by its close
    /// callback after every entity is terminal. Returns the
    /// exact evidence snapshot; terminal kill/fail return
    /// normally for the caller to record (checker rejects),
    /// every other failure halts retained via `fail`.
    #[cfg(not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    )))]
    #[inline(never)]
    pub(super) fn run_production<S: MemoryRegionSource>(
        manager: &mut ClaimedBuddyZoneManager<'_, '_, '_, '_, '_, S>,
        hhdm_offset: u64,
        arena_virtual: u64,
        arena_bytes: usize,
        stack_window_base: u64,
        publish_stacks: &mut dyn FnMut(&[u64; 4]) -> bool,
        init_frames: [u64; 10],
        production_root: u64,
        arm_timer: &mut dyn FnMut() -> bool,
        close_timer: &mut dyn FnMut() -> bool,
    ) -> um::ProdSnapshot {
        if activation::interrupts_enabled()
            || stack_window_base != STACK_WINDOW_BASE
            || arena_virtual == 0
            || arena_virtual % PAGE_BYTES != 0
            || arena_bytes == 0
            || production_root == 0
            || activation::observed_cr3() != production_root
        {
            fail("audit", production_root);
        }
        // SAFETY: caller claimed the arena exclusively from this
        // manager, zeroed it through the audited HHDM, and
        // retains it for the whole boot; the slice is handed to
        // the static heap and never dropped.
        let arena: &'static mut [u8] =
            unsafe { core::slice::from_raw_parts_mut(arena_virtual as *mut u8, arena_bytes) };
        ARENA_BASE.store(arena_virtual, Ordering::Relaxed);
        // SAFETY: see SyncCell note.
        unsafe { *HEAP.0.get() = Some(KernelHeap::new(arena)) };

        // Worker stacks: order-2 Buddy claims, painted via HHDM,
        // published into the guarded window by the caller in one
        // audited atomic step before any TCB names a window VA.
        let mut stack_allocations: [Option<_>; 4] = [const { None }; 4];
        let mut stack_physical = [0u64; 4];
        let mut stack_kernel_bases = [0u64; 4];
        for slot in 0..4usize {
            let allocation = match manager.allocate(STACK_ORDER, None) {
                Ok(Some(allocation)) => allocation,
                _ => fail("stack-claim", slot as u64),
            };
            if allocation.frame_count() != (1u64 << STACK_ORDER)
                || allocation.physical_start() % STACK_BYTES as u64 != 0
            {
                fail("stack-claim", allocation.physical_start());
            }
            let stack_kernel = hhdm_offset + allocation.physical_start();
            stack_kernel_bases[slot] = stack_kernel;
            stack_words(stack_kernel).fill(STACK_FILL_PATTERN);
            stack_physical[slot] = allocation.physical_start();
            stack_allocations[slot] = Some(allocation);
        }
        if !publish_stacks(&stack_physical) {
            fail("stack-publish", stack_window_base);
        }
        for id in 1..=um::PROD_WORKERS {
            let tcb = worker_tcb(id);
            let (saved_rsp, words) = initial_frame(
                stack_base(id),
                unified_trampoline_address(),
                tcb as u64,
                prod_worker_entry as *const () as usize as u64,
                id,
            );
            for (byte_offset, word) in words {
                stack_words(stack_kernel_bases[(id - 1) as usize])[byte_offset / 8] = word;
            }
            // SAFETY: static TCB, not running yet.
            unsafe {
                (*tcb).saved_rsp = saved_rsp;
                (*tcb).stack_base = stack_base(id);
                (*tcb).stack_top = stack_top(id);
                (*tcb).entry = prod_worker_entry as *const () as usize as u64;
                (*tcb).arg = id;
                (*tcb).state = ThreadState::Ready.as_u32();
                (*tcb).run_count = 0;
                (*tcb).preempt_count = 0;
                (*tcb).work_count = 0;
                (*tcb).pattern_errors = 0;
                (*tcb).result = 0;
                if !(*tcb).canary_intact() || !(*tcb).saved_rsp_in_bounds() {
                    fail("canary", id);
                }
            }
        }

        // Init root: clone the production kernel half byte-exact
        // (APIC/stack windows inherited through shared kernel
        // tables), UM-02 user window (code RX, data RW/NX,
        // guard, 16 KiB stack RW/NX). Frames are caller-claimed,
        // zeroed and retained: root, PDPT, PD, PT, code, data,
        // stack[4].
        let [root, pdpt, pd, pt, code, data, stack0, stack1, stack2, stack3] = init_frames;
        let stacks = [stack0, stack1, stack2, stack3];
        for physical in init_frames {
            if physical == 0 || physical % PAGE_BYTES != 0 {
                fail("init-frame", physical);
            }
        }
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
        // SAFETY: blob is a kernel-text byte range; destinations
        // are claimed frames via HHDM, never writable via their
        // user VAs.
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
            core::ptr::copy_nonoverlapping(
                b"ZYROS-CONSOLE-OK\n".as_ptr(),
                (hhdm_offset + data + 96) as *mut u8,
                17,
            );
            // NV-06/NV-07/NV-08 operator reply strings at
            // +1024, 128-byte slots (unknown/help/status/
            // spawn/kill/note-stored/note-empty).
            for (offset, text) in [
                (1024u64, b"unknown command\n".as_slice()),
                (
                    1152,
                    b"commands: help health status spawn kill read write reboot shutdown\n"
                        .as_slice(),
                ),
                (
                    1280,
                    b"status: faultsvc=failed oksvc=stopped oncesvc=stopped killsvc=idle\n"
                        .as_slice(),
                ),
                (1408, b"spawn: exit=42\n".as_slice()),
                (1536, b"kill: status=265 restarted=1\n".as_slice()),
                (1664, b"note: stored\n".as_slice()),
                (1792, b"note: empty\n".as_slice()),
            ] {
                core::ptr::copy_nonoverlapping(
                    text.as_ptr(),
                    (hhdm_offset + data + offset) as *mut u8,
                    text.len(),
                );
            }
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
        // SAFETY: profile-static entry stack, exclusively owned
        // here; retained permanently as rsp0 after install.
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
            APIC_MMIO_WINDOW_BASE,
            stack_base(1),
            stack_base(4),
            arena_virtual,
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
        serial::write_str(
            " frames=10 user_leaves=6 guard=1 kernel_half_equal=1 retained=1 if=0\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_RUNTIME_INIT_BASE\r\n");

        // Permanent descriptors + rsp0 + DPL3 syscall gate.
        if !descriptor_tables::active_contract_valid() || !exceptions::user_exit_gate_vacant() {
            fail("init-descriptor", 0);
        }
        let (user_cs, user_ss) = match descriptor_tables::install_user_descriptors(entry_stack_top)
        {
            Some(selectors) => selectors,
            None => fail("init-descriptor", 1),
        };
        if !exceptions::install_user_exit_gate() {
            fail("init-gate", 0);
        }
        if !descriptor_tables::active_contract_valid() {
            fail("init-descriptor", 2);
        }

        // NV-07 persistent storage (ADR-092): claim the DMA
        // frames from Buddy (order-2 virtqueue + bounce,
        // retained, exact accounting), discover the legacy
        // virtio-blk device over PCI config space, mount the
        // tiny append-slot filesystem (CRC scan, last-good
        // wins over a torn/corrupt newest slot) and append
        // the boot-counter record with a flush, all before
        // the first dispatch. Absence or any device failure
        // is a classed retained failure: the node contract
        // requires the disk the harness attaches.
        let (store_buddy_before, store_ram_frames) = match manager.audit() {
            Ok(accounting) => (accounting.free_frames(), accounting.total_frames()),
            Err(_) => fail("store-audit", 0),
        };
        let queue_allocation = match manager.allocate(2, None) {
            Ok(Some(allocation)) => allocation,
            _ => fail("store-dma-claim", 0),
        };
        let bounce_allocation = match manager.allocate(0, None) {
            Ok(Some(allocation)) => allocation,
            _ => fail("store-dma-claim", 1),
        };
        if queue_allocation.frame_count() != 4 || bounce_allocation.frame_count() != 1 {
            fail("store-dma-claim", queue_allocation.frame_count());
        }
        let store_buddy_after = match manager.audit() {
            Ok(accounting) => accounting.free_frames(),
            Err(_) => fail("store-audit", 1),
        };
        if store_buddy_before - store_buddy_after != crate::storage::DMA_FRAMES {
            fail("store-dma-claim", store_buddy_before - store_buddy_after);
        }
        let (store_pci_device, store_io_base) = match pci_find_virtio_blk() {
            Ok(found) => found,
            Err(detail) => fail("store-absent", detail),
        };
        let mut store_dev = match virtio_blk_init(
            store_pci_device,
            store_io_base,
            queue_allocation.physical_start(),
            bounce_allocation.physical_start(),
            hhdm_offset,
        ) {
            Ok(dev) => dev,
            Err(detail) => fail("store-init", detail),
        };
        let mut store_queue = crate::storage::RequestQueue::new();
        let mut store_slots = [[0u8; crate::storage::SECTOR_BYTES]; crate::storage::SLOT_COUNT];
        for (index, slot) in store_slots.iter_mut().enumerate() {
            if !store_execute(
                &mut store_dev,
                &mut store_queue,
                crate::storage::BlockOp::Read,
                index as u64,
                None,
                Some(slot),
            ) {
                fail("store-read", index as u64);
            }
        }
        let store_scan = crate::storage::scan_slots(&store_slots);
        let mut store_state = crate::storage::StoreState::mount(&store_scan);
        // NV-08 node identity: generated at first boot (or
        // on an NV-07 v1 disk) from the TSC mixed with
        // discovered device/root facts, persisted in the
        // boot record, and preserved verbatim thereafter.
        // A torn identity append falls back to last-good
        // through the CRC slot scan above.
        let node_id_generated = !store_state.has_node_id();
        let tsc: u64;
        // SAFETY: rdtsc is always available on x86-64 and
        // has no side effects beyond reading the counter.
        unsafe {
            let lo: u32;
            let hi: u32;
            core::arch::asm!("rdtsc", out("eax") lo, out("edx") hi,
                options(nomem, nostack, preserves_flags));
            tsc = (u64::from(hi) << 32) | u64::from(lo);
        }
        let identity_seed = tsc
            ^ store_dev.capacity_sectors.rotate_left(17)
            ^ (store_dev.pci_device << 32)
            ^ production_root
            ^ store_buddy_before.rotate_left(41);
        let boot_record = store_state.boot_record_with_identity(identity_seed);
        if !store_append(
            &mut store_dev,
            &mut store_queue,
            &mut store_state,
            boot_record,
        ) {
            fail("store-boot-append", boot_record.seq);
        }
        serial::write_str("[RT-STORE-BASE] pci_device=");
        serial::write_dec_u64(store_dev.pci_device);
        serial::write_str(" io_base=");
        serial::write_hex_u64(u64::from(store_dev.io_base));
        for (key, value) in [
            (" capacity_sectors=", store_dev.capacity_sectors),
            (" queue_size=", u64::from(store_dev.queue_size)),
            (" dma_frames=", crate::storage::DMA_FRAMES),
            (" buddy_free_before=", store_buddy_before),
            (" buddy_free_after=", store_buddy_after),
            (" slots=", crate::storage::SLOT_COUNT as u64),
            (" valid_slots=", store_scan.valid_slots),
            (" corrupt_slots=", store_scan.corrupt_slots),
            (" boot_count=", store_state.record.boot_count),
            (" seq=", store_state.record.seq),
            (" note_len=", store_state.record.note_len as u64),
            (" note_at_boot=", u64::from(store_state.note_at_boot)),
        ] {
            serial::write_str(key);
            serial::write_dec_u64(value);
        }
        serial::write_str(if store_dev.flush_supported {
            " flush=virtio retained=1\r\n"
        } else {
            " flush=writethrough retained=1\r\n"
        });
        debugcon_write_str("[DEBUG] ZYROS_RUNTIME_STORE_BASE\r\n");
        // NV-08 identity on the console and in records,
        // before first dispatch: the demo's boot line.
        serial::write_str("node: id=");
        serial::write_hex_u64(store_state.record.node_id);
        serial::write_str(" boot_count=");
        serial::write_dec_u64(store_state.record.boot_count);
        serial::write_str("\r\n");
        serial::write_str("[RT-NODE-ID] id=");
        serial::write_hex_u64(store_state.record.node_id);
        serial::write_str(" boot_count=");
        serial::write_dec_u64(store_state.record.boot_count);
        serial::write_str(if node_id_generated {
            " generated=1 persisted=1\r\n"
        } else {
            " generated=0 persisted=1\r\n"
        });
        debugcon_write_str("[DEBUG] ZYROS_RUNTIME_NODE_ID\r\n");

        // NW-02 virtio-net (ADR-095): discover the legacy
        // NIC before claiming anything. Absence (or a
        // modern-only function) is a classed path, not a
        // failure: no frames are claimed, the frame pipe
        // reports absent, and the Node v0 demo still
        // passes. A present device claims its DMA frames
        // from Buddy with exact before/after audit,
        // initializes, and proves the raw frame pipe with
        // one ARP request/reply exchange against the slirp
        // gateway before first dispatch; a present device
        // that fails init or the self-test is a classed
        // retained failure, like the store disk.
        let (net_buddy_before, _) = match manager.audit() {
            Ok(accounting) => (accounting.free_frames(), accounting.total_frames()),
            Err(_) => fail("net-audit", 0),
        };
        let mut net_rx_queue_allocation = None;
        let mut net_tx_queue_allocation = None;
        let mut net_buffers_allocation = None;
        let net_dev = match pci_find_virtio(0x1000, 0x1041) {
            Err(detail) if detail == 0 || detail == 0x1041 => {
                serial::write_str("[RT-NET-BASE] present=0 class=");
                serial::write_str(if detail == 0 { "absent" } else { "modern-only" });
                for (key, value) in [
                    (" detail=", detail),
                    (" dma_frames=", 0),
                    (" buddy_free_before=", net_buddy_before),
                    (" buddy_free_after=", net_buddy_before),
                ] {
                    serial::write_str(key);
                    serial::write_dec_u64(value);
                }
                serial::write_str(" retained=0\r\n");
                serial::write_str(
                    "[RT-NET-SELFTEST] result=absent tx=0 rx=0 arp_reply=0 drops=0\r\n",
                );
                VirtioNet::absent()
            }
            Err(detail) => fail("net-bar", detail),
            Ok((net_pci_device, net_io_base)) => {
                let rx_queue = match manager.allocate(2, None) {
                    Ok(Some(allocation)) => allocation,
                    _ => fail("net-dma-claim", 0),
                };
                let tx_queue = match manager.allocate(2, None) {
                    Ok(Some(allocation)) => allocation,
                    _ => fail("net-dma-claim", 1),
                };
                let buffers = match manager.allocate(3, None) {
                    Ok(Some(allocation)) => allocation,
                    _ => fail("net-dma-claim", 2),
                };
                if rx_queue.frame_count() != crate::net::QUEUE_FRAMES_PER_QUEUE
                    || tx_queue.frame_count() != crate::net::QUEUE_FRAMES_PER_QUEUE
                    || buffers.frame_count() != crate::net::BUFFER_FRAMES
                {
                    fail("net-dma-claim", buffers.frame_count());
                }
                let net_buddy_after = match manager.audit() {
                    Ok(accounting) => accounting.free_frames(),
                    Err(_) => fail("net-audit", 1),
                };
                if net_buddy_before - net_buddy_after != crate::net::DMA_FRAMES {
                    fail("net-dma-claim", net_buddy_before - net_buddy_after);
                }
                let mut dev = match virtio_net_init(
                    net_pci_device,
                    net_io_base,
                    rx_queue.physical_start(),
                    tx_queue.physical_start(),
                    buffers.physical_start(),
                    hhdm_offset,
                ) {
                    Ok(dev) => dev,
                    Err(detail) => fail("net-init", detail),
                };
                net_rx_queue_allocation = Some(rx_queue);
                net_tx_queue_allocation = Some(tx_queue);
                net_buffers_allocation = Some(buffers);
                serial::write_str("[RT-NET-BASE] present=1 pci_device=");
                serial::write_dec_u64(dev.pci_device);
                serial::write_str(" io_base=");
                serial::write_hex_u64(u64::from(dev.io_base));
                serial::write_str(" mac=");
                write_mac(&dev.mac);
                for (key, value) in [
                    (" rx_queue_size=", u64::from(dev.rx_queue_size)),
                    (" tx_queue_size=", u64::from(dev.tx_queue_size)),
                    (" rx_buffers=", crate::net::RX_BUFFERS as u64),
                    (" tx_buffers=", crate::net::TX_BUFFERS as u64),
                    (" dma_frames=", crate::net::DMA_FRAMES),
                    (" buddy_free_before=", net_buddy_before),
                    (" buddy_free_after=", net_buddy_after),
                ] {
                    serial::write_str(key);
                    serial::write_dec_u64(value);
                }
                serial::write_str(" features=mac retained=1\r\n");
                let (gateway_mac, rx_len) = match net_selftest(&mut dev) {
                    Ok(proof) => proof,
                    Err(detail) => fail("net-selftest", detail),
                };
                serial::write_str(
                    "[RT-NET-SELFTEST] result=ok tx=1 rx=1 arp_reply=1 gateway=10.0.2.2 gateway_mac=",
                );
                write_mac(&gateway_mac);
                for (key, value) in [
                    (" tx_len=", 60),
                    (" rx_len=", rx_len),
                    (" drops=", dev.drops),
                ] {
                    serial::write_str(key);
                    serial::write_dec_u64(value);
                }
                serial::write_str("\r\n");
                dev
            }
        };
        debugcon_write_str("[DEBUG] ZYROS_RUNTIME_NET_BASE\r\n");

        // One queue: workers 1-4 then init id 5, all Ready
        // before the single arming, so init is concurrent from
        // the first dispatch cycle.
        let mut table = um::UnifiedTable::production();
        for _ in 0..um::PROD_WORKERS {
            if table.create(um::EntityKind::KernelWorker).is_err() {
                fail("capacity", table.created() as u64);
            }
        }
        if table.create(um::EntityKind::UserProcess).is_err()
            || table.create(um::EntityKind::KernelWorker).is_ok()
            || !table.validate()
        {
            fail("capacity", 5);
        }
        // SAFETY: see SyncCell note; installed before the first
        // dispatch and retained after controlled stop.
        unsafe {
            *CONTEXT.0.get() = Some(UnifiedContext {
                table,
                lock: IrqLock::new(),
                expect: Expectations {
                    user_cs: u64::from(user_cs),
                    user_ss: u64::from(user_ss),
                    probe_rip: 0,
                    wx_rip: 0,
                    entry_stack_base,
                    entry_stack_top,
                    expect_if: true,
                },
                user_frames: [
                    UserFrame::first_entry_preempt(1),
                    UserFrame::default(),
                    UserFrame::default(),
                    UserFrame::default(),
                    UserFrame::default(),
                    UserFrame::default(),
                    UserFrame::default(),
                    UserFrame::default(),
                ],
                user_roots: [root, 0, 0, 0, 0, 0, 0, 0],
                slot_pid: [1, 0, 0, 0, 0, 0, 0, 0],
                spawn: SpawnTable::new(),
                supervisor: Supervisor::new(),
                pending: None,
                waiting_for: 0,
                ipc: IpcTable::new(),
                recv_ptr: [0; 8],
                recv_chan: [0; 8],
                ipc_send_efault: 0,
                ipc_recv_efault: 0,
                ipc_recv_einval: 0,
                write_epipe: 0,
                console_out_msgs: 0,
                console_out_bytes: 0,
                elf_loads: 0,
                elf_rejects: 0,
                line: LineDiscipline::new(),
                input_armed: false,
                injected_index: 0,
                injected_bytes: 0,
                serial_bytes: 0,
                console_polls: 0,
                console_line_len: 0,
                console_lines: 0,
                ack_received: false,
                operator: OperatorState::new(),
                opcmd_ptr: 0,
                store: store_state,
                store_dev,
                store_queue,
                net_dev,
                ram_frames: store_ram_frames,
                node_health_queries: 0,
                kill_pending: 0,
                kill_esrch: 0,
                kill_eperm: 0,
                init_syscalls: 0,
                init_getpid: 0,
                spawn_ok: 0,
                spawn_enoent: 0,
                spawn_eagain: 0,
                wait_ok: 0,
                wait_echild: 0,
                reaps: 0,
                child_exits: 0,
                child_kills: 0,
                reap_cr3_loads: 0,
                kernel_root: production_root,
                production: true,
                hhdm_offset,
                getpid: 0,
                syscalls: 0,
                enosys: 0,
                write_ok: 0,
                write_efault: 0,
                write_einval: 0,
                sleep_einval: 0,
                terminal: 0,
                init_faults: 0,
                actual_cr3_loads: 0,
                setup_loads: 0,
                worker_heap_allocs: 0,
                worker_heap_frees: 0,
            });
            (*boot_tcb()).state = ThreadState::Running.as_u32();
        }
        CURRENT_TCB.store(boot_tcb() as u64, Ordering::Relaxed);
        for id in 1..=um::PROD_WORKERS {
            serial::write_str("[RT-LOAD] id=");
            serial::write_dec_u64(id);
            serial::write_str(" kind=kernel_worker stack=");
            serial::write_hex_u64(stack_base(id));
            serial::write_str(" guard=1 frames=4 heap_blocks=16\r\n");
        }
        serial::write_str("[RT-LOAD] id=5 kind=user_process pid=1 root=");
        serial::write_hex_u64(root);
        serial::write_str(" user_leaves=6 guard=1 frames=10 kernel_half_equal=1\r\n");
        debugcon_write_str("[DEBUG] ZYROS_RUNTIME_LOAD\r\n");

        // SAFETY: clone kernel half is byte-exact shared tables;
        // SMEP/SMAP enabled only if advertised; kernel never
        // dereferences a user VA at CPL0.
        let _prior_cr4 = unsafe { activation::enable_smep_smap_if_advertised() };
        if !arm_timer() {
            fail("arm", 0);
        }
        // NV-02 dispatcher service: child allocation tokens live
        // here (manager lifetimes), pending requests live in the
        // context. Runs IF-clear in boot context before the next
        // dispatch; spawn claims exactly 10 Buddy frames and
        // builds a cloned root, reap returns exactly those 10.
        let mut child_allocations: [Option<[Option<_>; 10]>; 7] = [const { None }; 7];
        let mut service = || -> bool {
            let Some(pending) = ctx().pending.take() else {
                return true;
            };
            match pending {
                Pending::Spawn {
                    image,
                    grants,
                    service,
                } => {
                    // NV-04: ELF images validate before any
                    // frame claim; a malformed image is a
                    // classed -EINVAL for init, never a boot
                    // failure, and claims no Buddy frames.
                    let elf = match elf_image_bytes(image) {
                        Some(bytes) => match parse_elf(bytes) {
                            Ok(parsed) => Some((bytes, parsed)),
                            Err(error) => {
                                let context = ctx();
                                context.elf_rejects += 1;
                                context.user_frames[0].rax = (-EINVAL) as u64;
                                serial::write_str("[RT-ELF-REJECT] image=");
                                serial::write_dec_u64(image);
                                serial::write_str(" class=");
                                serial::write_str(error.as_str());
                                serial::write_str(" errno=");
                                serial::write_dec_u64(EINVAL as u64);
                                serial::write_str(" frames=0\r\n");
                                return true;
                            }
                        },
                        None => None,
                    };
                    let buddy_before = match manager.audit() {
                        Ok(accounting) => accounting.free_frames(),
                        Err(_) => return false,
                    };
                    let mut allocations: [Option<_>; 10] = [const { None }; 10];
                    let mut frames = [0u64; 10];
                    for index in 0..10 {
                        let allocation = match manager.allocate(0, None) {
                            Ok(Some(allocation)) => allocation,
                            _ => return false,
                        };
                        if allocation.frame_count() != 1
                            || allocation.physical_start() % PAGE_BYTES != 0
                        {
                            return false;
                        }
                        frames[index] = allocation.physical_start();
                        allocations[index] = Some(allocation);
                        // SAFETY: exclusively claimed frame, HHDM.
                        unsafe {
                            core::ptr::write_bytes(
                                (hhdm_offset + frames[index]) as *mut u8,
                                0,
                                PAGE_BYTES as usize,
                            );
                        }
                    }
                    let (pid, slot) = match ctx().spawn.commit_spawn(1, image, grants) {
                        Ok(pair) => pair,
                        Err(_) => return false,
                    };
                    if slot == 0 || slot > 7 {
                        return false;
                    }
                    let [croot, cpdpt, cpd, cpt, ccode, cdata, cs0, cs1, cs2, cs3] = frames;
                    let cstacks = [cs0, cs1, cs2, cs3];
                    for index in 0..512u64 {
                        let value = if index >= 256 {
                            hhdm_read_u64(hhdm_offset, production_root, index * 8)
                        } else {
                            0
                        };
                        hhdm_write_u64(hhdm_offset, croot, index * 8, value);
                    }
                    hhdm_write_u64(hhdm_offset, croot, 0, cpdpt | 0x7);
                    hhdm_write_u64(hhdm_offset, cpdpt, 0, cpd | 0x7);
                    hhdm_write_u64(hhdm_offset, cpd, 2 * 8, cpt | 0x7);
                    hhdm_write_u64(hhdm_offset, cpt, 0, ccode | 0x5);
                    hhdm_write_u64(hhdm_offset, cpt, 8, cdata | 0x7 | NX);
                    hhdm_write_u64(hhdm_offset, cpt, 2 * 8, 1 << 9);
                    for (page, physical) in cstacks.into_iter().enumerate() {
                        hhdm_write_u64(
                            hhdm_offset,
                            cpt,
                            (3 + page) as u64 * 8,
                            physical | 0x7 | NX,
                        );
                    }
                    if let Some((bytes, parsed)) = elf {
                        // Segment copy into the claimed code /
                        // data frames (zeroed above, so the
                        // memsz tail is bss). Placement was
                        // validated by parse_elf.
                        for segment in parsed.segments.iter().filter_map(|s| *s) {
                            let (frame, page_base) = if segment.vaddr < DATA_VA {
                                (ccode, CODE_VA)
                            } else {
                                (cdata, DATA_VA)
                            };
                            // SAFETY: claimed frame via HHDM;
                            // source is the embedded image table.
                            unsafe {
                                core::ptr::copy_nonoverlapping(
                                    bytes.as_ptr().add(segment.offset as usize),
                                    (hhdm_offset + frame + (segment.vaddr - page_base)) as *mut u8,
                                    segment.filesz as usize,
                                );
                            }
                        }
                    }
                    let (blob_start, blob_end) = match image {
                        crate::process::IMAGE_EXIT7 => (
                            zyros_child_exit7_blob_start as *const () as u64,
                            zyros_child_exit7_blob_end as *const () as u64,
                        ),
                        IMAGE_CONSOLE => (
                            zyros_console_blob_start as *const () as u64,
                            zyros_console_blob_end as *const () as u64,
                        ),
                        IMAGE_PING => (
                            zyros_ping_blob_start as *const () as u64,
                            zyros_ping_blob_end as *const () as u64,
                        ),
                        IMAGE_PONG => (
                            zyros_pong_blob_start as *const () as u64,
                            zyros_pong_blob_end as *const () as u64,
                        ),
                        crate::process::IMAGE_SVC_OK => (
                            zyros_svc_ok_blob_start as *const () as u64,
                            zyros_svc_ok_blob_end as *const () as u64,
                        ),
                        IMAGE_WAITER => (
                            zyros_waiter_blob_start as *const () as u64,
                            zyros_waiter_blob_end as *const () as u64,
                        ),
                        _ => (
                            zyros_child_fault_blob_start as *const () as u64,
                            zyros_child_fault_blob_end as *const () as u64,
                        ),
                    };
                    if elf.is_none()
                        && (blob_end <= blob_start || blob_end - blob_start >= PAGE_BYTES)
                    {
                        return false;
                    }
                    let blob_len = (blob_end - blob_start) as usize;
                    // SAFETY: kernel-text blob into claimed code
                    // frame via HHDM; stack fill via HHDM. ELF
                    // images already copied their segments.
                    unsafe {
                        if elf.is_none() {
                            core::ptr::copy_nonoverlapping(
                                blob_start as *const u8,
                                (hhdm_offset + ccode) as *mut u8,
                                blob_len,
                            );
                        }
                        for physical in cstacks {
                            core::ptr::write_bytes(
                                (hhdm_offset + physical) as *mut u8,
                                STACK_FILL,
                                PAGE_BYTES as usize,
                            );
                        }
                    }
                    hhdm_write_u64(hhdm_offset, cdata, 0, process_magic(pid));
                    hhdm_write_u64(hhdm_offset, cdata, 8, pid);
                    hhdm_write_u64(hhdm_offset, cs0, 0, CANARY);
                    for (va, physical, flags) in [
                        (CODE_VA, ccode, 0x5u64),
                        (DATA_VA, cdata, 0x7 | NX),
                        (STACK_BASE, cs0, 0x7 | NX),
                    ] {
                        match walk_leaf(hhdm_offset, croot, va) {
                            Some(entry) if entry == physical | flags => {}
                            _ => return false,
                        }
                    }
                    if walk_leaf(hhdm_offset, croot, GUARD_VA).is_some() {
                        return false;
                    }
                    let entity = match ctx().table.create(um::EntityKind::UserProcess) {
                        Ok(entity) => entity,
                        Err(_) => return false,
                    };
                    if entity != um::PROD_WORKERS + 1 + slot as u64 {
                        return false;
                    }
                    child_allocations[slot - 1] = Some(allocations);
                    let context = ctx();
                    context.slot_pid[slot] = pid;
                    context.ipc.claim_receivers(pid, grants);
                    context.user_roots[slot] = croot;
                    context.user_frames[slot] = UserFrame::first_entry_preempt(pid);
                    if let Some((_, parsed)) = elf {
                        // ELF entry ABI v1: rip = e_entry, the
                        // rest of first_entry_preempt (rsp, rdi
                        // pid, rsi magic) is unchanged.
                        context.user_frames[slot].rip = parsed.entry;
                        context.elf_loads += 1;
                    }
                    context.user_frames[0].rax = pid;
                    context.spawn_ok += 1;
                    let buddy_after = match manager.audit() {
                        Ok(accounting) => accounting.free_frames(),
                        Err(_) => return false,
                    };
                    if buddy_before - buddy_after != 10 {
                        return false;
                    }
                    serial::write_str("[RT-SPAWN] pid=");
                    serial::write_dec_u64(pid);
                    serial::write_str(" parent=1 image=");
                    serial::write_dec_u64(image);
                    serial::write_str(" slot=");
                    serial::write_dec_u64(slot as u64);
                    serial::write_str(" root=");
                    serial::write_hex_u64(croot);
                    serial::write_str(" frames=10 buddy_free_before=");
                    serial::write_dec_u64(buddy_before);
                    serial::write_str(" buddy_free_after=");
                    serial::write_dec_u64(buddy_after);
                    serial::write_str("\r\n");
                    if service != 0 {
                        // NV-05: commit the supervised start now
                        // that the child pid exists; policy,
                        // budget and backoff were checked at the
                        // spawn syscall before any frame claim.
                        let now = u64::from(exceptions::userpreempt::tick_cell());
                        let restarts = match ctx().supervisor.commit_start(service, pid, now) {
                            Ok(restarts) => restarts,
                            Err(_) => return false,
                        };
                        let def = match Supervisor::def(service) {
                            Some(def) => def,
                            None => return false,
                        };
                        serial::write_str("[RT-SVC-START] svc=");
                        serial::write_dec_u64(def.id);
                        serial::write_str(" name=");
                        serial::write_str(def.name);
                        serial::write_str(" image=");
                        serial::write_dec_u64(image);
                        serial::write_str(" pid=");
                        serial::write_dec_u64(pid);
                        serial::write_str(" start=");
                        serial::write_dec_u64(restarts + 1);
                        serial::write_str(" restart=");
                        serial::write_dec_u64(restarts);
                        serial::write_str(" policy=");
                        serial::write_str(def.policy.as_str());
                        serial::write_str(" max_restarts=");
                        serial::write_dec_u64(def.max_restarts);
                        serial::write_str(" backoff_ticks=");
                        serial::write_dec_u64(def.backoff_ticks);
                        serial::write_str(if def.heartbeat {
                            " health=heartbeat"
                        } else {
                            " health=exit-watch"
                        });
                        serial::write_str(" tick=");
                        serial::write_dec_u64(now);
                        serial::write_str("\r\n");
                    }
                    if let Some((bytes, parsed)) = elf {
                        serial::write_str("[RT-ELF-LOAD] pid=");
                        serial::write_dec_u64(pid);
                        serial::write_str(" image=");
                        serial::write_dec_u64(image);
                        serial::write_str(" entry=");
                        serial::write_hex_u64(parsed.entry);
                        serial::write_str(" segments=");
                        serial::write_dec_u64(parsed.segment_count as u64);
                        serial::write_str(" filesz=");
                        serial::write_dec_u64(parsed.filesz_total());
                        serial::write_str(" memsz=");
                        serial::write_dec_u64(parsed.memsz_total());
                        serial::write_str(" checksum=");
                        serial::write_hex_u64(checksum_fnv1a64(bytes));
                        serial::write_str(" frames=10\r\n");
                    }
                    true
                }
                Pending::Reap { pid, slot, status } => {
                    if slot == 0 || slot > 7 {
                        return false;
                    }
                    let buddy_before = match manager.audit() {
                        Ok(accounting) => accounting.free_frames(),
                        Err(_) => return false,
                    };
                    let child_root = ctx().user_roots[slot];
                    if activation::observed_cr3() == child_root {
                        // SAFETY: production root retained, IF
                        // clear, tick may be live but no entity is
                        // Running in the dispatcher.
                        unsafe { activation::load_cr3_sustained(production_root) };
                        ctx().actual_cr3_loads += 1;
                        ctx().reap_cr3_loads += 1;
                        ctx().table.note_reap_root_load();
                    }
                    let Some(allocations) = child_allocations[slot - 1].take() else {
                        return false;
                    };
                    for allocation in allocations {
                        let Some(allocation) = allocation else {
                            return false;
                        };
                        if manager.free(allocation).is_err() {
                            return false;
                        }
                    }
                    let entity = um::PROD_WORKERS + 1 + slot as u64;
                    if ctx().table.remove_exited(entity).is_err() {
                        return false;
                    }
                    let context = ctx();
                    context.slot_pid[slot] = 0;
                    context.user_roots[slot] = 0;
                    let buddy_after = match manager.audit() {
                        Ok(accounting) => accounting.free_frames(),
                        Err(_) => return false,
                    };
                    if buddy_after - buddy_before != 10 {
                        return false;
                    }
                    serial::write_str("[RT-REAP] pid=");
                    serial::write_dec_u64(pid);
                    serial::write_str(" parent=1 status=");
                    serial::write_dec_u64(status);
                    serial::write_str(" slot=");
                    serial::write_dec_u64(slot as u64);
                    serial::write_str(" frames=10 buddy_free_before=");
                    serial::write_dec_u64(buddy_before);
                    serial::write_str(" buddy_free_after=");
                    serial::write_dec_u64(buddy_after);
                    serial::write_str("\r\n");
                    true
                }
            }
        };
        dispatch_loop(
            production_root,
            production_root,
            user_cs,
            user_ss,
            &mut service,
        );
        if !close_timer() {
            fail("close", 0);
        }
        // Restore the production root if the last dispatch left
        // init's root active (counted as the one setup/teardown
        // load; there was no setup load, boot already ran on
        // the production root).
        if activation::observed_cr3() != production_root {
            // SAFETY: production root tables are retained and
            // the shared kernel half is identical; IF clear,
            // tick stopped, full flush, no PCID.
            unsafe { activation::load_cr3_sustained(production_root) };
            ctx().actual_cr3_loads += 1;
            ctx().setup_loads += 1;
        }
        if activation::observed_cr3() != production_root || activation::interrupts_enabled() {
            fail("restore", activation::observed_cr3());
        }

        // --- Exact outcome audit ---------------------------------
        let ticks = u64::from(exceptions::userpreempt::tick_cell());
        let terminal = ctx().terminal;
        {
            let context = ctx();
            let table = &context.table;
            let workers_exact = (1..=um::PROD_WORKERS).all(|id| {
                table.entity_yields(id) == um::PROD_WORKER_YIELDS
                    && table.entity_sleeps(id) == um::PROD_WORKER_SLEEPS
                    && table.entity_wakes(id) == um::PROD_WORKER_SLEEPS
                    && table.entity_preemptions(id) >= um::MIN_PREEMPTIONS
                    && table.entity_dispatches(id)
                        == table.entity_preemptions(id)
                            + um::PROD_WORKER_YIELDS
                            + um::PROD_WORKER_SLEEPS
                            + 1
            });
            let common = table.all_exited()
                && table.validate()
                && workers_exact
                && ticks > 0
                && ticks < um::TICK_CAP
                && ticks
                    == table.kernel_worker_ticks()
                        + table.user_quantum_ticks()
                        + table.user_preempt_ticks()
                        + table.idle_ticks()
                && table.dispatcher_ticks() == 0
                && table.irq_ticks() == 0
                && table.user_preempt_ticks() == table.user_preemptions_total()
                && context.worker_heap_allocs == um::PROD_WORKERS * um::PROD_WORKER_HEAP_BLOCKS
                && context.worker_heap_frees == um::PROD_WORKERS * um::PROD_WORKER_HEAP_BLOCKS
                && context.lock.depth() == 0
                && context.lock.acquisitions() == context.lock.releases()
                && context.lock.max_depth() == 1
                && context.actual_cr3_loads
                    == table.cr3_loads()
                        + table.idle_cr3_loads()
                        + context.setup_loads
                        + context.reap_cr3_loads
                && context.setup_loads <= 1
                && context.pending.is_none()
                && context.spawn.live_or_zombie() == 1;
            let clean = terminal == 0
                && table.is_clean_production(ticks)
                && context.getpid == 30
                && context.init_syscalls == um::PROD_INIT_SYSCALLS_TOTAL
                && context.syscalls == um::PROD_SYSCALLS_TOTAL
                && context.spawn_ok == 29
                && context.spawn_enoent == 1
                && context.spawn_eagain == 2
                && context.wait_ok == 29
                && context.wait_echild == 1
                && context.reaps == 29
                && context.child_exits == 23
                && context.child_kills == 6
                && context.enosys == 1
                && context.write_ok == 11
                && context.write_efault == 1
                && context.write_einval == 0
                && context.write_epipe == 1
                && context.sleep_einval == 0
                && context.init_faults == 0
                && context.ipc.send_ok() == 82
                && context.ipc.recv_ok() == 193
                && context.ipc.kernel_sends() == 98
                && context.ipc.send_eagain() == 1
                && context.ipc.send_epipe() == 1
                && context.ipc.send_eperm() == 1
                && context.ipc.send_einval() == 2
                && context.ipc_send_efault == 1
                && context.ipc_recv_efault == 1
                && context.ipc_recv_einval == 1
                && context.ipc.all_queues_empty()
                && context.console_out_msgs == 110
                && ((context.store.note_at_boot && context.console_out_bytes == 519)
                    || (!context.store.note_at_boot && context.console_out_bytes == 513))
                && context.console_line_len == 8
                && context.console_lines == 11
                && context.injected_bytes == CONSOLE_INJECTED.len() as u64
                && context.serial_bytes == 0
                && context.console_polls > 0
                && context.operator.commands() == 10
                && context.operator.unknown() == 1
                && context.operator.kills() == 2
                && context.operator.power() == Some(POWER_SHUTDOWN)
                && context.kill_esrch == 1
                && context.kill_eperm == 1
                && context.kill_pending == 0
                && context.opcmd_ptr == 0
                && context.elf_loads == 2
                && context.elf_rejects == 1
                && context.supervisor.starts() == 8
                && context.supervisor.restarts() == 4
                && context.supervisor.failed() == 2
                && context.supervisor.stopped() == 2
                && context.supervisor.heartbeats() == 2
                && context.supervisor.rejects() == 2
                && context.supervisor.status_queries() == 6
                && context.supervisor.all_terminal()
                && context.store_dev.present()
                && context.store.record.boot_count >= 1
                && context.store.record.seq > context.store.record.boot_count
                && context.store.record.seq <= 2 * context.store.record.boot_count
                && context.store.record.note_len == 11
                && context.store.record.note_bytes() == b"hello-zyros"
                && context.store.reads == 2
                && context.store.writes == 1
                && context.store.flushes == 3
                && context.store_queue.submitted() == 21
                && context.store_queue.completed() == 21
                && context.store_queue.refused() == 0
                && context.store_queue.is_empty()
                && context.store.record.node_id != 0
                && context.node_health_queries == 1
                && context.net_dev.eperm == 2
                && context.net_dev.status_queries == 1
                && context.net_dev.drops == 0
                && ((context.net_dev.present()
                    && context.net_dev.tx_frames == 1
                    && context.net_dev.rx_frames == 1)
                    || (!context.net_dev.present()
                        && context.net_dev.tx_frames == 0
                        && context.net_dev.rx_frames == 0))
                && context.ram_frames > 0;
            let non_clean = (terminal == 1 && context.init_faults == 1) || terminal == 2;
            if !common {
                fail("accounting-common", table.dispatches());
            }
            if !(clean || non_clean) {
                // Classed detail per failed exact total, so a
                // count drift names its counter in the record.
                for (ok, code) in [
                    (table.is_clean_production(ticks), 1u64),
                    (context.getpid == 30, 2),
                    (context.init_syscalls == um::PROD_INIT_SYSCALLS_TOTAL, 3),
                    (context.syscalls == um::PROD_SYSCALLS_TOTAL, 4),
                    (
                        context.spawn_ok == 29 && context.wait_ok == 29 && context.reaps == 29,
                        5,
                    ),
                    (context.child_exits == 23 && context.child_kills == 6, 6),
                    (context.write_ok == 11, 7),
                    (
                        context.ipc.send_ok() == 82 && context.ipc.recv_ok() == 193,
                        8,
                    ),
                    (context.ipc.kernel_sends() == 98, 9),
                    (
                        context.console_out_msgs == 110
                            && (context.console_out_bytes == 513
                                || context.console_out_bytes == 519),
                        10,
                    ),
                    (
                        context.console_lines == 11 && context.console_line_len == 8,
                        11,
                    ),
                    (
                        context.operator.commands() == 10 && context.operator.kills() == 2,
                        12,
                    ),
                    (context.elf_loads == 2 && context.elf_rejects == 1, 13),
                    (context.supervisor.status_queries() == 6, 14),
                    (context.spawn_enoent == 1 && context.spawn_eagain == 2, 15),
                    (context.wait_echild == 1 && context.enosys == 1, 16),
                    (
                        context.write_efault == 1
                            && context.write_einval == 0
                            && context.write_epipe == 1
                            && context.sleep_einval == 0
                            && context.init_faults == 0,
                        17,
                    ),
                    (
                        context.ipc.send_eagain() == 1
                            && context.ipc.send_epipe() == 1
                            && context.ipc.send_eperm() == 1
                            && context.ipc.send_einval() == 2
                            && context.ipc_send_efault == 1
                            && context.ipc_recv_efault == 1
                            && context.ipc_recv_einval == 1,
                        18,
                    ),
                    (context.ipc.all_queues_empty(), 19),
                    (
                        context.injected_bytes == CONSOLE_INJECTED.len() as u64
                            && context.serial_bytes == 0
                            && context.console_polls > 0,
                        20,
                    ),
                    (
                        context.operator.unknown() == 1
                            && context.operator.power() == Some(POWER_SHUTDOWN)
                            && context.kill_esrch == 1
                            && context.kill_eperm == 1
                            && context.kill_pending == 0
                            && context.opcmd_ptr == 0,
                        21,
                    ),
                    (
                        context.store.reads == 2
                            && context.store.writes == 1
                            && context.store.flushes == 3
                            && context.store_queue.submitted() == 21
                            && context.store.record.note_bytes() == b"hello-zyros",
                        23,
                    ),
                    (
                        context.net_dev.eperm == 2
                            && context.net_dev.status_queries == 1
                            && context.net_dev.drops == 0,
                        24,
                    ),
                    (
                        context.supervisor.starts() == 8
                            && context.supervisor.restarts() == 4
                            && context.supervisor.failed() == 2
                            && context.supervisor.stopped() == 2
                            && context.supervisor.heartbeats() == 2
                            && context.supervisor.rejects() == 2
                            && context.supervisor.all_terminal(),
                        22,
                    ),
                ] {
                    if !ok {
                        fail("accounting", code);
                    }
                }
                fail("accounting", table.dispatches());
            }
        }
        let mut max_watermark = 0u64;
        let mut min_headroom = STACK_BYTES as u64;
        let mut work_total = 0u64;
        for id in 1..=um::PROD_WORKERS {
            let tcb = worker_tcb(id);
            // SAFETY: exited worker TCB, not running, IF clear.
            unsafe {
                if !(*tcb).canary_intact()
                    || (*tcb).pattern_errors != 0
                    || (*tcb).work_count != um::PROD_WORKER_WORK_UNITS
                    || (*tcb).result != (id << 32) | um::PROD_WORKER_WORK_UNITS
                    || (*tcb).preempt_count != ctx().table.entity_preemptions(id)
                    || (*tcb).run_count != ctx().table.entity_dispatches(id)
                {
                    fail("accounting", id + 300);
                }
                work_total += (*tcb).work_count;
            }
            let words = stack_words(stack_kernel_bases[(id - 1) as usize]);
            if words[..STACK_CANARY_BYTES / 8]
                .iter()
                .any(|&word| word != STACK_FILL_PATTERN)
            {
                fail("canary", id + 100);
            }
            let first_changed = words
                .iter()
                .position(|&word| word != STACK_FILL_PATTERN)
                .unwrap_or(words.len());
            let headroom = (first_changed * 8) as u64;
            let watermark = STACK_BYTES as u64 - headroom;
            if watermark == 0
                || watermark >= (STACK_BYTES - STACK_CANARY_BYTES) as u64
                || headroom < (STACK_CANARY_BYTES + MIN_STACK_HEADROOM_BYTES) as u64
            {
                fail("headroom", headroom);
            }
            max_watermark = max_watermark.max(watermark);
            min_headroom = min_headroom.min(headroom);
        }
        let spin = hhdm_read_u64(hhdm_offset, data, 32);
        let error_mask = hhdm_read_u64(hhdm_offset, data, 24);
        if terminal == 0
            && (hhdm_read_u64(hhdm_offset, data, 0) != process_magic(1)
                || hhdm_read_u64(hhdm_offset, data, 8) != 1
                || hhdm_read_u64(hhdm_offset, data, 16) != 1
                || error_mask != 0x3
                || spin != COMPUTE_ITERS
                || hhdm_read_u64(hhdm_offset, data, 40) != 32
                || hhdm_read_u64(hhdm_offset, stack0, 0) != CANARY)
        {
            fail("init-evidence", error_mask);
        }
        // SAFETY: entry stack exclusively owned; read-only.
        let entry_canary = unsafe { core::ptr::read_volatile(entry_stack_base as *const u64) };
        let mut entry_watermark = 0u64;
        for offset in (8..ENTRY_STACK_BYTES).step_by(8) {
            // SAFETY: inside the entry stack range.
            let word = unsafe {
                core::ptr::read_volatile((entry_stack_base + offset as u64) as *const u64)
            };
            if word != u64::from_ne_bytes([ENTRY_FILL; 8]) {
                entry_watermark = ENTRY_STACK_BYTES as u64 - offset as u64;
                break;
            }
        }
        if entry_canary != CANARY
            || entry_watermark == 0
            || entry_watermark >= ENTRY_STACK_BYTES as u64
        {
            fail("entry-stack", entry_watermark);
        }
        let heap_accounting = heap().accounting();
        if heap_accounting.live_blocks != 0
            || heap_accounting.live_bytes != 0
            || heap_accounting.allocations != um::PROD_WORKERS * um::PROD_WORKER_HEAP_BLOCKS
            || heap_accounting.frees != um::PROD_WORKERS * um::PROD_WORKER_HEAP_BLOCKS
        {
            fail("accounting", heap_accounting.live_blocks);
        }
        // Retained permanently: stack tokens are forgotten,
        // never returned to Buddy.
        for slot in stack_allocations {
            if let Some(allocation) = slot {
                core::mem::forget(allocation);
            }
        }
        // DMA frames are likewise retained for the boot.
        core::mem::forget(queue_allocation);
        core::mem::forget(bounce_allocation);
        core::mem::forget(net_rx_queue_allocation);
        core::mem::forget(net_tx_queue_allocation);
        core::mem::forget(net_buffers_allocation);

        let context = ctx();
        let table = &context.table;
        let mut preempts = [0u64; um::MAX_ENTITIES];
        for (index, slot) in preempts.iter_mut().enumerate() {
            *slot = table.entity_preemptions(index as u64 + 1);
        }
        um::ProdSnapshot {
            terminal,
            dispatches: table.dispatches(),
            switches: 2 * table.dispatches(),
            preemptions: table.preemptions(),
            deferred_preemptions: table.deferred_preemptions(),
            preempts,
            preempt_min: preempts[..5].iter().copied().min().unwrap_or(0),
            preempt_max: preempts[..5].iter().copied().max().unwrap_or(0),
            worker_preempt_min: preempts[..4].iter().copied().min().unwrap_or(0),
            yields: table.yields(),
            sleeps: table.sleeps_total(),
            wakes: table.wakes_total(),
            wake_sequence: table.wake_sequence(),
            sleep_requested: table.sleep_requested_total(),
            sleep_observed: table.sleep_observed_total(),
            sleep_min_slack: (1..=um::PROD_WORKERS)
                .map(|id| table.entity_sleep_slack_min(id))
                .min()
                .unwrap_or(0),
            sleep_max_slack: (1..=um::PROD_WORKERS)
                .map(|id| table.entity_sleep_slack_max(id))
                .max()
                .unwrap_or(0),
            exits: table.exits(),
            resumes: table.resumes(),
            first_runs: table.first_runs(),
            queue_max_len: table.queue_max_len() as u64,
            kernel_worker_ticks: table.kernel_worker_ticks(),
            user_quantum_ticks: table.user_quantum_ticks(),
            user_preempt_ticks: table.user_preempt_ticks(),
            idle_ticks: table.idle_ticks(),
            dispatcher_ticks: table.dispatcher_ticks(),
            irq_ticks: table.irq_ticks(),
            idle_entries: table.idle_entries(),
            idle_dispatches: table.idle_dispatches(),
            transitions: table.transitions(),
            cr3_loads: table.cr3_loads(),
            idle_cr3_loads: table.idle_cr3_loads(),
            cr3_setup_loads: context.setup_loads + context.reap_cr3_loads,
            cr3_total_loads: context.actual_cr3_loads,
            work_total,
            lock_acquisitions: context.lock.acquisitions(),
            lock_releases: context.lock.releases(),
            lock_max_depth: u64::from(context.lock.max_depth()),
            heap_allocs: heap_accounting.allocations,
            heap_frees: heap_accounting.frees,
            heap_live_blocks: heap_accounting.live_blocks,
            worker_heap_allocs: context.worker_heap_allocs,
            worker_heap_frees: context.worker_heap_frees,
            max_watermark,
            min_headroom,
            init_root: root,
            init_exit_code: table.entity_exit_code(5),
            init_faults: context.init_faults,
            init_dispatches: table.entity_dispatches(5),
            init_syscalls: context.init_syscalls,
            init_yields: table.entity_yields(5),
            init_sleeps: table.entity_sleeps(5),
            init_wakes: table.entity_wakes(5),
            init_sleep_observed: table.entity_sleep_observed(5),
            init_sleep_slack_max: table.entity_sleep_slack_max(5),
            init_write_ok: context.write_ok,
            init_write_efault: context.write_efault,
            init_write_einval: context.write_einval,
            init_enosys: context.enosys,
            init_getpid: context.init_getpid,
            init_spin: spin,
            init_error_mask: error_mask,
            spawn_ok: context.spawn_ok,
            spawn_enoent: context.spawn_enoent,
            spawn_eagain: context.spawn_eagain,
            wait_ok: context.wait_ok,
            wait_echild: context.wait_echild,
            wait_blocks: table.wait_switches(),
            reaps: context.reaps,
            child_exits: context.child_exits,
            child_kills: context.child_kills,
            child_preemptions: table.user_preemptions_total() - table.entity_preemptions(5),
            cr3_user_user_loads: table.user_user_loads(),
            buddy_child_frames: 10,
            ipc_blocks: table.ipc_switches(),
            ipc_send_ok: context.ipc.send_ok(),
            ipc_recv_ok: context.ipc.recv_ok(),
            ipc_kernel_sends: context.ipc.kernel_sends(),
            ipc_send_eagain: context.ipc.send_eagain(),
            ipc_send_epipe: context.ipc.send_epipe(),
            ipc_send_eperm: context.ipc.send_eperm(),
            ipc_send_efault: context.ipc_send_efault,
            ipc_send_einval: context.ipc.send_einval(),
            ipc_recv_efault: context.ipc_recv_efault,
            ipc_recv_einval: context.ipc_recv_einval,
            init_write_epipe: context.write_epipe,
            console_out_msgs: context.console_out_msgs,
            console_out_bytes: context.console_out_bytes,
            console_line_len: context.console_line_len,
            console_lines: context.console_lines,
            console_injected_bytes: context.injected_bytes,
            console_serial_bytes: context.serial_bytes,
            console_polls: context.console_polls,
            op_cmds: context.operator.commands(),
            op_unknown: context.operator.unknown(),
            op_kills: context.operator.kills(),
            kill_esrch: context.kill_esrch,
            kill_eperm: context.kill_eperm,
            power_shutdown: u64::from(context.operator.power() == Some(POWER_SHUTDOWN)),
            power_reboot: u64::from(context.operator.power() == Some(POWER_REBOOT)),
            elf_loads: context.elf_loads,
            elf_rejects: context.elf_rejects,
            svc_starts: context.supervisor.starts(),
            svc_restarts: context.supervisor.restarts(),
            svc_failed: context.supervisor.failed(),
            svc_stopped: context.supervisor.stopped(),
            svc_heartbeats: context.supervisor.heartbeats(),
            svc_rejects: context.supervisor.rejects(),
            svc_status_queries: context.supervisor.status_queries(),
            store_boot_count: context.store.record.boot_count,
            store_seq: context.store.record.seq,
            store_note_len: context.store.record.note_len as u64,
            store_note_at_boot: u64::from(context.store.note_at_boot),
            store_reads: context.store.reads,
            store_writes: context.store.writes,
            store_flushes: context.store.flushes,
            store_corrupt_slots: context.store.corrupt_slots,
            store_dma_frames: crate::storage::DMA_FRAMES,
            store_requests: context.store_queue.submitted(),
            node_id: context.store.record.node_id,
            node_health_queries: context.node_health_queries,
            net_present: u64::from(context.net_dev.present()),
            net_tx_frames: context.net_dev.tx_frames,
            net_rx_frames: context.net_dev.rx_frames,
            net_drops: context.net_dev.drops,
            net_eperm: context.net_dev.eperm,
            net_status_queries: context.net_dev.status_queries,
            net_dma_frames: if context.net_dev.present() {
                crate::net::DMA_FRAMES
            } else {
                0
            },
        }
    }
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
        /// NV-01a: same erased inputs, unified engine entry. The
        /// extra argument is the verified schedpol buffer physical
        /// base (Buddy zone backing for worker stacks/heap).
        #[cfg(feature = "qemu-unified-sched-test")]
        pub(crate) execute_unified: fn(
            &Context,
            u64,
            &mut dyn FnMut() -> bool,
            &mut dyn FnMut() -> bool,
        ) -> crate::unified::UnifiedSnapshot,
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
            #[cfg(feature = "qemu-unified-sched-test")]
            execute_unified: execute_erased_unified::<S>,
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

    /// NV-01a trampoline: identical erased-input reconstruction,
    /// unified dispatcher engine.
    #[cfg(feature = "qemu-unified-sched-test")]
    pub(crate) fn execute_erased_unified<S: MemoryRegionSource>(
        ctx: &Context,
        buffer_physical_base: u64,
        arm_timer: &mut dyn FnMut() -> bool,
        close_timer: &mut dyn FnMut() -> bool,
    ) -> crate::unified::UnifiedSnapshot {
        // SAFETY: one-shot context contract above.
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
        super::unified_guest::run_unified(inputs, buffer_physical_base, arm_timer, close_timer)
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
        // NV-03: write before the console service exists
        // -> -EPIPE (write is IPC to console, no ambient sink).
        mov eax, 1
        mov edi, 0x401040
        mov esi, 11
        int 0x80
        cmp rax, -32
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
        // NW-02 ABI v0.8 probes: net_status (init-only)
        // packs present|tx<<8|rx<<16|drops<<24; after the
        // kernel ARP self-test that is exactly 0x10101 with
        // a NIC and 0 without one (absent boot still
        // passes). net_send/net_recv without GRANT_NET
        // (init never touches frames) -> -EPERM.
        mov eax, 17
        int 0x80
        cmp rax, 0x10101
        je zyros_init_blob_net_ok
        test rax, rax
        jne zyros_init_blob_bad
zyros_init_blob_net_ok:
        mov eax, 15
        lea rdi, [r12 + 768]
        mov esi, 60
        int 0x80
        cmp rax, -1
        jne zyros_init_blob_bad
        mov eax, 16
        lea rdi, [r12 + 768]
        mov esi, 1514
        int 0x80
        cmp rax, -1
        jne zyros_init_blob_bad
        cmp qword ptr [r12], rbx
        jne zyros_init_blob_bad
        // NV-02: spawn unknown image -> -ENOENT.
        xor edx, edx
        mov eax, 5
        mov edi, 99
        xor esi, esi
        int 0x80
        cmp rax, -2
        jne zyros_init_blob_bad
        // wait unknown pid -> -ECHILD.
        mov eax, 6
        mov edi, 999
        int 0x80
        cmp rax, -10
        jne zyros_init_blob_bad
        // 8 spawn/exit-7/wait cycles.
        mov qword ptr [r12 + 56], 8
zyros_init_blob_cycle:
        xor edx, edx
        mov eax, 5
        mov edi, 1
        xor esi, esi
        int 0x80
        cmp rax, 2
        jb zyros_init_blob_bad
        mov rdi, rax
        mov eax, 6
        int 0x80
        cmp rax, 7
        jne zyros_init_blob_bad
        dec qword ptr [r12 + 56]
        jne zyros_init_blob_cycle
        // Fault child: killed, status 256+14.
        xor edx, edx
        mov eax, 5
        mov edi, 2
        xor esi, esi
        int 0x80
        cmp rax, 2
        jb zyros_init_blob_bad
        mov rdi, rax
        mov eax, 6
        int 0x80
        cmp rax, 270
        jne zyros_init_blob_bad
        // Cap: 7 concurrent children (init + 7 = 8), next spawn
        // -> -EAGAIN, then wait all 7 for status 7.
        mov qword ptr [r12 + 56], 0
zyros_init_blob_cap_spawn:
        xor edx, edx
        mov eax, 5
        mov edi, 1
        xor esi, esi
        int 0x80
        cmp rax, 2
        jb zyros_init_blob_bad
        mov rcx, qword ptr [r12 + 56]
        mov qword ptr [r12 + rcx*8 + 128], rax
        inc rcx
        mov qword ptr [r12 + 56], rcx
        cmp rcx, 7
        jne zyros_init_blob_cap_spawn
        xor edx, edx
        mov eax, 5
        mov edi, 1
        xor esi, esi
        int 0x80
        cmp rax, -11
        jne zyros_init_blob_bad
        mov qword ptr [r12 + 56], 0
zyros_init_blob_cap_wait:
        mov rcx, qword ptr [r12 + 56]
        mov rdi, qword ptr [r12 + rcx*8 + 128]
        mov eax, 6
        int 0x80
        cmp rax, 7
        jne zyros_init_blob_bad
        inc qword ptr [r12 + 56]
        cmp qword ptr [r12 + 56], 7
        jne zyros_init_blob_cap_wait
        // NV-03: spawn console service (image 3, recv grant
        // channel 0 = mask 16), then banner write is IPC to it.
        xor edx, edx
        mov eax, 5
        mov edi, 3
        mov esi, 16
        int 0x80
        cmp rax, 2
        jb zyros_init_blob_bad
        mov qword ptr [r12 + 128], rax
        mov eax, 1
        mov edi, 0x401040
        mov esi, 11
        int 0x80
        cmp rax, 11
        jne zyros_init_blob_bad
        // Fill channel 2 queue (depth 4) before its receiver
        // exists; the fifth send is -EAGAIN.
        mov qword ptr [r12 + 56], 0
zyros_init_blob_fill:
        mov rax, qword ptr [r12 + 56]
        mov byte ptr [r12 + 256], 0xf0
        mov byte ptr [r12 + 257], al
        mov dword ptr [r12 + 258], 0
        mov word ptr [r12 + 262], 0
        mov eax, 7
        mov edi, 2
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_init_blob_bad
        inc qword ptr [r12 + 56]
        cmp qword ptr [r12 + 56], 4
        jne zyros_init_blob_fill
        mov eax, 7
        mov edi, 2
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, -11
        jne zyros_init_blob_bad
        // Spawn pong/consumer (image 5: send ch1+ch3, recv
        // ch2 = mask 74); it drains the fill and acks on ch1.
        xor edx, edx
        mov eax, 5
        mov edi, 5
        mov esi, 74
        int 0x80
        cmp rax, 2
        jb zyros_init_blob_bad
        mov qword ptr [r12 + 136], rax
        mov eax, 8
        mov edi, 1
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 8
        jne zyros_init_blob_bad
        cmp byte ptr [r12 + 512], 0xa0
        jne zyros_init_blob_bad
        cmp byte ptr [r12 + 513], 4
        jne zyros_init_blob_bad
        // Spawn ping/producer (image 4: send ch2, recv ch3 =
        // mask 132); ping-pong + producer/consumer run, then
        // reap both with exact statuses 21/22.
        xor edx, edx
        mov eax, 5
        mov edi, 4
        mov esi, 132
        int 0x80
        cmp rax, 2
        jb zyros_init_blob_bad
        mov qword ptr [r12 + 144], rax
        mov rdi, rax
        mov eax, 6
        int 0x80
        cmp rax, 21
        jne zyros_init_blob_bad
        mov rdi, qword ptr [r12 + 136]
        mov eax, 6
        int 0x80
        cmp rax, 22
        jne zyros_init_blob_bad
        // Receiver of channel 2 is dead: send -> -EPIPE.
        mov eax, 7
        mov edi, 2
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, -32
        jne zyros_init_blob_bad
        // Console input line (COM1 polling + labelled
        // injected script) arrives on channel 1: "status".
        mov eax, 8
        mov edi, 1
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 6
        jne zyros_init_blob_bad
        cmp dword ptr [r12 + 512], 0x74617473
        jne zyros_init_blob_bad
        cmp word ptr [r12 + 516], 0x7375
        jne zyros_init_blob_bad
        // NV-04: malformed ELF image 7 (RWX text) -> -EINVAL,
        // init survives; ELF workload image 6 (send grant
        // channel 0 = mask 1) writes through the console and
        // exits 42 computed.
        xor edx, edx
        mov eax, 5
        mov edi, 7
        xor esi, esi
        int 0x80
        cmp rax, -22
        jne zyros_init_blob_bad
        xor edx, edx
        mov eax, 5
        mov edi, 6
        mov esi, 1
        int 0x80
        cmp rax, 2
        jb zyros_init_blob_bad
        mov rdi, rax
        mov eax, 6
        int 0x80
        cmp rax, 42
        jne zyros_init_blob_bad
        // NV-05 bounded supervised phase (ADR-090). Init is
        // the supervisor: spawn with rdx = service id, wait
        // (exit watch), sleep the table backoff, restart
        // within budget. faultsvc (svc 1, on-failure, max 2,
        // backoff 4) faults every run: 3 starts, then failed;
        // a 4th start is refused -EAGAIN and the node stays up.
        mov qword ptr [r12 + 56], 3
zyros_init_blob_faultsvc:
        mov eax, 5
        mov edi, 2
        xor esi, esi
        mov edx, 1
        int 0x80
        cmp rax, 2
        jb zyros_init_blob_bad
        mov rdi, rax
        mov eax, 6
        int 0x80
        cmp rax, 270
        jne zyros_init_blob_bad
        dec qword ptr [r12 + 56]
        je zyros_init_blob_faultsvc_done
        mov eax, 4
        mov edi, 4
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
        jmp zyros_init_blob_faultsvc
zyros_init_blob_faultsvc_done:
        mov eax, 5
        mov edi, 2
        xor esi, esi
        mov edx, 1
        int 0x80
        cmp rax, -11
        jne zyros_init_blob_bad
        // oksvc (svc 2, always, max 1, backoff 2, heartbeat
        // IPC on channel 1 + exit 0): 2 starts, then stopped.
        mov qword ptr [r12 + 56], 2
zyros_init_blob_oksvc:
        mov eax, 5
        mov edi, 8
        mov esi, 2
        mov edx, 2
        int 0x80
        cmp rax, 2
        jb zyros_init_blob_bad
        mov qword ptr [r12 + 152], rax
        mov eax, 8
        mov edi, 1
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 8
        jne zyros_init_blob_bad
        cmp byte ptr [r12 + 512], 0xb0
        jne zyros_init_blob_bad
        mov rax, qword ptr [r12 + 152]
        cmp byte ptr [r12 + 513], al
        jne zyros_init_blob_bad
        mov rdi, qword ptr [r12 + 152]
        mov eax, 6
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
        dec qword ptr [r12 + 56]
        je zyros_init_blob_oksvc_done
        mov eax, 4
        mov edi, 2
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
        jmp zyros_init_blob_oksvc
zyros_init_blob_oksvc_done:
        // oncesvc (svc 3, never): one run exits 7, restart
        // refused -EPERM (policy-never).
        mov eax, 5
        mov edi, 1
        xor esi, esi
        mov edx, 3
        int 0x80
        cmp rax, 2
        jb zyros_init_blob_bad
        mov rdi, rax
        mov eax, 6
        int 0x80
        cmp rax, 7
        jne zyros_init_blob_bad
        mov eax, 5
        mov edi, 1
        xor esi, esi
        mov edx, 3
        int 0x80
        cmp rax, -1
        jne zyros_init_blob_bad
        // Status data source: exact packed words (state |
        // restarts<<8 | starts<<16 | heartbeats<<24 |
        // last_status<<32).
        mov eax, 9
        mov edi, 1
        int 0x80
        mov rcx, 0x10e00030204
        cmp rax, rcx
        jne zyros_init_blob_bad
        mov eax, 9
        mov edi, 2
        int 0x80
        cmp rax, 0x2020103
        jne zyros_init_blob_bad
        mov eax, 9
        mov edi, 3
        int 0x80
        mov rcx, 0x700010003
        cmp rax, rcx
        jne zyros_init_blob_bad
        // NV-06/NV-07/NV-08 operator phase (ADR-091/092/
        // 093). The boot is non-terminating here: init parks
        // in opcmd for one console line at a time and
        // executes the parsed command until shutdown/
        // reboot. Scripted sequence: bogus, help, health,
        // status, spawn, kill, read note,
        // write note hello-zyros, read note, shutdown.
zyros_init_blob_op_loop:
        mov eax, 10
        lea rdi, [r12 + 512]
        mov esi, 128
        int 0x80
        cmp rax, -22
        je zyros_init_blob_op_unknown
        cmp rax, 1
        je zyros_init_blob_op_help
        cmp rax, 2
        je zyros_init_blob_op_status
        cmp rax, 3
        je zyros_init_blob_op_spawn
        cmp rax, 4
        je zyros_init_blob_op_kill
        cmp rax, 5
        je zyros_init_blob_op_reboot
        cmp rax, 6
        je zyros_init_blob_op_shutdown
        cmp rax, 7
        je zyros_init_blob_op_write_note
        cmp rax, 8
        je zyros_init_blob_op_read_note
        cmp rax, 9
        je zyros_init_blob_op_health
        jmp zyros_init_blob_bad
zyros_init_blob_op_unknown:
        mov eax, 1
        lea rdi, [r12 + 1024]
        mov esi, 16
        int 0x80
        cmp rax, 16
        jne zyros_init_blob_bad
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_help:
        mov eax, 1
        lea rdi, [r12 + 1152]
        mov esi, 67
        int 0x80
        cmp rax, 67
        jne zyros_init_blob_bad
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_health:
        // Node health (NV-08): kernel formats the line
        // into +768; write it through the console service.
        mov eax, 14
        lea rdi, [r12 + 768]
        mov esi, 128
        int 0x80
        cmp rax, 124
        jne zyros_init_blob_bad
        mov eax, 1
        lea rdi, [r12 + 768]
        mov esi, 124
        int 0x80
        cmp rax, 124
        jne zyros_init_blob_bad
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_status:
        // Re-verify the exact packed status words, then
        // report them to the operator through the console.
        mov eax, 9
        mov edi, 1
        int 0x80
        mov rcx, 0x10e00030204
        cmp rax, rcx
        jne zyros_init_blob_bad
        mov eax, 9
        mov edi, 2
        int 0x80
        cmp rax, 0x2020103
        jne zyros_init_blob_bad
        mov eax, 9
        mov edi, 3
        int 0x80
        mov rcx, 0x700010003
        cmp rax, rcx
        jne zyros_init_blob_bad
        mov eax, 1
        lea rdi, [r12 + 1280]
        mov esi, 67
        int 0x80
        cmp rax, 67
        jne zyros_init_blob_bad
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_spawn:
        // Operator-launched ELF workload, reaped exact.
        xor edx, edx
        mov eax, 5
        mov edi, 6
        mov esi, 1
        int 0x80
        cmp rax, 2
        jb zyros_init_blob_bad
        mov rdi, rax
        mov eax, 6
        int 0x80
        cmp rax, 42
        jne zyros_init_blob_bad
        mov eax, 1
        lea rdi, [r12 + 1408]
        mov esi, 15
        int 0x80
        cmp rax, 15
        jne zyros_init_blob_bad
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_kill:
        // Kill a supervised service (NV-08): killsvc
        // (svc 4, waiter image 9, mask 66, on-failure,
        // max 1 restart, backoff 2). Two cycles: spawn,
        // ack, kill, reap 265; sleep the backoff; the
        // supervisor restart runs and is killed again,
        // exhausting the budget (failed, node stays up).
        // Kill error probes run on the first cycle only.
        mov qword ptr [r12 + 176], 0
zyros_init_blob_op_kill_cycle:
        mov eax, 5
        mov edi, 9
        mov esi, 66
        mov edx, 4
        int 0x80
        cmp rax, 2
        jb zyros_init_blob_bad
        mov qword ptr [r12 + 160], rax
        mov eax, 8
        mov edi, 1
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 8
        jne zyros_init_blob_bad
        cmp byte ptr [r12 + 512], 0xc0
        jne zyros_init_blob_bad
        mov rax, qword ptr [r12 + 160]
        cmp byte ptr [r12 + 513], al
        jne zyros_init_blob_bad
        cmp qword ptr [r12 + 176], 0
        jne zyros_init_blob_op_kill_now
        mov eax, 11
        mov edi, 999
        int 0x80
        cmp rax, -3
        jne zyros_init_blob_bad
        mov eax, 11
        mov edi, 1
        int 0x80
        cmp rax, -1
        jne zyros_init_blob_bad
zyros_init_blob_op_kill_now:
        mov eax, 11
        mov rdi, qword ptr [r12 + 160]
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
        mov rdi, qword ptr [r12 + 160]
        mov eax, 6
        int 0x80
        cmp rax, 265
        jne zyros_init_blob_bad
        inc qword ptr [r12 + 176]
        cmp qword ptr [r12 + 176], 2
        je zyros_init_blob_op_kill_done
        mov eax, 4
        mov edi, 2
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
        jmp zyros_init_blob_op_kill_cycle
zyros_init_blob_op_kill_done:
        mov eax, 1
        lea rdi, [r12 + 1536]
        mov esi, 29
        int 0x80
        cmp rax, 29
        jne zyros_init_blob_bad
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_write_note:
        // Note text follows "write note " (11 bytes) in the
        // zero-padded opcmd line buffer at +512; scan for
        // the NUL terminator, then store-write it.
        xor ecx, ecx
zyros_init_blob_note_len:
        cmp byte ptr [r12 + rcx + 523], 0
        je zyros_init_blob_note_store
        inc rcx
        cmp rcx, 64
        ja zyros_init_blob_bad
        jmp zyros_init_blob_note_len
zyros_init_blob_note_store:
        test rcx, rcx
        je zyros_init_blob_bad
        mov qword ptr [r12 + 168], rcx
        mov eax, 13
        xor edi, edi
        lea rsi, [r12 + 523]
        mov rdx, rcx
        int 0x80
        cmp rax, qword ptr [r12 + 168]
        jne zyros_init_blob_bad
        mov eax, 1
        lea rdi, [r12 + 1664]
        mov esi, 13
        int 0x80
        cmp rax, 13
        jne zyros_init_blob_bad
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_read_note:
        // Reply buffer at +768: "note: " prefix, note bytes
        // from store-read at +774, newline appended.
        mov dword ptr [r12 + 768], 0x65746f6e
        mov word ptr [r12 + 772], 0x203a
        mov eax, 13
        mov edi, 1
        lea rsi, [r12 + 774]
        mov edx, 64
        int 0x80
        cmp rax, -2
        je zyros_init_blob_note_empty
        cmp rax, 1
        jb zyros_init_blob_bad
        cmp rax, 64
        ja zyros_init_blob_bad
        mov byte ptr [r12 + rax + 774], 10
        lea rsi, [rax + 7]
        mov qword ptr [r12 + 168], rsi
        mov eax, 1
        lea rdi, [r12 + 768]
        int 0x80
        cmp rax, qword ptr [r12 + 168]
        jne zyros_init_blob_bad
        jmp zyros_init_blob_op_loop
zyros_init_blob_note_empty:
        mov eax, 1
        lea rdi, [r12 + 1792]
        mov esi, 12
        int 0x80
        cmp rax, 12
        jne zyros_init_blob_bad
        jmp zyros_init_blob_op_loop
zyros_init_blob_op_reboot:
        mov eax, 12
        mov edi, 1
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
        jmp zyros_init_blob_op_stop
zyros_init_blob_op_shutdown:
        mov eax, 12
        xor edi, edi
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
zyros_init_blob_op_stop:
        // Final console write, shutdown message, reap console.
        mov eax, 1
        lea rdi, [r12 + 96]
        mov esi, 17
        int 0x80
        cmp rax, 17
        jne zyros_init_blob_bad
        mov byte ptr [r12 + 256], 0xff
        mov eax, 7
        xor edi, edi
        lea rsi, [r12 + 256]
        mov edx, 1
        int 0x80
        cmp rax, 1
        jne zyros_init_blob_bad
        mov rdi, qword ptr [r12 + 128]
        mov eax, 6
        int 0x80
        test rax, rax
        jne zyros_init_blob_bad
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

// NV-02 child blobs: exit-7 (getpid verified, exit 7) and fault
// (getpid verified, read a supervisor kernel page -> #PF error 5,
// killed as zombie; init survives and reaps status 270).
#[cfg(not(any(
    feature = "qemu-buddy-page-table-test",
    feature = "qemu-irq-entry-test",
    feature = "qemu-pm-clock-test"
)))]
core::arch::global_asm!(
    r#"
    .section .text.zyros_child_exit7_blob,"ax"
    .global zyros_child_exit7_blob_start
    .type zyros_child_exit7_blob_start, @function
zyros_child_exit7_blob_start:
        mov r12d, 0x401000
        cmp qword ptr [r12], rsi
        jne zyros_child_exit7_blob_bad
        cmp qword ptr [r12 + 8], rdi
        jne zyros_child_exit7_blob_bad
        mov r13, rdi
        mov eax, 3
        int 0x80
        cmp rax, r13
        jne zyros_child_exit7_blob_bad
        xor eax, eax
        mov edi, 7
        int 0x80
zyros_child_exit7_blob_bad:
        ud2
    .global zyros_child_exit7_blob_end
zyros_child_exit7_blob_end:
    .size zyros_child_exit7_blob_start, .-zyros_child_exit7_blob_start
    .previous
    "#
);
#[cfg(not(any(
    feature = "qemu-buddy-page-table-test",
    feature = "qemu-irq-entry-test",
    feature = "qemu-pm-clock-test"
)))]
core::arch::global_asm!(
    r#"
    .section .text.zyros_child_fault_blob,"ax"
    .global zyros_child_fault_blob_start
    .type zyros_child_fault_blob_start, @function
zyros_child_fault_blob_start:
        mov r12d, 0x401000
        cmp qword ptr [r12], rsi
        jne zyros_child_fault_blob_bad
        cmp qword ptr [r12 + 8], rdi
        jne zyros_child_fault_blob_bad
        mov r13, rdi
        mov eax, 3
        int 0x80
        cmp rax, r13
        jne zyros_child_fault_blob_bad
        mov rax, qword ptr [0xffffffff80000000]
        xor eax, eax
        xor edi, edi
        int 0x80
zyros_child_fault_blob_bad:
        ud2
    .global zyros_child_fault_blob_end
zyros_child_fault_blob_end:
    .size zyros_child_fault_blob_start, .-zyros_child_fault_blob_start
    .previous
    "#
);

// NV-05 heartbeat service blob (image 8, oksvc): verify
// magic/pid, getpid, send one 8-byte heartbeat [0xb0, pid]
// on channel 1 (console-in; init is the receiver), exit 0.
// Spawned only under supervision (svc 2, send grant ch1).
#[cfg(not(any(
    feature = "qemu-buddy-page-table-test",
    feature = "qemu-irq-entry-test",
    feature = "qemu-pm-clock-test"
)))]
core::arch::global_asm!(
    r#"
    .section .text.zyros_svc_ok_blob,"ax"
    .global zyros_svc_ok_blob_start
    .type zyros_svc_ok_blob_start, @function
zyros_svc_ok_blob_start:
        mov r12d, 0x401000
        cmp qword ptr [r12], rsi
        jne zyros_svc_ok_blob_bad
        cmp qword ptr [r12 + 8], rdi
        jne zyros_svc_ok_blob_bad
        mov r13, rdi
        mov eax, 3
        int 0x80
        cmp rax, r13
        jne zyros_svc_ok_blob_bad
        mov byte ptr [r12 + 256], 0xb0
        mov rax, r13
        mov byte ptr [r12 + 257], al
        mov dword ptr [r12 + 258], 0
        mov word ptr [r12 + 262], 0
        mov eax, 7
        mov edi, 1
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_svc_ok_blob_bad
        xor eax, eax
        xor edi, edi
        int 0x80
zyros_svc_ok_blob_bad:
        ud2
    .global zyros_svc_ok_blob_end
zyros_svc_ok_blob_end:
    .size zyros_svc_ok_blob_start, .-zyros_svc_ok_blob_start
    .previous
    "#
);

// NV-06 waiter blob (image 9): verify magic/pid, getpid,
// ack [0xc0, pid] on channel 1, then block in recv on
// channel 2 until the operator kill terminates it (status
// 265). It never exits on its own in the script.
#[cfg(not(any(
    feature = "qemu-buddy-page-table-test",
    feature = "qemu-irq-entry-test",
    feature = "qemu-pm-clock-test"
)))]
core::arch::global_asm!(
    r#"
    .section .text.zyros_waiter_blob,"ax"
    .global zyros_waiter_blob_start
    .type zyros_waiter_blob_start, @function
zyros_waiter_blob_start:
        mov r12d, 0x401000
        cmp qword ptr [r12], rsi
        jne zyros_waiter_blob_bad
        cmp qword ptr [r12 + 8], rdi
        jne zyros_waiter_blob_bad
        mov r13, rdi
        mov eax, 3
        int 0x80
        cmp rax, r13
        jne zyros_waiter_blob_bad
        mov byte ptr [r12 + 256], 0xc0
        mov rax, r13
        mov byte ptr [r12 + 257], al
        mov dword ptr [r12 + 258], 0
        mov word ptr [r12 + 262], 0
        mov eax, 7
        mov edi, 1
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_waiter_blob_bad
        mov eax, 8
        mov edi, 2
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        // Only reached if a message ever arrives: exit 9.
        xor eax, eax
        mov edi, 9
        int 0x80
zyros_waiter_blob_bad:
        ud2
    .global zyros_waiter_blob_end
zyros_waiter_blob_end:
    .size zyros_waiter_blob_start, .-zyros_waiter_blob_start
    .previous
    "#
);

// NV-03 service blobs. Data slots: +0 magic, +8 pid, +56
// counter, +72 accumulator, +256 send buffer, +512 recv
// buffer. Console (image 3) owns serial output: recv ch0,
// write bytes out (its write is the serial path), exit 0 on
// the 0xff shutdown message. Ping/producer (image 4) and
// pong/consumer (image 5) prove directed-channel IPC:
// capability probes, 16 ping-pong rounds, then 32 producer
// messages in 8 acked batches of 4 (queue depth), exact
// checksum sum 11440, exit 21/22.
#[cfg(not(any(
    feature = "qemu-buddy-page-table-test",
    feature = "qemu-irq-entry-test",
    feature = "qemu-pm-clock-test"
)))]
core::arch::global_asm!(
    r#"
    .section .text.zyros_console_blob,"ax"
    .global zyros_console_blob_start
    .type zyros_console_blob_start, @function
zyros_console_blob_start:
        mov r12d, 0x401000
        cmp qword ptr [r12], rsi
        jne zyros_console_blob_bad
        cmp qword ptr [r12 + 8], rdi
        jne zyros_console_blob_bad
        mov r13, rdi
        mov eax, 3
        int 0x80
        cmp rax, r13
        jne zyros_console_blob_bad
zyros_console_blob_loop:
        mov eax, 8
        xor edi, edi
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 1
        jb zyros_console_blob_bad
        cmp rax, 128
        ja zyros_console_blob_bad
        cmp rax, 1
        jne zyros_console_blob_write
        cmp byte ptr [r12 + 512], 0xff
        je zyros_console_blob_exit
zyros_console_blob_write:
        mov r14, rax
        mov eax, 1
        lea rdi, [r12 + 512]
        mov rsi, r14
        int 0x80
        cmp rax, r14
        jne zyros_console_blob_bad
        jmp zyros_console_blob_loop
zyros_console_blob_exit:
        xor eax, eax
        xor edi, edi
        int 0x80
zyros_console_blob_bad:
        ud2
    .global zyros_console_blob_end
zyros_console_blob_end:
    .size zyros_console_blob_start, .-zyros_console_blob_start
    .previous
    "#
);
#[cfg(not(any(
    feature = "qemu-buddy-page-table-test",
    feature = "qemu-irq-entry-test",
    feature = "qemu-pm-clock-test"
)))]
core::arch::global_asm!(
    r#"
    .section .text.zyros_ping_blob,"ax"
    .global zyros_ping_blob_start
    .type zyros_ping_blob_start, @function
zyros_ping_blob_start:
        mov r12d, 0x401000
        cmp qword ptr [r12], rsi
        jne zyros_ping_blob_bad
        cmp qword ptr [r12 + 8], rdi
        jne zyros_ping_blob_bad
        mov r13, rdi
        mov eax, 3
        int 0x80
        cmp rax, r13
        jne zyros_ping_blob_bad
        // Probes: ungranted send ch0 -> -EPERM.
        mov eax, 7
        xor edi, edi
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, -1
        jne zyros_ping_blob_bad
        // Bad source pointer -> -EFAULT.
        mov eax, 7
        mov edi, 2
        mov rsi, 0xffffffff80000000
        mov edx, 8
        int 0x80
        cmp rax, -14
        jne zyros_ping_blob_bad
        // Oversize message -> -EINVAL.
        mov eax, 7
        mov edi, 2
        lea rsi, [r12 + 256]
        mov edx, 129
        int 0x80
        cmp rax, -22
        jne zyros_ping_blob_bad
        // Unknown channel -> -EINVAL.
        mov eax, 7
        mov edi, 99
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, -22
        jne zyros_ping_blob_bad
        // Recv cap not the fixed frame size -> -EINVAL.
        mov eax, 8
        mov edi, 3
        lea rsi, [r12 + 512]
        mov edx, 64
        int 0x80
        cmp rax, -22
        jne zyros_ping_blob_bad
        // 16 ping-pong rounds on ch2/ch3.
        mov qword ptr [r12 + 56], 0
zyros_ping_blob_round:
        mov rax, qword ptr [r12 + 56]
        mov byte ptr [r12 + 256], 0x50
        mov byte ptr [r12 + 257], al
        lea rcx, [rax + rax*2]
        mov byte ptr [r12 + 258], cl
        lea rcx, [rax*4 + rax]
        mov byte ptr [r12 + 259], cl
        mov dword ptr [r12 + 260], 0
        mov eax, 7
        mov edi, 2
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_ping_blob_bad
        mov eax, 8
        mov edi, 3
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 8
        jne zyros_ping_blob_bad
        cmp byte ptr [r12 + 512], 0x51
        jne zyros_ping_blob_bad
        mov rax, qword ptr [r12 + 56]
        cmp byte ptr [r12 + 513], al
        jne zyros_ping_blob_bad
        inc qword ptr [r12 + 56]
        cmp qword ptr [r12 + 56], 16
        jne zyros_ping_blob_round
        // Producer: 8 batches of 4 messages (queue depth),
        // value (i+1)^2 for i=0..31, ack per batch on ch3.
        mov qword ptr [r12 + 56], 0
        mov qword ptr [r12 + 72], 0
zyros_ping_blob_batch:
        mov qword ptr [r12 + 64], 0
zyros_ping_blob_item:
        mov rax, qword ptr [r12 + 56]
        shl rax, 2
        add rax, qword ptr [r12 + 64]
        mov byte ptr [r12 + 256], 0x60
        mov byte ptr [r12 + 257], al
        lea rcx, [rax + 1]
        imul rcx, rcx
        mov word ptr [r12 + 258], cx
        mov dword ptr [r12 + 260], 0
        mov eax, 7
        mov edi, 2
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_ping_blob_bad
        inc qword ptr [r12 + 64]
        cmp qword ptr [r12 + 64], 4
        jne zyros_ping_blob_item
        mov eax, 8
        mov edi, 3
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 8
        jne zyros_ping_blob_bad
        cmp byte ptr [r12 + 512], 0x61
        jne zyros_ping_blob_bad
        mov rax, qword ptr [r12 + 56]
        cmp byte ptr [r12 + 513], al
        jne zyros_ping_blob_bad
        movzx rax, word ptr [r12 + 514]
        add qword ptr [r12 + 72], rax
        inc qword ptr [r12 + 56]
        cmp qword ptr [r12 + 56], 8
        jne zyros_ping_blob_batch
        cmp qword ptr [r12 + 72], 11440
        jne zyros_ping_blob_bad
        xor eax, eax
        mov edi, 21
        int 0x80
zyros_ping_blob_bad:
        ud2
    .global zyros_ping_blob_end
zyros_ping_blob_end:
    .size zyros_ping_blob_start, .-zyros_ping_blob_start
    .previous
    "#
);
#[cfg(not(any(
    feature = "qemu-buddy-page-table-test",
    feature = "qemu-irq-entry-test",
    feature = "qemu-pm-clock-test"
)))]
core::arch::global_asm!(
    r#"
    .section .text.zyros_pong_blob,"ax"
    .global zyros_pong_blob_start
    .type zyros_pong_blob_start, @function
zyros_pong_blob_start:
        mov r12d, 0x401000
        cmp qword ptr [r12], rsi
        jne zyros_pong_blob_bad
        cmp qword ptr [r12 + 8], rdi
        jne zyros_pong_blob_bad
        mov r13, rdi
        mov eax, 3
        int 0x80
        cmp rax, r13
        jne zyros_pong_blob_bad
        // Bad recv buffer -> -EFAULT, message stays queued.
        mov eax, 8
        mov edi, 2
        mov rsi, 0xffffffff80000000
        mov edx, 128
        int 0x80
        cmp rax, -14
        jne zyros_pong_blob_bad
        // Drain the 4 queue-fill messages in FIFO order.
        mov qword ptr [r12 + 56], 0
zyros_pong_blob_fill:
        mov eax, 8
        mov edi, 2
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 8
        jne zyros_pong_blob_bad
        cmp byte ptr [r12 + 512], 0xf0
        jne zyros_pong_blob_bad
        mov rax, qword ptr [r12 + 56]
        cmp byte ptr [r12 + 513], al
        jne zyros_pong_blob_bad
        inc qword ptr [r12 + 56]
        cmp qword ptr [r12 + 56], 4
        jne zyros_pong_blob_fill
        // Ack the drain to init on ch1.
        mov byte ptr [r12 + 256], 0xa0
        mov byte ptr [r12 + 257], 4
        mov dword ptr [r12 + 258], 0
        mov word ptr [r12 + 262], 0
        mov eax, 7
        mov edi, 1
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_pong_blob_bad
        // 16 pong replies on ch3.
        mov qword ptr [r12 + 56], 0
zyros_pong_blob_round:
        mov eax, 8
        mov edi, 2
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 8
        jne zyros_pong_blob_bad
        cmp byte ptr [r12 + 512], 0x50
        jne zyros_pong_blob_bad
        mov rax, qword ptr [r12 + 56]
        cmp byte ptr [r12 + 513], al
        jne zyros_pong_blob_bad
        mov byte ptr [r12 + 256], 0x51
        mov byte ptr [r12 + 257], al
        lea rcx, [rax + rax*2]
        mov byte ptr [r12 + 258], cl
        lea rcx, [rax*4 + rax]
        mov byte ptr [r12 + 259], cl
        mov dword ptr [r12 + 260], 0
        mov eax, 7
        mov edi, 3
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_pong_blob_bad
        inc qword ptr [r12 + 56]
        cmp qword ptr [r12 + 56], 16
        jne zyros_pong_blob_round
        // Consumer: 8 batches of 4, verify value (i+1)^2,
        // ack each batch sum on ch3.
        mov qword ptr [r12 + 56], 0
zyros_pong_blob_batch:
        mov qword ptr [r12 + 64], 0
        mov qword ptr [r12 + 72], 0
zyros_pong_blob_item:
        mov eax, 8
        mov edi, 2
        lea rsi, [r12 + 512]
        mov edx, 128
        int 0x80
        cmp rax, 8
        jne zyros_pong_blob_bad
        cmp byte ptr [r12 + 512], 0x60
        jne zyros_pong_blob_bad
        mov rax, qword ptr [r12 + 56]
        shl rax, 2
        add rax, qword ptr [r12 + 64]
        cmp byte ptr [r12 + 513], al
        jne zyros_pong_blob_bad
        lea rcx, [rax + 1]
        imul rcx, rcx
        cmp word ptr [r12 + 514], cx
        jne zyros_pong_blob_bad
        add qword ptr [r12 + 72], rcx
        inc qword ptr [r12 + 64]
        cmp qword ptr [r12 + 64], 4
        jne zyros_pong_blob_item
        mov byte ptr [r12 + 256], 0x61
        mov rax, qword ptr [r12 + 56]
        mov byte ptr [r12 + 257], al
        mov rax, qword ptr [r12 + 72]
        mov word ptr [r12 + 258], ax
        mov dword ptr [r12 + 260], 0
        mov eax, 7
        mov edi, 3
        lea rsi, [r12 + 256]
        mov edx, 8
        int 0x80
        cmp rax, 8
        jne zyros_pong_blob_bad
        inc qword ptr [r12 + 56]
        cmp qword ptr [r12 + 56], 8
        jne zyros_pong_blob_batch
        xor eax, eax
        mov edi, 22
        int 0x80
zyros_pong_blob_bad:
        ud2
    .global zyros_pong_blob_end
zyros_pong_blob_end:
    .size zyros_pong_blob_start, .-zyros_pong_blob_start
    .previous
    "#
);

// NV-01a blob (pid 1/2): getpid, yield, initial sleep
// (96/128 ticks), compute 24M with register canary + spin
// counter, yield, exit 42/7. Data slots: +0 magic, +8 pid,
// +16 yield counter, +32 spin counter, +40 sleep requested,
// +64 string. No write syscall: no [USCHED-WRITE] record exists.
#[cfg(feature = "qemu-unified-sched-test")]
core::arch::global_asm!(
    r#"
    .section .text.zyros_unified_blob,"ax"
    .global zyros_unified_blob_start
    .type zyros_unified_blob_start, @function
zyros_unified_blob_start:
        mov r12d, 0x401000
        mov rbx, rsi
        mov r13, rdi
        mov r14, rsi
        mov rax, 0xc0ffee123456789a
        xor r14, rax
        cmp qword ptr [r12], rbx
        jne zyros_unified_blob_bad
        mov qword ptr [r12 + 8], rdi
        mov eax, 3
        int 0x80
        cmp rax, r13
        jne zyros_unified_blob_bad
        inc qword ptr [r12 + 16]
        mov eax, 2
        int 0x80
        test rax, rax
        jne zyros_unified_blob_bad
        cmp r13, 1
        je zyros_unified_blob_a
        cmp r13, 2
        je zyros_unified_blob_b
        ud2
zyros_unified_blob_a:
        mov edi, 96
        call zyros_unified_blob_sleep
        mov r15, 24000000
        call zyros_unified_blob_compute
        inc qword ptr [r12 + 16]
        mov eax, 2
        int 0x80
        test rax, rax
        jne zyros_unified_blob_bad
        cmp qword ptr [r12 + 16], 2
        jne zyros_unified_blob_bad
        xor eax, eax
        mov edi, 42
        int 0x80
        ud2
zyros_unified_blob_b:
        mov edi, 128
        call zyros_unified_blob_sleep
        mov r15, 24000000
        call zyros_unified_blob_compute
        inc qword ptr [r12 + 16]
        mov eax, 2
        int 0x80
        test rax, rax
        jne zyros_unified_blob_bad
        cmp qword ptr [r12 + 16], 2
        jne zyros_unified_blob_bad
        xor eax, eax
        mov edi, 7
        int 0x80
        ud2
zyros_unified_blob_compute:
        mov rcx, r15
zyros_unified_blob_chunk:
        mov rdx, 65536
        cmp rcx, rdx
        jae zyros_unified_blob_inner
        mov rdx, rcx
zyros_unified_blob_inner:
        sub rcx, rdx
        add qword ptr [r12 + 32], rdx
zyros_unified_blob_spin:
        dec rdx
        jne zyros_unified_blob_spin
        cmp qword ptr [r12], rbx
        jne zyros_unified_blob_bad
        mov rax, rbx
        mov rdx, 0xc0ffee123456789a
        xor rax, rdx
        cmp rax, r14
        jne zyros_unified_blob_bad
        test rcx, rcx
        jne zyros_unified_blob_chunk
        ret
zyros_unified_blob_sleep:
        mov qword ptr [r12 + 40], rdi
        mov eax, 4
        int 0x80
        test rax, rax
        jne zyros_unified_blob_bad
        cmp qword ptr [r12], rbx
        jne zyros_unified_blob_bad
        ret
zyros_unified_blob_bad:
        ud2
    .global zyros_unified_blob_end
zyros_unified_blob_end:
    .size zyros_unified_blob_start, .-zyros_unified_blob_start
    .previous
    "#
);
