// SPDX-License-Identifier: MIT OR Apache-2.0
//! KT-01 isolated cooperative kernel-threads proof (ADR-074).
//!
//! Claims a heap arena and per-worker stacks from the committed Buddy
//! runtime, allocates TCBs from the KH-01 heap core, and runs a fixed
//! round-robin script: 4 workers x 64 yields, then clean exit, with
//! the boot context as sole handoff partner and reaper. IF stays
//! clear, there is no timer, preemption or scheduler policy. Any
//! mismatch retains every claim and halts with a classed failure
//! record; there is no retry and no production-boot change.

#[cfg(any(
    feature = "qemu-kernel-heap-test",
    feature = "qemu-lapic-calibration-test",
    feature = "qemu-lapic-prediction-test",
    feature = "qemu-lapic-expiry-test",
    feature = "qemu-lapic-delivery-prep-test",
    feature = "qemu-lapic-delivery-test",
    feature = "qemu-lapic-periodic-test",
    feature = "qemu-kernel-sched-test",
    feature = "qemu-kernel-sched-policy-test",
    feature = "qemu-lapic-countdown-test",
    feature = "qemu-irq-entry-test",
    feature = "qemu-pm-clock-test",
))]
compile_error!("kernel-threads profile is isolated from heap/timer/IRQ profiles");

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicU64, Ordering};

use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
use crate::arch::x86_64::serial;
use crate::memory::heap::KernelHeap;
use crate::thread::{
    context_switch, initial_frame, trampoline_address, Tcb, ThreadError, ThreadState, ThreadTable,
    BOOT_ID, MAX_THREADS, MIN_STACK_HEADROOM_BYTES, STACK_BYTES, STACK_CANARY_BYTES,
    STACK_FILL_PATTERN, STACK_ORDER,
};
use crate::{arch, memory};

const ARENA_ORDER: u8 = 6;
const ARENA_FRAMES: u64 = 1 << ARENA_ORDER;
const ARENA_BYTES: usize = 256 * 1024;
const SCRIPT_WORKERS: u32 = 4;
const YIELDS_PER_WORKER: u64 = 64;
const EXPECTED_SWITCHES: u64 = 2 * SCRIPT_WORKERS as u64 * (YIELDS_PER_WORKER + 1);
const EXPECTED_YIELDS: u64 = SCRIPT_WORKERS as u64 * YIELDS_PER_WORKER;
const EXPECTED_RUNS: u64 = SCRIPT_WORKERS as u64 * (YIELDS_PER_WORKER + 1);

struct SyncCell<T>(UnsafeCell<T>);
// SAFETY: single BSP, IF clear, cooperative handoff only; exactly one
// context runs at a time and every access is through the script.
unsafe impl<T> Sync for SyncCell<T> {}

static TABLE: SyncCell<ThreadTable> = SyncCell(UnsafeCell::new(ThreadTable::new()));
static BOOT_TCB: SyncCell<Tcb> = SyncCell(UnsafeCell::new(Tcb::new(BOOT_ID)));
static CURRENT_TCB: AtomicU64 = AtomicU64::new(0);

fn table() -> &'static mut ThreadTable {
    // SAFETY: see SyncCell note; no concurrent access is possible.
    unsafe { &mut *TABLE.0.get() }
}

fn boot_tcb() -> *mut Tcb {
    BOOT_TCB.0.get()
}

fn fail(class: &str, detail: u64) -> ! {
    table().retain_all();
    serial::write_str("[THREAD-FAIL] class=");
    serial::write_str(class);
    serial::write_str(" detail=");
    serial::write_dec_u64(detail);
    serial::write_str(" retained=1\r\n");
    debugcon_write_str("[DEBUG] ZYROS_KERNEL_THREADS_FAILED\r\n");
    arch::x86_64::halt_forever();
}

fn current_tcb() -> *mut Tcb {
    CURRENT_TCB.load(Ordering::Relaxed) as *mut Tcb
}

/// Voluntary handoff from a worker back to the boot context. Resumes
/// exactly once, after the boot context switches back in.
#[inline(never)]
fn yield_now() {
    let tcb = current_tcb();
    // SAFETY: CURRENT_TCB is set by the boot context before every
    // switch-in and names this worker's heap-allocated TCB.
    let id = unsafe { (*tcb).id };
    if id == BOOT_ID || unsafe { !(*tcb).canary_intact() } {
        fail("canary", id as u64);
    }
    if table().yield_to_boot(id).is_err() {
        fail("state", id as u64);
    }
    unsafe {
        (*tcb).state = ThreadState::Ready.as_u32();
        (*tcb).yield_count += 1;
    }
    CURRENT_TCB.store(boot_tcb() as u64, Ordering::Relaxed);
    // SAFETY: boot saved_rsp names the boot context's suspended
    // switch call; IF/DF are clear (profile invariant).
    unsafe {
        context_switch(
            core::ptr::addr_of_mut!((*tcb).saved_rsp),
            (*boot_tcb()).saved_rsp,
        );
    }
    // Resumed by the boot context exactly once.
    if current_tcb() != tcb || table().current() != id {
        fail("state", id as u64);
    }
}

/// Final handoff from a worker to the boot context; never returns.
/// Called by the trampoline with the entry result.
#[no_mangle]
extern "C" fn zyros_thread_exit(tcb: *mut Tcb, result: u64) -> ! {
    // SAFETY: the trampoline passes this worker's TCB pointer from
    // its fabricated initial frame.
    let id = unsafe { (*tcb).id };
    if id == BOOT_ID || unsafe { !(*tcb).canary_intact() } {
        fail("canary", id as u64);
    }
    if table().exit_to_boot(id).is_err() {
        fail("state", id as u64);
    }
    unsafe {
        (*tcb).state = ThreadState::Exited.as_u32();
        (*tcb).result = result;
    }
    CURRENT_TCB.store(boot_tcb() as u64, Ordering::Relaxed);
    // SAFETY: as in yield_now; this worker is never resumed, so the
    // switch does not return here.
    unsafe {
        context_switch(
            core::ptr::addr_of_mut!((*tcb).saved_rsp),
            (*boot_tcb()).saved_rsp,
        );
    }
    fail("state", id as u64);
}

/// Scripted worker body: verify a per-thread stack pattern, count,
/// yield; repeat. A pattern mismatch is counted and reported through
/// a zero result so the boot context classifies the failure.
extern "C" fn worker_entry(arg: u64) -> u64 {
    let id = arg;
    let seed = 0x5a59_524f_5354_4800u64 ^ (id << 8) ^ id;
    let mut pattern = [0u64; 64];
    for (index, word) in pattern.iter_mut().enumerate() {
        *word = seed ^ (index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    let mut counter = 0u64;
    for _ in 0..YIELDS_PER_WORKER {
        core::hint::black_box(&pattern);
        for (index, &word) in pattern.iter().enumerate() {
            if word != seed ^ (index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) {
                let tcb = current_tcb();
                // SAFETY: current worker TCB, as in yield_now.
                unsafe { (*tcb).pattern_errors += 1 };
                return 0;
            }
        }
        counter += 1;
        yield_now();
    }
    core::hint::black_box(&pattern);
    if counter != YIELDS_PER_WORKER {
        return 0;
    }
    id * 1000 + counter
}

fn stack_words(stack_base: u64) -> &'static mut [u64] {
    // SAFETY: stack_base is the HHDM address of an exclusively owned
    // Buddy order-2 claim; supervisor-writable coverage of usable
    // frames was proved by the boot HHDM audit. IF is clear.
    unsafe { core::slice::from_raw_parts_mut(stack_base as *mut u64, STACK_BYTES / 8) }
}

fn canary_zone_intact(stack_base: u64) -> bool {
    stack_words(stack_base)[..STACK_CANARY_BYTES / 8]
        .iter()
        .all(|&word| word == STACK_FILL_PATTERN)
}

/// (watermark, headroom): deepest changed word from the stack top,
/// and untouched bytes above the stack base. Their sum is STACK_BYTES.
fn watermark(stack_base: u64) -> (u64, u64) {
    let words = stack_words(stack_base);
    let first_changed = words
        .iter()
        .position(|&word| word != STACK_FILL_PATTERN)
        .unwrap_or(words.len());
    let headroom = (first_changed * 8) as u64;
    (STACK_BYTES as u64 - headroom, headroom)
}

/// Run the KT-01 script. `hhdm_offset` is the audited HHDM offset;
/// arena and stack frames come from the Buddy manager and are
/// exclusively owned for the whole experiment.
#[inline(never)]
pub(crate) fn run<S: memory::MemoryRegionSource>(
    manager: &mut memory::ClaimedBuddyZoneManager<'_, '_, '_, '_, '_, S>,
    hhdm_offset: u64,
) {
    let baseline = match manager.audit() {
        Ok(accounting) => accounting,
        Err(_) => fail("audit", 0),
    };
    // GATE-01: the committed Buddy baseline carries exactly the
    // retained production table frames as allocated; nothing else.
    if baseline.allocated_frames() > 64 {
        fail("audit", baseline.allocated_frames());
    }
    serial::write_str("[THREAD-BASE] workers=");
    serial::write_dec_u64(SCRIPT_WORKERS as u64);
    serial::write_str(" capacity=");
    serial::write_dec_u64(MAX_THREADS as u64);
    serial::write_str(" stack_bytes=");
    serial::write_dec_u64(STACK_BYTES as u64);
    serial::write_str(" arena_frames=");
    serial::write_dec_u64(ARENA_FRAMES);
    serial::write_str(" buddy_free_before=");
    serial::write_dec_u64(baseline.free_frames());
    serial::write_str(" buddy_alloc_before=");
    serial::write_dec_u64(baseline.allocated_frames());
    serial::write_str("\r\n");

    let arena_allocation = match manager.allocate(ARENA_ORDER, None) {
        Ok(Some(allocation)) => allocation,
        Ok(None) => fail("arena-claim", 0),
        Err(_) => fail("arena-claim", 1),
    };
    if arena_allocation.frame_count() != ARENA_FRAMES
        || arena_allocation.physical_start() == 0
        || arena_allocation.physical_start() % ARENA_BYTES as u64 != 0
    {
        fail("arena-claim", arena_allocation.physical_start());
    }
    let arena_virtual = match hhdm_offset.checked_add(arena_allocation.physical_start()) {
        Some(address) => address,
        None => fail("arena-claim", 2),
    };
    // SAFETY: exclusively owned 64-frame claim, HHDM coverage audited,
    // interrupts disabled on this single BSP. Dropped before return.
    let arena = unsafe { core::slice::from_raw_parts_mut(arena_virtual as *mut u8, ARENA_BYTES) };
    arena.fill(0);
    let mut heap = KernelHeap::new(arena);

    // Create workers up to capacity: TCB from the heap, stack from
    // Buddy. The script runs the first SCRIPT_WORKERS; the rest prove
    // capacity and are reaped without running.
    let mut tcb_offsets = [0usize; MAX_THREADS];
    let mut tcb_ptrs = [0u64; MAX_THREADS];
    let mut stack_allocations = [None, None, None, None, None, None, None, None];
    for slot in 0..MAX_THREADS {
        let id = match table().create() {
            Ok(id) => id,
            Err(_) => fail("capacity", slot as u64),
        };
        let offset = match heap.allocate(256, 16) {
            Ok(offset) => offset,
            Err(error) => fail("tcb-alloc", error as u64),
        };
        let allocation = match manager.allocate(STACK_ORDER, None) {
            Ok(Some(allocation)) => allocation,
            Ok(None) => fail("stack-claim", id as u64),
            Err(_) => fail("stack-claim", id as u64 + 100),
        };
        if allocation.frame_count() != (1u64 << STACK_ORDER)
            || allocation.physical_start() == 0
            || allocation.physical_start() % STACK_BYTES as u64 != 0
        {
            fail("stack-claim", allocation.physical_start());
        }
        let stack_base = match hhdm_offset.checked_add(allocation.physical_start()) {
            Some(address) => address,
            None => fail("stack-claim", id as u64 + 200),
        };
        let tcb_ptr = arena_virtual + offset as u64;
        // SAFETY: offset names a live 256-byte heap block, 16-byte
        // aligned relative to the page-aligned arena base.
        let tcb = tcb_ptr as *mut Tcb;
        unsafe { core::ptr::write(tcb, Tcb::new(id)) };
        stack_words(stack_base).fill(STACK_FILL_PATTERN);
        let (saved_rsp, words) = initial_frame(
            stack_base,
            trampoline_address(),
            tcb_ptr,
            worker_entry as *const () as usize as u64,
            id as u64,
        );
        for (byte_offset, word) in words {
            stack_words(stack_base)[byte_offset / 8] = word;
        }
        unsafe {
            (*tcb).saved_rsp = saved_rsp;
            (*tcb).stack_base = stack_base;
            (*tcb).stack_top = stack_base + STACK_BYTES as u64;
            (*tcb).entry = worker_entry as *const () as usize as u64;
            (*tcb).arg = id as u64;
            if !(*tcb).canary_intact() || !(*tcb).saved_rsp_in_bounds() {
                fail("canary", id as u64);
            }
        }
        tcb_offsets[slot] = offset;
        tcb_ptrs[slot] = tcb_ptr;
        stack_allocations[slot] = Some(allocation);
    }
    let capacity_rejected =
        table().created() == MAX_THREADS && table().create() == Err(ThreadError::Capacity);
    if !capacity_rejected {
        fail("capacity", MAX_THREADS as u64);
    }
    // Misuse before the script: yield/exit a New worker and begin an
    // unknown worker must be rejected without state change.
    let misuse_before = table().yield_to_boot(1).is_err()
        && table().exit_to_boot(1).is_err()
        && table().begin_run(99).is_err()
        && table().switches() == 0;
    if !misuse_before {
        fail("state", 0);
    }

    // Boot context record: static TCB shape, bootstrap stack.
    unsafe {
        (*boot_tcb()).state = ThreadState::Running.as_u32();
    }
    CURRENT_TCB.store(boot_tcb() as u64, Ordering::Relaxed);

    // Fixed round-robin script until every script worker has exited.
    let mut handoffs = 0u64;
    loop {
        let mut all_exited = true;
        for id in 1..=SCRIPT_WORKERS {
            match table().state(id) {
                Some(ThreadState::Exited) => {}
                Some(ThreadState::New) | Some(ThreadState::Ready) => {
                    all_exited = false;
                    let tcb = tcb_ptrs[(id - 1) as usize] as *mut Tcb;
                    // SAFETY: heap TCB created above, exclusively
                    // owned; worker is not running.
                    unsafe {
                        if !(*tcb).canary_intact() || !(*tcb).saved_rsp_in_bounds() {
                            fail("canary", id as u64);
                        }
                        if !canary_zone_intact((*tcb).stack_base) {
                            fail("canary", id as u64 + 100);
                        }
                        if table().begin_run(id).is_err() {
                            fail("state", id as u64);
                        }
                        (*tcb).state = ThreadState::Running.as_u32();
                        (*tcb).run_count += 1;
                        CURRENT_TCB.store(tcb as u64, Ordering::Relaxed);
                        context_switch(
                            core::ptr::addr_of_mut!((*boot_tcb()).saved_rsp),
                            (*tcb).saved_rsp,
                        );
                        // Worker yielded or exited back to boot.
                        if current_tcb() != boot_tcb() || table().current() != BOOT_ID {
                            fail("state", id as u64 + 100);
                        }
                        if !(*tcb).canary_intact() || !canary_zone_intact((*tcb).stack_base) {
                            fail("canary", id as u64 + 200);
                        }
                        match table().state(id) {
                            Some(ThreadState::Ready) => {
                                if !(*tcb).saved_rsp_in_bounds() {
                                    fail("canary", id as u64 + 300);
                                }
                            }
                            Some(ThreadState::Exited) => {}
                            _ => fail("state", id as u64 + 200),
                        }
                    }
                    handoffs += 1;
                    if handoffs > EXPECTED_RUNS {
                        fail("accounting", handoffs);
                    }
                }
                _ => fail("state", id as u64 + 300),
            }
        }
        if all_exited {
            break;
        }
    }

    // Misuse after exit: yield, double-exit and resume must reject.
    let misuse_after = table().yield_to_boot(1).is_err()
        && table().exit_to_boot(1).is_err()
        && table().begin_run(1).is_err();
    if !misuse_after {
        fail("state", 1);
    }

    // Exact accounting and results, cross-checked table vs TCBs.
    let mut results_sum = 0u64;
    let mut max_watermark = 0u64;
    let mut min_headroom = STACK_BYTES as u64;
    for id in 1..=SCRIPT_WORKERS {
        let tcb = tcb_ptrs[(id - 1) as usize] as *const Tcb;
        // SAFETY: exited worker TCB, not running, exclusively owned.
        unsafe {
            if (*tcb).pattern_errors != 0 {
                fail("pattern", id as u64);
            }
            if (*tcb).result != id as u64 * 1000 + YIELDS_PER_WORKER {
                fail("result", (*tcb).result);
            }
            if (*tcb).yield_count != YIELDS_PER_WORKER
                || (*tcb).run_count != YIELDS_PER_WORKER + 1
                || table().yield_count(id) != YIELDS_PER_WORKER
                || table().run_count(id) != YIELDS_PER_WORKER + 1
            {
                fail("accounting", id as u64);
            }
            results_sum += (*tcb).result;
            let (mark, headroom) = watermark((*tcb).stack_base);
            if mark == 0
                || mark >= (STACK_BYTES - STACK_CANARY_BYTES) as u64
                || headroom < (STACK_CANARY_BYTES + MIN_STACK_HEADROOM_BYTES) as u64
            {
                fail("headroom", headroom);
            }
            if mark > max_watermark {
                max_watermark = mark;
            }
            if headroom < min_headroom {
                min_headroom = headroom;
            }
        }
    }
    if table().switches() != EXPECTED_SWITCHES
        || table().total_yields() != EXPECTED_YIELDS
        || table().total_runs() != EXPECTED_RUNS
        || handoffs != EXPECTED_RUNS
    {
        fail("accounting", table().switches());
    }

    // Teardown: reap all, free TCBs, return stacks and arena, exact
    // heap and Buddy equality.
    for slot in 0..MAX_THREADS {
        let id = slot as u32 + 1;
        if table().reap(id).is_err() {
            fail("state", id as u64 + 400);
        }
        if heap.free(tcb_offsets[slot]).is_err() {
            fail("accounting", id as u64 + 100);
        }
        let allocation = match stack_allocations[slot].take() {
            Some(allocation) => allocation,
            None => fail("accounting", id as u64 + 200),
        };
        if manager.free(allocation).is_err() {
            fail("accounting", id as u64 + 300);
        }
    }
    if !table().all_reaped() {
        fail("state", 2);
    }
    let heap_accounting = heap.accounting();
    if heap_accounting.live_blocks != 0
        || heap_accounting.live_bytes != 0
        || heap_accounting.allocations != MAX_THREADS as u64
        || heap_accounting.frees != MAX_THREADS as u64
    {
        fail("accounting", heap_accounting.live_blocks);
    }
    drop(heap);
    if manager.free(arena_allocation).is_err() {
        fail("accounting", 3);
    }
    let after = match manager.audit() {
        Ok(accounting) => accounting,
        Err(_) => fail("audit", 1),
    };
    if after.free_frames() != baseline.free_frames()
        || after.allocated_frames() != baseline.allocated_frames()
        || after.largest_free_order() != baseline.largest_free_order()
    {
        fail("accounting", after.free_frames());
    }

    serial::write_str("[THREAD-RESULT] switches=");
    serial::write_dec_u64(table().switches());
    serial::write_str(" yields=");
    serial::write_dec_u64(table().total_yields());
    serial::write_str(" runs=");
    serial::write_dec_u64(table().total_runs());
    serial::write_str(" results_sum=");
    serial::write_dec_u64(results_sum);
    serial::write_str(" capacity_rejected=1 misuse_rejected=1 heap_allocs=");
    serial::write_dec_u64(heap_accounting.allocations);
    serial::write_str(" heap_frees=");
    serial::write_dec_u64(heap_accounting.frees);
    serial::write_str(" heap_accounting_equal=1 max_watermark=");
    serial::write_dec_u64(max_watermark);
    serial::write_str(" min_headroom=");
    serial::write_dec_u64(min_headroom);
    serial::write_str(" buddy_free_after=");
    serial::write_dec_u64(after.free_frames());
    serial::write_str("\r\n");
    serial::write_str(
        "[ OK ] Cooperative kernel threads, exactly-once handoff and clean exit passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_KERNEL_THREADS_PASSED\r\n");
}
