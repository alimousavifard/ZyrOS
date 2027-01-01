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
        /// USR-03: descriptor uid for the child
        /// (inherited, spawn-as target, or root for
        /// legacy/supervised/auto spawns).
        uid: u16,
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
    #[cfg(zyros_keyboard)]
    keyboard: crate::drivers::ps2::Keyboard,
    console_polls: u64,
    console_line_len: u64,
    console_lines: u64,
    ack_received: bool,
    /// USR-04 (ADR-158): next console line is a
    /// password: echo and checksum logging are
    /// suppressed and the line is delivered as
    /// operator code 78 (secret line).
    secret_next_line: bool,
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
    /// STO-07: boot-time install plan + journal state.
    /// Execution only via the consent command; the
    /// general store stays refused on partitioned disks.
    install_plan: Option<crate::install::Plan>,
    install_state: crate::install::FormatState,
    install_attempts: u64,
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
/// STO-07 stack-headroom fix: the install-plan builder
/// (128-entry range array) and the in-flight journal
/// sector live in this registered static workspace,
/// never on the bootstrap stack or inside the
/// by-value-constructed dispatcher context. Serialized
/// by the same single-BSP discipline as CONTEXT: the
/// builder is used once at mount, the sector only by
/// the single outstanding install-format operation.
struct InstallWorkspace {
    builder: crate::install::PlanBuilder,
    sector: [u8; crate::storage::SECTOR_BYTES],
    /// Expected readback header, compared against
    /// `sector` without a stack temporary.
    expected: [u8; crate::storage::SECTOR_BYTES],
    /// STO-08 store region: legacy 0..16, or the
    /// formatted data partition store region.
    store_base_lba: u64,
    store_end_lba: u64,
    /// STO-18: mounted slot capacity for sink bounds.
    store_capacity: u32,
    /// STO-08 mount scan, off the bootstrap stack.
    scan: crate::storage::MountScan,
    /// STO-12/14 discovered plan (AHCI first, then
    /// NVMe), staged here so the production frame
    /// does not grow by a by-value `Plan`
    /// (bootstrap-stack gate).
    readonly_plan: Option<crate::install::Plan>,
    /// STO-15/16: live AHCI or NVMe session retained
    /// when its plan is installed (consent format
    /// and/or mounted store); `None` otherwise. One
    /// slot enforces the virtio > AHCI > NVMe
    /// priority. Off the bootstrap stack and outside
    /// the by-value dispatcher context.
    session: Option<RetainedSession>,
    /// STO-15/16: the mounted store is backed by the
    /// retained session above, not virtio-blk.
    session_store: bool,
    /// STO-15/16: one session operation submitted
    /// through the io state machine, executed
    /// synchronously at poll (payload in `sector`).
    session_pending: Option<SessionPending>,
    /// STO-17 (ADR-150): backup-GPT repair facts per
    /// source slot (0 virtio, 1 AHCI, 2 NVMe), staged
    /// at discovery so the dispatcher context does not
    /// grow. Bound to the installed plan by identity
    /// and source flags before any repair write.
    repair: [Option<RepairInfo>; 3],
    /// STO-17: repair facts from the most recent
    /// `finish_install_plan`, moved into the caller's
    /// source slot immediately after.
    repair_pending: Option<RepairInfo>,
    /// STO-19: validated multi-sector object chunk
    /// cache, fed during mount scans. Static workspace
    /// only: 8 x 480 payload bytes never sit on the
    /// bootstrap stack or in the dispatcher context.
    big_cache: crate::storage::BigObjectCache,
}

/// STO-17: validated backup header plus the plan
/// identity it was discovered under.
#[derive(Clone, Copy)]
struct RepairInfo {
    identity: u64,
    backup: crate::gpt::Header,
}

/// STO-15/16: retained consent/mount session.
enum RetainedSession {
    Ahci(crate::drivers::ahci::Session),
    Nvme(crate::drivers::nvme::Session),
}

impl RetainedSession {
    fn arm_write_window(&mut self, first: u64, end: u64) {
        match self {
            Self::Ahci(session) => session.arm_write_window(first, end),
            Self::Nvme(session) => session.arm_write_window(first, end),
        }
    }
}

/// STO-15/16: pending session io operation (see
/// `InstallWorkspace::session_pending`).
#[derive(Clone, Copy)]
enum SessionPending {
    Write { lba: u64 },
    Flush,
    Read { lba: u64 },
}
static INSTALL_WORKSPACE: SyncCell<InstallWorkspace> =
    SyncCell(UnsafeCell::new(InstallWorkspace {
        builder: crate::install::PlanBuilder::EMPTY,
        sector: [0; crate::storage::SECTOR_BYTES],
        expected: [0; crate::storage::SECTOR_BYTES],
        store_base_lba: 0,
        store_end_lba: crate::storage::SLOT_COUNT as u64,
        store_capacity: crate::storage::SLOT_COUNT as u32,
        scan: crate::storage::MountScan::new(),
        readonly_plan: None,
        session: None,
        session_store: false,
        session_pending: None,
        repair: [None; 3],
        repair_pending: None,
        big_cache: crate::storage::BigObjectCache::new(),
    }));
fn store_slot_lba(slot: usize) -> u64 {
    let workspace = install_workspace();
    crate::storage::StoreState::slot_lba(
        workspace.store_base_lba,
        workspace.store_end_lba,
        workspace.store_capacity,
        slot,
    )
    .unwrap_or(u64::MAX)
}
fn install_workspace() -> &'static mut InstallWorkspace {
    // SAFETY: see SyncCell note; single BSP, IF clear or
    // boot-only mount path, never re-entered.
    unsafe { &mut *INSTALL_WORKSPACE.0.get() }
}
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
///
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
    // FIX-AGT-03: a first heartbeat confirms an
    // agent-restarted heartbeat service's pending task.
    agent_note_heartbeat(id, pid);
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
// ARCH-01 (ADR-117): recovery/accounting, dispatcher,
// validation and production chunks live in sibling
// submodules, re-exported here so `unified_guest::...`
// caller paths and the inventory symbol
// `::unified_guest::CONTEXT` (the static stays in this
// file) are unchanged. Pure code motion.
mod recovery;
#[allow(unused_imports)]
use recovery::*;
mod agent;
#[allow(unused_imports)]
use agent::*;
mod console;
#[cfg(zyros_demo)]
mod demo;
use console::poll_console_input;
mod io;
mod syscall;
pub(super) use syscall::on_user_event;
mod dispatcher;
pub(super) use dispatcher::on_timer;
#[allow(unused_imports)]
use dispatcher::*;
mod production;
#[cfg(zyros_runtime)]
pub(super) use production::run_production;
#[allow(unused_imports)]
use production::*;
mod validation;
#[cfg(feature = "qemu-unified-sched-test")]
pub(super) use validation::run_unified;
