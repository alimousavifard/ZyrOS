// SPDX-License-Identifier: MIT OR Apache-2.0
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
        /// REC-01: kernel auto-respawn of a heartbeat
        /// service. Init did not ask for this spawn:
        /// its rax is never written, and a refusal
        /// marks the service Failed instead of
        /// answering an errno nobody waits for.
        auto: bool,
    },
    Reap {
        pid: u64,
        slot: usize,
        status: u64,
    },
}

use crate::drivers::{
    pci::*,
    virtio::{block::*, net::*, DeviceDma},
};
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
    /// PERF-06 (ADR-103): pending console echo batch.
    echo_batch: EchoBatch,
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
    /// STB-02 (ADR-109): contained recoverable failures
    /// (console echo drop, operator-command refuse,
    /// spurious heartbeat) that continued the node
    /// instead of halting; each emits `[RT-CONTAINED]`.
    contained_events: u64,
    /// RES-01 (ADR-110): resource-quota state (CPU
    /// budgets, storage/net/log window counters, child
    /// rejects). IPC quota accounting lives in `ipc`
    /// keyed by service identity; the overall log quota
    /// lives in the serial layer beside the ring.
    quotas: QuotaTable,
    /// PERF-01 (ADR-100) baseline snapshot at the first
    /// operator prompt: tick, dispatches and serial trace
    /// bytes when init first parks in `opcmd`
    /// (time-to-console, count-based). Zero until then.
    perf_console_tick: u64,
    perf_console_dispatches: u64,
    perf_console_trace_bytes: u64,
    /// PERF-08 (ADR-104): child frame claim/free totals,
    /// spawn pre-zero bytes actually written vs skipped
    /// because a later write overwrites the whole frame
    /// (root clone, stack fill, exact-cover ELF page),
    /// and live/max child frames (reuse measurement).
    perf_spawn_frames: u64,
    perf_spawn_zero_bytes: u64,
    perf_spawn_zero_skipped_bytes: u64,
    perf_frames_freed: u64,
    perf_child_frames_live: u64,
    perf_child_frames_max: u64,
    /// PERF-04/05 (ADR-102): storage I/O deadline tracker
    /// and validation phase accounting (milestones,
    /// segment budgets, exact net-wait ticks).
    io_tracker: crate::unified::IoTracker,
    phase: crate::unified::PhaseTracker,
    /// NV-07 storage: mounted tiny-filesystem state, the
    /// legacy virtio-blk device and the bounded request
    /// queue. Absent in the isolated profile.
    store: crate::storage::StoreState,
    io: Option<io::Operation>,
    store_dev: VirtioBlk,
    store_queue: crate::storage::RequestQueue,
    /// NW-02 net device + frame-pipe counters. Absent
    /// (present()=false) in the isolated profile and
    /// when no NIC is attached; probes still count.
    net_dev: VirtioNet,
    /// NW-03 parked blocking net_recv: buffer VA, pid
    /// and tick deadline (0 = nobody parked). The
    /// dispatcher poll delivers one frame or wakes the
    /// service with -EAGAIN at the deadline, so frame
    /// waits are exact transitions, never poll counts.
    net_recv_ptr: u64,
    net_recv_pid: u64,
    net_recv_deadline: u64,
    /// PERF-05: tick the current `net_recv` park began;
    /// wake adds `now - park_tick` to net-wait exactly.
    net_recv_park_tick: u64,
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
    /// Normal-boot mode: init syscall script, [RT-INIT-*]
    /// records, kill/fail terminals. Isolated mode keeps the
    /// NV-01a exact-exit script.
    production: bool,
    /// AD-05/06 scenario class (ADR-098): validation (`demo`)
    /// runs the kernel test workers under the bounded
    /// watchdog; operational normal boot runs none, uncapped,
    /// under the progress watchdog. Isolated mode is bounded
    /// by its own profile contract.
    validation: bool,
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
struct CpuLocal {
    boot: SyncCell<Tcb>,
    workers: SyncCell<[Tcb; 4]>,
    current: AtomicU64,
    in_handler: AtomicBool,
}
static BSP: CpuLocal = CpuLocal {
    boot: SyncCell(UnsafeCell::new(Tcb::new(0))),
    workers: SyncCell(UnsafeCell::new([
        Tcb::new(1),
        Tcb::new(2),
        Tcb::new(3),
        Tcb::new(4),
    ])),
    current: AtomicU64::new(0),
    in_handler: AtomicBool::new(false),
};
static HEAP: SyncCell<Option<KernelHeap<'static>>> = SyncCell(UnsafeCell::new(None));
static ARENA_BASE: AtomicU64 = AtomicU64::new(0);
static ABORT: AtomicU32 = AtomicU32::new(0);
#[cfg(feature = "qemu-unified-sched-test")]
static DOMAIN_OWNER: PhysicalMemoryDomainOwner = PhysicalMemoryDomainOwner::new();

pub(super) fn is_installed() -> bool {
    // SAFETY: see SyncCell note; read-only presence check.
    unsafe { (*CONTEXT.0.get()).is_some() }
}

/// A borrow cannot escape the callback. Disable local interrupts before
/// borrowing and finish the borrow before switching stacks or restoring IF.
/// The latch detects accidental re-entry on this BSP; it is not an SMP lock.
fn with_context<R>(run: impl FnOnce(&mut UnifiedContext) -> R) -> R {
    static BORROWED: AtomicBool = AtomicBool::new(false);
    let restore = if_enabled();
    cli();
    if BORROWED.swap(true, Ordering::Acquire) {
        fail("context-reentry", 0);
    }
    // SAFETY: installed before dispatch. Interrupts are masked and this
    // is the only live borrow. Callers must never switch stacks in run.
    let result = run(unsafe { (*CONTEXT.0.get()).as_mut().expect("unified context") });
    BORROWED.store(false, Ordering::Release);
    if restore {
        sti();
    }
    result
}
fn boot_tcb() -> *mut Tcb {
    BSP.boot.0.get()
}

fn worker_tcb(id: u64) -> *mut Tcb {
    // SAFETY: see SyncCell note; id is a worker id (1..=4)
    // by construction in both geometries.
    unsafe { BSP.workers.0.get().cast::<Tcb>().add((id - 1) as usize) }
}

fn with_heap<R>(run: impl FnOnce(&mut KernelHeap<'static>) -> R) -> R {
    // Heap callers hold the IRQ lock or are in final audit with IF clear.
    static BORROWED: AtomicBool = AtomicBool::new(false);
    if if_enabled() || BORROWED.swap(true, Ordering::Acquire) {
        fail("heap-access", 0);
    }
    // SAFETY: heap installed, no preemption, no recursive borrow.
    let result = run(unsafe { (*HEAP.0.get()).as_mut().expect("heap installed") });
    BORROWED.store(false, Ordering::Release);
    result
}
fn cli() {
    // SAFETY: clearing IF is always safe.
    unsafe { core::arch::asm!("cli", options(nostack)) }
}

fn sti() {
    // SAFETY: callers restore IF only in worker code, where a
    // tick delivery is handled by design.
    unsafe { core::arch::asm!("sti", options(nostack)) }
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
    if !with_context(|c| c.table.validate()) {
        fail("queue", with_context(|c| c.table.queue_len()) as u64);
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
        (*tcb).state = match with_context(|c| c.table.state(id)) {
            Some(um::EntityState::Ready) => ThreadState::Ready.as_u32(),
            Some(um::EntityState::Exited) => ThreadState::Exited.as_u32(),
            _ => ThreadState::Retained.as_u32(),
        };
        BSP.current.store(boot_tcb() as u64, Ordering::Relaxed);
        context_switch(
            core::ptr::addr_of_mut!((*tcb).saved_rsp),
            (*boot_tcb()).saved_rsp,
        );
    }
    if BSP.current.load(Ordering::Relaxed) != tcb as u64
        || with_context(|c| c.table.current()) != Some(id)
    {
        fail(class, id);
    }
}

struct LockGuard {
    saved_if: bool,
}

fn lock_acquire() -> LockGuard {
    let saved_if = if_enabled();
    cli();
    match with_context(|c| c.lock.acquire(saved_if)) {
        Ok(saved) => LockGuard { saved_if: saved },
        Err(_) => fail("irq-alloc", 1),
    }
}

fn lock_release(guard: LockGuard) {
    let restored = match with_context(|c| c.lock.release(guard.saved_if)) {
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
    let Some(id) = with_context(|c| c.table.current()) else {
        return;
    };
    if with_context(|c| c.table.kind(id)) != Some(um::EntityKind::KernelWorker) {
        return;
    }
    cli();
    let Some(from) = with_context(|c| c.table.deferred_preempt()) else {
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
            with_context(|c| c.table.entity_preemptions(id)),
        );
    }
}

fn locked_alloc(size: usize, align: usize) -> usize {
    let guard = lock_acquire();
    if with_context(|c| c.lock.check_heap_entry()).is_err() {
        fail("irq-alloc", 2);
    }
    let offset = match with_heap(|h| h.allocate(size, align)) {
        Ok(offset) => offset,
        Err(error) => fail("heap-alloc", error as u64),
    };
    lock_release(guard);
    offset
}

fn locked_free(offset: usize) {
    let guard = lock_acquire();
    if with_context(|c| c.lock.check_heap_entry()).is_err() {
        fail("irq-alloc", 3);
    }
    if with_heap(|h| h.free(offset)).is_err() {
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
    with_context(|c| c.worker_heap_allocs += 1);
    offset
}

fn worker_heap_free(id: u64, block: usize, offset: usize) -> bool {
    let size = heap_block_bytes(id as u32);
    let base = ARENA_BASE.load(Ordering::Relaxed);
    // SAFETY: as in worker_heap_alloc; still exclusively owned.
    let payload = unsafe { core::slice::from_raw_parts((base + offset as u64) as *const u8, size) };
    let intact = payload
        .iter()
        .enumerate()
        .all(|(index, &byte)| byte == block_pattern(id, block, index));
    if !intact {
        return false;
    }
    locked_free(offset);
    with_context(|c| c.worker_heap_frees += 1);
    true
}

fn yield_now(id: u64) {
    cli();
    if with_context(|c| c.lock.check_switch()).is_err() {
        fail("lock", id);
    }
    if with_context(|c| c.table.yield_current(id)).is_err() {
        fail("yield", id);
    }
    check_queue();
    exceptions::userpreempt::clear_need_resched();
    switch_worker_to_boot(id, "yield");
    sti();
}

fn sleep_now(id: u64, duration: u64) {
    cli();
    if with_context(|c| c.lock.check_switch()).is_err() {
        fail("lock", id);
    }
    let now = exceptions::userpreempt::tick_cell();
    if with_context(|c| c.table.sleep_current(id, now, duration)).is_err() {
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
    if !(1..=with_context(|c| c.table.workers())).contains(&id)
        || unsafe { !(*tcb).canary_intact() }
    {
        fail("canary", id);
    }
    if with_context(|c| c.table.exit_current(id, result)).is_err() {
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
        pattern
            .iter()
            .enumerate()
            .all(|(index, &word)| word == seed ^ (index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))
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
        if round >= 4 && !worker_heap_free(id, (round - 4) as usize, blocks[(round - 4) as usize]) {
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
        pattern
            .iter()
            .enumerate()
            .all(|(index, &word)| word == seed ^ (index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15))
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
        if round >= 8 && !worker_heap_free(id, (round - 8) as usize, blocks[(round - 8) as usize]) {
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
    let now = exceptions::userpreempt::tick_cell();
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
    // AD-08: class from the recorded failure class, so
    // heartbeat-missing and operator intent are exact.
    let failure_class = context
        .supervisor
        .last_failure(def.id)
        .unwrap_or(crate::process::FailureClass::None);
    serial::write_str(if failure_class.is_failure() {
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
    serial::write_str(" failure_class=");
    serial::write_str(failure_class.as_str());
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

/// SVC-01: is `pid` a running heartbeat service? Its
/// heartbeat sends are kernel-consumed (recorded, never
/// queued to init), so a periodic heartbeat cannot fill
/// init's inbox or be mistaken for operator input.
fn is_heartbeat_service(context: &UnifiedContext, pid: u64) -> bool {
    context
        .supervisor
        .service_of_pid(pid)
        .and_then(Supervisor::def)
        .is_some_and(|def| def.heartbeat)
}

fn record_svc_heartbeat(context: &mut UnifiedContext, pid: u64) {
    let Some((id, count)) = context
        .supervisor
        .heartbeat(pid, exceptions::userpreempt::tick_cell())
    else {
        // STB-02 (ADR-109): a heartbeat byte from a pid
        // that is not a heartbeat service is that
        // process's misbehaviour, not a kernel invariant.
        // SVC-01 keeps that path exactly: the message
        // was queued by the ordinary IPC send and is
        // still delivered; only the heartbeat accounting
        // is refused, and the node continues. A real
        // heartbeat service never reaches this branch:
        // its send is kernel-consumed in the syscall.
        record_contained(
            context,
            "svc-heartbeat",
            crate::unified::RecoveryAction::RejectRequest,
            pid,
        );
        return;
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

mod user_memory;
use user_memory::*;
/// STB-02 (ADR-109): record one contained recoverable
/// failure and continue. `domain=` is the prefix
/// classification of `class`; `action=` is the action
/// actually taken (never wider than the domain's
/// recovery action). Counted in the context so the
/// total is auditable, and emitted at Info level so
/// production logs show every containment.
fn record_contained(
    context: &mut UnifiedContext,
    class: &str,
    action: crate::unified::RecoveryAction,
    detail: u64,
) {
    context.contained_events += 1;
    serial::write_str("[RT-CONTAINED] class=");
    serial::write_str(class);
    serial::write_str(" domain=");
    serial::write_str(crate::unified::classify_fail_class(class).as_str());
    serial::write_str(" action=");
    serial::write_str(action.as_str());
    serial::write_str(" detail=");
    serial::write_dec_u64(detail);
    serial::write_str(" count=");
    serial::write_dec_u64(context.contained_events);
    serial::write_str("\r\n");
}
/// RES-01 (ADR-110): stable quota principal for a user
/// process. Supervised services key on (service id,
/// generation); init and the console service are the
/// critical principals; unsupervised children key on
/// their entity slot so a respawn inherits at most one
/// short window of usage.
fn quota_key(context: &UnifiedContext, pid: u64, slot: usize) -> ServiceKey {
    if pid == 1 {
        ServiceKey::INIT
    } else if let Some(key) = context.supervisor.service_key_of_pid(pid) {
        key
    } else if context.ipc.receiver_live(CHAN_CONSOLE_OUT)
        && context.ipc.receiver(CHAN_CONSOLE_OUT) == pid
    {
        ServiceKey::CONSOLE
    } else {
        ServiceKey::unsupervised(slot as u64)
    }
}

/// RES-01: CPU window budget for a user process: the
/// service table value for supervised services, the
/// default for unsupervised children. Critical
/// principals ignore the budget (`cpu_eligible`).
fn quota_cpu_budget(context: &UnifiedContext, pid: u64) -> u64 {
    context
        .supervisor
        .service_of_pid(pid)
        .and_then(Supervisor::def)
        .map_or(crate::process::quotas::CPU_BUDGET_DEFAULT_TICKS, |def| {
            def.cpu_budget_ticks
        })
}

/// RES-01: whether a queued entity may dispatch at
/// `now`. Kernel workers, the isolated profile and
/// critical principals always dispatch; a supervised or
/// unsupervised user process whose CPU budget is
/// exhausted in this window is skipped (throttled),
/// never killed, until the window resets.
fn quota_eligible(context: &UnifiedContext, entity: u64, now: u64) -> bool {
    if !context.production || context.table.kind(entity) != Some(um::EntityKind::UserProcess) {
        return true;
    }
    let slot = (entity - context.table.workers() - 1) as usize;
    let pid = context.slot_pid[slot];
    if pid == 0 {
        return true;
    }
    context.quotas.cpu_eligible(
        quota_key(context, pid, slot),
        now,
        quota_cpu_budget(context, pid),
    )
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
enum Termination<'a> {
    Exit(u64),
    Fault(&'a UserEvent),
    Operator(&'a str),
    /// REC-01: watchdog stall kill of a heartbeat
    /// service. Like an operator kill (265, zombie)
    /// but not counted as an operator kill; the
    /// supervisor class is heartbeat-missing and
    /// kernel auto-restart is armed by `terminate`.
    Stall,
}
fn terminate_child(context: &mut UnifiedContext, pid: u64, cause: Termination<'_>) {
    let slot = context
        .slot_pid
        .iter()
        .position(|&p| p == pid)
        .unwrap_or_else(|| fail("child-slot", pid));
    let entity = context.table.workers() + 1 + slot as u64;
    let status = match cause {
        Termination::Exit(code) => code,
        Termination::Fault(event) => WAIT_KILL_BASE + event.vector,
        Termination::Operator(_) | Termination::Stall => WAIT_KILL_BASE + KILL_SIGNAL,
    };
    let killed = !matches!(cause, Termination::Exit(_));
    if context.spawn.terminate(pid, status, killed).is_err() {
        fail("child-state", pid)
    }
    context.ipc.terminate(pid);
    context.recv_ptr[slot] = 0;
    if context.net_recv_pid == pid {
        context.phase.add_net_wait(
            exceptions::userpreempt::tick_cell().saturating_sub(context.net_recv_park_tick),
        );
        context.net_recv_pid = 0;
        context.net_recv_ptr = 0;
        context.net_recv_deadline = 0;
        context.net_recv_park_tick = 0;
    }
    if killed {
        context.child_kills += 1;
    } else {
        context.child_exits += 1;
    }
    let transition = match cause {
        Termination::Operator(mode) => {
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
            context.table.kill_entity(entity)
        }
        Termination::Stall => {
            serial::write_str("[RT-KILL] pid=");
            serial::write_dec_u64(pid);
            serial::write_str(" parent=1 signal=");
            serial::write_dec_u64(KILL_SIGNAL);
            serial::write_str(" status=");
            serial::write_dec_u64(status);
            serial::write_str(" mode=stall zombie=1\r\n");
            context.table.kill_entity(entity)
        }
        Termination::Fault(event) => {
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
            context.table.kill_current(entity)
        }
        Termination::Exit(code) => {
            serial::write_str("[RT-CHILD-EXIT] pid=");
            serial::write_dec_u64(pid);
            serial::write_str(" parent=1 code=");
            serial::write_dec_u64(code);
            serial::write_str(" status=");
            serial::write_dec_u64(code);
            serial::write_str(" zombie=1\r\n");
            context.table.exit_current(entity, code)
        }
    };
    if transition.is_err() {
        fail("child-transition", entity);
    }
    record_svc_exit(context, pid, status, killed);
    // Operator delivery has its own pending-kill acknowledgement.
    // REC-01 stall kill: init is not waiting on the
    // heartbeat service (it parks in opcmd); the kernel
    // reaps the zombie itself, so no parent wake.
    if !matches!(cause, Termination::Operator(_) | Termination::Stall) {
        wake_waiting_parent(context, pid, status);
    }
}
/// NW-03 frame-pipe record: the kernel records the
/// mechanism only (direction, length, service pid);
/// protocol semantics are validated by the ring-3 net
/// service, never parsed in ring 0 for the record.
fn record_net_frame(pid: u64, dir: &str, len: u64) {
    serial::write_str("[RT-NET-FRAME] pid=");
    serial::write_dec_u64(pid);
    serial::write_str(" dir=");
    serial::write_str(dir);
    serial::write_str(" len=");
    serial::write_dec_u64(len);
    serial::write_str("\r\n");
}

/// NW-03 dispatcher net poll, run before each dispatch
/// (console-input / storage-service precedent), NET-01
/// independent RX: reap TX completions, poll link
/// state (throttled, transitions recorded once), and
/// harvest inbound frames into the bounded kernel ring
/// whether or not the net service is parked, so frames
/// arriving while netsvc is busy or stopped are queued
/// (or dropped classed ring-full), never stranded in
/// DMA buffers. If the service is parked in blocking
/// net_recv, deliver at most one queued frame or wake
/// it with -EAGAIN at its tick deadline. Bounded per
/// pass; only the single parked waiter is served.
fn poll_net_input(context: &mut UnifiedContext) {
    if !context.production || !context.net_dev.present() {
        return;
    }
    net_reap_tx(&mut context.net_dev);
    let now = exceptions::userpreempt::tick_cell();
    if let Some(up) = net_link_poll(&mut context.net_dev, now) {
        serial::write_str("[RT-NET-LINK] state=");
        serial::write_str(if up { "up" } else { "down" });
        serial::write_str(" source=");
        serial::write_str(context.net_dev.link.source().as_str());
        serial::write_str(" transitions=");
        serial::write_dec_u64(context.net_dev.link.transitions());
        serial::write_str(" tick=");
        serial::write_dec_u64(now);
        serial::write_str("\r\n");
    }
    net_harvest_rx(&mut context.net_dev);
    if context.net_recv_pid == 0 {
        return;
    }
    let queued = net_rx_peek_len(&context.net_dev);
    if queued.is_none() && now < context.net_recv_deadline {
        return;
    }
    let pid = context.net_recv_pid;
    let ptr = context.net_recv_ptr;
    context
        .phase
        .add_net_wait(now.saturating_sub(context.net_recv_park_tick));
    context.net_recv_pid = 0;
    context.net_recv_ptr = 0;
    context.net_recv_deadline = 0;
    context.net_recv_park_tick = 0;
    let slot = match context.slot_pid.iter().position(|&p| p == pid) {
        Some(slot) => slot,
        None => fail("net-deliver", pid),
    };
    match queued {
        Some(len) => {
            // RES-01 (ADR-110): RX packet quota. Exhaustion
            // drops the frame classed and wakes the service
            // with -EAGAIN, exactly the deadline outcome it
            // already handles; the queued frame is still
            // consumed so ring accounting stays exact, and
            // the drop joins the device drop counter as
            // well as the quota counter.
            if context.quotas.admit_net_rx(now) {
                let mut frame = [0u8; crate::net::MAX_FRAME_BYTES];
                if net_rx_pop_into(&mut context.net_dev, &mut frame) != Some(len) {
                    fail("net-deliver", pid);
                }
                copyout(context, context.user_roots[slot], ptr, &frame[..len]);
                context.phase.mark(crate::unified::Phase::NetFirstRx, now);
                record_net_frame(pid, "rx", len as u64);
                context.user_frames[slot].rax = len as u64;
            } else {
                if net_rx_discard(&mut context.net_dev) != Some(len) {
                    fail("net-deliver", pid);
                }
                context.net_dev.drops += 1;
                serial::write_str("[RT-NET-QUOTA] dir=rx class=quota-net errno=");
                serial::write_dec_u64(EAGAIN as u64);
                serial::write_str(" drops=");
                serial::write_dec_u64(context.quotas.net_rx_drops());
                serial::write_str("\r\n");
                context.user_frames[slot].rax = (-EAGAIN) as u64;
            }
        }
        None => {
            context.user_frames[slot].rax = (-EAGAIN) as u64;
        }
    }
    let entity = context.table.workers() + 1 + slot as u64;
    if context.table.wake_net(entity).is_err() {
        fail("net-wake", entity);
    }
}
fn deliver_operator_kill(context: &mut UnifiedContext, pid: u64, mode: &str) {
    terminate_child(context, pid, Termination::Operator(mode));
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
    if context.waiting_for == pid {
        // SVC-01 stop escalation of a Ready target: init
        // is wait-blocked on it, so deliver the wait
        // status (265), not the kill-syscall result.
        wake_waiting_parent(context, pid, WAIT_KILL_BASE + KILL_SIGNAL);
        return;
    }
    context.user_frames[0].rax = 0;
    let init_id = context.table.workers() + 1;
    if context.table.wake_waiter(init_id).is_err() {
        fail("kill", init_id);
    }
}

/// SVC-01 graceful-stop timeout escalation, run on
/// every dispatcher pass in both scenarios: a service
/// still `Stopping` at its deadline is killed through
/// the existing operator-kill machinery (blocked target
/// immediately, Ready target deferred to its next
/// block), recorded once per stop. The termination
/// class stays operator-stop/operator-restart, and a
/// wait-blocked init wakes with status 265. This is
/// the live path for oksvc/killsvc, which have no
/// clean-stop channel, and the backstop for netsvc.
fn svc_stop_escalation_check(context: &mut UnifiedContext) {
    if !context.production {
        return;
    }
    let now = exceptions::userpreempt::tick_cell();
    while let Some((svc, pid, timeout)) = context.supervisor.stop_escalation(now) {
        serial::write_str("[RT-SVC-STOP-TIMEOUT] svc=");
        serial::write_dec_u64(svc);
        serial::write_str(" name=");
        serial::write_str(Supervisor::def(svc).map_or("unknown", |def| def.name));
        serial::write_str(" pid=");
        serial::write_dec_u64(pid);
        serial::write_str(" timeout_ticks=");
        serial::write_dec_u64(timeout);
        serial::write_str(
            " class=stop-timeout action=kill
",
        );
        let slot = match context.slot_pid.iter().position(|&p| p == pid) {
            Some(slot) => slot,
            None => fail("svc-stop-timeout", pid),
        };
        let entity = context.table.workers() + 1 + slot as u64;
        if context.table.state(entity) == Some(um::EntityState::Blocked) {
            deliver_operator_kill(context, pid, "stop-timeout");
            wake_waiting_parent(context, pid, WAIT_KILL_BASE + KILL_SIGNAL);
        } else if context.kill_pending == 0 {
            context.kill_pending = pid;
        } else {
            // One lifecycle operation at a time by
            // construction (init executes each stop to
            // completion); a second pending kill would
            // be a kernel-state bug, not a service one.
            fail("svc-stop-timeout", pid);
        }
    }
}

/// REC-01 (ADR-115) kernel auto-restart, run on every
/// dispatcher pass in the operational scenario only:
/// reap a heartbeat-service failure zombie immediately
/// (freeing its slot/frames; init's tracked pid then
/// waits -ECHILD), and once the supervisor backoff
/// elapses queue the respawn through the ordinary
/// pending-spawn machinery as an `auto` spawn. One
/// pending operation at a time: a busy pending slot
/// defers to the next pass, never overwrites init's
/// request. Budget-exhausted services stay Failed
/// with the node up; operator control disarms.
fn svc_auto_restart_check(context: &mut UnifiedContext) {
    if !context.production || context.validation || context.pending.is_some() {
        return;
    }
    // Zombie reap first, for any heartbeat service.
    for def in crate::process::SERVICE_TABLE {
        let zombie = context.supervisor.zombie_pid(def.id);
        if zombie == 0 {
            continue;
        }
        match context.spawn.reap(1, zombie) {
            Ok((status, slot, _)) => {
                context.supervisor.note_zombie_reaped(def.id);
                // Kernel wait on init's behalf: the
                // wait_ok == reaps identity stays exact.
                context.wait_ok += 1;
                context.reaps += 1;
                serial::write_str("[RT-SVC-AUTO-REAP] svc=");
                serial::write_dec_u64(def.id);
                serial::write_str(" name=");
                serial::write_str(def.name);
                serial::write_str(" pid=");
                serial::write_dec_u64(zombie);
                serial::write_str(" status=");
                serial::write_dec_u64(status);
                serial::write_str("\r\n");
                context.pending = Some(Pending::Reap {
                    pid: zombie,
                    slot,
                    status,
                });
                return;
            }
            Err(_) => {
                // Already reaped by init (it was waiting
                // after all): clear and continue.
                context.supervisor.note_zombie_reaped(def.id);
            }
        }
    }
    let now = exceptions::userpreempt::tick_cell();
    if let Some(def) = context.supervisor.auto_restart_due(now) {
        serial::write_str("[RT-SVC-AUTO-RESTART] svc=");
        serial::write_dec_u64(def.id);
        serial::write_str(" name=");
        serial::write_str(def.name);
        serial::write_str(" image=");
        serial::write_dec_u64(def.image);
        serial::write_str(" tick=");
        serial::write_dec_u64(now);
        serial::write_str("\r\n");
        context.pending = Some(Pending::Spawn {
            image: def.image,
            grants: def.grants,
            service: def.id,
            auto: true,
        });
    }
}

mod console;
#[cfg(zyros_demo)]
mod demo;
use console::poll_console_input;
mod io;
mod syscall;
pub(super) use syscall::on_user_event;
/// Tick classification, called after exactly one EOI (the
/// UM-02b gate handler owns ownership, ISR evidence, cap stop
/// and EOI). Wake-before-decision inside the model, then
/// exactly one class. Returns true to resume the interrupted
/// frame via iretq; preemption switches to boot (worker stack
/// switch, or user frame save + dispatcher return) and this
/// handler resumes only when the entity is redispatched.
pub(super) fn on_timer(event: UserEvent, now: u64, stop: bool) -> bool {
    exceptions::userpreempt::clear_need_resched();
    // RES-01: the serial overall log quota windows on
    // this tick; updating it here keeps the serial layer
    // free of a tick-source dependency across profiles.
    serial::note_tick(now);
    if stop {
        ABORT.store(1, Ordering::SeqCst);
        if with_context(|c| c.production && c.validation) {
            // Validation watchdog: the bounded demo phase did
            // not finish inside the tick cap. Recorded as
            // terminal=watchdog, a checker failure for the
            // demo script, never clean. Operational scenarios
            // never reach `stop` (uncapped gate, ADR-098).
            // PERF-05: name where it stalled and separate
            // network wait from kernel time. IRQ context:
            // read context fields only (serial write is
            // already done here).
            let (last_phase, last_phase_tick, last_success, net_wait) = with_context(|c| {
                (
                    c.phase.last_phase().map_or("none", |phase| phase.as_str()),
                    c.phase.last_phase_tick(),
                    c.io_tracker.last_success_any_tick(),
                    c.phase.net_wait_ticks(),
                )
            });
            serial::write_str("[RT-RESULT] terminal=watchdog ticks=");
            serial::write_dec_u64(now);
            serial::write_str(" tick_cap=1024 class=tick-cap last_phase=");
            serial::write_str(last_phase);
            serial::write_str(" last_phase_tick=");
            serial::write_dec_u64(last_phase_tick);
            serial::write_str(" last_success_tick=");
            serial::write_dec_u64(last_success);
            serial::write_str(" net_wait_ticks=");
            serial::write_dec_u64(net_wait);
            serial::write_str(" kernel_ticks=");
            serial::write_dec_u64(now.saturating_sub(net_wait));
            serial::write_str(" retained=1\r\n");
        }
        fail("tick-cap", now);
    }
    if BSP.in_handler.swap(true, Ordering::SeqCst) {
        with_context(|c| c.table.note_irq_tick());
        fail("irq-tick", now);
    }
    let action = with_context(|context| {
        // Authorize the interrupted context before classification.
        match context.table.current() {
            Some(id) if context.table.kind(id) == Some(um::EntityKind::UserProcess) => {
                let slot = (id - context.table.workers() - 1) as usize;
                let root = context.user_roots[slot];
                if event.cs & 0x3 != 0x3 || !authorize_event(&event, &context.expect, root) {
                    fail("tick-auth", event.vector);
                }
                // RES-01 (ADR-110): charge this tick to the
                // interrupted service principal. Kernel
                // workers and idle charge nobody; critical
                // principals are accounted, never throttled.
                if context.production {
                    let pid = context.slot_pid[slot];
                    if pid != 0 {
                        let key = quota_key(context, pid, slot);
                        context.quotas.charge_cpu_tick(key, now);
                    }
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
        action
    });
    match action {
        um::TickAction::Resume { .. } | um::TickAction::Idle { .. } => {
            BSP.in_handler.store(false, Ordering::SeqCst);
            true
        }
        um::TickAction::Dispatcher => fail("dispatcher-tick", now),
        um::TickAction::PreemptToBoot { id } => {
            check_queue();
            BSP.in_handler.store(false, Ordering::SeqCst);
            if event.cs & 0x3 == 0x3 {
                with_context(|context| {
                    let slot = (id - context.table.workers() - 1) as usize;
                    context.user_frames[slot] = event.frame;
                });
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
    // AD-05/06 progress watchdog (operational normal boot
    // only): bounds wedges, never uptime or operator idle.
    // Scenario geometry is immutable for the loop; resolve it
    // once so validation pays no per-dispatch watchdog cost
    // against its bounded tick cap.
    #[cfg(zyros_runtime)]
    let mut watchdog = crate::runtime::OperationalWatchdog::new();
    let operational = with_context(|c| c.production && !c.validation);
    let bounded = !operational;
    loop {
        // PERF-03 (ADR-101): drain the log ring outside
        // entity execution, once per dispatcher pass, so
        // syscall/IPC paths only enqueue bytes.
        serial::drain();
        // NV-02 dispatcher service: execute a pending
        // spawn/reap (Buddy claim/free + root construction)
        // before any further dispatch, IF clear.
        if with_context(|c| c.pending.is_some()) && !service() {
            fail("spawn-service", 0);
        }
        with_context(io::service);
        with_context(svc_auto_restart_check);
        with_context(poll_console_input);
        with_context(poll_net_input);
        with_context(svc_stop_escalation_check);
        if ABORT.load(Ordering::Relaxed) != 0 {
            fail("tick-cap", exceptions::userpreempt::tick_cell());
        }
        #[cfg(zyros_runtime)]
        if operational {
            progress_watchdog_check(&mut watchdog);
        }
        if with_context(|c| c.table.all_exited()) {
            break;
        }
        // RES-01 (ADR-110): dispatch the first queued
        // entity whose CPU budget admits it at this tick.
        // Throttled entities stay Ready in place (counted
        // skips); when every queued entity is throttled
        // the dispatcher throttle-idles until the window
        // resets instead of spinning with IF clear.
        let now = exceptions::userpreempt::tick_cell();
        serial::note_tick(now);
        let (dispatch, throttle_idle) = with_context(|c| {
            let (ids, len) = c.table.ready_queue();
            let mut chosen = None;
            let mut skipped = 0u64;
            for id in ids[..len].iter().copied() {
                if quota_eligible(c, id, now) {
                    chosen = Some(id);
                    break;
                }
                skipped += 1;
            }
            match chosen {
                Some(id) => {
                    for _ in 0..skipped {
                        c.quotas.note_cpu_throttled_skip();
                    }
                    (c.table.dispatch_entity(id).map(Some), false)
                }
                None if len > 0 => {
                    c.quotas.note_cpu_throttle_idle();
                    (Ok(None), true)
                }
                None => (Ok(None), false),
            }
        });
        let dispatch = match dispatch {
            Ok(dispatch) => dispatch,
            Err(_) => fail("state", 1),
        };
        match dispatch {
            None => {
                // All live entities blocked: idle on kernel root.
                let cr3_load = match with_context(|c| {
                    if throttle_idle {
                        c.table.begin_throttle_idle()
                    } else {
                        c.table.begin_idle()
                    }
                }) {
                    Ok(load) => load,
                    Err(_) => fail("idle", 0),
                };
                if cr3_load {
                    // SAFETY: kernel root audited; IF=0.
                    unsafe { activation::load_cr3_sustained(kernel_cr3) };
                    with_context(|c| c.actual_cr3_loads += 1);
                }
                if activation::observed_cr3() != kernel_root || activation::interrupts_enabled() {
                    fail("idle", activation::observed_cr3());
                }
                check_queue();
                // SAFETY: sti;hlt architected pair; tick handler
                // wakes due sleepers and iretq returns here.
                unsafe {
                    core::arch::asm!("sti", "hlt", "cli", options(nomem, nostack));
                }
                if activation::interrupts_enabled() || with_context(|c| c.table.end_idle()).is_err()
                {
                    fail("idle", 1);
                }
            }
            Some(dispatch) => {
                check_queue();
                // Dispatch bound is validation/isolated only;
                // operational dispatch counts are unbounded
                // (ADR-098).
                if bounded && with_context(|c| c.table.dispatches()) > 1024 {
                    fail("dispatch-bound", with_context(|c| c.table.dispatches()));
                }
                let root = match dispatch.kind {
                    um::EntityKind::KernelWorker => kernel_root,
                    um::EntityKind::UserProcess => with_context(|c| {
                        c.user_roots[(dispatch.id - c.table.workers() - 1) as usize]
                    }),
                };
                if dispatch.cr3_load {
                    // SAFETY: root audited; IF=0; no PCID.
                    unsafe { activation::load_cr3_sustained(root) };
                    with_context(|c| c.actual_cr3_loads += 1);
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
                            BSP.current.store(tcb as u64, Ordering::Relaxed);
                            context_switch(
                                core::ptr::addr_of_mut!((*boot_tcb()).saved_rsp),
                                (*tcb).saved_rsp,
                            );
                        }
                        BSP.current.store(boot_tcb() as u64, Ordering::Relaxed);
                        if with_context(|c| c.table.current()).is_some()
                            || activation::observed_cr3() != kernel_root
                            || activation::interrupts_enabled()
                        {
                            fail("dispatch-return", dispatch.id);
                        }
                    }
                    um::EntityKind::UserProcess => {
                        let slot = (dispatch.id - with_context(|c| c.table.workers()) - 1) as usize;
                        let args = EnterArgs {
                            frame: with_context(|c| c.user_frames[slot]),
                            user_cs: u64::from(user_cs),
                            user_ss: u64::from(user_ss),
                        };
                        // SAFETY: root active, descriptors/gate/
                        // rsp0 installed, blob audited, handler
                        // armed. Returns via handler switch back.
                        unsafe { zyros_uproc_enter(&args) };
                        if with_context(|c| c.table.current()).is_some()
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
        if readiness.probe_report().has_blocker(blocker) {
            blocker_mask |= 1u32 << (blocker as u32);
        }
    }
    let user_leaves_before = match critical_page_table.count_user_mappings() {
        Ok(count) => count as u64,
        Err(_) => fail("audit", 1),
    };
    if blocker_mask != EXPECTED_BLOCKER_MASK
        || user_leaves_before != 0
        || !readiness.is_expected_probe()
    {
        fail("blocker-mask", u64::from(blocker_mask));
    }
    let old_cr3 = cpu_paging_state.raw_cr3() & !(1u64 << 63);
    let candidate_cr3 = readiness.probe_report().candidate_cr3_value();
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
    let claims =
        match handoff.claim_zone_plans(ZONE_ORDER, classes, &plans[..plan_count], &mut claim_words)
        {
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
                core::ptr::write_bytes((hhdm_offset + physical) as *mut u8, 0, PAGE_BYTES as usize);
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
    let alias_count =
        match page_table_inspector.collect_physical_aliases(apic_phys, PAGE_BYTES, &mut aliases) {
            Ok(count) if count >= 1 => count,
            _ => fail("apic-alias", 1),
        };
    // SAFETY: CPL0 CPUID snapshot; PAT not written in profile.
    let pat = match unsafe { PatSnapshot::capture(CpuInfo::detect().features()) } {
        Ok(pat) => pat,
        Err(_) => fail("apic-alias", 2),
    };
    // SAFETY: complete active-root alias inventory just collected.
    let audit = match unsafe { pat.audit_mmio_page_aliases(apic_phys, &aliases[..alias_count]) } {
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
            let expected = match page_table_inspector.translate(VirtualAddress::new(source_va)) {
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
            echo_batch: EchoBatch::new(),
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
            contained_events: 0,
            quotas: QuotaTable::new(),
            perf_console_tick: 0,
            perf_console_dispatches: 0,
            perf_console_trace_bytes: 0,
            perf_spawn_frames: 0,
            perf_spawn_zero_bytes: 0,
            perf_spawn_zero_skipped_bytes: 0,
            perf_frames_freed: 0,
            perf_child_frames_live: 0,
            perf_child_frames_max: 0,
            io_tracker: crate::unified::IoTracker::new(),
            phase: crate::unified::PhaseTracker::new(),
            store: crate::storage::StoreState::mount(&crate::storage::MountScan {
                best: None,
                valid_slots: 0,
                empty_slots: 0,
                corrupt_slots: 0,
                unsupported_slots: 0,
            }),
            io: None,
            store_dev: VirtioBlk::absent(),
            net_dev: VirtioNet::absent(),
            net_recv_ptr: 0,
            net_recv_pid: 0,
            net_recv_deadline: 0,
            net_recv_park_tick: 0,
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
            validation: false,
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
    BSP.current.store(boot_tcb() as u64, Ordering::Relaxed);

    // --- Switch to kernel root, arm, dispatch loop --------------
    // SAFETY: audits prove every root preserves kernel
    // text/data/stack/descriptors/IDT/HHDM/serial; SMEP/SMAP
    // only if advertised; kernel never dereferences a user VA.
    let prior_cr4 = unsafe { activation::enable_smep_smap_if_advertised() };
    let cr4_under = activation::current_cr4();
    // SAFETY: extended candidate audited above; IF=0; timer
    // still masked.
    unsafe { activation::load_cr3_sustained(candidate_cr3) };
    with_context(|c| c.actual_cr3_loads += 1);
    with_context(|c| c.setup_loads += 1);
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
    let ticks = exceptions::userpreempt::tick_cell();
    with_context(|context| {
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
    });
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
                || (*tcb).preempt_count != with_context(|c| c.table.entity_preemptions(id))
                || (*tcb).run_count != with_context(|c| c.table.entity_dispatches(id))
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
        let word =
            unsafe { core::ptr::read_volatile((entry_stack_base + offset as u64) as *const u64) };
        if word != u64::from_ne_bytes([ENTRY_FILL; 8]) {
            entry_watermark = ENTRY_STACK_BYTES as u64 - offset as u64;
            break;
        }
    }
    if entry_canary != CANARY || entry_watermark == 0 || entry_watermark >= ENTRY_STACK_BYTES as u64
    {
        fail("entry-stack", entry_watermark);
    }
    let heap_accounting = with_heap(|h| h.accounting());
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
    with_context(|c| c.actual_cr3_loads += 1);
    with_context(|c| c.setup_loads += 1);
    // SAFETY: prior_cr4 captured before SMEP/SMAP enable.
    unsafe { activation::restore_cr4(prior_cr4) };
    if activation::observed_cr3() != old_cr3
        || activation::interrupts_enabled()
        || activation::current_cr4() != prior_cr4
        || with_context(|c| {
            c.actual_cr3_loads != c.table.cr3_loads() + c.table.idle_cr3_loads() + c.setup_loads
                || c.setup_loads != 2
        })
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

    let snapshot = with_context(|context| {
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
            sleep_switches: table.sleep_switches(),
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
    });
    // SAFETY: handler unreachable (gate removed, all entities
    // exited); clear the cell.
    unsafe { *CONTEXT.0.get() = None };
    snapshot
}
/// Normal-boot engine (ADR-086, AD-05/06 ADR-098):
/// validation runs the four schedpol kernel test workers
/// plus embedded init (pid 1, entity 5); operational runs
/// no test workers (init is entity 1). Both share one FIFO
/// queue on the GATE-01 production root from the first
/// dispatch.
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
/// Read and scan every storage slot, returning the mounted
/// state. Slots are read one sector at a time: buffering
/// all 16 (8 KiB) in `run_production`, whose frame stays
/// alive across the whole dispatch loop, permanently cost
/// 8 KiB of bootstrap-stack headroom and broke the IRQ
/// replay gate (>= 32 KiB headroom in the normal control).
#[cfg(zyros_runtime)]
#[inline(never)]
fn mount_store(
    dev: &mut VirtioBlk,
    queue: &mut crate::storage::RequestQueue,
) -> (crate::storage::StoreState, u64, u64) {
    let mut scan = crate::storage::MountScan::new();
    let mut sector = [0u8; crate::storage::SECTOR_BYTES];
    for index in 0..crate::storage::SLOT_COUNT {
        if !store_execute(
            dev,
            queue,
            crate::storage::BlockOp::Read,
            index as u64,
            None,
            Some(&mut sector),
        ) {
            fail("store-read", index as u64);
        }
        scan.observe(index, &sector);
    }
    (
        crate::storage::StoreState::mount(&scan),
        scan.valid_slots,
        scan.corrupt_slots,
    )
}

#[cfg(zyros_runtime)]
#[inline(never)]
pub(super) fn run_production<S: MemoryRegionSource>(
    manager: &mut ClaimedBuddyZoneManager<'_, '_, '_, '_, '_, S>,
    hhdm_offset: u64,
    arena_virtual: u64,
    arena_bytes: usize,
    stack_window_base: u64,
    publish_stacks: &mut dyn FnMut(&[u64; 4]) -> bool,
    init_frames: [u64; 14],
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

    // Scenario class resolved once in build.rs (ADR-098).
    let validation = cfg!(zyros_validation);
    let workers = if validation { um::PROD_WORKERS } else { 0 };
    // Worker stacks (validation only): order-2 Buddy claims,
    // painted via HHDM, published into the guarded window by
    // the caller in one audited atomic step before any TCB
    // names a window VA. Operationally no stack frames are
    // claimed and the retained window carries no stack
    // leaves, only its guard.
    let mut stack_allocations: [Option<_>; 4] = [const { None }; 4];
    let mut stack_physical = [0u64; 4];
    let mut stack_kernel_bases = [0u64; 4];
    for slot in 0..workers as usize {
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
    for id in 1..=workers {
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

    // Init root (USR-01, ADR-116): clone the production
    // kernel half byte-exact (APIC/stack windows
    // inherited through shared kernel tables), then load
    // the Rust init ELF (image 13) through the same
    // parse_elf quota path as a spawned program: its
    // segment pages W^X per segment, the data page
    // (magic/pid/boot-flags slots), guard, 16 KiB stack
    // RW/NX. Frames are caller-claimed, zeroed and
    // retained: root, PDPT, PD, PT, segment pages,
    // data, stack[4] -- 14 in total (INIT_FRAMES), and
    // the loader quota (24 frames) is enforced on init
    // exactly as on a child, so an over-quota init image
    // fails closed here instead of booting.
    let init_elf_bytes = match image_elf_bytes(IMAGE_INIT) {
        Some(bytes) => bytes,
        None => fail("init-elf", IMAGE_INIT),
    };
    let init_elf = match parse_elf(init_elf_bytes) {
        Ok(parsed) => parsed,
        Err(error) => fail("init-elf", error.errno() as u64),
    };
    if init_elf.child_frames() != init_frames.len() as u64
        || init_elf.child_frames() > PROCESS_FRAME_QUOTA
    {
        fail("init-elf", init_elf.child_frames());
    }
    let init_entry = init_elf.entry;
    let [root, pdpt, pd, pt, seg0, seg1, seg2, seg3, seg4, data, stack0, stack1, stack2, stack3] =
        init_frames;
    let segment_frames = [seg0, seg1, seg2, seg3, seg4];
    let stacks = [stack0, stack1, stack2, stack3];
    for physical in init_frames {
        if physical == 0 || physical % PAGE_BYTES != 0 {
            fail("init-frame", physical);
        }
    }
    // Leaf plan, mirroring the spawn loader: segment
    // pages in page-plan order, then data, then stack.
    let mut leaves = [(0u64, 0u64, 0u64); 10];
    let mut leaf_count = 0usize;
    for (index, (page, flags)) in init_elf.page_plan()[..init_elf.page_count() as usize]
        .iter()
        .copied()
        .enumerate()
    {
        let pte = if flags & 0x1 != 0 {
            0x5
        } else if flags & 0x2 != 0 {
            0x7 | NX
        } else {
            0x5 | NX
        };
        leaves[leaf_count] = (page, segment_frames[index], pte);
        leaf_count += 1;
    }
    leaves[leaf_count] = (DATA_VA, data, 0x7 | NX);
    leaf_count += 1;
    for (page, physical) in stacks.into_iter().enumerate() {
        leaves[leaf_count] = (STACK_BASE + page as u64 * PAGE_BYTES, physical, 0x7 | NX);
        leaf_count += 1;
    }
    if leaf_count != leaves.len() {
        fail("init-elf", leaf_count as u64);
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
    hhdm_write_u64(hhdm_offset, pt, 2 * 8, 1 << 9);
    for (va, physical, flags) in leaves {
        let index = (va - WINDOW_BASE) / PAGE_BYTES;
        if index >= 512 {
            fail("init-clone", va);
        }
        hhdm_write_u64(hhdm_offset, pt, index * 8, physical | flags);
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
    if user_leaves != 10 || nonzero != 11 {
        fail("init-clone", user_leaves);
    }
    for (va, physical, flags) in leaves {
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

    // Segment copy page by page into the claimed frames
    // (frames arrive zeroed from the caller, so the
    // memsz tail is bss); stack fill; data-page slots:
    // magic, pid, and the USR-01 boot-flags word
    // selecting the validation script vs the
    // operational operator loop. Reply texts are init's
    // own rodata now, not kernel-written data slots.
    for segment in init_elf.segments.iter().filter_map(|s| *s) {
        let mut done = 0u64;
        while done < segment.filesz {
            let va = segment.vaddr + done;
            let page = va & !0xfff;
            let offset = va - page;
            let chunk = core::cmp::min(PAGE_BYTES - offset, segment.filesz - done);
            let Some((_, frame, _)) = leaves
                .iter()
                .copied()
                .find(|(leaf_va, _, _)| *leaf_va == page)
            else {
                fail("init-elf", page);
            };
            // SAFETY: claimed frame via HHDM; source is
            // the embedded init image.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    init_elf_bytes
                        .as_ptr()
                        .add((segment.offset + done) as usize),
                    (hhdm_offset + frame + offset) as *mut u8,
                    chunk as usize,
                );
            }
            done += chunk;
        }
    }
    // SAFETY: claimed stack frames via HHDM.
    unsafe {
        for physical in stacks {
            core::ptr::write_bytes(
                (hhdm_offset + physical) as *mut u8,
                STACK_FILL,
                PAGE_BYTES as usize,
            );
        }
    }
    hhdm_write_u64(hhdm_offset, data, 0, process_magic(1));
    hhdm_write_u64(hhdm_offset, data, 8, 1);
    hhdm_write_u64(
        hhdm_offset,
        data,
        INIT_BOOT_FLAGS_OFFSET,
        if validation { INIT_BOOT_FLAG_DEMO } else { 0 },
    );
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
        init_elf_bytes.as_ptr() as u64,
        APIC_MMIO_WINDOW_BASE,
        arena_virtual,
    ] {
        match walk_leaf(hhdm_offset, root, va) {
            Some(entry) if entry & 1 != 0 && entry & 0x4 == 0 => {}
            _ => fail("init-kernel-audit", va),
        }
    }
    // Worker stack leaves are supervisor-only in validation;
    // operationally the window must carry no stack leaf at
    // all (production isolation, ADR-098).
    for id in 1..=um::PROD_WORKERS {
        let leaf = walk_leaf(hhdm_offset, root, stack_base(id));
        let ok = if id <= workers {
            matches!(leaf, Some(entry) if entry & 1 != 0 && entry & 0x4 == 0)
        } else {
            leaf.is_none()
        };
        if !ok {
            fail("init-kernel-audit", stack_base(id));
        }
    }

    serial::write_str("[RT-INIT-BASE] pid=1 root=");
    serial::write_hex_u64(root);
    serial::write_str(" production_root=");
    serial::write_hex_u64(production_root);
    serial::write_str(" frames=14 user_leaves=10 guard=1 kernel_half_equal=1 image=13 entry=");
    serial::write_hex_u64(init_entry);
    serial::write_str(" segments=");
    serial::write_dec_u64(init_elf.segment_count as u64);
    serial::write_str(" pages=");
    serial::write_dec_u64(init_elf.page_count());
    serial::write_str(" retained=1 if=0\r\n");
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

    // NV-07 persistent storage (ADR-092): claim the DMA
    // frames from Buddy (sized virtqueue + bounce,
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
    let (store_pci_device, store_io_base) = match pci_find_virtio_blk() {
        Ok(found) => found,
        Err(detail) => fail("store-absent", detail),
    };
    let setup = match prepare_block(store_pci_device, store_io_base) {
        Ok(setup) => setup,
        Err(detail) => fail("store-prepare", detail),
    };
    let expected_frames = 1u64 << setup.order();
    let queue_allocation = match manager.allocate(setup.order(), None) {
        Ok(Some(allocation)) => allocation,
        _ => fail("store-dma-claim", 0),
    };
    let bounce_allocation = match manager.allocate(0, None) {
        Ok(Some(allocation)) => allocation,
        _ => fail("store-dma-claim", 1),
    };
    let queue_frames = queue_allocation.frame_count();
    let store_dma_frames = queue_frames + 1;
    if queue_frames != expected_frames || bounce_allocation.frame_count() != 1 {
        fail("store-dma-claim", queue_allocation.frame_count());
    }
    let store_buddy_after = match manager.audit() {
        Ok(accounting) => accounting.free_frames(),
        Err(_) => fail("store-audit", 1),
    };
    if store_buddy_before - store_buddy_after != store_dma_frames {
        fail("store-dma-claim", store_buddy_before - store_buddy_after);
    }
    let storage_dma = DeviceDma::new([queue_allocation, bounce_allocation]);
    let mut store_dev = match virtio_blk_init(
        setup,
        storage_dma.address(0),
        queue_frames,
        storage_dma.address(1),
        hhdm_offset,
    ) {
        Ok(dev) => dev,
        Err(detail) => fail("store-init", detail),
    };
    let mut store_queue = crate::storage::RequestQueue::new();
    let (mut store_state, store_valid_slots, store_corrupt_slots) =
        mount_store(&mut store_dev, &mut store_queue);
    // NV-08 node identity: generated at first boot (or
    // on an NV-07 v1 disk) from the TSC mixed with
    // discovered device/root facts, persisted in the
    // boot record, and preserved verbatim thereafter.
    // A torn identity append falls back to last-good
    // through the CRC slot scan above.
    // FIX-02 (ADR-108): identity generation and the boot
    // append happen only on a writable mount. Corrupt,
    // unsupported-version and read-only mounts enter
    // recovery: last-good (if any) is served, nothing is
    // written, and no new identity is minted.
    let node_id_generated = store_state.writable() && !store_state.has_node_id();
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
    if store_state.writable() {
        let boot_record = store_state.boot_record_with_identity(identity_seed);
        if !store_append(
            &mut store_dev,
            &mut store_queue,
            &mut store_state,
            boot_record,
        ) {
            fail("store-boot-append", boot_record.seq);
        }
    }
    serial::write_str("[RT-STORE-BASE] pci_device=");
    serial::write_dec_u64(store_dev.pci_device);
    serial::write_str(" io_base=");
    serial::write_hex_u64(u64::from(store_dev.io_base));
    for (key, value) in [
        (" capacity_sectors=", store_dev.capacity_sectors),
        (" queue_size=", u64::from(store_dev.queue_size)),
        (" dma_frames=", store_dma_frames),
        (" buddy_free_before=", store_buddy_before),
        (" buddy_free_after=", store_buddy_after),
        (" slots=", crate::storage::SLOT_COUNT as u64),
        (" valid_slots=", store_valid_slots),
        (" corrupt_slots=", store_corrupt_slots),
        (" boot_count=", store_state.record.boot_count),
        (" seq=", store_state.record.seq),
        (" note_len=", store_state.record.note_len as u64),
        (" note_at_boot=", u64::from(store_state.note_at_boot)),
    ] {
        serial::write_str(key);
        serial::write_dec_u64(value);
    }
    serial::write_str(" mount=");
    serial::write_str(store_state.mount_state.as_str());
    serial::write_str(" unsupported_slots=");
    serial::write_dec_u64(store_state.unsupported_slots);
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
    } else if store_state.writable() || store_state.has_node_id() {
        " generated=0 persisted=1\r\n"
    } else {
        // FIX-02 recovery: identity unknown, not persisted.
        " generated=0 persisted=0 recovery=1\r\n"
    });
    debugcon_write_str("[DEBUG] ZYROS_RUNTIME_NODE_ID\r\n");

    // NW-02 virtio-net (ADR-095): discover the legacy
    // NIC before claiming anything. Absence (or a
    // modern-only function) is a classed path, not a
    // failure: no frames are claimed, the frame pipe
    // reports absent, and the Node v0 demo still
    // passes. A present device claims its DMA frames
    // from Buddy with exact before/after audit,
    // then initializes the raw frame pipe. Only the demo
    // requires an ARP exchange with the slirp gateway.
    // Device initialization failures are fatal in all modes.
    let (net_buddy_before, _) = match manager.audit() {
        Ok(accounting) => (accounting.free_frames(), accounting.total_frames()),
        Err(_) => fail("net-audit", 0),
    };
    let mut network_dma = None;
    let mut net_dma_frames = 0;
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
            serial::write_str("[RT-NET-SELFTEST] result=absent tx=0 rx=0 arp_reply=0 drops=0\r\n");
            VirtioNet::absent()
        }
        Err(detail) => fail("net-bar", detail),
        Ok((net_pci_device, net_io_base)) => {
            let setup = match prepare_net(net_pci_device, net_io_base) {
                Ok(setup) => setup,
                Err(detail) => fail("net-prepare", detail),
            };
            let rx_queue = match manager.allocate(setup.rx_order(), None) {
                Ok(Some(allocation)) => allocation,
                _ => fail("net-dma-claim", 0),
            };
            let tx_queue = match manager.allocate(setup.tx_order(), None) {
                Ok(Some(allocation)) => allocation,
                _ => fail("net-dma-claim", 1),
            };
            let buffers = match manager.allocate(3, None) {
                Ok(Some(allocation)) => allocation,
                _ => fail("net-dma-claim", 2),
            };
            if rx_queue.frame_count() != 1u64 << setup.rx_order()
                || tx_queue.frame_count() != 1u64 << setup.tx_order()
                || buffers.frame_count() != crate::net::BUFFER_FRAMES
            {
                fail("net-dma-claim", buffers.frame_count());
            }
            let net_buddy_after = match manager.audit() {
                Ok(accounting) => accounting.free_frames(),
                Err(_) => fail("net-audit", 1),
            };
            net_dma_frames =
                rx_queue.frame_count() + tx_queue.frame_count() + buffers.frame_count();
            if net_buddy_before - net_buddy_after != net_dma_frames {
                fail("net-dma-claim", net_buddy_before - net_buddy_after);
            }
            let dma = DeviceDma::new([rx_queue, tx_queue, buffers]);
            let mut dev = match virtio_net_init(
                setup,
                dma.address(0),
                dma.address(1),
                dma.address(2),
                hhdm_offset,
            ) {
                Ok(dev) => dev,
                Err(detail) => fail("net-init", detail),
            };
            network_dma = Some(dma);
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
                (" dma_frames=", net_dma_frames),
                (" buddy_free_before=", net_buddy_before),
                (" buddy_free_after=", net_buddy_after),
            ] {
                serial::write_str(key);
                serial::write_dec_u64(value);
            }
            serial::write_str(
                if dev.link.source() == crate::net::LinkSource::ConfigStatus {
                    " features=mac+status retained=1\r\n"
                } else {
                    " features=mac retained=1\r\n"
                },
            );
            if cfg!(zyros_demo) {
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
            } else {
                serial::write_str("[RT-NET-SELFTEST] result=skipped reason=local-boot\r\n");
            }
            dev
        }
    };
    // NET-01 initial link state, recorded once in both
    // NIC classes; later transitions record in the
    // dispatcher poll with transitions>=1.
    serial::write_str("[RT-NET-LINK] state=");
    serial::write_str(if net_dev.link.up() { "up" } else { "down" });
    serial::write_str(" source=");
    serial::write_str(net_dev.link.source().as_str());
    serial::write_str(" transitions=0 tick=0\r\n");
    debugcon_write_str("[DEBUG] ZYROS_RUNTIME_NET_BASE\r\n");

    // One queue: validation workers 1-4 then init id 5, or
    // operational init alone as id 1, Ready before the
    // single arming.
    let mut table = um::UnifiedTable::for_scenario(validation);
    for _ in 0..workers {
        if table.create(um::EntityKind::KernelWorker).is_err() {
            fail("capacity", table.created() as u64);
        }
    }
    if table.create(um::EntityKind::UserProcess).is_err()
        || table.create(um::EntityKind::KernelWorker).is_ok()
        || !table.validate()
    {
        fail("capacity", workers + 1);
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
                // USR-01: entry ABI v1 at the ELF entry
                // point; rsp/rdi/rsi from first_entry.
                {
                    let mut frame = UserFrame::first_entry_preempt(1);
                    frame.rip = init_entry;
                    frame
                },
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
            supervisor: Supervisor::for_scenario(validation),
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
            echo_batch: EchoBatch::new(),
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
            contained_events: 0,
            quotas: QuotaTable::new(),
            perf_console_tick: 0,
            perf_console_dispatches: 0,
            perf_console_trace_bytes: 0,
            perf_spawn_frames: 0,
            perf_spawn_zero_bytes: 0,
            perf_spawn_zero_skipped_bytes: 0,
            perf_frames_freed: 0,
            perf_child_frames_live: 0,
            perf_child_frames_max: 0,
            io_tracker: crate::unified::IoTracker::new(),
            phase: crate::unified::PhaseTracker::new(),
            store: store_state,
            io: None,
            store_dev,
            store_queue,
            net_dev,
            net_recv_ptr: 0,
            net_recv_pid: 0,
            net_recv_deadline: 0,
            net_recv_park_tick: 0,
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
            validation,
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
    BSP.current.store(boot_tcb() as u64, Ordering::Relaxed);
    for id in 1..=workers {
        serial::write_str("[RT-LOAD] id=");
        serial::write_dec_u64(id);
        serial::write_str(" kind=kernel_worker stack=");
        serial::write_hex_u64(stack_base(id));
        serial::write_str(" guard=1 frames=4 heap_blocks=16\r\n");
    }
    serial::write_str("[RT-LOAD] id=");
    serial::write_dec_u64(workers + 1);
    serial::write_str(" kind=user_process pid=1 root=");
    serial::write_hex_u64(root);
    serial::write_str(" user_leaves=10 guard=1 frames=14 kernel_half_equal=1\r\n");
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
    // dispatch; spawn claims the child's proportional
    // Buddy frames (AD-07: 10 for a blob, tables + stack +
    // data + segment pages for an ELF, quota-bounded) and
    // builds a cloned root; reap returns exactly those.
    let mut child_allocations: [Option<[Option<_>; 24]>; 7] = [const { None }; 7];
    let mut child_frame_counts = [0u64; 7];
    let mut service = || {
        with_context(|context| {
            let Some(pending) = context.pending.take() else {
                return true;
            };
            match pending {
                Pending::Spawn {
                    image,
                    grants,
                    service,
                    auto,
                } => {
                    // REC-01: refusal answer for this
                    // spawn. Init-requested spawns answer
                    // -errno in init's rax; a kernel
                    // auto-respawn has no waiter, so a
                    // refusal marks the service Failed
                    // (operator svc start recovers) and
                    // init's frame is never touched.
                    macro_rules! refuse_spawn {
                        ($errno:expr) => {
                            if auto {
                                context.supervisor.note_auto_spawn_refused(
                                    service,
                                    exceptions::userpreempt::tick_cell(),
                                );
                                record_contained(
                                    context,
                                    "svc-auto-restart",
                                    crate::unified::RecoveryAction::RestartService,
                                    service,
                                );
                            } else {
                                context.user_frames[0].rax = (-$errno) as u64;
                            }
                        };
                    }
                    // NV-04/AD-07: ELF images validate before
                    // any frame claim; a malformed or
                    // over-quota image is a classed rejection
                    // for init (-EINVAL, or -ENOMEM for
                    // quota), never a boot failure, and
                    // claims no Buddy frames.
                    let elf = match image_elf_bytes(image) {
                        Some(bytes) => match parse_elf(bytes) {
                            Ok(parsed) => Some((bytes, parsed)),
                            Err(error) => {
                                context.elf_rejects += 1;
                                refuse_spawn!(error.errno());
                                serial::write_str("[RT-ELF-REJECT] image=");
                                serial::write_dec_u64(image);
                                serial::write_str(" class=");
                                serial::write_str(error.as_str());
                                serial::write_str(" errno=");
                                serial::write_dec_u64(error.errno() as u64);
                                serial::write_str(" frames=0\r\n");
                                return true;
                            }
                        },
                        None => None,
                    };
                    // AD-07 proportional allocation: tables +
                    // stack + data page + exactly the distinct
                    // segment pages (10 for a blob). The quota
                    // was enforced in parse_elf; re-check the
                    // claim here so no path can exceed it.
                    let frames_needed = match &elf {
                        Some((_, parsed)) => parsed.child_frames(),
                        None => BLOB_CHILD_FRAMES,
                    };
                    if frames_needed > PROCESS_FRAME_QUOTA {
                        return false;
                    }
                    // PERF-11 (ADR-105): per-service frame
                    // quota, checked on the exact claim
                    // before any frame is claimed. Refusal
                    // is classed `-ENOMEM`, claims nothing,
                    // and init survives.
                    if service != 0
                        && context
                            .supervisor
                            .check_frame_quota(service, frames_needed)
                            .is_err()
                    {
                        context.supervisor.note_reject();
                        refuse_spawn!(ENOMEM);
                        serial::write_str("[RT-SVC-REJECT] svc=");
                        serial::write_dec_u64(service);
                        serial::write_str(" name=");
                        serial::write_str(
                            Supervisor::def(service).map_or("unknown", |def| def.name),
                        );
                        serial::write_str(" class=quota errno=");
                        serial::write_dec_u64(ENOMEM as u64);
                        serial::write_str(" frames=0\r\n");
                        return true;
                    }
                    let buddy_before = match manager.audit() {
                        Ok(accounting) => accounting.free_frames(),
                        Err(_) => return false,
                    };
                    // FIX-03 (ADR-108): transactional claim.
                    // Genuine memory exhaustion refuses the
                    // spawn `-ENOMEM` with every claimed
                    // frame rolled back; other services and
                    // init keep running. The pid is
                    // committed only after the full claim.
                    // Accounting mirrors
                    // `process::simulate_spawn_claim`.
                    if buddy_before < frames_needed {
                        refuse_spawn!(ENOMEM);
                        serial::write_str("[RT-SPAWN-REJECT] image=");
                        serial::write_dec_u64(image);
                        serial::write_str(" class=enomem errno=");
                        serial::write_dec_u64(ENOMEM as u64);
                        serial::write_str(" needed=");
                        serial::write_dec_u64(frames_needed);
                        serial::write_str(" claimed=0 rolled_back=0 buddy_free=");
                        serial::write_dec_u64(buddy_before);
                        serial::write_str("\r\n");
                        return true;
                    }
                    let mut allocations: [Option<_>; 24] = [const { None }; 24];
                    let mut frames = [0u64; 24];
                    for index in 0..frames_needed as usize {
                        let allocation = match manager.allocate(0, None) {
                            Ok(Some(allocation)) => allocation,
                            _ => {
                                // Roll back every frame claimed
                                // so far; a free failure here
                                // is an allocator invariant
                                // break, not exhaustion.
                                for claimed in allocations.iter_mut().take(index) {
                                    if let Some(allocation) = claimed.take() {
                                        if manager.free(allocation).is_err() {
                                            return false;
                                        }
                                    }
                                }
                                refuse_spawn!(ENOMEM);
                                serial::write_str("[RT-SPAWN-REJECT] image=");
                                serial::write_dec_u64(image);
                                serial::write_str(" class=enomem errno=");
                                serial::write_dec_u64(ENOMEM as u64);
                                serial::write_str(" needed=");
                                serial::write_dec_u64(frames_needed);
                                serial::write_str(" claimed=");
                                serial::write_dec_u64(index as u64);
                                serial::write_str(" rolled_back=");
                                serial::write_dec_u64(index as u64);
                                serial::write_str(" buddy_free=");
                                serial::write_dec_u64(buddy_before);
                                serial::write_str("\r\n");
                                return true;
                            }
                        };
                        if allocation.frame_count() != 1
                            || allocation.physical_start() % PAGE_BYTES != 0
                        {
                            return false;
                        }
                        frames[index] = allocation.physical_start();
                        allocations[index] = Some(allocation);
                        // PERF-08 (ADR-104): no pre-zero here.
                        // Frames a later write overwrites in
                        // full (root clone, stack fill,
                        // exact-cover ELF page) never need it;
                        // the rest are zeroed once the leaf
                        // plan below names them.
                    }
                    let (pid, slot) = match context.spawn.commit_spawn(1, image, grants) {
                        Ok(pair) => pair,
                        Err(error) => {
                            // FIX-03: commit refused after the
                            // claim; roll every frame back
                            // and refuse classed, never halt.
                            for claimed in allocations.iter_mut() {
                                if let Some(allocation) = claimed.take() {
                                    if manager.free(allocation).is_err() {
                                        return false;
                                    }
                                }
                            }
                            let errno = match error {
                                crate::process::SpawnError::Again => EAGAIN,
                                crate::process::SpawnError::NoEnt => ENOENT,
                                crate::process::SpawnError::InvalidGrant => EINVAL,
                                crate::process::SpawnError::ReceiverBusy => EBUSY,
                                _ => EINVAL,
                            };
                            if errno == EAGAIN {
                                context.spawn_eagain += 1;
                            }
                            refuse_spawn!(errno);
                            serial::write_str("[RT-SPAWN-REJECT] image=");
                            serial::write_dec_u64(image);
                            serial::write_str(" class=commit errno=");
                            serial::write_dec_u64(errno as u64);
                            serial::write_str(" needed=");
                            serial::write_dec_u64(frames_needed);
                            serial::write_str(" claimed=");
                            serial::write_dec_u64(frames_needed);
                            serial::write_str(" rolled_back=");
                            serial::write_dec_u64(frames_needed);
                            serial::write_str(" buddy_free=");
                            serial::write_dec_u64(buddy_before);
                            serial::write_str("\r\n");
                            return true;
                        }
                    };
                    if slot == 0 || slot > 7 {
                        return false;
                    }
                    let [croot, cpdpt, cpd, cpt] = [frames[0], frames[1], frames[2], frames[3]];
                    // Leaf plan: (VA, frame, PTE flags). Blob
                    // children keep the code/data/stack shape;
                    // ELF children map exactly their segment
                    // pages (W^X per segment), the data page
                    // when no segment covers it, and the stack.
                    let mut leaves = [(0u64, 0u64, 0u64); 20];
                    let mut leaf_count = 0usize;
                    let mut next_frame = 4usize;
                    let mut data_frame = 0u64;
                    let mut stack_frames = [0u64; 4];
                    if let Some((_, parsed)) = &elf {
                        // PERF-08: one-pass page plan instead
                        // of rescanning per page via page_at.
                        for (page, flags) in parsed.page_plan()[..parsed.page_count() as usize]
                            .iter()
                            .copied()
                        {
                            let pte = if flags & 0x1 != 0 {
                                0x5
                            } else if flags & 0x2 != 0 {
                                0x7 | NX
                            } else {
                                0x5 | NX
                            };
                            leaves[leaf_count] = (page, frames[next_frame], pte);
                            if page == DATA_VA {
                                data_frame = frames[next_frame];
                            }
                            leaf_count += 1;
                            next_frame += 1;
                        }
                        if data_frame == 0 {
                            data_frame = frames[next_frame];
                            leaves[leaf_count] = (DATA_VA, data_frame, 0x7 | NX);
                            leaf_count += 1;
                            next_frame += 1;
                        }
                    } else {
                        leaves[leaf_count] = (CODE_VA, frames[next_frame], 0x5);
                        leaf_count += 1;
                        next_frame += 1;
                        data_frame = frames[next_frame];
                        leaves[leaf_count] = (DATA_VA, data_frame, 0x7 | NX);
                        leaf_count += 1;
                        next_frame += 1;
                    }
                    for page in 0..4usize {
                        stack_frames[page] = frames[next_frame];
                        leaves[leaf_count] = (
                            STACK_BASE + page as u64 * PAGE_BYTES,
                            stack_frames[page],
                            0x7 | NX,
                        );
                        leaf_count += 1;
                        next_frame += 1;
                    }
                    if next_frame as u64 != frames_needed {
                        return false;
                    }
                    // PERF-08 zeroing, exact set only: the
                    // three lower tables (few entries written
                    // below), the data page and partial
                    // segment/blob pages (bss/edges). Skipped:
                    // root (all 512 entries written below),
                    // stack (STACK_FILL overwrites), and
                    // exact-cover ELF pages (segment copy
                    // overwrites). No frame reaches the child
                    // with stale bytes: every byte is either
                    // zeroed here or written before first run.
                    let mut zeroed_frames = 0u64;
                    let mut zero_frame = |physical: u64| {
                        zeroed_frames += 1;
                        // SAFETY: exclusively claimed frame, HHDM.
                        unsafe {
                            core::ptr::write_bytes(
                                (hhdm_offset + physical) as *mut u8,
                                0,
                                PAGE_BYTES as usize,
                            );
                        }
                    };
                    zero_frame(cpdpt);
                    zero_frame(cpd);
                    zero_frame(cpt);
                    for (va, physical, _) in leaves[..leaf_count].iter().copied() {
                        let stack_page = (STACK_BASE..STACK_TOP).contains(&va);
                        let exact_cover = match &elf {
                            Some((_, parsed)) => parsed.page_fully_file_backed(va),
                            None => false,
                        };
                        if !stack_page && !exact_cover {
                            zero_frame(physical);
                        }
                    }
                    context.perf_spawn_frames += frames_needed;
                    context.perf_spawn_zero_bytes += zeroed_frames * PAGE_BYTES;
                    context.perf_spawn_zero_skipped_bytes +=
                        (frames_needed - zeroed_frames) * PAGE_BYTES;
                    context.perf_child_frames_live += frames_needed;
                    if context.perf_child_frames_live > context.perf_child_frames_max {
                        context.perf_child_frames_max = context.perf_child_frames_live;
                    }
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
                    hhdm_write_u64(hhdm_offset, cpt, 2 * 8, 1 << 9);
                    for (va, physical, flags) in leaves[..leaf_count].iter().copied() {
                        let index = (va - WINDOW_BASE) / PAGE_BYTES;
                        if index >= 512 {
                            return false;
                        }
                        hhdm_write_u64(hhdm_offset, cpt, index * 8, physical | flags);
                    }
                    if let Some((bytes, parsed)) = &elf {
                        // Segment copy page by page into the
                        // claimed frames (partial pages zeroed
                        // above, so the memsz tail is bss;
                        // exact-cover pages fully overwritten).
                        // Placement
                        // and quota were validated by parse_elf.
                        for segment in parsed.segments.iter().filter_map(|s| *s) {
                            let mut done = 0u64;
                            while done < segment.filesz {
                                let va = segment.vaddr + done;
                                let page = va & !0xfff;
                                let offset = va - page;
                                let chunk =
                                    core::cmp::min(PAGE_BYTES - offset, segment.filesz - done);
                                let Some((_, frame, _)) = leaves[..leaf_count]
                                    .iter()
                                    .copied()
                                    .find(|(leaf_va, _, _)| *leaf_va == page)
                                else {
                                    return false;
                                };
                                // SAFETY: claimed frame via HHDM;
                                // source is the embedded image.
                                unsafe {
                                    core::ptr::copy_nonoverlapping(
                                        bytes.as_ptr().add((segment.offset + done) as usize),
                                        (hhdm_offset + frame + offset) as *mut u8,
                                        chunk as usize,
                                    );
                                }
                                done += chunk;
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
                                (hhdm_offset + leaves[0].1) as *mut u8,
                                blob_len,
                            );
                        }
                        for physical in stack_frames {
                            core::ptr::write_bytes(
                                (hhdm_offset + physical) as *mut u8,
                                STACK_FILL,
                                PAGE_BYTES as usize,
                            );
                        }
                    }
                    hhdm_write_u64(hhdm_offset, data_frame, 0, process_magic(pid));
                    hhdm_write_u64(hhdm_offset, data_frame, 8, pid);
                    hhdm_write_u64(hhdm_offset, stack_frames[0], 0, CANARY);
                    for (va, physical, flags) in leaves[..leaf_count].iter().copied() {
                        match walk_leaf(hhdm_offset, croot, va) {
                            Some(entry) if entry == physical | flags => {}
                            _ => return false,
                        }
                    }
                    if walk_leaf(hhdm_offset, croot, GUARD_VA).is_some() {
                        return false;
                    }
                    let entity = match context.table.create(um::EntityKind::UserProcess) {
                        Ok(entity) => entity,
                        Err(_) => return false,
                    };
                    if entity != context.table.workers() + 1 + slot as u64 {
                        return false;
                    }
                    child_allocations[slot - 1] = Some(allocations);
                    child_frame_counts[slot - 1] = frames_needed;

                    context.slot_pid[slot] = pid;
                    context.ipc.claim_receivers(pid, grants);
                    context.user_roots[slot] = croot;
                    context.user_frames[slot] = UserFrame::first_entry_preempt(pid);
                    if let Some((_, parsed)) = &elf {
                        // ELF entry ABI v1: rip = e_entry, the
                        // rest of first_entry_preempt (rsp, rdi
                        // pid, rsi magic) is unchanged.
                        context.user_frames[slot].rip = parsed.entry;
                        context.elf_loads += 1;
                    }
                    if !auto {
                        context.user_frames[0].rax = pid;
                    }
                    context.spawn_ok += 1;
                    let buddy_after = match manager.audit() {
                        Ok(accounting) => accounting.free_frames(),
                        Err(_) => return false,
                    };
                    if buddy_before - buddy_after != frames_needed {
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
                    serial::write_str(" frames=");
                    serial::write_dec_u64(frames_needed);
                    serial::write_str(" buddy_free_before=");
                    serial::write_dec_u64(buddy_before);
                    serial::write_str(" buddy_free_after=");
                    serial::write_dec_u64(buddy_after);
                    serial::write_str("\r\n");
                    if service != 0 {
                        // NV-05: commit the supervised start now
                        // that the child pid exists; policy,
                        // budget and backoff were checked at the
                        // spawn syscall before any frame claim.
                        let now = exceptions::userpreempt::tick_cell();
                        let restarts = match context.supervisor.commit_start(service, pid, now) {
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
                        // SVC-01: exponential-backoff cap and
                        // graceful-stop deadline for this
                        // service (append-only record fields).
                        serial::write_str(" max_backoff_ticks=");
                        serial::write_dec_u64(def.max_backoff_ticks);
                        serial::write_str(" stop_timeout_ticks=");
                        serial::write_dec_u64(def.stop_timeout_ticks);
                        serial::write_str("\r\n");
                    }
                    if let Some((bytes, parsed)) = &elf {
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
                        serial::write_str(" pages=");
                        serial::write_dec_u64(parsed.page_count());
                        serial::write_str(" frames=");
                        serial::write_dec_u64(frames_needed);
                        serial::write_str("\r\n");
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
                    let child_root = context.user_roots[slot];
                    if activation::observed_cr3() == child_root {
                        // SAFETY: production root retained, IF
                        // clear, tick may be live but no entity is
                        // Running in the dispatcher.
                        unsafe { activation::load_cr3_sustained(production_root) };
                        context.actual_cr3_loads += 1;
                        context.reap_cr3_loads += 1;
                        context.table.note_reap_root_load();
                    }
                    let Some(allocations) = child_allocations[slot - 1].take() else {
                        return false;
                    };
                    let frames_freed = child_frame_counts[slot - 1];
                    if frames_freed == 0 || frames_freed > PROCESS_FRAME_QUOTA {
                        return false;
                    }
                    child_frame_counts[slot - 1] = 0;
                    context.perf_frames_freed += frames_freed;
                    context.perf_child_frames_live =
                        context.perf_child_frames_live.saturating_sub(frames_freed);
                    for allocation in allocations.into_iter().take(frames_freed as usize) {
                        let Some(allocation) = allocation else {
                            return false;
                        };
                        if manager.free(allocation).is_err() {
                            return false;
                        }
                    }
                    let entity = context.table.workers() + 1 + slot as u64;
                    if context.table.remove_exited(entity).is_err() {
                        return false;
                    }

                    context.slot_pid[slot] = 0;
                    context.user_roots[slot] = 0;
                    let buddy_after = match manager.audit() {
                        Ok(accounting) => accounting.free_frames(),
                        Err(_) => return false,
                    };
                    if buddy_after - buddy_before != frames_freed {
                        return false;
                    }
                    serial::write_str("[RT-REAP] pid=");
                    serial::write_dec_u64(pid);
                    serial::write_str(" parent=1 status=");
                    serial::write_dec_u64(status);
                    serial::write_str(" slot=");
                    serial::write_dec_u64(slot as u64);
                    serial::write_str(" frames=");
                    serial::write_dec_u64(frames_freed);
                    serial::write_str(" buddy_free_before=");
                    serial::write_dec_u64(buddy_before);
                    serial::write_str(" buddy_free_after=");
                    serial::write_dec_u64(buddy_after);
                    serial::write_str("\r\n");
                    true
                }
            }
        })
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
        with_context(|c| c.actual_cr3_loads += 1);
        with_context(|c| c.setup_loads += 1);
    }
    if activation::observed_cr3() != production_root || activation::interrupts_enabled() {
        fail("restore", activation::observed_cr3());
    }

    // --- Exact outcome audit ---------------------------------
    let ticks = exceptions::userpreempt::tick_cell();
    let terminal = with_context(|c| c.terminal);
    with_context(|context| {
        let table = &context.table;
        let workers_exact = (1..=context.table.workers()).all(|id| {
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
            && (!context.validation || ticks < um::TICK_CAP)
            && ticks
                == table.kernel_worker_ticks()
                    + table.user_quantum_ticks()
                    + table.user_preempt_ticks()
                    + table.idle_ticks()
            && table.dispatcher_ticks() == 0
            && table.irq_ticks() == 0
            && table.user_preempt_ticks() == table.user_preemptions_total()
            && context.worker_heap_allocs == context.table.workers() * um::PROD_WORKER_HEAP_BLOCKS
            && context.worker_heap_frees == context.table.workers() * um::PROD_WORKER_HEAP_BLOCKS
            && context.lock.depth() == 0
            && context.lock.acquisitions() == context.lock.releases()
            && context.lock.max_depth() == u32::from(context.table.workers() > 0)
            && context.actual_cr3_loads
                == table.cr3_loads()
                    + table.idle_cr3_loads()
                    + context.setup_loads
                    + context.reap_cr3_loads
            && context.setup_loads <= 1
            && context.io.is_none()
            && context.pending.is_none()
            && context.spawn.live_or_zombie() == 1;
        if !common {
            fail("accounting-common", table.dispatches());
        }
        match terminal {
            0 => {
                if !table.closed_runtime(ticks, context.validation)
                    || !context.supervisor.quiescent()
                    || !context.ipc.all_queues_empty()
                    || context.waiting_for != 0
                    || context.kill_pending != 0
                    || context.opcmd_ptr != 0
                    || context.net_recv_pid != 0
                    || context.store_queue.submitted()
                        != context.store_queue.completed() + context.store_queue.abandoned()
                    || context.store_queue.refused() != 0
                    || !context.store_queue.is_empty()
                    || !context.store_dev.present()
                    || (context.store.writable() && context.store.record.node_id == 0)
                    || context.ram_frames == 0
                    || context.operator.power().is_none()
                    || context.spawn.spawned() != context.spawn.reaped()
                {
                    fail("runtime-invariant", table.dispatches());
                }
                #[cfg(zyros_demo)]
                demo::verify(context, ticks);
            }
            1 if context.init_faults == 1 => {}
            2 => {}
            _ => fail("terminal", terminal),
        }
    });
    let mut max_watermark = 0u64;
    // Operationally there are no worker stacks: watermark and
    // headroom report 0, never a fabricated stack geometry.
    let mut min_headroom = if workers > 0 { STACK_BYTES as u64 } else { 0 };
    let mut work_total = 0u64;
    for id in 1..=workers {
        let tcb = worker_tcb(id);
        // SAFETY: exited worker TCB, not running, IF clear.
        unsafe {
            if !(*tcb).canary_intact()
                || (*tcb).pattern_errors != 0
                || (*tcb).work_count != um::PROD_WORKER_WORK_UNITS
                || (*tcb).result != (id << 32) | um::PROD_WORKER_WORK_UNITS
                || (*tcb).preempt_count != with_context(|c| c.table.entity_preemptions(id))
                || (*tcb).run_count != with_context(|c| c.table.entity_dispatches(id))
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
    // PERF-02: the yield/error-mask/spin/sleep data slots
    // are validation script evidence. Operational init
    // never runs that script, so only identity and the
    // stack canary are audited there.
    if terminal == 0
        && (hhdm_read_u64(hhdm_offset, data, 0) != process_magic(1)
            || hhdm_read_u64(hhdm_offset, data, 8) != 1
            || hhdm_read_u64(hhdm_offset, stack0, 0) != CANARY
            || (validation
                && (hhdm_read_u64(hhdm_offset, data, 16) != 1
                    || error_mask != 0x3
                    || spin != COMPUTE_ITERS
                    || hhdm_read_u64(hhdm_offset, data, 40) != 32)))
    {
        fail("init-evidence", error_mask);
    }
    // SAFETY: entry stack exclusively owned; read-only.
    let entry_canary = unsafe { core::ptr::read_volatile(entry_stack_base as *const u64) };
    let mut entry_watermark = 0u64;
    for offset in (8..ENTRY_STACK_BYTES).step_by(8) {
        // SAFETY: inside the entry stack range.
        let word =
            unsafe { core::ptr::read_volatile((entry_stack_base + offset as u64) as *const u64) };
        if word != u64::from_ne_bytes([ENTRY_FILL; 8]) {
            entry_watermark = ENTRY_STACK_BYTES as u64 - offset as u64;
            break;
        }
    }
    if entry_canary != CANARY || entry_watermark == 0 || entry_watermark >= ENTRY_STACK_BYTES as u64
    {
        fail("entry-stack", entry_watermark);
    }
    let heap_accounting = with_heap(|h| h.accounting());
    if heap_accounting.live_blocks != 0
        || heap_accounting.live_bytes != 0
        || heap_accounting.allocations != workers * um::PROD_WORKER_HEAP_BLOCKS
        || heap_accounting.frees != workers * um::PROD_WORKER_HEAP_BLOCKS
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
    storage_dma.retain_until_reset();
    if let Some(dma) = network_dma {
        dma.retain_until_reset();
    }

    with_context(|context| {
        let table = &context.table;
        let mut preempts = [0u64; um::MAX_ENTITIES];
        for (index, slot) in preempts.iter_mut().enumerate() {
            *slot = table.entity_preemptions(index as u64 + 1);
        }
        let init_id = table.init_entity();
        let initial = (workers + 1) as usize;
        um::ProdSnapshot {
            workers,
            validation,
            terminal,
            dispatches: table.dispatches(),
            switches: 2 * table.dispatches(),
            preemptions: table.preemptions(),
            deferred_preemptions: table.deferred_preemptions(),
            preempts,
            preempt_min: preempts[..initial].iter().copied().min().unwrap_or(0),
            preempt_max: preempts[..initial].iter().copied().max().unwrap_or(0),
            worker_preempt_min: preempts[..workers as usize]
                .iter()
                .copied()
                .min()
                .unwrap_or(0),
            yields: table.yields(),
            sleeps: table.sleeps_total(),
            wakes: table.wakes_total(),
            sleep_switches: table.sleep_switches(),
            wake_sequence: table.wake_sequence(),
            sleep_requested: table.sleep_requested_total(),
            sleep_observed: table.sleep_observed_total(),
            // Validation slack is the workers'; operational
            // slack is init's (the only initial entity).
            sleep_min_slack: if table.sleeps_total() == 0 {
                0
            } else {
                (1..=workers.max(1))
                    .map(|id| table.entity_sleep_slack_min(id))
                    .min()
                    .unwrap_or(0)
            },
            sleep_max_slack: (1..=workers.max(1))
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
            init_exit_code: table.entity_exit_code(init_id),
            init_faults: context.init_faults,
            init_dispatches: table.entity_dispatches(init_id),
            init_syscalls: context.init_syscalls,
            init_yields: table.entity_yields(init_id),
            init_sleeps: table.entity_sleeps(init_id),
            init_wakes: table.entity_wakes(init_id),
            init_sleep_observed: table.entity_sleep_observed(init_id),
            init_sleep_slack_max: table.entity_sleep_slack_max(init_id),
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
            child_preemptions: table.user_preemptions_total() - table.entity_preemptions(init_id),
            cr3_user_user_loads: table.user_user_loads(),
            buddy_child_frames: 10,
            ipc_blocks: table.ipc_switches(),
            net_blocks: table.net_switches(),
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
            store_dma_frames,
            store_requests: context.store_queue.submitted(),
            store_io_failures: context.store.io_failures,
            node_id: context.store.record.node_id,
            node_health_queries: context.node_health_queries,
            net_present: u64::from(context.net_dev.present()),
            net_tx_frames: context.net_dev.tx_frames,
            net_rx_frames: context.net_dev.rx_frames,
            net_drops: context.net_dev.drops,
            net_eperm: context.net_dev.send_eperm
                + context.net_dev.recv_eperm
                + context.net_dev.mac_eperm,
            net_status_queries: context.net_dev.status_queries,
            net_mac_queries: context.net_dev.mac_queries,
            net_dma_frames,
            perf_console_tick: context.perf_console_tick,
            perf_console_dispatches: context.perf_console_dispatches,
            perf_console_trace_bytes: context.perf_console_trace_bytes,
            perf_trace_bytes: serial::bytes_written(),
            perf_echo_batches: context.echo_batch.batches(),
            perf_echo_bytes: context.echo_batch.bytes(),
            perf_ipc_coalesced: context.ipc.wake_coalesced(),
            perf_wake_scan_skips: context.table.wake_scan_skips(),
            perf_spawn_frames: context.perf_spawn_frames,
            perf_spawn_zero_bytes: context.perf_spawn_zero_bytes,
            perf_spawn_zero_skipped_bytes: context.perf_spawn_zero_skipped_bytes,
            perf_frames_freed: context.perf_frames_freed,
            perf_child_frames_max: context.perf_child_frames_max,
            perf_net_rx_polls: context.net_dev.rx_polls,
            perf_net_rx_harvested: context.net_dev.rx_harvested,
            perf_net_rx_batches: context.net_dev.rx_batches,
            perf_net_rx_held_max: context.net_dev.rx_held_max,
            perf_net_rx_isr_reads: context.net_dev.rx_isr_reads,
            perf_net_rx_notifies: context.net_dev.rx_notifies,
            perf_tx_reap_skips: context.net_dev.tx_reap_skips,
            quota_cpu_ticks: context.quotas.cpu_ticks_total(),
            quota_cpu_throttled_skips: context.quotas.cpu_throttled_skips(),
            quota_cpu_throttle_idles: context.quotas.cpu_throttle_idles(),
            quota_ipc_rejects: context.ipc.quota_rejects(),
            quota_storage_rejects: context.quotas.storage_rejects(),
            quota_net_tx_rejects: context.quotas.net_tx_rejects(),
            quota_net_rx_drops: context.quotas.net_rx_drops(),
            quota_child_rejects: context.quotas.child_rejects(),
            quota_log_drops: context.quotas.console_log_drops() + serial::log_quota_drops(),
            net_rx_ring_drops: context.net_dev.rx_ring_drops(),
            net_rx_queued: net_rx_queued_len(&context.net_dev) as u64,
            net_tx_full_drops: context.net_dev.tx_full_drops,
            net_tx_link_drops: context.net_dev.tx_link_drops,
            net_link_up: u64::from(context.net_dev.link.up()),
            net_link_transitions: context.net_dev.link.transitions(),
            io_timeouts: context.io_tracker.timeouts(),
            io_last_success_tick: context.io_tracker.last_success_any_tick(),
            phase_tick: [
                context.phase.tick(crate::unified::Phase::ConsoleReady),
                context.phase.tick(crate::unified::Phase::NetFirstRx),
                context
                    .phase
                    .tick(crate::unified::Phase::StoreWriteComplete),
                context.phase.tick(crate::unified::Phase::ShutdownRequest),
            ],
            phase_duration: [
                context.phase.duration(crate::unified::Phase::ConsoleReady),
                context.phase.duration(crate::unified::Phase::NetFirstRx),
                context
                    .phase
                    .duration(crate::unified::Phase::StoreWriteComplete),
                context
                    .phase
                    .duration(crate::unified::Phase::ShutdownRequest),
            ],
            phase_over_budget: [
                u64::from(
                    context
                        .phase
                        .over_budget(crate::unified::Phase::ConsoleReady),
                ),
                u64::from(context.phase.over_budget(crate::unified::Phase::NetFirstRx)),
                u64::from(
                    context
                        .phase
                        .over_budget(crate::unified::Phase::StoreWriteComplete),
                ),
                u64::from(
                    context
                        .phase
                        .over_budget(crate::unified::Phase::ShutdownRequest),
                ),
            ],
            net_wait_ticks: context.phase.net_wait_ticks(),
        }
    })
}

/// AD-05/06 progress watchdog check (operational normal boot
/// only; `#[inline(never)]` keeps the validation dispatch
/// loop free of watchdog code against its bounded tick cap).
#[cfg(zyros_runtime)]
#[inline(never)]
fn progress_watchdog_check(watchdog: &mut crate::runtime::OperationalWatchdog) {
    // Progress = dispatches. Legitimate external idle
    // is exactly: init parked in opcmd for an operator
    // line, console service alive with an empty output
    // queue, nothing runnable, no pending spawn/reap,
    // store I/O, kill or net-frame wait. That state may
    // last indefinitely (long sti;hlt idle, late
    // command); any other no-progress window is a
    // wedge and fails classed.
    // PERF-04: dispatch progress must not mask a stalled
    // storage request or a wedged heartbeat service.
    // `io::service` already checked the I/O deadline this
    // pass; this is the backstop consult, plus the
    // per-service stall check (heartbeat services only;
    // netsvc/console block legitimately on net/IPC).
    with_context(io::check_overdue);
    let now = exceptions::userpreempt::tick_cell();
    if let Some(svc) = with_context(|c| {
        c.supervisor
            .stalled(now, crate::runtime::PROGRESS_WINDOW_TICKS)
    }) {
        let last_progress = with_context(|c| c.supervisor.last_progress_tick(svc).unwrap_or(0));
        serial::write_str("[RT-SVC-STALLED] svc=");
        serial::write_dec_u64(svc);
        serial::write_str(" name=");
        serial::write_str(Supervisor::def(svc).map_or("unknown", |def| def.name));
        serial::write_str(" age_ticks=");
        serial::write_dec_u64(now.saturating_sub(last_progress));
        serial::write_str(" window=");
        // The deadline that fired is the service's own
        // heartbeat window when it has one (SVC-01
        // oksvc: four heartbeat periods).
        serial::write_dec_u64(
            Supervisor::def(svc)
                .map(|def| def.heartbeat_window_ticks)
                .filter(|window| *window > 0)
                .unwrap_or(crate::runtime::PROGRESS_WINDOW_TICKS),
        );
        serial::write_str(" retained=0 action=restart\r\n");
        // REC-01 (ADR-115): a stalled heartbeat service
        // is contained, not a node halt. Kill it
        // classed heartbeat-missing; the supervisor
        // policy/budget/backoff decision arms kernel
        // auto-restart (or Failed, node up), and the
        // dispatcher reaps/respawns without init.
        with_context(|c| {
            if let Some(pid) = c.supervisor.note_stall(svc) {
                record_contained(
                    c,
                    "svc-stalled",
                    crate::unified::RecoveryAction::RestartService,
                    svc,
                );
                terminate_child(c, pid, Termination::Stall);
            }
        });
    }
    let (progress, external_idle) = with_context(|c| {
        (
            c.table.dispatches(),
            c.opcmd_ptr != 0
                && c.table.queue_len() == 0
                && c.pending.is_none()
                && c.io.is_none()
                && c.kill_pending == 0
                && c.net_recv_pid == 0
                && c.ipc.receiver_live(CHAN_CONSOLE_OUT)
                && c.ipc.queue_len(CHAN_CONSOLE_OUT) == 0,
        )
    });
    if !watchdog.observe(
        exceptions::userpreempt::tick_cell(),
        progress,
        external_idle,
    ) {
        serial::write_str("[RT-RESULT] terminal=watchdog ticks=");
        serial::write_dec_u64(exceptions::userpreempt::tick_cell());
        serial::write_str(" watchdog=progress window=8192 class=no-progress retained=1\r\n");
        fail("progress-watchdog", exceptions::userpreempt::tick_cell());
    }
}
