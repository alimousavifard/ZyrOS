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

// Standalone host tests compile this file directly with rustc.
#[cfg(test)]
#[path = "../crates/zyros-abi/src/numbers.rs"]
mod abi;
#[cfg(not(test))]
use zyros_abi as abi;

// RES-01 (ADR-110): complete resource quotas live in
// `quotas.rs`, declared here with `#[path]` and
// re-exported (the PERF-10 trackers pattern) so the
// existing MODEL host steps cover it with no `ci.yml`
// change.
#[path = "quotas.rs"]
pub mod quotas;
#[allow(unused_imports)]
pub use quotas::{QuotaClass, QuotaTable, ServiceKey, WindowCounter};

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
/// Exclusive end of the user window accepted by copyin
/// validation and ELF placement (AD-07, ADR-099): the blob
/// code/data/guard/stack pages plus the multi-page ELF
/// region above them, all inside the one user page table
/// (PD index 2). The guard/stack pages stay unmappable by
/// ELF segments; copyin still walks the caller's root and
/// requires a writable NX leaf per spanned page.
pub const WINDOW_END: u64 = WINDOW_BASE + 0x10_0000;
/// Syscall gate vector (DPL3 interrupt gate).
pub const SYSCALL_VECTOR: u64 = abi::SYSCALL_VECTOR;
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
pub const SYS_EXIT: u64 = abi::SYS_EXIT;
/// Syscall number: write(rdi = ptr, rsi = len) -> bytes or error.
pub const SYS_WRITE: u64 = abi::SYS_WRITE;
/// Syscall number: yield() -> 0, resume later after the gate.
pub const SYS_YIELD: u64 = abi::SYS_YIELD;
/// Syscall number: getpid() -> pid.
pub const SYS_GETPID: u64 = abi::SYS_GETPID;
/// Syscall number (ABI v0.1 append): sleep(rdi = ticks) -> 0 on wake.
pub const SYS_SLEEP: u64 = abi::SYS_SLEEP;
/// Syscall number (ABI v0.2 append, NV-02): spawn(rdi = image_id)
/// -> child pid, or -ENOENT (unknown image) / -EAGAIN (process cap)
/// / -EPERM (caller is not init). Embedded image table only.
#[allow(dead_code)]
pub const SYS_SPAWN: u64 = abi::SYS_SPAWN;
/// Syscall number (ABI v0.2 append, NV-02): wait(rdi = pid) ->
/// exit status (exit code, or 256 + fault vector for a killed
/// child), blocking until the child is a zombie, then reaping it.
/// -ECHILD when pid is not an unreaped child of the caller.
#[allow(dead_code)]
pub const SYS_WAIT: u64 = abi::SYS_WAIT;
/// Embedded image ids (NV-02): exit-7 child and fault child.
pub const IMAGE_EXIT7: u64 = 1;
pub const IMAGE_FAULT: u64 = 2;
/// Syscall number (ABI v0.3 append, NV-03): send(rdi = channel,
/// rsi = ptr, rdx = len) -> len, or -EPERM (no send grant),
/// -EINVAL (unknown channel or len outside 1..=128), -EFAULT
/// (bad source range), -EAGAIN (bounded queue full) or -EPIPE
/// (channel receiver terminated). Non-blocking.
#[allow(dead_code)]
pub const SYS_SEND: u64 = abi::SYS_SEND;
/// Syscall number (ABI v0.3 append, NV-03): recv(rdi = channel,
/// rsi = ptr, rdx = cap) -> message len. Cap must equal the
/// fixed 128-byte frame capacity. Blocks in the unified
/// dispatcher until a message arrives; -EPERM without the recv
/// grant, -EINVAL unknown channel/cap, -EFAULT bad buffer.
#[allow(dead_code)]
pub const SYS_RECV: u64 = abi::SYS_RECV;
/// Embedded image ids (NV-03): console service, ping/producer
/// service and pong/consumer service.
pub const IMAGE_CONSOLE: u64 = 3;
pub const IMAGE_PING: u64 = 4;
pub const IMAGE_PONG: u64 = 5;
/// Syscall number (ABI v0.4 append, NV-05): svc_status(rdi =
/// service id) -> packed status (see `Supervisor::status_word`),
/// or -ENOENT (unknown service) / -EPERM (caller is not init).
/// The `status` data source for the static service table.
/// Spawn (5) gains an optional third argument: rdx = service
/// id (0 = unsupervised, the NV-02..NV-04 behaviour); a
/// non-zero id must name a table entry whose image and grants
/// match exactly, and the supervisor model enforces policy,
/// restart budget and backoff before any frame is claimed.
#[allow(dead_code)]
pub const SYS_SVC_STATUS: u64 = abi::SYS_SVC_STATUS;
/// Embedded image id (NV-05): heartbeat service that sends one
/// heartbeat message on the console-in channel, then exits 0.
pub const IMAGE_SVC_OK: u64 = 8;
/// Syscall number (ABI v0.5 append, NV-06): opcmd(rdi = ptr,
/// rsi = cap) -> operator command code. Cap must equal the
/// 128-byte line frame. Init-only; blocks in the unified
/// dispatcher until the console line discipline completes a
/// line, copies the line into the parked buffer, parses it
/// with `parse_operator_command` and returns the command code
/// (1..=6), or -EINVAL for an unknown/empty line (the line is
/// still copied), -EPERM for a non-init caller, -EFAULT for a
/// bad buffer. This is the ack-based prompt: console input
/// bytes are consumed only while init is parked here (or in
/// the NV-03 first-line recv), never ahead of the operator.
#[allow(dead_code)]
pub const SYS_OPCMD: u64 = abi::SYS_OPCMD;
/// Syscall number (ABI v0.5 append, NV-06): kill(rdi = pid)
/// -> 0 once the target child is terminated (zombie status
/// 256 + 9), blocking the caller until delivery when the
/// target has not blocked yet. Init-only; -EPERM for a
/// non-init caller or target pid 1, -ESRCH when pid is not a
/// live child. Delivery is immediate for a blocked target
/// and deferred to the target's next block (recv/sleep/wait)
/// otherwise, so a target that never blocks delays the kill
/// until the tick-cap watchdog fails the boot closed.
#[allow(dead_code)]
pub const SYS_KILL: u64 = abi::SYS_KILL;
/// Syscall number (ABI v0.5 append, NV-06): power(rdi = 0
/// shutdown | 1 reboot) -> 0. Init-only; records the request
/// and the reverse-order service stop, but the mechanism
/// (QEMU debug-exit for shutdown, keyboard-controller reset
/// pulse for reboot) runs only after init has stopped the
/// console service, exited clean and the controlled tick
/// stop has completed. -EPERM non-init, -EINVAL unknown
/// request, -EBUSY while a supervised service is not
/// terminal, -EAGAIN when a request is already recorded.
#[allow(dead_code)]
pub const SYS_POWER: u64 = abi::SYS_POWER;
/// Syscall number (ABI v0.6 append, NV-07): store(rdi = op,
/// rsi = ptr, rdx = len/cap) -> bytes or error. Init-only.
/// Op 0 writes the note (copyin, 1..=64 printable ASCII,
/// appended to the tiny filesystem and flushed before
/// returning the length); op 1 reads the note (copyout into
/// a 64-byte-capable buffer, returns the length, or -ENOENT
/// when no note is stored). -EPERM non-init, -EINVAL unknown
/// op or invalid note/cap, -EFAULT bad buffer.
#[allow(dead_code)]
pub const SYS_STORE: u64 = abi::SYS_STORE;
/// Store operation: write the note.
#[allow(dead_code)]
pub const STORE_WRITE_NOTE: u64 = abi::STORE_WRITE_NOTE;
/// Store operation: read the note.
#[allow(dead_code)]
pub const STORE_READ_NOTE: u64 = abi::STORE_READ_NOTE;
/// FS-01 (ADR-118, ABI v0.16 append): named-object
/// store ops (put/get/list/delete) over the same
/// init-only `store` syscall; see the ABI numbers
/// module for the buffer contract. `ENOSPC` is the
/// capacity refusal.
#[allow(dead_code)]
pub const STORE_FS_PUT: u64 = abi::STORE_FS_PUT;
#[allow(dead_code)]
pub const STORE_FS_GET: u64 = abi::STORE_FS_GET;
#[allow(dead_code)]
pub const STORE_FS_LIST: u64 = abi::STORE_FS_LIST;
#[allow(dead_code)]
pub const STORE_FS_DELETE: u64 = abi::STORE_FS_DELETE;
/// STO-01 (ADR-124, ABI v0.20 append): confirmed
/// format/repair store op; see the ABI numbers module.
#[allow(dead_code)]
pub const STORE_FORMAT: u64 = abi::STORE_FORMAT;
/// STO-07 (ADR-140, ABI v0.21 append): consent-gated
/// journaled data-partition format store op.
#[allow(dead_code)]
pub const STORE_INSTALL_FORMAT: u64 = abi::STORE_INSTALL_FORMAT;
/// STO-17 (ADR-150, ABI v0.22 append): consent-gated
/// primary-GPT repair store op.
#[allow(dead_code)]
pub const STORE_GPT_REPAIR: u64 = abi::STORE_GPT_REPAIR;
/// STO-19 (ADR-152, ABI v0.23 append): multi-sector
/// named object store ops (generated-pattern put,
/// validated get).
#[allow(dead_code)]
pub const STORE_FS_PUT_BIG: u64 = abi::STORE_FS_PUT_BIG;
#[allow(dead_code)]
pub const STORE_FS_GET_BIG: u64 = abi::STORE_FS_GET_BIG;
/// VFS-01 (ADR-154, ABI v0.24 append): directory/path
/// store op over the named-object store.
#[allow(dead_code)]
pub const STORE_FS_VFS: u64 = abi::STORE_FS_VFS;
/// USR-02 (ADR-155, ABI v0.25 append): user/owner/
/// mode store op over the named-object store.
#[allow(dead_code)]
pub const STORE_USERS: u64 = abi::STORE_USERS;
/// SVC-02 (ADR-159, ABI v0.28 append): persisted
/// service-unit store op over the named-object
/// store, init-only.
#[allow(dead_code)]
pub const STORE_UNITS: u64 = abi::STORE_UNITS;
pub const STORE_LOG: u64 = abi::STORE_LOG;
/// USR-03 (ADR-157, ABI v0.26 append): process uid
/// syscalls. `getuid` returns the caller descriptor
/// uid; `setuid` is a root-only audited transition;
/// `spawn_as` is init/root-only and starts a child
/// under an enabled user's uid (children otherwise
/// inherit). Store/VFS ops enforce the caller uid.
#[allow(dead_code)]
pub const SYS_GETUID: u64 = abi::SYS_GETUID;
#[allow(dead_code)]
pub const SYS_SETUID: u64 = abi::SYS_SETUID;
#[allow(dead_code)]
pub const SYS_SPAWN_AS: u64 = abi::SYS_SPAWN_AS;
/// IPC-01 (ADR-162, ABI v0.31 append): endpoint
/// owner/gid/mode policy, delegation, audit drain.
pub const SYS_IPC_POLICY: u64 = abi::SYS_IPC_POLICY;
#[allow(dead_code)]
pub const IPC_POLICY_SET: u64 = abi::IPC_POLICY_SET;
#[allow(dead_code)]
pub const IPC_POLICY_GET: u64 = abi::IPC_POLICY_GET;
#[allow(dead_code)]
pub const IPC_POLICY_DELEGATE: u64 = abi::IPC_POLICY_DELEGATE;
#[allow(dead_code)]
pub const IPC_POLICY_AUDIT_DRAIN: u64 = abi::IPC_POLICY_AUDIT_DRAIN;
#[allow(dead_code)]
pub const EACCES: i64 = abi::EACCES;
#[allow(dead_code)]
pub const EEXIST: i64 = abi::EEXIST;
#[allow(dead_code)]
pub const ENOTDIR: i64 = abi::ENOTDIR;
#[allow(dead_code)]
pub const EISDIR: i64 = abi::EISDIR;
#[allow(dead_code)]
pub const ENOTEMPTY: i64 = abi::ENOTEMPTY;
#[allow(dead_code)]
pub const FS_BUFFER_BYTES: usize = abi::FS_BUFFER_BYTES;
#[allow(dead_code)]
pub const ENOSPC: i64 = abi::ENOSPC;
/// Syscall number (ABI v0.7 append, NV-08; v0.13
/// selector, FIX-05/FIX-08): node(rdi = ptr, rsi = cap,
/// rdx = selector) -> line length. Init-only; cap must
/// equal `NODE_LINE_BYTES` (256). Selector 0 formats the
/// health line (identity, boot count, uptime sampled at
/// the call, service states/restarts, inventory) and
/// records `[RT-HEALTH]`; selector 1 formats the dynamic
/// supervisor status line (state/restarts/last cause per
/// service, from live supervisor state, never a template).
/// Lines are variable-length and never truncated: 256
/// bytes covers full 64-bit boot/uptime/RAM plus the
/// supervisor-bounded restart counts (max 3). Init writes
/// the line through the console in <=128-byte chunks.
/// -EPERM non-init, -EINVAL bad cap/selector, -EFAULT
/// bad buffer.
#[allow(dead_code)]
pub const SYS_NODE: u64 = abi::SYS_NODE;
#[allow(dead_code)]
pub const NODE_LINE_BYTES: usize = abi::NODE_LINE_BYTES;
#[allow(dead_code)]
pub const NODE_OP_HEALTH: u64 = abi::NODE_OP_HEALTH;
#[allow(dead_code)]
pub const NODE_OP_STATUS: u64 = abi::NODE_OP_STATUS;
/// D-01 (ADR-119, ABI v0.17 append): device-model
/// inventory selector for the `device` operator command.
pub const NODE_OP_DEVICE: u64 = abi::NODE_OP_DEVICE;
/// AGT-01 (ADR-120, ABI v0.18 append): agent line
/// selector for the `agent` operator command.
pub const NODE_OP_AGENT: u64 = abi::NODE_OP_AGENT;
pub const NODE_OP_FABRIC: u64 = abi::NODE_OP_FABRIC;
/// Syscall number (ABI v0.8 append, NW-02): net_send(rdi =
/// ptr, rsi = len) -> len, the kernel-owned virtio-net
/// frame pipe for the future ring-3 net service. Only the
/// holder of `GRANT_NET` may call it; everyone else (init
/// included: init never touches frames) gets -EPERM,
/// probed in the normal-boot script. -EINVAL for a frame
/// length outside 14..=1514, -EFAULT bad source range,
/// -ENOENT when no NIC is present, -EAGAIN when every TX
/// buffer is device-owned (bounded retry is the caller's,
/// never a kernel spin). Non-blocking; completion is
/// polled and reaped by the kernel adapter.
#[allow(dead_code)]
pub const SYS_NET_SEND: u64 = abi::SYS_NET_SEND;
/// Syscall number (ABI v0.8 append, NW-02): net_recv(rdi =
/// ptr, rsi = cap) -> frame length. Cap must equal the
/// 1514-byte maximum frame. Grant-gated exactly like
/// net_send (-EPERM without `GRANT_NET`); -EINVAL bad
/// cap, -EFAULT bad buffer, -ENOENT no NIC. NW-03 makes
/// it blocking: the caller parks and the dispatcher poll
/// delivers one frame or wakes it with -EAGAIN at a
/// bounded 64-tick deadline, so frame waits are exact
/// transitions, never poll counts (IRQ routing deferred).
#[allow(dead_code)]
pub const SYS_NET_RECV: u64 = abi::SYS_NET_RECV;
/// Syscall number (ABI v0.8 append, NW-02): net_status()
/// -> packed word (see `net_status_word`). Init-only;
/// -EPERM for a non-init caller. Absent NIC packs
/// present=0 with zero counters, never an error, so the
/// Node v0 demo passes with networking absent.
#[allow(dead_code)]
pub const SYS_NET_STATUS: u64 = abi::SYS_NET_STATUS;
/// Spawn grant bit for the net frame pipe (NW-02): the
/// single future net service holds it; at most one live
/// holder, enforced at spawn like a recv grant. Channel
/// grants keep bits 0..=7; this is bit 8 and no other
/// bits are valid.
#[allow(dead_code)]
pub const GRANT_NET: u64 = abi::GRANT_NET;
/// Legacy packed `net_status` word (ABI v0.8, version 0
/// selector 0): present | tx_frames<<8 | rx_frames<<16 |
/// drops<<24, each counter truncated to 8 bits. Kept for
/// compatibility; NW-04 callers use the versioned form.
#[allow(dead_code)]
pub const fn net_status_word(present: bool, tx: u64, rx: u64, drops: u64) -> u64 {
    present as u64 | ((tx & 0xff) << 8) | ((rx & 0xff) << 16) | ((drops & 0xff) << 24)
}
/// `net_status` interface version (ABI v0.10 append,
/// NW-04): net_status(rdi = version, rsi = selector).
/// Version 2 returns one full 64-bit value per selector
/// so counters never truncate: 0 = header
/// (version<<56 | present), 1 = tx_frames, 2 =
/// rx_frames, 3 = drops. Version 0 selector 0 is the
/// legacy packed word above. Any other version or
/// selector is -EINVAL. Init-only either way.
#[allow(dead_code)]
pub const NET_STATUS_VERSION: u64 = 2;
#[allow(dead_code)]
pub const NET_STATUS_HEADER: u64 = 0;
#[allow(dead_code)]
pub const NET_STATUS_TX: u64 = 1;
#[allow(dead_code)]
pub const NET_STATUS_RX: u64 = 2;
#[allow(dead_code)]
pub const NET_STATUS_DROPS: u64 = 3;
#[allow(dead_code)]
pub const fn net_status_header(present: bool) -> u64 {
    (NET_STATUS_VERSION << 56) | present as u64
}
/// Resolve one versioned `net_status` query to its
/// 64-bit value, or `None` for an unknown version or
/// selector (the guest maps that to -EINVAL).
#[allow(dead_code)]
pub const fn net_status_query(
    version: u64,
    selector: u64,
    present: bool,
    tx: u64,
    rx: u64,
    drops: u64,
) -> Option<u64> {
    match (version, selector) {
        (0, NET_STATUS_HEADER) => Some(net_status_word(present, tx, rx, drops)),
        (NET_STATUS_VERSION, NET_STATUS_HEADER) => Some(net_status_header(present)),
        (NET_STATUS_VERSION, NET_STATUS_TX) => Some(tx),
        (NET_STATUS_VERSION, NET_STATUS_RX) => Some(rx),
        (NET_STATUS_VERSION, NET_STATUS_DROPS) => Some(drops),
        _ => None,
    }
}
/// Blocking `net_recv` deadline bounds in ticks (ABI
/// v0.10 append, NW-04): rdx = 0 selects the NW-03
/// default, an explicit value must lie in
/// 1..=NET_RECV_DEADLINE_MAX_TICKS, anything above is
/// -EINVAL for the grant holder. The UDP echo wait uses
/// the maximum so a host peer reacting to the operator
/// ready line is not racing a 64-tick window; the wait
/// is still one exact net-block transition.
#[allow(dead_code)]
pub const NET_RECV_DEADLINE_DEFAULT_TICKS: u64 = 64;
#[allow(dead_code)]
pub const NET_RECV_DEADLINE_MAX_TICKS: u64 = 512;
#[allow(dead_code)]
pub const fn net_recv_deadline_ticks(requested: u64) -> Option<u64> {
    if requested == 0 {
        Some(NET_RECV_DEADLINE_DEFAULT_TICKS)
    } else if requested <= NET_RECV_DEADLINE_MAX_TICKS {
        Some(requested)
    } else {
        None
    }
}
/// TX completions reaped per dispatcher poll (NW-04):
/// one full TX buffer ring, so a corrupt or flooded
/// used ring cannot make a poll unbounded; remaining
/// completions reap on later polls.
#[allow(dead_code)]
pub const NET_TX_REAP_BUDGET: u64 = 8;
/// UDP echo port bound by the net service (NW-04) and
/// the exact datagram count one `udp` command echoes.
#[allow(dead_code)]
pub const NET_UDP_ECHO_PORT: u64 = 7777;
#[allow(dead_code)]
pub const NET_UDP_ECHO_COUNT: u64 = 4;
/// Embedded image id (NV-06): waiter service for the operator
/// `kill` command: getpid, ack on channel 1, then block in
/// recv on channel 2 until killed.
pub const IMAGE_WAITER: u64 = 9;
/// Syscall number (ABI v0.9 append, NW-03): net_mac() ->
/// the device MAC packed little-endian (byte 0 in bits
/// 0..8), for the ring-3 net service to build Ethernet
/// frames with its own address. Grant-gated exactly like
/// net_send/net_recv (-EPERM without `GRANT_NET`); -ENOENT
/// when no NIC is present, which is how the service learns
/// the absent class at bring-up. No existing numbers move.
#[allow(dead_code)]
pub const SYS_NET_MAC: u64 = abi::SYS_NET_MAC;
/// Syscall number (ABI v0.11 append, AD-08): svc_control
/// (rdi = op, rsi = service id) -> 0. Init-only operator
/// lifecycle control: the supervisor model validates and
/// records the start/stop/restart intent (desired state,
/// explicit `stopping` state, budget reset on manual
/// start), and init executes it with the existing
/// spawn/wait/clean-stop machinery. -EPERM non-init,
/// -ENOENT unknown service, -EINVAL unknown op, -EBUSY
/// start/restart of a running service or stop with a
/// running dependent, -EAGAIN stop/restart of a service
/// that is not running.
#[allow(dead_code)]
pub const SYS_SVC_CONTROL: u64 = abi::SYS_SVC_CONTROL;
/// Syscall number (ABI v0.12 append, NET-01): net_info
/// (rdi = selector) -> value. Grant-gated like the
/// frame pipe (init may also call it): link state,
/// tick clock for overall operator-command deadlines,
/// and classed RX-ring/TX-full backpressure counters.
/// Unknown selector -EINVAL, no grant -EPERM.
#[allow(dead_code)]
pub const SYS_NET_INFO: u64 = abi::SYS_NET_INFO;
#[allow(dead_code)]
pub const NET_INFO_LINK: u64 = abi::NET_INFO_LINK;
#[allow(dead_code)]
pub const NET_INFO_TICK: u64 = abi::NET_INFO_TICK;
#[allow(dead_code)]
pub const NET_INFO_RX_QUEUED: u64 = abi::NET_INFO_RX_QUEUED;
#[allow(dead_code)]
pub const NET_INFO_RX_RING_DROPS: u64 = abi::NET_INFO_RX_RING_DROPS;
#[allow(dead_code)]
pub const NET_INFO_TX_FULL_DROPS: u64 = abi::NET_INFO_TX_FULL_DROPS;
#[allow(dead_code)]
pub const NET_INFO_LINK_TRANSITIONS: u64 = abi::NET_INFO_LINK_TRANSITIONS;
/// Overall operator net-command deadline expired
/// (NET-01 classed reply errno).
#[allow(dead_code)]
pub const ETIMEDOUT: i64 = abi::ETIMEDOUT;
/// REC-01 (ADR-115): contained storage/device I/O failure.
#[allow(dead_code)]
pub const EIO: i64 = abi::EIO;
#[allow(dead_code)]
pub const SVC_CONTROL_START: u64 = abi::SVC_CONTROL_START;
#[allow(dead_code)]
pub const SVC_CONTROL_STOP: u64 = abi::SVC_CONTROL_STOP;
#[allow(dead_code)]
pub const SVC_CONTROL_RESTART: u64 = abi::SVC_CONTROL_RESTART;
/// Embedded image id (NW-03): supervised ring-3 net
/// service (ARP + ICMP echo over the NW-02 frame pipe).
pub const IMAGE_NET: u64 = 10;
/// Embedded image id (AD-07): the independent Rust
/// userspace program (`userspace/hello`, ADR-099), built
/// by the userspace workspace as a multi-page ELF and
/// embedded by the kernel build; spawned by init in every
/// normal boot with the console-out send grant.
pub const IMAGE_HELLO: u64 = 11;
/// Embedded image id (AD-07): over-quota ELF twin whose
/// single segment claims more mapped memory than the
/// per-process quota, so quota rejection (`-ENOMEM`,
/// class `quota`, no frames claimed) is proven in normal
/// boot alongside the malformed-ELF rejection.
pub const IMAGE_ELF_QUOTA: u64 = 12;
/// Embedded image id (USR-01, ADR-116): init itself,
/// the Rust `userspace/init` program. The kernel loads
/// it at boot through the same `parse_elf` quota path
/// as a spawned ELF; it is deliberately absent from
/// `check_spawn`, so `spawn(13)` is `-ENOENT` and init
/// can never spawn a second init.
#[allow(dead_code)]
pub const IMAGE_INIT: u64 = 13;
/// Embedded image id (USR-03, ADR-157): the uid
/// probe (`userspace/uidprobe`), spawned by init
/// under an operator-selected uid via `spawn-as
/// <user>`; it reports getuid, alice/bob/fabric.key
/// store decisions and its setuid attempt on the
/// console, then exits 0.
pub const IMAGE_UIDPROBE: u64 = 14;
/// USR-01 init boot-flags slot (ABI v0.15 append):
/// the kernel publishes the scenario flags word at
/// `DATA_VA + INIT_BOOT_FLAGS_OFFSET` in init's data
/// page before first entry; bit 0 is the validation
/// (demo) script, clear is operational.
#[allow(dead_code)]
pub const INIT_BOOT_FLAGS_OFFSET: u64 = abi::INIT_BOOT_FLAGS_OFFSET;
#[allow(dead_code)]
pub const INIT_BOOT_FLAG_DEMO: u64 = abi::INIT_BOOT_FLAG_DEMO;
/// Net-service IPC request operations (NW-03): init sends
/// `[0xe0, op, ip0, ip1, ip2, ip3, 0, 0]` on channel 3;
/// the service replies on channel 1.
#[allow(dead_code)]
pub const NET_REQ_STATUS: u64 = 1;
#[allow(dead_code)]
pub const NET_REQ_PING: u64 = 2;
#[allow(dead_code)]
pub const NET_REQ_STOP: u64 = 3;
/// NW-04: echo NET_UDP_ECHO_COUNT UDP datagrams
/// addressed to NET_UDP_ECHO_PORT, reply
/// [0xe3, echoes, present, drops_delta].
#[allow(dead_code)]
pub const NET_REQ_UDP: u64 = 4;
/// No such process (kill target is not a live child).
#[allow(dead_code)]
pub const ESRCH: i64 = abi::ESRCH;
/// Operator kill signal number in the wait status (256 + 9).
pub const KILL_SIGNAL: u64 = 9;
/// Power request argument: clean shutdown.
pub const POWER_SHUTDOWN: u64 = abi::POWER_SHUTDOWN;
/// Power request argument: reboot.
pub const POWER_REBOOT: u64 = abi::POWER_REBOOT;
/// QEMU isa-debug-exit I/O port. The FADT snapshot carries
/// no PM1 control block or DSDT `_S5_` package, so ACPI S5
/// cannot be constructed honestly yet; shutdown therefore
/// uses the debug-exit device, labelled as such in records,
/// with a halt fallback when the device is absent.
#[allow(dead_code)]
pub const DEBUG_EXIT_PORT: u16 = abi::DEBUG_EXIT_PORT;
/// Debug-exit value: QEMU exits with status (0x10 << 1) | 1.
#[allow(dead_code)]
pub const DEBUG_EXIT_VALUE: u32 = abi::DEBUG_EXIT_VALUE;
/// Broken pipe: the channel receiver has terminated.
#[allow(dead_code)]
pub const EPIPE: i64 = abi::EPIPE;
/// Receiver slot already claimed by a live process (spawn).
#[allow(dead_code)]
pub const EBUSY: i64 = abi::EBUSY;
/// NV-03 directed IPC channels: 0 console-out (receiver is the
/// console service), 1 console-in line + service ack (receiver
/// init), 2 ping/producer to pong/consumer, 3 pong/acks back.
pub const IPC_CHANNELS: usize = 4;
pub const CHAN_CONSOLE_OUT: u64 = 0;
pub const CHAN_CONSOLE_IN: u64 = 1;
pub const CHAN_PING: u64 = 2;
pub const CHAN_PONG: u64 = 3;
/// Fixed message frame capacity in bytes.
pub const IPC_MSG_BYTES: usize = abi::IPC_MSG_BYTES;
/// Bounded queue depth per channel.
pub const IPC_QUEUE_DEPTH: usize = 4;
/// Spawn grant mask bits: send grant for channel c is bit c,
/// recv grant is bit 4 + c. No other bits are valid; there is
/// no ambient channel authority.
pub const fn grant_send(channel: u64) -> u64 {
    1u64 << channel
}
pub const fn grant_recv(channel: u64) -> u64 {
    1u64 << (4 + channel)
}
/// Init's predefined grants (creator of every service): send to
/// console-out and ping, recv console-in, and (NW-03) send on
/// channel 3, whose receiver is the net service once the
/// ping/producer service that first held it has exited. Init
/// still holds no `GRANT_NET`: it never touches frames.
pub const INIT_GRANTS: u64 = grant_send(CHAN_CONSOLE_OUT)
    | grant_recv(CHAN_CONSOLE_IN)
    | grant_send(CHAN_PING)
    | grant_send(CHAN_PONG);
/// Deterministic injected console-input script: the NV-03
/// first line (`statux`, backspace, `s`, CR -> `status`),
/// then the NV-06/NV-07/NV-08/NW-03/NW-04 operator command
/// sequence `bogus`, `help`, `health`, `status`, `spawn`,
/// `kill`, `net status`, `ping 10.0.2.2`, `udp`,
/// `kill net`, `ping 10.0.2.2`, `udp`, `read note`,
/// `write note hello-zyros`,
/// `read note`, `shutdown`, each
/// CR-terminated. The first `read note` proves persistence:
/// empty on a fresh disk, the stored note after a reboot on
/// the same disk.
/// Only the explicit demo consumes these bytes. Serial sessions never fall back to injected input.
pub const CONSOLE_INJECTED: &[u8] =
    b"statux\x7fs\rbogus\rhelp\rhealth\rstatus\rspawn\rkill\rnet status\rping 10.0.2.2\rudp\rkill net\rping 10.0.2.2\rudp\rread note\rwrite note hello-zyros\rread note\rshutdown\r";
/// Line the script must produce after line discipline.
pub const CONSOLE_EXPECTED_LINE: &[u8] = b"status";
/// Maximum console line length in bytes.
pub const CONSOLE_LINE_BYTES: usize = 128;
/// Wait-status encoding base for a fault-killed child.
pub const WAIT_KILL_BASE: u64 = 256;
/// Maximum accepted sleep duration in ticks.
pub const SLEEP_MAX_TICKS: u64 = 4096;
/// Unknown syscall number error (returned negated in rax).
pub const ENOSYS: i64 = abi::ENOSYS;
/// Bad user pointer/range error (returned negated in rax).
pub const EFAULT: i64 = abi::EFAULT;
/// Invalid argument error, e.g. write length 0 or > 256.
pub const EINVAL: i64 = abi::EINVAL;
/// Operation not permitted (spawn/wait by a non-init process).
#[allow(dead_code)]
pub const EPERM: i64 = abi::EPERM;
/// No such embedded image (spawn).
#[allow(dead_code)]
pub const ENOENT: i64 = abi::ENOENT;
/// No such child (wait).
#[allow(dead_code)]
pub const ECHILD: i64 = abi::ECHILD;
/// Process cap reached (spawn).
#[allow(dead_code)]
pub const EAGAIN: i64 = abi::EAGAIN;
/// Per-process memory quota exceeded (AD-07 ELF spawn).
#[allow(dead_code)]
pub const ENOMEM: i64 = abi::ENOMEM;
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

// ARCH-01 (ADR-117): the process model is split into
// coherent submodules under `src/process/`, declared
// here with `#[path]` (the RES-01 quotas pattern) and
// re-exported below, so the standalone
// `MODEL=src/process.rs` host steps compile unchanged
// and every existing `crate::process::...` caller path
// keeps resolving. Pure code motion: no record, count,
// reply or accounting change.
#[path = "process/elf.rs"]
pub mod elf;
#[path = "process/ipc.rs"]
pub mod ipc;
#[path = "process/lifecycle.rs"]
pub mod lifecycle;
#[path = "process/operator.rs"]
pub mod operator;
#[path = "process/spawn.rs"]
pub mod spawn;
#[path = "process/supervisor.rs"]
pub mod supervisor;
#[allow(unused_imports)]
pub use elf::*;
#[allow(unused_imports)]
pub use ipc::*;
#[allow(unused_imports)]
pub use lifecycle::*;
#[allow(unused_imports)]
pub use operator::*;
#[allow(unused_imports)]
pub use spawn::*;
#[allow(unused_imports)]
pub use supervisor::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operator_input_and_power_contract() {
        let line = operator_line(b"  write note sample  ");
        assert_eq!(parse_operator_command(line), OperatorCommand::WriteNote);
        assert_eq!(note_text(line), Some(&b"sample"[..]));
        assert!(Supervisor::new().quiescent());
        let mut op = OperatorState::new();
        assert!(!op.note_power(2));
        assert!(op.note_power(POWER_REBOOT));
        assert!(!op.note_power(POWER_SHUTDOWN));
    }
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
        assert_eq!(WINDOW_END, 0x50_0000);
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
        // AD-07: a multi-page ELF text rip above the stack
        // authorizes; guard/stack/data rips never do.
        let mut ev = event();
        ev.frame.rip = 0x410000;
        assert!(authorize_event(&ev, &e, 0x10000));
        for rip in [DATA_VA, GUARD_VA, STACK_BASE, WINDOW_END] {
            let mut ev = event();
            ev.frame.rip = rip;
            assert!(!authorize_event(&ev, &e, 0x10000));
        }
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
        assert_eq!(table.check_spawn(99, 0), Err(SpawnError::NoEnt));
        let (pid, slot) = table.commit_spawn(1, IMAGE_EXIT7, 0).unwrap();
        assert_eq!((pid, slot), (2, 1));
        assert_eq!(table.wait_status(1, pid), Ok(None));
        assert_eq!(table.reap(1, pid), Err(SpawnError::NoChild));
        assert_eq!(table.terminate(pid, 7, false), Ok(1));
        assert_eq!(table.terminate(pid, 7, false), Err(SpawnError::Illegal));
        assert_eq!(table.wait_status(1, pid), Ok(Some(7)));
        assert_eq!(table.reap(1, pid), Ok((7, 1, false)));
        assert_eq!(table.wait_status(1, pid), Err(SpawnError::NoChild));
        // Slot reused, pid monotonic.
        let (pid2, slot2) = table.commit_spawn(1, IMAGE_FAULT, 0).unwrap();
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
            table.commit_spawn(1, IMAGE_EXIT7, 0).unwrap();
        }
        assert_eq!(table.check_spawn(IMAGE_EXIT7, 0), Err(SpawnError::Again));
        assert_eq!(table.check_spawn(99, 0), Err(SpawnError::NoEnt));
        assert_eq!(table.unreaped_children(1), 7);
        // Orphans of a non-init parent reparent to init.
        let mut table = SpawnTable::new();
        let (child, _) = table.commit_spawn(1, IMAGE_EXIT7, 0).unwrap();
        let (grandchild, _) = table.commit_spawn(child, IMAGE_EXIT7, 0).unwrap();
        assert_eq!(table.reparent_to_init(child), 1);
        assert_eq!(table.entry(grandchild).unwrap().parent, 1);
        assert_eq!(
            table.wait_status(child, grandchild),
            Err(SpawnError::NoChild)
        );
    }

    #[test]
    fn usr03_process_uid_inherit_spawn_as_and_setuid() {
        // Init/legacy default is root; a plain spawn
        // inherits the parent's uid.
        let mut table = SpawnTable::new();
        assert_eq!(table.uid_of(1), Some(ROOT_UID));
        let (legacy, _) = table.commit_spawn(1, IMAGE_EXIT7, 0).unwrap();
        assert_eq!(table.uid_of(legacy), Some(ROOT_UID));
        // spawn-as fixes the child's uid; its own
        // child inherits it, and reparenting to init
        // does not change it.
        let (alice, _) = table
            .commit_spawn_as(1, IMAGE_UIDPROBE, grant_send(CHAN_CONSOLE_OUT), 2)
            .unwrap();
        assert_eq!(table.uid_of(alice), Some(2));
        let (grandchild, _) = table.commit_spawn(alice, IMAGE_EXIT7, 0).unwrap();
        assert_eq!(table.uid_of(grandchild), Some(2));
        assert_eq!(table.reparent_to_init(alice), 1);
        assert_eq!(table.uid_of(grandchild), Some(2));
        // Non-root setuid is denied, uid unchanged,
        // even to itself or back to root.
        assert_eq!(table.setuid(alice, ROOT_UID), Err(SpawnError::Perm));
        assert_eq!(table.setuid(alice, 2), Err(SpawnError::Perm));
        assert_eq!(table.uid_of(alice), Some(2));
        // Root setuid transitions once and is then
        // stuck (no way back); unknown/zombie refuse.
        let (root_child, _) = table.commit_spawn(1, IMAGE_EXIT7, 0).unwrap();
        assert_eq!(table.setuid(root_child, 3), Ok((ROOT_UID, 3)));
        assert_eq!(table.setuid(root_child, ROOT_UID), Err(SpawnError::Perm));
        assert_eq!(table.setuid(999, 2), Err(SpawnError::NoChild));
        table.terminate(legacy, 7, false).unwrap();
        assert_eq!(table.setuid(legacy, 2), Err(SpawnError::Illegal));
        assert_eq!(table.uid_of(999), None);
        assert_eq!(table.check_spawn(IMAGE_UIDPROBE, 1), Ok(()));
    }

    #[test]
    fn ipc_grants_queue_full_and_fifo() {
        let mut ipc = IpcTable::new();
        // No grant: -EPERM class, queue unchanged.
        assert_eq!(
            ipc.send(
                9,
                IpcCaller::ROOT,
                ServiceKey::unsupervised(9),
                0,
                CHAN_PING,
                b"x"
            ),
            Err(IpcError::Perm)
        );
        assert_eq!(
            ipc.recv(9, IpcCaller::ROOT, 0, CHAN_PING),
            Err(IpcError::Perm)
        );
        // Unknown channel / bad lengths: -EINVAL class.
        assert_eq!(
            ipc.send(1, IpcCaller::ROOT, ServiceKey::INIT, INIT_GRANTS, 99, b"x"),
            Err(IpcError::Inval)
        );
        assert_eq!(
            ipc.send(
                1,
                IpcCaller::ROOT,
                ServiceKey::INIT,
                INIT_GRANTS,
                CHAN_PING,
                b""
            ),
            Err(IpcError::Inval)
        );
        assert_eq!(
            ipc.send(
                1,
                IpcCaller::ROOT,
                ServiceKey::INIT,
                INIT_GRANTS,
                CHAN_PING,
                &[0u8; 129]
            ),
            Err(IpcError::Inval)
        );
        // Fill before the receiver spawns: depth exactly 4.
        for seq in 0..4u8 {
            assert_eq!(
                ipc.send(
                    1,
                    IpcCaller::ROOT,
                    ServiceKey::INIT,
                    INIT_GRANTS,
                    CHAN_PING,
                    &[0xf0, seq]
                ),
                Ok(0)
            );
        }
        assert_eq!(
            ipc.send(
                1,
                IpcCaller::ROOT,
                ServiceKey::INIT,
                INIT_GRANTS,
                CHAN_PING,
                b"full"
            ),
            Err(IpcError::Again)
        );
        assert_eq!(ipc.queue_len(CHAN_PING), IPC_QUEUE_DEPTH);
        // Receiver claims and drains in FIFO order, then blocks.
        let pong_grants = grant_recv(CHAN_PING) | grant_send(CHAN_PONG);
        ipc.claim_receivers(20, pong_grants, IpcCaller::ROOT);
        for seq in 0..4u8 {
            let msg = ipc
                .recv(20, IpcCaller::ROOT, pong_grants, CHAN_PING)
                .unwrap();
            assert_eq!(&msg.bytes[..msg.len], &[0xf0, seq]);
            assert_eq!(msg.sender, 1);
        }
        assert_eq!(
            ipc.recv(20, IpcCaller::ROOT, pong_grants, CHAN_PING),
            Err(IpcError::Block)
        );
        // Blocked delivery exactly once.
        ipc.note_blocked(20, CHAN_PING);
        assert_eq!(
            ipc.send(
                1,
                IpcCaller::ROOT,
                ServiceKey::INIT,
                INIT_GRANTS,
                CHAN_PING,
                b"wake"
            ),
            Ok(20)
        );
        let (pid, msg) = ipc.deliver_blocked(CHAN_PING).unwrap();
        assert_eq!((pid, &msg.bytes[..msg.len]), (20, b"wake".as_slice()));
        assert_eq!(ipc.deliver_blocked(CHAN_PING), None);
        assert_eq!((ipc.send_ok(), ipc.recv_ok()), (5, 5));
        assert_eq!(
            (ipc.send_eagain(), ipc.send_eperm(), ipc.send_einval()),
            (1, 1, 3)
        );
        assert!(ipc.all_queues_empty());
    }

    #[test]
    fn ipc_dead_peer_epipe_and_reclaim() {
        let mut ipc = IpcTable::new();
        let grants = grant_recv(CHAN_PONG);
        ipc.claim_receivers(19, grants, IpcCaller::ROOT);
        let sender = grant_send(CHAN_PONG);
        assert_eq!(
            ipc.send(
                20,
                IpcCaller::ROOT,
                ServiceKey::unsupervised(20),
                sender,
                CHAN_PONG,
                b"hi"
            ),
            Ok(0)
        );
        ipc.terminate(19);
        assert_eq!(
            ipc.send(
                20,
                IpcCaller::ROOT,
                ServiceKey::unsupervised(20),
                sender,
                CHAN_PONG,
                b"hi"
            ),
            Err(IpcError::Pipe)
        );
        assert_eq!(ipc.send_epipe(), 1);
        assert!(!ipc.receiver_live(CHAN_PONG));
        // A new receiver reclaims the slot; the stale queued
        // message is discarded, never delivered to it.
        ipc.claim_receivers(21, grants, IpcCaller::ROOT);
        assert_eq!(ipc.discarded(), 1);
        assert_eq!(
            ipc.recv(21, IpcCaller::ROOT, grants, CHAN_PONG),
            Err(IpcError::Block)
        );
        assert_eq!(
            ipc.send(
                20,
                IpcCaller::ROOT,
                ServiceKey::unsupervised(20),
                sender,
                CHAN_PONG,
                b"yo"
            ),
            Ok(0)
        );
        assert_eq!(
            ipc.recv(21, IpcCaller::ROOT, grants, CHAN_PONG)
                .unwrap()
                .len,
            2
        );
    }

    #[test]
    fn ipc_console_write_requires_live_console() {
        let mut ipc = IpcTable::new();
        assert_eq!(
            ipc.console_write(
                1,
                IpcCaller::ROOT,
                ServiceKey::INIT,
                INIT_GRANTS,
                b"ZYROS-INIT\n"
            ),
            Err(IpcError::Pipe)
        );
        assert_eq!(
            ipc.console_write(9, IpcCaller::ROOT, ServiceKey::unsupervised(9), 0, b"x"),
            Err(IpcError::Perm)
        );
        ipc.claim_receivers(18, grant_recv(CHAN_CONSOLE_OUT), IpcCaller::ROOT);
        ipc.note_blocked(18, CHAN_CONSOLE_OUT);
        assert_eq!(
            ipc.console_write(
                1,
                IpcCaller::ROOT,
                ServiceKey::INIT,
                INIT_GRANTS,
                b"ZYROS-INIT\n"
            ),
            Ok(18)
        );
        let (pid, msg) = ipc.deliver_blocked(CHAN_CONSOLE_OUT).unwrap();
        assert_eq!(pid, 18);
        assert_eq!(&msg.bytes[..msg.len], b"ZYROS-INIT\n");
    }

    #[test]
    fn perf06_ipc_wake_coalescing() {
        let mut ipc = IpcTable::new();
        ipc.claim_receivers(18, grant_recv(CHAN_CONSOLE_OUT), IpcCaller::ROOT);
        // First send to a blocked console wakes it once.
        ipc.note_blocked(18, CHAN_CONSOLE_OUT);
        assert_eq!(
            ipc.console_write(1, IpcCaller::ROOT, ServiceKey::INIT, INIT_GRANTS, b"a"),
            Ok(18)
        );
        assert_eq!(ipc.wake_coalesced(), 0);
        let (pid, _) = ipc.deliver_blocked(CHAN_CONSOLE_OUT).unwrap();
        assert_eq!(pid, 18);
        // Receiver runnable with the wake outstanding:
        // further sends queue without another wake and
        // count as coalesced notifications.
        assert_eq!(
            ipc.console_write(1, IpcCaller::ROOT, ServiceKey::INIT, INIT_GRANTS, b"b"),
            Ok(0)
        );
        assert_eq!(
            ipc.console_write(1, IpcCaller::ROOT, ServiceKey::INIT, INIT_GRANTS, b"c"),
            Ok(0)
        );
        assert_eq!(ipc.wake_coalesced(), 2);
        // FIFO order is unchanged by coalescing.
        let grants = grant_recv(CHAN_CONSOLE_OUT);
        assert_eq!(
            ipc.recv(18, IpcCaller::ROOT, grants, CHAN_CONSOLE_OUT)
                .unwrap()
                .bytes[0],
            b'b'
        );
        assert_eq!(
            ipc.recv(18, IpcCaller::ROOT, grants, CHAN_CONSOLE_OUT)
                .unwrap()
                .bytes[0],
            b'c'
        );
        // Re-blocking re-arms the wake: next send wakes.
        ipc.note_blocked(18, CHAN_CONSOLE_OUT);
        assert_eq!(
            ipc.console_write(1, IpcCaller::ROOT, ServiceKey::INIT, INIT_GRANTS, b"d"),
            Ok(18)
        );
        assert_eq!(ipc.wake_coalesced(), 2);
    }

    #[test]
    fn ipc01_uid_gid_policy_delegation_and_audit() {
        // Channel 2 first claim establishes owner
        // alice (2), gid team (4), mode 770.
        let alice = IpcCaller::new(2, 4, true);
        let bob = IpcCaller::new(3, 4, true);
        let carol = IpcCaller::new(5, 5, false);
        let grants = grant_send(CHAN_PING) | grant_recv(CHAN_PING);
        let mut ipc = IpcTable::new();
        ipc.claim_receivers(20, grants, alice);
        assert_eq!(ipc.policy(CHAN_PING), Some(IpcPolicy::new(2, 4, 0o770)));
        // Owner send/recv; sender stamp is kernel
        // identity even when payload claims root.
        assert!(ipc
            .send(
                20,
                alice,
                ServiceKey::unsupervised(20),
                grants,
                CHAN_PING,
                b"uid=0"
            )
            .is_ok());
        let msg = ipc.recv(20, alice, grants, CHAN_PING).unwrap();
        assert_eq!((msg.sender_uid, msg.sender_gid), (2, 4));
        // Group member send allowed after claiming
        // receiver; owner does not move.
        ipc.terminate(20);
        ipc.claim_receivers(21, grants, bob);
        assert_eq!(ipc.policy(CHAN_PING), Some(IpcPolicy::new(2, 4, 0o770)));
        assert!(ipc
            .send(
                21,
                bob,
                ServiceKey::unsupervised(21),
                grants,
                CHAN_PING,
                b"team"
            )
            .is_ok());
        assert_eq!(ipc.recv(21, bob, grants, CHAN_PING).unwrap().sender_uid, 3);
        // Other: grant alone is not enough.
        ipc.terminate(21);
        ipc.claim_receivers(22, grants, carol);
        assert_eq!(
            ipc.send(
                22,
                carol,
                ServiceKey::unsupervised(22),
                grants,
                CHAN_PING,
                b"x"
            ),
            Err(IpcError::Access)
        );
        assert_eq!(
            ipc.recv(22, carol, grants, CHAN_PING),
            Err(IpcError::Access)
        );
        assert_eq!((ipc.send_eaccess(), ipc.recv_eaccess()), (1, 1));
        // Delegation: group x may copy send to a
        // group target, other may not, and a target
        // without the class bit is refused even by
        // the owner.
        assert_eq!(
            ipc.delegate(bob, grants, alice, 20, CHAN_PING, false),
            Ok(grant_send(CHAN_PING))
        );
        assert_eq!(
            ipc.delegate(carol, grants, alice, 20, CHAN_PING, false),
            Err(IpcError::Access)
        );
        assert_eq!(
            ipc.delegate(alice, grants, carol, 22, CHAN_PING, false),
            Err(IpcError::Access)
        );
        // Recv transfer moves the receiver slot.
        assert_eq!(
            ipc.delegate(alice, grants, bob, 21, CHAN_PING, true),
            Ok(grant_recv(CHAN_PING))
        );
        assert_eq!(ipc.receiver(CHAN_PING), 21);
        // Set policy: owner/root only.
        assert_eq!(
            ipc.set_policy(bob, CHAN_PING, IpcPolicy::new(3, 4, 0o770)),
            Err(IpcError::Access)
        );
        assert!(ipc
            .set_policy(alice, CHAN_PING, IpcPolicy::new(2, 4, 0o640))
            .is_ok());
        // Owner precedence: alice is also a member,
        // owner bits (rw-) deny delegation x even
        // though group bits are r-- and other ---.
        assert_eq!(
            ipc.delegate(alice, grants, bob, 21, CHAN_PING, false),
            Err(IpcError::Access)
        );
        // Audit ring is bounded: six denials keep
        // the newest four, in order.
        assert_eq!(ipc.audit_drain(), Some((5, 2, IPC_AUDIT_DELEGATE)));
        assert_eq!(ipc.audit_drain(), Some((2, 2, IPC_AUDIT_DELEGATE)));
        assert_eq!(ipc.audit_drain(), Some((3, 2, IPC_AUDIT_SET)));
        assert_eq!(ipc.audit_drain(), Some((2, 2, IPC_AUDIT_DELEGATE)));
        assert_eq!(ipc.audit_drain(), None);
        // System defaults: console-out other write,
        // console-in root-only.
        assert_eq!(
            ipc.policy(CHAN_CONSOLE_OUT),
            Some(IpcPolicy::new(0, 0, 0o622))
        );
        assert_eq!(
            ipc.policy(CHAN_CONSOLE_IN),
            Some(IpcPolicy::new(0, 0, 0o622))
        );
    }

    #[test]
    fn perf06_echo_batching_preserves_byte_stream() {
        // The whole validation input script echoes as 17
        // line batches (172 bytes), not 153 per-byte
        // messages; the concatenated stream is identical.
        let mut line = LineDiscipline::new();
        let mut batch = EchoBatch::new();
        let mut stream = [0u8; 256];
        let mut stream_len = 0usize;
        let flush = |batch: &mut EchoBatch, stream: &mut [u8; 256], stream_len: &mut usize| {
            if let Some((bytes, len)) = batch.take() {
                stream[*stream_len..*stream_len + len].copy_from_slice(&bytes[..len]);
                *stream_len += len;
            }
        };
        for &byte in CONSOLE_INJECTED {
            match line.feed(byte) {
                LineEvent::Echo(bytes, len) => {
                    assert!(batch.push(&bytes[..len]).is_none());
                }
                LineEvent::Complete => {
                    assert!(batch.push(b"\r\n").is_none());
                    flush(&mut batch, &mut stream, &mut stream_len);
                    line.reset();
                }
                LineEvent::Ignored => {}
            }
        }
        assert!(batch.is_empty());
        assert_eq!(batch.batches(), 17);
        assert_eq!(batch.bytes(), 172);
        assert_eq!(stream_len, 172);
        // First line keeps the backspace erase sequence.
        assert_eq!(&stream[..12], b"statux\x08 \x08s\r\n");
        assert_eq!(&stream[stream_len - 10..stream_len], b"shutdown\r\n");
        // A lone byte flushes immediately at burst end;
        // an over-long burst splits at the message bound.
        let mut batch = EchoBatch::new();
        assert!(batch.push(b"x").is_none());
        let (bytes, len) = batch.take().unwrap();
        assert_eq!(&bytes[..len], b"x");
        for _ in 0..200 {
            if let Some((_, len)) = batch.push(b"y") {
                assert_eq!(len, IPC_MSG_BYTES);
            }
        }
        assert_eq!(batch.take().unwrap().1, 200 - IPC_MSG_BYTES);
        assert_eq!(batch.bytes(), 1 + 200);
    }

    #[test]
    fn spawn_grant_validation_and_receiver_conflict() {
        let mut table = SpawnTable::new();
        assert_eq!(table.grants_of(1), INIT_GRANTS);
        assert_eq!(
            table.check_spawn(IMAGE_PING, 1 << 9),
            Err(SpawnError::InvalidGrant)
        );
        // Init already receives console-in.
        assert_eq!(
            table.check_spawn(IMAGE_PONG, grant_recv(CHAN_CONSOLE_IN)),
            Err(SpawnError::ReceiverBusy)
        );
        let (console, _) = table
            .commit_spawn(1, IMAGE_CONSOLE, grant_recv(CHAN_CONSOLE_OUT))
            .unwrap();
        assert_eq!(
            table.check_spawn(IMAGE_PING, grant_recv(CHAN_CONSOLE_OUT)),
            Err(SpawnError::ReceiverBusy)
        );
        table.terminate(console, 0, false).unwrap();
        // Zombie receiver no longer blocks reclaim.
        assert_eq!(
            table.check_spawn(IMAGE_CONSOLE, grant_recv(CHAN_CONSOLE_OUT)),
            Ok(())
        );
        // NW-02 net grant: single live holder, init holds
        // none, bits above 8 stay invalid.
        assert_eq!(INIT_GRANTS & GRANT_NET, 0);
        assert_eq!(table.check_spawn(IMAGE_PING, GRANT_NET), Ok(()));
        let (net_holder, _) = table.commit_spawn(1, IMAGE_PING, GRANT_NET).unwrap();
        assert_eq!(
            table.check_spawn(IMAGE_PONG, GRANT_NET),
            Err(SpawnError::ReceiverBusy)
        );
        table.terminate(net_holder, 0, false).unwrap();
        assert_eq!(table.check_spawn(IMAGE_PONG, GRANT_NET), Ok(()));
        // ABI v0.8 numbers append; status word packing exact.
        assert_eq!((SYS_NET_SEND, SYS_NET_RECV, SYS_NET_STATUS), (15, 16, 17));
        assert_eq!((SYS_NET_MAC, IMAGE_NET), (18, 10));
        assert_eq!(net_status_word(false, 0, 0, 0), 0);
        assert_eq!(net_status_word(true, 1, 1, 0), 0x10101);
        assert_eq!(net_status_word(true, 0x123, 0x45, 0x67), 0x67452301);
        // NW-04 versioned net_status: full 64-bit
        // counters, header carries version + present,
        // unknown version/selector rejected.
        assert_eq!(net_status_header(true), (2u64 << 56) | 1);
        assert_eq!(net_status_header(false), 2u64 << 56);
        let big = (1u64 << 40) + 7;
        assert_eq!(
            net_status_query(2, NET_STATUS_TX, true, big, 3, 4),
            Some(big)
        );
        assert_eq!(
            net_status_query(2, NET_STATUS_RX, true, 1, big, 4),
            Some(big)
        );
        assert_eq!(
            net_status_query(2, NET_STATUS_DROPS, false, 0, 0, big),
            Some(big)
        );
        assert_eq!(
            net_status_query(0, NET_STATUS_HEADER, true, 1, 1, 0),
            Some(0x10101)
        );
        assert_eq!(net_status_query(1, 0, true, 1, 1, 0), None);
        assert_eq!(net_status_query(2, 4, true, 1, 1, 0), None);
        assert_eq!(net_status_query(0, 1, true, 1, 1, 0), None);
        assert_eq!(net_recv_deadline_ticks(0), Some(64));
        assert_eq!(net_recv_deadline_ticks(1), Some(1));
        assert_eq!(net_recv_deadline_ticks(512), Some(512));
        assert_eq!(net_recv_deadline_ticks(513), None);
        assert_eq!(
            (NET_TX_REAP_BUDGET, NET_UDP_ECHO_PORT, NET_UDP_ECHO_COUNT),
            (8, 7777, 4)
        );
        assert_eq!(NET_REQ_UDP, 4);
        assert_eq!(validate_frame_range(DATA_VA, 1514), Ok(()));
        assert_eq!(
            validate_frame_range(DATA_VA, 1515),
            Err(WriteRangeError::Invalid)
        );
        assert_eq!(
            validate_frame_range(DATA_VA, 0),
            Err(WriteRangeError::Invalid)
        );
        assert_eq!(
            validate_frame_range(0xffff_ffff_8000_0000, 60),
            Err(WriteRangeError::Fault)
        );
    }

    #[test]
    fn line_discipline_script_and_bounds() {
        // The full injected script: NV-03 first line, then the
        // NV-06/NV-07 operator sequence. The guest resets the
        // line discipline after each completed line.
        let mut line = LineDiscipline::new();
        let mut echo = [0u8; 256];
        let mut echo_len = 0usize;
        let mut lines = [[0u8; 32]; 17];
        let mut line_lens = [0usize; 17];
        let mut completed = 0usize;
        for &byte in CONSOLE_INJECTED {
            match line.feed(byte) {
                LineEvent::Echo(bytes, len) => {
                    echo[echo_len..echo_len + len].copy_from_slice(&bytes[..len]);
                    echo_len += len;
                }
                LineEvent::Complete => {
                    echo[echo_len..echo_len + 2].copy_from_slice(b"\r\n");
                    echo_len += 2;
                    lines[completed][..line.line().len()].copy_from_slice(line.line());
                    line_lens[completed] = line.line().len();
                    completed += 1;
                    line.reset();
                }
                LineEvent::Ignored => {}
            }
        }
        assert_eq!(completed, 17);
        assert_eq!(&lines[0][..line_lens[0]], CONSOLE_EXPECTED_LINE);
        assert_eq!(&lines[1][..line_lens[1]], b"bogus");
        assert_eq!(&lines[3][..line_lens[3]], b"health");
        assert_eq!(&lines[7][..line_lens[7]], b"net status");
        assert_eq!(&lines[8][..line_lens[8]], b"ping 10.0.2.2");
        assert_eq!(&lines[9][..line_lens[9]], b"udp");
        assert_eq!(&lines[10][..line_lens[10]], b"kill net");
        assert_eq!(&lines[11][..line_lens[11]], b"ping 10.0.2.2");
        assert_eq!(&lines[12][..line_lens[12]], b"udp");
        assert_eq!(&lines[13][..line_lens[13]], b"read note");
        assert_eq!(&lines[14][..line_lens[14]], b"write note hello-zyros");
        assert_eq!(&lines[16][..line_lens[16]], b"shutdown");
        assert_eq!(CONSOLE_INJECTED.len(), 153);
        assert_eq!(
            &echo[..echo_len],
            b"statux\x08 \x08s\r\nbogus\r\nhelp\r\nhealth\r\nstatus\r\nspawn\r\nkill\r\nnet status\r\nping 10.0.2.2\r\nudp\r\nkill net\r\nping 10.0.2.2\r\nudp\r\nread note\r\nwrite note hello-zyros\r\nread note\r\nshutdown\r\n"
        );
        // Backspace on empty and control bytes are ignored.
        let mut line = LineDiscipline::new();
        assert_eq!(line.feed(0x7f), LineEvent::Ignored);
        assert_eq!(line.feed(0x01), LineEvent::Ignored);
        // Overflow drops beyond 128 without echo.
        for _ in 0..CONSOLE_LINE_BYTES {
            assert!(matches!(line.feed(b'a'), LineEvent::Echo(_, 1)));
        }
        assert_eq!(line.feed(b'b'), LineEvent::Ignored);
        assert_eq!(line.dropped(), 1);
        assert_eq!(line.line().len(), CONSOLE_LINE_BYTES);
    }

    #[test]
    fn elf_workload_parses_and_malformed_twin_is_wx() {
        let image = parse_elf(&ELF_WORKLOAD_IMAGE).unwrap();
        assert_eq!(image.entry, CODE_VA + 0xb0);
        assert_eq!(image.segment_count, 2);
        let text = image.segments[0].unwrap();
        assert_eq!((text.vaddr, text.flags), (CODE_VA, 5));
        let data = image.segments[1].unwrap();
        assert_eq!((data.vaddr, data.flags), (DATA_VA + 0x200, 6));
        assert!(data.filesz < data.memsz, "bss tail present");
        assert_eq!(image.memsz_total(), text.memsz + data.memsz);
        assert_eq!(
            &ELF_WORKLOAD_IMAGE[0x210..0x217],
            ELF_MESSAGE,
            "message lives in the RW segment"
        );
        assert_eq!(parse_elf(&ELF_MALFORMED_IMAGE), Err(ElfError::Wx));
        assert_eq!(ElfError::Wx.as_str(), "wx");
        assert!(elf_image_bytes(IMAGE_ELF).is_some());
        assert!(elf_image_bytes(IMAGE_ELF_MALFORMED).is_some());
        assert!(elf_image_bytes(IMAGE_ELF_QUOTA).is_some());
        assert!(elf_image_bytes(IMAGE_PING).is_none());
        // The hand-laid ELF claims the blob identity:
        // tables + stack + code/data pages = 10 frames.
        assert_eq!(image.page_count(), 2);
        assert_eq!(image.child_frames(), BLOB_CHILD_FRAMES);
        // Spawn table knows every ELF id; rejection is the
        // loader's, not -ENOENT.
        let table = SpawnTable::new();
        assert_eq!(table.check_spawn(IMAGE_ELF, 1), Ok(()));
        assert_eq!(table.check_spawn(IMAGE_ELF_MALFORMED, 0), Ok(()));
        assert_eq!(table.check_spawn(IMAGE_HELLO, 1), Ok(()));
        assert_eq!(table.check_spawn(IMAGE_ELF_QUOTA, 0), Ok(()));
    }

    #[test]
    fn elf_mutations_reject_with_exact_classes() {
        // (byte offset, new bytes, expected class). Offsets are
        // ELF64 header / program-header fields of the fixture:
        // phdr0 at 64, phdr1 at 120; flags +4, offset +8,
        // vaddr +16, filesz +32, memsz +40, align +48.
        let cases: &[(usize, &[u8], ElfError)] = &[
            (0, &[0], ElfError::Magic),
            (4, &[1], ElfError::Class),
            (5, &[2], ElfError::Data),
            (6, &[2], ElfError::Version),
            (7, &[3], ElfError::Version),
            (16, &[3, 0], ElfError::Type),       // ET_DYN (PIE)
            (18, &[0x28, 0], ElfError::Machine), // AArch64
            (20, &[2, 0, 0, 0], ElfError::Version),
            (52, &[63, 0], ElfError::Phdr),          // e_ehsize
            (54, &[55, 0], ElfError::Phdr),          // e_phentsize
            (56, &[9, 0], ElfError::Phdr),           // e_phnum above cap
            (32, &[0xff, 0xff], ElfError::Phdr),     // e_phoff past end
            (64, &[3, 0, 0, 0], ElfError::PhdrType), // PT_INTERP
            (64, &[2, 0, 0, 0], ElfError::PhdrType), // PT_DYNAMIC
            (68, &[7, 0, 0, 0], ElfError::Wx),
            (68, &[1, 0, 0, 0], ElfError::Segment), // X without R
            (68, &[0x0d, 0, 0, 0], ElfError::Segment), // unknown flag bit
            (96, &[0xff, 0x0f], ElfError::Segment), // filesz > memsz
            (104, &[0, 0], ElfError::Segment),      // memsz zero
            (72, &[0xff, 0xff], ElfError::Segment), // file range past end
            (112, &[3, 0], ElfError::Segment),      // align not power of two
            (128, &[0x01], ElfError::Segment),      // data offset congruence
            (136, &[0x00, 0x32, 0x40], ElfError::Placement), // data at stack
            (80, &[0x00, 0x20, 0x40], ElfError::Placement), // text at guard page
            (24, &[0x00, 0x12, 0x40], ElfError::Entry), // entry in RW segment
            (24, &[0x00, 0x00, 0x50], ElfError::Entry), // entry outside
        ];
        for (offset, patch, expected) in cases {
            let mut mutated = ELF_WORKLOAD_IMAGE;
            mutated[*offset..*offset + patch.len()].copy_from_slice(patch);
            assert_eq!(
                parse_elf(&mutated),
                Err(*expected),
                "mutation at {offset} must reject as {expected:?}"
            );
        }
        // Truncated and oversized images are size-class.
        assert_eq!(parse_elf(&ELF_WORKLOAD_IMAGE[..32]), Err(ElfError::Size));
        assert_eq!(
            parse_elf(&[0u8; ELF_MAX_FILE_BYTES + 1]),
            Err(ElfError::Size)
        );
        // Overlap: move the data segment into the text range
        // (vaddr CODE_VA + 0x100, offset congruence kept by
        // align 0x1000: 0x100 % 0x1000 == offset % 0x1000
        // requires offset low bits 0x100; use offset 0x100).
        let mut mutated = ELF_WORKLOAD_IMAGE;
        mutated[128..136].copy_from_slice(&0x100u64.to_le_bytes());
        mutated[136..144].copy_from_slice(&(CODE_VA + 0x100).to_le_bytes());
        mutated[124..128].copy_from_slice(&4u32.to_le_bytes()); // R only
        assert_eq!(parse_elf(&mutated), Err(ElfError::Overlap));
        // Segment-count cap: five PT_LOAD headers (three
        // extra R-only headers crafted in the file padding).
        let mut mutated = ELF_WORKLOAD_IMAGE;
        mutated[56..58].copy_from_slice(&5u16.to_le_bytes());
        for (index, slot) in [0x300u64, 0x310, 0x320].into_iter().enumerate() {
            let base = 176 + index * 56;
            mutated[base..base + 56].fill(0);
            mutated[base..base + 4].copy_from_slice(&1u32.to_le_bytes());
            mutated[base + 4..base + 8].copy_from_slice(&4u32.to_le_bytes());
            mutated[base + 8..base + 16].copy_from_slice(&0x200u64.to_le_bytes());
            mutated[base + 16..base + 24].copy_from_slice(&(DATA_VA + slot).to_le_bytes());
            mutated[base + 32..base + 40].copy_from_slice(&1u64.to_le_bytes());
            mutated[base + 40..base + 48].copy_from_slice(&1u64.to_le_bytes());
            mutated[base + 48..base + 56].copy_from_slice(&1u64.to_le_bytes());
        }
        assert_eq!(parse_elf(&mutated), Err(ElfError::Segments));
        // vaddr + memsz overflow.
        let mut mutated = ELF_WORKLOAD_IMAGE;
        mutated[136..144].copy_from_slice(&u64::MAX.to_le_bytes());
        assert_eq!(parse_elf(&mutated), Err(ElfError::Segment));
        // PT_NULL is the one ignored non-LOAD header.
        let mut mutated = ELF_WORKLOAD_IMAGE;
        // Turn the data header into PT_NULL and expect a
        // 1-segment image whose entry is still valid.
        mutated[120..124].copy_from_slice(&0u32.to_le_bytes());
        let image = parse_elf(&mutated).unwrap();
        assert_eq!(image.segment_count, 1);
    }

    #[test]
    fn elf_multi_page_quota_and_proportional_frames() {
        // AD-07: the over-quota twin rejects classed quota
        // (-ENOMEM), before placement would also fail.
        // SVC-02 raised the mapped-bytes quota to
        // 60 KiB, so the twin's memsz is pushed past
        // it here.
        let mut over = ELF_QUOTA_IMAGE;
        over[104..112].copy_from_slice(&70000u64.to_le_bytes());
        assert_eq!(parse_elf(&over), Err(ElfError::Quota));
        assert_eq!(ElfError::Quota.as_str(), "quota");
        assert_eq!(ElfError::Quota.errno(), ENOMEM);
        assert_eq!(ElfError::Wx.errno(), EINVAL);
        // The same image inside quota is a valid multi-page
        // segment: 20,000 bytes at 0x410000 spans 5 pages,
        // and the child claims tables + stack + data page
        // + 5 segment pages = 14 frames, proportionally.
        let mut mutated = ELF_QUOTA_IMAGE;
        mutated[104..112].copy_from_slice(&20000u64.to_le_bytes());
        let image = parse_elf(&mutated).unwrap();
        assert_eq!(image.segment_count, 1);
        assert_eq!(image.page_count(), 5);
        assert_eq!(image.child_frames(), 14);
        assert_eq!(image.page_at(0), Some((0x410000, 5)));
        assert_eq!(image.page_at(4), Some((0x414000, 5)));
        assert_eq!(image.page_at(5), None);
        // PERF-08: one-pass page plan equals page_at order,
        // cached page count equals the plan length, and
        // exact-cover detection is conservative: interior
        // pages fully inside filesz skip pre-zeroing, edge
        // and bss pages never do.
        let plan = image.page_plan();
        for index in 0..image.page_count() {
            assert_eq!(Some(plan[index as usize]), image.page_at(index));
        }
        assert_eq!(plan[image.page_count() as usize], (0, 0));
        let workload = parse_elf(&ELF_WORKLOAD_IMAGE).unwrap();
        assert!(!workload.page_fully_file_backed(CODE_VA));
        assert!(!workload.page_fully_file_backed(DATA_VA));
        let synthetic = ElfImage {
            entry: 0x410000,
            segments: [
                Some(ElfSegment {
                    offset: 0,
                    vaddr: 0x410800,
                    filesz: 0x2000,
                    memsz: 0x2800,
                    flags: 5,
                }),
                None,
                None,
                None,
            ],
            segment_count: 1,
            pages: 3,
        };
        assert!(!synthetic.page_fully_file_backed(0x410000));
        assert!(synthetic.page_fully_file_backed(0x411000));
        assert!(!synthetic.page_fully_file_backed(0x412000));
        // Exactly at the byte quota passes; one byte over
        // is quota, not placement.
        let mut mutated = ELF_QUOTA_IMAGE;
        mutated[104..112].copy_from_slice(&ELF_QUOTA_MEM_BYTES.to_le_bytes());
        assert!(parse_elf(&mutated).is_ok());
        let mut mutated = ELF_QUOTA_IMAGE;
        mutated[104..112].copy_from_slice(&(ELF_QUOTA_MEM_BYTES + 1).to_le_bytes());
        assert_eq!(parse_elf(&mutated), Err(ElfError::Quota));
        // Placement: a segment overlapping the guard/stack
        // pages or the reserved data slots rejects, while
        // the same span above the stack is placed.
        let mut mutated = ELF_QUOTA_IMAGE;
        mutated[104..112].copy_from_slice(&8192u64.to_le_bytes());
        mutated[80..88].copy_from_slice(&GUARD_VA.to_le_bytes());
        mutated[24..32].copy_from_slice(&GUARD_VA.to_le_bytes());
        assert_eq!(parse_elf(&mutated), Err(ElfError::Placement));
        let mut mutated = ELF_QUOTA_IMAGE;
        mutated[104..112].copy_from_slice(&4096u64.to_le_bytes());
        mutated[80..88].copy_from_slice(&DATA_VA.to_le_bytes());
        mutated[24..32].copy_from_slice(&DATA_VA.to_le_bytes());
        assert_eq!(parse_elf(&mutated), Err(ElfError::Placement));
        // Shared page, conflicting flags: move the hand-laid
        // data segment onto the text page's second half as
        // RW (overlap-free ranges, one shared page).
        let mut mutated = ELF_WORKLOAD_IMAGE;
        mutated[128..136].copy_from_slice(&0x200u64.to_le_bytes());
        mutated[136..144].copy_from_slice(&(CODE_VA + 0x800).to_le_bytes());
        mutated[168..176].copy_from_slice(&1u64.to_le_bytes());
        // Text memsz ends at CODE_VA + 0x13b, so ranges do
        // not overlap but both cover the code page.
        assert_eq!(parse_elf(&mutated), Err(ElfError::Placement));
    }

    #[test]
    fn supervisor_table_shape_and_start_order() {
        assert_eq!(SERVICE_TABLE.len(), 5);
        assert_eq!(SERVICE_TABLE[0].name, "faultsvc");
        assert_eq!(SERVICE_TABLE[0].policy, RestartPolicy::OnFailure);
        assert_eq!(SERVICE_TABLE[0].max_restarts, 2);
        assert_eq!(SERVICE_TABLE[0].backoff_ticks, 4);
        assert_eq!(SERVICE_TABLE[1].name, "oksvc");
        // SVC-01: production heartbeat service.
        assert_eq!(SERVICE_TABLE[1].policy, RestartPolicy::OnFailure);
        assert_eq!(SERVICE_TABLE[1].max_restarts, 3);
        assert!(SERVICE_TABLE[1].heartbeat);
        assert!(!SERVICE_TABLE[1].validation_only);
        assert_eq!(
            SERVICE_TABLE[1].heartbeat_window_ticks,
            4 * HEARTBEAT_PERIOD_TICKS
        );
        // REL-02: central registry short names + ack tags.
        let shorts: [&str; 5] = ["fault", "ok", "once", "net", "kill"];
        for (index, def) in SERVICE_TABLE.iter().enumerate() {
            assert_eq!(def.short_name, shorts[index]);
            assert_eq!(def.id, index as u64 + 1);
        }
        assert_eq!(SERVICE_TABLE[3].ack_tag, 0xd0);
        assert_eq!(SERVICE_TABLE[4].ack_tag, 0xc0);
        assert!(SERVICE_TABLE[..3].iter().all(|def| def.ack_tag == 0));
        for def in SERVICE_TABLE {
            assert!(def.stop_timeout_ticks > 0, "{}", def.name);
            assert!(def.max_backoff_ticks >= def.backoff_ticks);
        }
        assert_eq!(SERVICE_TABLE[2].policy, RestartPolicy::Never);
        assert_eq!(SERVICE_TABLE[3].name, "netsvc");
        assert_eq!(SERVICE_TABLE[3].image, IMAGE_NET);
        assert_eq!(
            SERVICE_TABLE[3].grants,
            grant_send(CHAN_CONSOLE_IN) | grant_recv(CHAN_PONG) | GRANT_NET
        );
        assert_eq!(SERVICE_TABLE[3].policy, RestartPolicy::OnFailure);
        assert_eq!(SERVICE_TABLE[3].max_restarts, 1);
        assert_eq!(SERVICE_TABLE[4].name, "killsvc");
        assert_eq!(SERVICE_TABLE[4].image, IMAGE_WAITER);
        assert_eq!(SERVICE_TABLE[4].policy, RestartPolicy::OnFailure);
        assert_eq!(SERVICE_TABLE[4].max_restarts, 1);
        let mut sup = Supervisor::new();
        // Unknown id and image/grants mismatch are NoEnt.
        assert_eq!(
            sup.check_start(99, IMAGE_FAULT, 0, 0),
            Err(ServiceError::NoEnt)
        );
        assert_eq!(
            sup.check_start(1, IMAGE_EXIT7, 0, 0),
            Err(ServiceError::NoEnt)
        );
        assert_eq!(
            sup.check_start(2, IMAGE_SVC_OK, 0, 0),
            Err(ServiceError::NoEnt)
        );
        // First starts follow table order.
        assert_eq!(
            sup.check_start(2, IMAGE_SVC_OK, grant_send(CHAN_CONSOLE_IN), 0),
            Err(ServiceError::Order)
        );
        assert!(sup.check_start(1, IMAGE_FAULT, 0, 0).is_ok());
        assert_eq!(sup.commit_start(1, 22, 10), Ok(0));
        // Already running is Busy; order now permits oksvc.
        assert_eq!(
            sup.check_start(1, IMAGE_FAULT, 0, 10),
            Err(ServiceError::Busy)
        );
        assert!(sup
            .check_start(2, IMAGE_SVC_OK, grant_send(CHAN_CONSOLE_IN), 10)
            .is_ok());
    }

    #[test]
    fn supervisor_on_failure_backoff_budget_and_failed() {
        let mut sup = Supervisor::new();
        let mut now = 100u64;
        for (run, pid) in [(0u64, 22u64), (1, 23), (2, 24)] {
            assert!(sup.check_start(1, IMAGE_FAULT, 0, now).is_ok());
            assert_eq!(sup.commit_start(1, pid, now), Ok(run));
            let (def, action, restarts, ready) = sup
                .terminate(pid, WAIT_KILL_BASE + 14, true, now + 1)
                .unwrap();
            assert_eq!(def.name, "faultsvc");
            assert_eq!(restarts, run);
            if run < 2 {
                assert_eq!(action, ServiceAction::Restart);
                // SVC-01 exponential backoff: 4, then 8.
                assert_eq!(ready, now + 1 + (4 << run));
                assert_eq!(sup.state(1), Some(ServiceState::Backoff));
                // Backoff is enforced to the tick.
                assert_eq!(
                    sup.check_start(1, IMAGE_FAULT, 0, ready - 1),
                    Err(ServiceError::Backoff)
                );
                now = ready;
            } else {
                assert_eq!(action, ServiceAction::Failed);
                assert_eq!(sup.state(1), Some(ServiceState::Failed));
            }
        }
        // Budget exhausted: further starts are refused, counted.
        assert_eq!(
            sup.check_start(1, IMAGE_FAULT, 0, now + 100),
            Err(ServiceError::Budget)
        );
        sup.note_reject();
        assert_eq!(sup.starts(), 3);
        assert_eq!(sup.restarts(), 2);
        assert_eq!(sup.failed(), 1);
        assert_eq!(sup.rejects(), 1);
        // Status word: failed(4) | restarts 2<<8 | starts 3<<16
        // | last_status 270<<32.
        assert_eq!(sup.status_word(1), Some(4 | 2 << 8 | 3 << 16 | 270 << 32));
        assert_eq!(sup.status_queries(), 1);
        assert_eq!(sup.status_word(99), None);
    }

    #[test]
    fn supervisor_heartbeat_on_failure_and_never() {
        let mut sup = Supervisor::new();
        // faultsvc must start first (order), then oksvc.
        sup.check_start(1, IMAGE_FAULT, 0, 0).unwrap();
        sup.commit_start(1, 22, 0).unwrap();
        sup.terminate(22, 270, true, 1).unwrap();
        let grants = grant_send(CHAN_CONSOLE_IN);
        // SVC-01: oksvc runs until stopped; a kill is a
        // failure restart (backoff 2, then 4), a clean
        // exit after a heartbeat stops without restart
        // (on-failure), and the status word pins
        // running/starts/heartbeats while it runs.
        assert!(sup.check_start(2, IMAGE_SVC_OK, grants, 10).is_ok());
        assert_eq!(sup.commit_start(2, 25, 10), Ok(0));
        assert_eq!(sup.heartbeat(25, 10), Some((2, 1)));
        assert_eq!(sup.heartbeat(999, 10), None);
        assert_eq!(sup.status_word(2), Some(1 | 1 << 16 | 1 << 24));
        let (_, action, _, ready) = sup.terminate(25, 265, true, 11).unwrap();
        assert_eq!(action, ServiceAction::Restart);
        assert_eq!(ready, 11 + 2);
        assert!(sup.check_start(2, IMAGE_SVC_OK, grants, ready).is_ok());
        assert_eq!(sup.commit_start(2, 26, ready), Ok(1));
        assert_eq!(sup.heartbeat(26, ready), Some((2, 2)));
        let (_, action, _, ready) = sup.terminate(26, 265, true, 20).unwrap();
        assert_eq!(action, ServiceAction::Restart);
        assert_eq!(ready, 20 + 4);
        assert!(sup.check_start(2, IMAGE_SVC_OK, grants, ready).is_ok());
        assert_eq!(sup.commit_start(2, 27, ready), Ok(2));
        assert_eq!(sup.heartbeat(27, ready), Some((2, 3)));
        let (_, action, _, _) = sup.terminate(27, 0, false, 30).unwrap();
        assert_eq!(action, ServiceAction::Stopped);
        assert_eq!(sup.state(2), Some(ServiceState::Stopped));
        assert_eq!(sup.heartbeats(), 3);
        assert_eq!(sup.status_word(2), Some(3 | 2 << 8 | 3 << 16 | 3 << 24));
        // oncesvc: policy never, failure still stops cleanly
        // in supervision terms and refuses any restart.
        assert!(sup.check_start(3, IMAGE_EXIT7, 0, 100).is_ok());
        assert_eq!(sup.commit_start(3, 27, 100), Ok(0));
        let (_, action, restarts, _) = sup.terminate(27, 7, false, 101).unwrap();
        assert_eq!(action, ServiceAction::Stopped);
        assert_eq!(restarts, 0);
        assert_eq!(
            sup.check_start(3, IMAGE_EXIT7, 0, 200),
            Err(ServiceError::Policy)
        );
        // on-failure + clean exit stops without restart.
        let mut sup = Supervisor::new();
        sup.commit_start(1, 22, 0).unwrap();
        let (_, action, _, _) = sup.terminate(22, 0, false, 1).unwrap();
        assert_eq!(action, ServiceAction::Stopped);
        assert!(!sup.all_terminal());
    }
    #[test]
    fn supervisor_operational_skips_validation_services() {
        // PERF-02/SVC-01: operational boots refuse the
        // validation-only faultsvc/oncesvc, start the
        // production heartbeat oksvc first, then
        // netsvc/killsvc; validation keeps strict
        // table order.
        let mut sup = Supervisor::for_scenario(false);
        assert_eq!(
            sup.check_start(1, IMAGE_FAULT, 0, 0),
            Err(ServiceError::Policy)
        );
        assert_eq!(
            sup.check_start(3, IMAGE_EXIT7, 0, 0),
            Err(ServiceError::Policy)
        );
        let net_grants = grant_send(CHAN_CONSOLE_IN) | grant_recv(CHAN_PONG) | GRANT_NET;
        // oksvc (operational) has not started: netsvc
        // first start is out of order.
        assert_eq!(
            sup.check_start(4, IMAGE_NET, net_grants, 0),
            Err(ServiceError::Order)
        );
        assert!(sup
            .check_start(2, IMAGE_SVC_OK, grant_send(CHAN_CONSOLE_IN), 0)
            .is_ok());
        assert_eq!(sup.commit_start(2, 3, 0), Ok(0));
        assert!(sup.check_start(4, IMAGE_NET, net_grants, 0).is_ok());
        assert_eq!(sup.commit_start(4, 4, 0), Ok(0));
        assert_eq!(sup.state(1), Some(ServiceState::Idle));
        assert_eq!(sup.status_word(1), Some(0));
        let val = Supervisor::for_scenario(true);
        assert_eq!(
            val.check_start(4, IMAGE_NET, net_grants, 0),
            Err(ServiceError::Order)
        );
    }

    #[test]
    fn supervisor_stalled_heartbeat_service_detected() {
        // PERF-04: oksvc (heartbeat) wedges while faultsvc
        // keeps progressing (terminate/restart cycles);
        // the stall is still reported.
        let mut sup = Supervisor::new();
        sup.commit_start(1, 22, 0).unwrap();
        sup.commit_start(2, 25, 0).unwrap();
        assert_eq!(sup.heartbeat(25, 10), Some((2, 1)));
        assert_eq!(sup.last_progress_tick(2), Some(10));
        // faultsvc progresses far past oksvc's heartbeat.
        sup.terminate(22, 270, true, 5000).unwrap();
        assert_eq!(sup.last_progress_tick(1), Some(5000));
        sup.commit_start(1, 23, 5004).unwrap();
        // SVC-01: oksvc's own heartbeat deadline (four
        // periods) wins over the caller's 8192 window.
        let window = 4 * HEARTBEAT_PERIOD_TICKS;
        assert_eq!(sup.stalled(10 + window - 1, 8192), None);
        assert_eq!(sup.stalled(10 + window, 8192), Some(2));
        // A fresh heartbeat refreshes the window.
        assert_eq!(sup.heartbeat(25, 5004), Some((2, 2)));
        assert_eq!(sup.stalled(5004 + window - 1, 8192), None);
        assert_eq!(sup.stalled(5004 + window, 8192), Some(2));
        // Termination is progress and ends the stall: a
        // non-running service is never reported.
        sup.terminate(25, 0, false, 5004 + window).unwrap();
        assert_eq!(sup.stalled(5004 + 3 * window, 8192), None);
    }

    #[test]
    fn supervisor_non_heartbeat_service_never_stalled() {
        // netsvc/killsvc/console block legitimately on
        // net/IPC waits: unbounded silence is not a stall.
        let mut sup = Supervisor::for_scenario(false);
        sup.commit_start(4, 3, 0).unwrap();
        sup.commit_start(5, 4, 0).unwrap();
        assert_eq!(sup.stalled(1_000_000, 8192), None);
        let mut sup = Supervisor::new();
        sup.commit_start(1, 22, 0).unwrap();
        assert_eq!(sup.stalled(1_000_000, 8192), None);
    }

    #[test]
    fn rec01_stall_kill_arms_kernel_auto_restart() {
        // Operational: oksvc stalls, watchdog note_stall
        // fires exactly once, termination classes
        // heartbeat-missing (not killed), zombie is
        // kernel-reaped and respawn is due at backoff.
        let mut sup = Supervisor::for_scenario(false);
        sup.commit_start(2, 30, 0).unwrap();
        assert_eq!(sup.heartbeat(30, 10), Some((2, 1)));
        let window = 4 * HEARTBEAT_PERIOD_TICKS;
        assert_eq!(sup.stalled(10 + window, 8192), Some(2));
        assert_eq!(sup.note_stall(2), Some(30));
        assert_eq!(sup.note_stall(2), None);
        let (_, action, restarts, ready) = sup.terminate(30, 265, true, 10 + window).unwrap();
        assert_eq!(action, ServiceAction::Restart);
        assert_eq!(restarts, 0);
        assert_eq!(sup.last_failure(2), Some(FailureClass::HeartbeatMissing));
        assert_eq!(sup.state(2), Some(ServiceState::Backoff));
        assert_eq!(sup.zombie_pid(2), 30);
        sup.note_zombie_reaped(2);
        assert_eq!(sup.zombie_pid(2), 0);
        assert_eq!(sup.auto_restart_due(ready - 1), None);
        assert_eq!(sup.auto_restart_due(ready).map(|def| def.id), Some(2));
        // Respawn commit disarms; next stall re-arms.
        sup.commit_start(2, 31, ready).unwrap();
        assert_eq!(sup.auto_restart_due(ready + 100_000), None);
        assert_eq!(sup.note_stall(2), Some(31));
        let (_, action, _, _) = sup.terminate(31, 265, true, ready + window).unwrap();
        assert_eq!(action, ServiceAction::Restart);
        assert_eq!(sup.zombie_pid(2), 31);
    }

    #[test]
    fn rec01_auto_restart_budget_exhaustion_and_operator_override() {
        // Budget: oksvc max 3 restarts; the fourth
        // failure is Failed, zombie still kernel-reaped,
        // no auto-restart due. Operator start recovers.
        let mut sup = Supervisor::for_scenario(false);
        let mut pid = 40;
        let mut now = 0;
        sup.commit_start(2, pid, now).unwrap();
        for _ in 0..4 {
            assert_eq!(sup.note_stall(2), Some(pid));
            let (_, action, _, ready) = sup.terminate(pid, 265, true, now + 5000).unwrap();
            assert_eq!(sup.zombie_pid(2), pid);
            sup.note_zombie_reaped(2);
            if action == ServiceAction::Restart {
                assert!(sup.auto_restart_due(ready).is_some());
                pid += 1;
                now = ready;
                sup.commit_start(2, pid, now).unwrap();
            } else {
                assert_eq!(action, ServiceAction::Failed);
                assert_eq!(sup.state(2), Some(ServiceState::Failed));
                assert_eq!(sup.auto_restart_due(now + 1_000_000), None);
            }
        }
        assert_eq!(
            sup.control(2, ServiceControlOp::Start, now),
            Ok(ServiceState::Idle)
        );
        // Operator stop during auto-restart Backoff wins.
        let mut sup = Supervisor::for_scenario(false);
        sup.commit_start(2, 50, 0).unwrap();
        assert_eq!(sup.note_stall(2), Some(50));
        sup.terminate(50, 265, true, 5000).unwrap();
        sup.note_zombie_reaped(2);
        assert_eq!(
            sup.control(2, ServiceControlOp::Stop, 5001),
            Ok(ServiceState::Stopped)
        );
        assert_eq!(sup.auto_restart_due(1_000_000), None);
        assert_eq!(sup.desired_running(2), Some(false));
        // Operator restart during Backoff hands respawn
        // back to init (auto disarmed, state Backoff).
        let mut sup = Supervisor::for_scenario(false);
        sup.commit_start(2, 60, 0).unwrap();
        assert_eq!(sup.note_stall(2), Some(60));
        sup.terminate(60, 265, true, 5000).unwrap();
        sup.note_zombie_reaped(2);
        assert_eq!(
            sup.control(2, ServiceControlOp::Restart, 5001),
            Ok(ServiceState::Backoff)
        );
        assert_eq!(sup.auto_restart_due(1_000_000), None);
        // Auto-spawn refusal marks Failed, disarmed.
        let mut sup = Supervisor::for_scenario(false);
        sup.commit_start(2, 70, 0).unwrap();
        assert_eq!(sup.note_stall(2), Some(70));
        let (_, _, _, ready) = sup.terminate(70, 265, true, 5000).unwrap();
        sup.note_zombie_reaped(2);
        assert!(sup.auto_restart_due(ready).is_some());
        sup.note_auto_spawn_refused(2, ready);
        assert_eq!(sup.state(2), Some(ServiceState::Failed));
        assert_eq!(sup.auto_restart_due(ready + 1_000_000), None);
        // Validation scenario never arms kernel recovery:
        // init-driven lifecycle and demo pins unchanged.
        let mut sup = Supervisor::for_scenario(true);
        sup.commit_start(2, 80, 0).unwrap();
        assert_eq!(sup.note_stall(2), Some(80));
        sup.terminate(80, 265, true, 5000).unwrap();
        assert_eq!(sup.zombie_pid(2), 0);
        assert_eq!(sup.auto_restart_due(1_000_000), None);
        // Non-heartbeat services never stall-note.
        let mut sup = Supervisor::for_scenario(false);
        sup.commit_start(4, 90, 0).unwrap();
        assert_eq!(sup.note_stall(4), None);
    }

    #[test]
    fn ad08_operator_stop_start_restart_lifecycle() {
        // Operational supervisor: netsvc running.
        let mut sup = Supervisor::for_scenario(false);
        let net = Supervisor::def(4).unwrap();
        sup.commit_start(2, 28, 10).unwrap();
        sup.commit_start(4, 29, 10).unwrap();
        // Start of a running service and stop of an idle
        // dependent are refused, changing nothing.
        assert_eq!(
            sup.control(4, ServiceControlOp::Start, 0),
            Err(ServiceError::Busy)
        );
        assert_eq!(
            sup.control(5, ServiceControlOp::Stop, 0),
            Err(ServiceError::NotRunning)
        );
        // Clean operator stop: explicit Stopping state,
        // desired=false, termination is not a failure
        // and never restarts.
        assert_eq!(
            sup.control(4, ServiceControlOp::Stop, 0),
            Ok(ServiceState::Stopping)
        );
        assert_eq!(sup.state(4), Some(ServiceState::Stopping));
        assert_eq!(sup.desired_running(4), Some(false));
        assert!(!sup.quiescent());
        let (_def, action, _r, _ready) = sup.terminate(29, 0, false, 20).unwrap();
        assert_eq!(action, ServiceAction::Stopped);
        assert_eq!(sup.state(4), Some(ServiceState::Stopped));
        assert_eq!(sup.last_failure(4), Some(FailureClass::OperatorStop));
        // oksvc is still running, so not quiescent.
        assert!(!sup.quiescent());
        // Manual start resets the budget and re-arms the
        // spawn gate from Stopped.
        assert_eq!(
            sup.control(4, ServiceControlOp::Start, 0),
            Ok(ServiceState::Idle)
        );
        assert_eq!(sup.desired_running(4), Some(true));
        assert!(sup.check_start(4, net.image, net.grants, 30).is_ok());
        sup.commit_start(4, 33, 30).unwrap();
        // Operator restart: Stopping with desired=true,
        // termination lands in Backoff for the respawn.
        assert_eq!(
            sup.control(4, ServiceControlOp::Restart, 0),
            Ok(ServiceState::Stopping)
        );
        let (_def, action, _r, ready) = sup.terminate(33, 0, false, 40).unwrap();
        assert_eq!(action, ServiceAction::Restart);
        assert_eq!(ready, 40 + net.backoff_ticks);
        assert_eq!(sup.state(4), Some(ServiceState::Backoff));
        assert_eq!(sup.last_failure(4), Some(FailureClass::OperatorRestart));
        assert_eq!(sup.control_ops(), 3);
    }

    #[test]
    fn ad08_dependency_order_and_reverse_stop() {
        let mut sup = Supervisor::for_scenario(false);
        sup.commit_start(2, 28, 0).unwrap();
        let kill = Supervisor::def(5).unwrap();
        // killsvc depends on netsvc: start refused while
        // netsvc is not running, by both gates.
        assert_eq!(
            sup.control(5, ServiceControlOp::Start, 0),
            Err(ServiceError::Dependency)
        );
        // First start hits the table-order gate first;
        // the dependency gate binds restarts (below).
        assert_eq!(
            sup.check_start(5, kill.image, kill.grants, 0),
            Err(ServiceError::Order)
        );
        sup.commit_start(4, 29, 0).unwrap();
        assert!(sup.check_start(5, kill.image, kill.grants, 1).is_ok());
        sup.commit_start(5, 31, 1).unwrap();
        // Reverse order: netsvc cannot stop under a
        // running dependent.
        assert_eq!(
            sup.control(4, ServiceControlOp::Stop, 0),
            Err(ServiceError::Dependency)
        );
        sup.terminate(31, 265, true, 5).unwrap();
        // killsvc is in Backoff; stop netsvc, then its
        // restart is refused on dependency.
        assert_eq!(
            sup.control(4, ServiceControlOp::Stop, 0),
            Ok(ServiceState::Stopping)
        );
        sup.terminate(29, 0, false, 6).unwrap();
        assert_eq!(
            sup.check_start(5, kill.image, kill.grants, 100),
            Err(ServiceError::Dependency)
        );
    }

    #[test]
    fn ad08_heartbeat_missing_is_a_failure_class() {
        let mut sup = Supervisor::new();
        sup.commit_start(1, 22, 0).unwrap();
        sup.commit_start(2, 25, 0).unwrap();
        // Clean exit without the per-run heartbeat.
        let (_def, action, _r, _ready) = sup.terminate(25, 0, false, 5).unwrap();
        assert_eq!(sup.last_failure(2), Some(FailureClass::HeartbeatMissing));
        assert!(FailureClass::HeartbeatMissing.is_failure());
        // On-failure + budget left: still restarts.
        assert_eq!(action, ServiceAction::Restart);
        // Second run beats, then exits clean.
        sup.commit_start(2, 26, 10).unwrap();
        assert_eq!(sup.heartbeat(26, 11), Some((2, 1)));
        let (_def, action, _r, _ready) = sup.terminate(26, 0, false, 12).unwrap();
        assert_eq!(sup.last_failure(2), Some(FailureClass::CleanExit));
        assert_eq!(action, ServiceAction::Stopped);
    }

    #[test]
    fn svc01_svc_commands_parse_exactly_all_services() {
        // Net keeps AD-08 codes 14/15/16; fault/ok/
        // once/kill follow in start/stop/restart blocks.
        for (line, service, op, code) in [
            (b"svc start net".as_slice(), 4, ServiceControlOp::Start, 14),
            (b"svc stop net".as_slice(), 4, ServiceControlOp::Stop, 15),
            (
                b"svc restart net".as_slice(),
                4,
                ServiceControlOp::Restart,
                16,
            ),
            (
                b"svc start fault".as_slice(),
                1,
                ServiceControlOp::Start,
                17,
            ),
            (b"svc stop fault".as_slice(), 1, ServiceControlOp::Stop, 18),
            (
                b"svc restart fault".as_slice(),
                1,
                ServiceControlOp::Restart,
                19,
            ),
            (b"svc start ok".as_slice(), 2, ServiceControlOp::Start, 20),
            (b"svc stop ok".as_slice(), 2, ServiceControlOp::Stop, 21),
            (
                b"svc restart ok".as_slice(),
                2,
                ServiceControlOp::Restart,
                22,
            ),
            (b"svc start once".as_slice(), 3, ServiceControlOp::Start, 23),
            (b"svc stop once".as_slice(), 3, ServiceControlOp::Stop, 24),
            (
                b"svc restart once".as_slice(),
                3,
                ServiceControlOp::Restart,
                25,
            ),
            (b"svc start kill".as_slice(), 5, ServiceControlOp::Start, 26),
            (b"svc stop kill".as_slice(), 5, ServiceControlOp::Stop, 27),
            (
                b"svc restart kill".as_slice(),
                5,
                ServiceControlOp::Restart,
                28,
            ),
        ] {
            let command = OperatorCommand::SvcControl { op, service };
            assert_eq!(parse_operator_command(line), command);
            assert_eq!(command.code(), code);
            assert!(command.is_known());
        }
        for line in [
            b"svc start".as_slice(),
            b"svc stop killsvc".as_slice(),
            b"svc restart".as_slice(),
            b"start net".as_slice(),
            b"svc start netsvc".as_slice(),
            b"svc bounce net".as_slice(),
        ] {
            assert_eq!(parse_operator_command(line), OperatorCommand::Unknown);
        }
        assert_eq!(SYS_SVC_CONTROL, 19);
        assert_eq!(
            ServiceControlOp::from_code(SVC_CONTROL_RESTART),
            Some(ServiceControlOp::Restart)
        );
        assert_eq!(ServiceControlOp::from_code(99), None);
    }

    #[test]
    fn svc01_stop_timeout_escalates_once_and_keeps_class() {
        let mut sup = Supervisor::for_scenario(false);
        sup.commit_start(2, 3, 0).unwrap();
        sup.commit_start(4, 4, 0).unwrap();
        // No stop in flight: no escalation, ever.
        assert_eq!(sup.stop_escalation(1_000_000), None);
        // Operator stop arms the 64-tick deadline.
        assert_eq!(
            sup.control(2, ServiceControlOp::Stop, 100),
            Ok(ServiceState::Stopping)
        );
        assert_eq!(sup.stop_escalation(163), None);
        assert_eq!(sup.stop_escalation(164), Some((2, 3, 64)));
        // Fires once per stop.
        assert_eq!(sup.stop_escalation(200), None);
        // The escalated kill keeps the operator class.
        let (_, action, _, _) = sup.terminate(3, 265, true, 164).unwrap();
        assert_eq!(action, ServiceAction::Stopped);
        assert_eq!(sup.last_failure(2), Some(FailureClass::OperatorStop));
        assert_eq!(sup.stop_escalation(1_000_000), None);
        // Restart arms it too, class operator-restart,
        // backoff is the base (budget was reset).
        assert_eq!(
            sup.control(4, ServiceControlOp::Restart, 300),
            Ok(ServiceState::Stopping)
        );
        assert_eq!(sup.stop_escalation(364), Some((4, 4, 64)));
        let (_, action, _, ready) = sup.terminate(4, 265, true, 364).unwrap();
        assert_eq!(action, ServiceAction::Restart);
        assert_eq!(ready, 364 + 2);
        assert_eq!(sup.last_failure(4), Some(FailureClass::OperatorRestart));
        // A clean stop before the deadline never escalates.
        let mut sup = Supervisor::for_scenario(false);
        sup.commit_start(2, 3, 0).unwrap();
        sup.control(2, ServiceControlOp::Stop, 10).unwrap();
        sup.terminate(3, 0, false, 20).unwrap();
        assert_eq!(sup.stop_escalation(1_000_000), None);
    }

    #[test]
    fn svc01_exponential_backoff_caps_and_manual_reset() {
        let fault = Supervisor::def(1).unwrap();
        assert_eq!(effective_backoff_ticks(&fault, 0), 4);
        assert_eq!(effective_backoff_ticks(&fault, 1), 8);
        assert_eq!(effective_backoff_ticks(&fault, 2), 16);
        assert_eq!(effective_backoff_ticks(&fault, 3), 32);
        assert_eq!(effective_backoff_ticks(&fault, 4), 32);
        assert_eq!(effective_backoff_ticks(&fault, 1_000), 32);
        let ok = Supervisor::def(2).unwrap();
        assert_eq!(effective_backoff_ticks(&ok, 0), 2);
        assert_eq!(effective_backoff_ticks(&ok, 1), 4);
        assert_eq!(effective_backoff_ticks(&ok, 2), 8);
        assert_eq!(effective_backoff_ticks(&ok, 3), 16);
        assert_eq!(effective_backoff_ticks(&ok, 9), 16);
        let once = Supervisor::def(3).unwrap();
        assert_eq!(effective_backoff_ticks(&once, 0), 0);
        assert_eq!(effective_backoff_ticks(&once, 5), 0);
        // Manual start resets the restart budget; the
        // respawn itself counts as a restart at commit,
        // so the next failure's exponent is that count
        // (the formula keys on restarts at termination).
        let mut sup = Supervisor::new();
        sup.commit_start(1, 22, 0).unwrap();
        sup.terminate(22, 270, true, 1).unwrap();
        sup.commit_start(1, 23, 5).unwrap();
        let (_, _, _, ready) = sup.terminate(23, 270, true, 6).unwrap();
        assert_eq!(ready, 6 + 8);
        sup.control(1, ServiceControlOp::Start, 100).unwrap();
        sup.commit_start(1, 24, 100).unwrap();
        let (_, _, _, ready) = sup.terminate(24, 270, true, 101).unwrap();
        assert_eq!(ready, 101 + 8);
    }

    #[test]
    fn svc01_dependency_restart_refused_and_shutdown_order() {
        let mut sup = Supervisor::for_scenario(false);
        sup.commit_start(2, 3, 0).unwrap();
        sup.commit_start(4, 4, 0).unwrap();
        sup.commit_start(5, 5, 0).unwrap();
        // Restarting netsvc under a running dependent
        // is refused exactly like stopping it.
        assert_eq!(
            sup.control(4, ServiceControlOp::Restart, 10),
            Err(ServiceError::Dependency)
        );
        assert_eq!(sup.state(4), Some(ServiceState::Running));
        // Manual start of the dependent requires the
        // dependency Running (already covered for the
        // first start; here after a stop).
        sup.control(5, ServiceControlOp::Stop, 10).unwrap();
        sup.terminate(5, 265, true, 11).unwrap();
        sup.control(4, ServiceControlOp::Stop, 12).unwrap();
        sup.terminate(4, 0, false, 13).unwrap();
        assert_eq!(
            sup.control(5, ServiceControlOp::Start, 14),
            Err(ServiceError::Dependency)
        );
        // Shutdown order: dependents first, then reverse
        // table order; every service exactly once.
        let order = Supervisor::shutdown_order();
        assert_eq!(order, [5, 4, 3, 2, 1]);
        for def in SERVICE_TABLE {
            let at = order.iter().position(|&id| id == def.id).unwrap();
            for dep in SERVICE_TABLE {
                if def.depends_on & (1u64 << dep.id) != 0 {
                    let dep_at = order.iter().position(|&id| id == dep.id).unwrap();
                    assert!(at < dep_at, "{} before dependency {}", def.name, dep.name);
                }
            }
        }
    }

    #[test]
    fn operator_command_parsing_is_exact() {
        for (line, command, code) in [
            (b"help".as_slice(), OperatorCommand::Help, 1),
            (b"health".as_slice(), OperatorCommand::Health, 9),
            (b"status".as_slice(), OperatorCommand::Status, 2),
            (b"spawn".as_slice(), OperatorCommand::Spawn, 3),
            (b"kill".as_slice(), OperatorCommand::Kill, 4),
            (b"reboot".as_slice(), OperatorCommand::Reboot, 5),
            (b"shutdown".as_slice(), OperatorCommand::Shutdown, 6),
            (b"bogus".as_slice(), OperatorCommand::Unknown, 0),
            (b"write note hi".as_slice(), OperatorCommand::WriteNote, 7),
            (b"read note".as_slice(), OperatorCommand::ReadNote, 8),
            (b"write note".as_slice(), OperatorCommand::Unknown, 0),
            (b"write note ".as_slice(), OperatorCommand::Unknown, 0),
            (b"read notes".as_slice(), OperatorCommand::Unknown, 0),
            (b"fs put alpha one".as_slice(), OperatorCommand::FsPut, 30),
            (
                b"fs put beta.txt two two".as_slice(),
                OperatorCommand::FsPut,
                30,
            ),
            (b"fs get alpha".as_slice(), OperatorCommand::FsGet, 31),
            (b"fs ls".as_slice(), OperatorCommand::FsList, 32),
            (b"fs rm alpha".as_slice(), OperatorCommand::FsDelete, 33),
            (
                b"fs putbig blob 1500".as_slice(),
                OperatorCommand::FsPutBig,
                46,
            ),
            (b"fs getbig blob".as_slice(), OperatorCommand::FsGetBig, 47),
            (b"fs mkdir /docs".as_slice(), OperatorCommand::FsMkdir, 48),
            (
                b"user create alice".as_slice(),
                OperatorCommand::UserCreate,
                52,
            ),
            (
                b"user create alice /home/alice".as_slice(),
                OperatorCommand::UserCreate,
                52,
            ),
            (b"user list".as_slice(), OperatorCommand::UserList, 53),
            (
                b"user disable alice".as_slice(),
                OperatorCommand::UserDisable,
                54,
            ),
            (
                b"fs chmod 600 /home/alice/secret".as_slice(),
                OperatorCommand::FsChmod,
                55,
            ),
            (
                b"fs chown alice /docs".as_slice(),
                OperatorCommand::FsChown,
                56,
            ),
            (
                b"as alice read /home/alice/secret".as_slice(),
                OperatorCommand::AsRead,
                57,
            ),
            (
                b"as bob write /home/alice/secret".as_slice(),
                OperatorCommand::AsWrite,
                58,
            ),
            (
                b"as alice write /home/alice/secret rotated".as_slice(),
                OperatorCommand::AsWrite,
                58,
            ),
            (b"user create Alice".as_slice(), OperatorCommand::Unknown, 0),
            (b"user create".as_slice(), OperatorCommand::Unknown, 0),
            (
                b"fs chmod 999 /docs".as_slice(),
                OperatorCommand::Unknown,
                0,
            ),
            (b"fs chmod 60 /docs".as_slice(), OperatorCommand::Unknown, 0),
            (b"as alice read".as_slice(), OperatorCommand::Unknown, 0),
            (
                b"as alice read /docs extra".as_slice(),
                OperatorCommand::Unknown,
                0,
            ),
            (b"fs rmdir /docs".as_slice(), OperatorCommand::FsRmdir, 49),
            (b"fs stat /docs".as_slice(), OperatorCommand::FsStat, 50),
            (b"fs stat /".as_slice(), OperatorCommand::FsStat, 50),
            (
                b"fs mv /docs/a /docs/b".as_slice(),
                OperatorCommand::FsRename,
                51,
            ),
            (b"fs ls /docs".as_slice(), OperatorCommand::FsList, 32),
            (b"fs put /docs/a hi".as_slice(), OperatorCommand::FsPut, 30),
            (b"fs get /docs/a".as_slice(), OperatorCommand::FsGet, 31),
            (b"fs rm /docs/a".as_slice(), OperatorCommand::FsDelete, 33),
            (
                b"fs putbig /docs/blob 900".as_slice(),
                OperatorCommand::FsPutBig,
                46,
            ),
            (
                b"fs getbig /docs/blob".as_slice(),
                OperatorCommand::FsGetBig,
                47,
            ),
            (b"shell".as_slice(), OperatorCommand::Shell, 59),
            (b"pwd".as_slice(), OperatorCommand::ShellPwd, 60),
            (b"cd ..".as_slice(), OperatorCommand::ShellCd, 61),
            (b"cd".as_slice(), OperatorCommand::ShellCd, 61),
            (b"ls docs".as_slice(), OperatorCommand::ShellLs, 62),
            (b"cat ../note".as_slice(), OperatorCommand::ShellCat, 63),
            (
                b"echo hello world > docs/note".as_slice(),
                OperatorCommand::ShellEcho,
                64,
            ),
            (b"echo hi >note".as_slice(), OperatorCommand::ShellEcho, 64),
            (b"mkdir docs".as_slice(), OperatorCommand::ShellMkdir, 65),
            (b"rmdir docs".as_slice(), OperatorCommand::ShellRmdir, 66),
            (b"rm docs/note".as_slice(), OperatorCommand::ShellRm, 67),
            (b"mv a b".as_slice(), OperatorCommand::ShellMv, 68),
            (b"stat .".as_slice(), OperatorCommand::ShellStat, 69),
            (b"whoami".as_slice(), OperatorCommand::ShellWhoami, 70),
            (b"su alice".as_slice(), OperatorCommand::ShellSu, 71),
            (b"history".as_slice(), OperatorCommand::ShellHistory, 72),
            (b"exit".as_slice(), OperatorCommand::ShellExit, 73),
            (b"spawn-as alice".as_slice(), OperatorCommand::SpawnAs, 74),
            (b"login alice".as_slice(), OperatorCommand::ShellLogin, 75),
            (b"logout".as_slice(), OperatorCommand::ShellLogout, 76),
            (b"passwd alice".as_slice(), OperatorCommand::ShellPasswd, 77),
            (b"service list".as_slice(), OperatorCommand::Service, 79),
            (
                b"service define base ok never 0".as_slice(),
                OperatorCommand::Service,
                79,
            ),
            (
                b"service define app waiter on-failure 2 base".as_slice(),
                OperatorCommand::Service,
                79,
            ),
            (
                b"service start app".as_slice(),
                OperatorCommand::Service,
                79,
            ),
            (
                b"service status app".as_slice(),
                OperatorCommand::Service,
                79,
            ),
            (
                b"service enable base".as_slice(),
                OperatorCommand::Service,
                79,
            ),
            (
                b"service define app net never 0".as_slice(),
                OperatorCommand::Unknown,
                0,
            ),
            (
                b"service define app ok sometimes 0".as_slice(),
                OperatorCommand::Unknown,
                0,
            ),
            (
                b"service define app ok never 4".as_slice(),
                OperatorCommand::Unknown,
                0,
            ),
            (b"service start".as_slice(), OperatorCommand::Unknown, 0),
            (b"log".as_slice(), OperatorCommand::ShellLog, 80),
            (b"group list".as_slice(), OperatorCommand::Group, 81),
            (b"group create team".as_slice(), OperatorCommand::Group, 81),
            (b"group add bob team".as_slice(), OperatorCommand::Group, 81),
            (
                b"group remove bob team".as_slice(),
                OperatorCommand::Group,
                81,
            ),
            (
                b"group primary bob team".as_slice(),
                OperatorCommand::Group,
                81,
            ),
            (b"group create Team".as_slice(), OperatorCommand::Unknown, 0),
            (b"group add bob".as_slice(), OperatorCommand::Unknown, 0),
            (
                b"group frobnicate team".as_slice(),
                OperatorCommand::Unknown,
                0,
            ),
            (
                b"fs chgrp team /docs/note".as_slice(),
                OperatorCommand::FsChgrp,
                82,
            ),
            (b"groups".as_slice(), OperatorCommand::ShellGroups, 83),
            (
                b"chmod 640 note".as_slice(),
                OperatorCommand::ShellChmod,
                84,
            ),
            (b"chmod 999 note".as_slice(), OperatorCommand::Unknown, 0),
            (
                b"chgrp team note".as_slice(),
                OperatorCommand::ShellChgrp,
                85,
            ),
            (
                b"service frobnicate app".as_slice(),
                OperatorCommand::Unknown,
                0,
            ),
            (b"login Alice".as_slice(), OperatorCommand::Unknown, 0),
            (b"passwd".as_slice(), OperatorCommand::Unknown, 0),
            (b"spawn-as".as_slice(), OperatorCommand::Unknown, 0),
            (b"spawn-as Alice".as_slice(), OperatorCommand::Unknown, 0),
            (b"cat a//b".as_slice(), OperatorCommand::Unknown, 0),
            (b"echo hi >".as_slice(), OperatorCommand::Unknown, 0),
            (b"su Alice".as_slice(), OperatorCommand::Unknown, 0),
            (b"fs mkdir docs".as_slice(), OperatorCommand::Unknown, 0),
            (b"fs mkdir /a//b".as_slice(), OperatorCommand::Unknown, 0),
            (b"fs mkdir /../a".as_slice(), OperatorCommand::Unknown, 0),
            (
                b"fs mv /docs/a /other/b".as_slice(),
                OperatorCommand::Unknown,
                0,
            ),
            (b"fs putbig blob 0".as_slice(), OperatorCommand::Unknown, 0),
            (
                b"fs putbig blob 3841".as_slice(),
                OperatorCommand::Unknown,
                0,
            ),
            (
                b"fs putbig blob 01500".as_slice(),
                OperatorCommand::Unknown,
                0,
            ),
            (b"fs put alpha".as_slice(), OperatorCommand::Unknown, 0),
            (b"fs put Alpha one".as_slice(), OperatorCommand::Unknown, 0),
            (b"fs put a/b one".as_slice(), OperatorCommand::Unknown, 0),
            (
                b"fs put alpha  padded".as_slice(),
                OperatorCommand::Unknown,
                0,
            ),
            (b"fs get".as_slice(), OperatorCommand::Unknown, 0),
            (b"fs get a b".as_slice(), OperatorCommand::Unknown, 0),
            (b"fs ls x".as_slice(), OperatorCommand::Unknown, 0),
            (b"fs rm .hidden".as_slice(), OperatorCommand::Unknown, 0),
            (b"fs".as_slice(), OperatorCommand::Unknown, 0),
            (b"net status".as_slice(), OperatorCommand::NetStatus, 10),
            (b"ping 10.0.2.2".as_slice(), OperatorCommand::Ping, 11),
            (b"ping 192.168.0.1".as_slice(), OperatorCommand::Ping, 11),
            (b"kill net".as_slice(), OperatorCommand::KillNet, 12),
            (b"udp".as_slice(), OperatorCommand::Udp, 13),
            (b"udp 7777".as_slice(), OperatorCommand::Unknown, 0),
            (b"ping".as_slice(), OperatorCommand::Unknown, 0),
            (b"ping 10.0.2".as_slice(), OperatorCommand::Unknown, 0),
            (b"ping 10.0.2.256".as_slice(), OperatorCommand::Unknown, 0),
            (b"ping 010.0.2.2".as_slice(), OperatorCommand::Unknown, 0),
            (b"ping 10.0.2.2.1".as_slice(), OperatorCommand::Unknown, 0),
            (b"net".as_slice(), OperatorCommand::Unknown, 0),
            (b"kill netsvc".as_slice(), OperatorCommand::Unknown, 0),
            (b"spawn elf".as_slice(), OperatorCommand::Unknown, 0),
            (b"STATUS".as_slice(), OperatorCommand::Unknown, 0),
            (b"".as_slice(), OperatorCommand::Empty, 0),
            (b"   ".as_slice(), OperatorCommand::Empty, 0),
        ] {
            assert_eq!(parse_operator_command(line), command, "{line:?}");
            assert_eq!(command.code(), code);
            assert_eq!(command.is_known(), code != 0);
        }
        // Surrounding spaces are ignored, inner ones are not.
        assert_eq!(
            parse_operator_command(b"  shutdown "),
            OperatorCommand::Shutdown
        );
        assert_eq!(
            parse_operator_command(b"shut down"),
            OperatorCommand::Unknown
        );
        assert_eq!(OperatorCommand::Shutdown.as_str(), "shutdown");
        assert_eq!(OperatorCommand::WriteNote.as_str(), "write-note");
        assert_eq!(OperatorCommand::NetStatus.as_str(), "net-status");
        assert_eq!(OperatorCommand::Udp.as_str(), "udp");
        assert_eq!(ping_target(b"ping 10.0.2.2"), Some([10, 0, 2, 2]));
        assert_eq!(ping_target(b"ping 0.0.0.0"), Some([0, 0, 0, 0]));
        assert_eq!(ping_target(b"ping 10.0.2.2 "), None);
        assert_eq!(
            note_text(b"write note hello-zyros"),
            Some(b"hello-zyros".as_slice())
        );
        assert_eq!(note_text(b"write note  padded"), None);
        assert_eq!(
            fs_put_parts(b"fs put beta.txt two two"),
            Some((b"beta.txt".as_slice(), b"two two".as_slice()))
        );
        assert_eq!(fs_put_parts(b"fs put alpha "), None);
        assert_eq!(
            fs_name_arg(b"fs get alpha", b"fs get "),
            Some(b"alpha".as_slice())
        );
        assert_eq!(fs_name_arg(b"fs rm alpha", b"fs get "), None);
        assert_eq!(OperatorCommand::FsPut.as_str(), "fs-put");
        assert_eq!(OperatorCommand::FsList.as_str(), "fs-list");
        assert_eq!((SYS_STORE, STORE_WRITE_NOTE, STORE_READ_NOTE), (13, 0, 1));
        assert_eq!(
            (STORE_FS_PUT, STORE_FS_GET, STORE_FS_LIST, STORE_FS_DELETE),
            (2, 3, 4, 5)
        );
        assert_eq!(STORE_FORMAT, 6);
        assert_eq!((STORE_FS_PUT_BIG, STORE_FS_GET_BIG), (9, 10));
        assert_eq!(STORE_FS_VFS, 11);
        assert_eq!((STORE_USERS, EACCES), (12, 13));
        assert_eq!(STORE_UNITS, 13);
        assert_eq!(STORE_LOG, 14);
        // USR-03 append pins: process-uid syscalls.
        assert_eq!(
            (SYS_GETUID, SYS_SETUID, SYS_SPAWN_AS, SYS_IPC_POLICY),
            (21, 22, 23, 24)
        );
        assert_eq!(IMAGE_UIDPROBE, 14);
        assert_eq!(
            fs_putbig_parts(b"fs putbig blob 1500"),
            Some((b"blob".as_slice(), 1500))
        );
        assert_eq!(STORE_INSTALL_FORMAT, 7);
        assert_eq!(STORE_GPT_REPAIR, 8);
        // STO-07: exact consent line shape only.
        assert_eq!(
            parse_operator_command(b"install INSTALL ZYROS 0123abcd"),
            OperatorCommand::InstallFormat
        );
        assert_eq!(OperatorCommand::InstallFormat.code(), 44);
        assert_eq!(
            install_suffix(b"install INSTALL ZYROS 0123abcd"),
            Some(b"0123abcd".as_slice())
        );
        // STO-17: exact repair consent line shape only.
        assert_eq!(
            parse_operator_command(b"repair-gpt REPAIR GPT 0123abcd"),
            OperatorCommand::RepairGpt
        );
        assert_eq!(OperatorCommand::RepairGpt.code(), 45);
        assert_eq!(
            repair_suffix(b"repair-gpt REPAIR GPT 0123abcd"),
            Some(b"0123abcd".as_slice())
        );
        for line in [
            b"repair-gpt".as_slice(),
            b"repair-gpt REPAIR GPT".as_slice(),
            b"repair-gpt REPAIR GPT 0123ABCd".as_slice(),
            b"repair-gpt INSTALL ZYROS 0123abcd".as_slice(),
            b"install REPAIR GPT 0123abcd".as_slice(),
        ] {
            assert_eq!(parse_operator_command(line), OperatorCommand::Unknown);
        }
        for line in [
            b"install".as_slice(),
            b"install INSTALL ZYROS".as_slice(),
            b"install INSTALL ZYROS 0123ABCd".as_slice(),
            b"install INSTALL ZYROS 0123abc".as_slice(),
            b"install INSTALL ZYROS 0123abcde".as_slice(),
            b"INSTALL ZYROS 0123abcd".as_slice(),
        ] {
            assert_eq!(parse_operator_command(line), OperatorCommand::Unknown);
        }
        // STO-01: bare format prompts, exact confirm runs.
        assert_eq!(parse_operator_command(b"format"), OperatorCommand::Format);
        assert_eq!(
            parse_operator_command(b"format confirm"),
            OperatorCommand::FormatConfirm
        );
        assert_eq!(OperatorCommand::Format.code(), 37);
        assert_eq!(OperatorCommand::FormatConfirm.code(), 38);
        assert_eq!(
            parse_operator_command(b"format confirm now"),
            OperatorCommand::Unknown
        );
        assert_eq!((FS_BUFFER_BYTES, ENOSPC), (256, 28));
        assert_eq!(SYS_NODE, 14);
        // Health line: exact fixed-width demo shape.
        let (line, len) = format_health_line(
            0x0123_4567_89ab_cdef,
            1,
            123,
            [
                (ServiceState::Failed, 2),
                (ServiceState::Stopped, 1),
                (ServiceState::Stopped, 0),
                (ServiceState::Running, 0),
                (ServiceState::Idle, 0),
            ],
            64899,
            true,
        );
        assert_eq!(
            &line[..len],
            b"health: id=0123456789abcdef boot=0001 up=000123 \
svc=fail/2,stop/1,stop/0,run/0,idle/0 cpu=1 ram=064899 \
dev=blk,com1,lapic,net1\n"
                .as_slice()
        );
        assert_eq!(len, 127);
        // FIX-04: no modulo wrap past the field widths:
        // 30 minutes of 1 ms ticks, boot 10000, ram past
        // six digits all print in full.
        let (line, len) = format_health_line(
            0x0123_4567_89ab_cdef,
            10_000,
            1_800_000,
            [
                (ServiceState::Failed, 2),
                (ServiceState::Stopped, 1),
                (ServiceState::Stopped, 0),
                (ServiceState::Running, 0),
                (ServiceState::Idle, 0),
            ],
            1_048_576,
            true,
        );
        let text = core::str::from_utf8(&line[..len]).expect("health utf8");
        assert!(text.contains("boot=10000 up=1800000 "), "{text}");
        assert!(text.contains("ram=1048576 "), "{text}");
        // Extreme uptime: full 64-bit digits present.
        let (line, len) = format_health_line(
            1,
            1,
            u64::MAX,
            [(ServiceState::Idle, 0); SERVICE_TABLE.len()],
            1,
            false,
        );
        let text = core::str::from_utf8(&line[..len]).expect("health utf8");
        assert!(text.contains("up=18446744073709551615 "), "{text}");
        // FIX-05: long uptime (1 h / 24 h of 1 ms ticks)
        // and a stopped netsvc produce a complete,
        // newline-terminated line past the old 128-byte
        // frame, never a truncated one; init accepts the
        // variable length and writes it in chunks.
        for uptime in [3_600_000u64, 86_400_000] {
            let (line, len) = format_health_line(
                0x0123_4567_89ab_cdef,
                10_000,
                uptime,
                [
                    (ServiceState::Failed, 2),
                    (ServiceState::Running, 0),
                    (ServiceState::Stopped, 0),
                    (ServiceState::Stopped, 1),
                    (ServiceState::Idle, 0),
                ],
                1_048_576,
                true,
            );
            let text = core::str::from_utf8(&line[..len]).expect("health utf8");
            assert!(text.ends_with("dev=blk,com1,lapic,net1\n"), "{text}");
            assert!(text.contains("stop/1"), "{text}");
            assert!(len <= NODE_LINE_BYTES);
        }
        // Extreme reachable shape: full 64-bit boot,
        // uptime and RAM with supervisor-bounded restarts
        // (max 3) and longest state names still fits.
        let (line, len) = format_health_line(
            u64::MAX,
            u64::MAX,
            u64::MAX,
            [(ServiceState::Stopping, 3); SERVICE_TABLE.len()],
            u64::MAX,
            true,
        );
        assert!(len < NODE_LINE_BYTES, "health len {len}");
        assert_eq!(line[len - 1], b'\n');
        // FIX-08: dynamic status line, exact demo shape
        // (state/restarts/last cause from live state).
        let (line, len) = format_status_line([
            (ServiceState::Failed, 2, FailureClass::Killed),
            (ServiceState::Running, 0, FailureClass::None),
            (ServiceState::Stopped, 0, FailureClass::NonZeroExit),
            (ServiceState::Running, 0, FailureClass::None),
            (ServiceState::Idle, 0, FailureClass::None),
        ]);
        assert_eq!(
            &line[..len],
            b"status: fault=failed/2/killed ok=running/0/none \
once=stopped/0/nonzero-exit net=running/0/none kill=idle/0/none\n"
                .as_slice()
        );
        assert_eq!(len, 112);
        // Stopped netsvc reports stopped with its cause,
        // never the old static running template.
        let (line, len) = format_status_line([
            (ServiceState::Idle, 0, FailureClass::None),
            (ServiceState::Running, 0, FailureClass::None),
            (ServiceState::Idle, 0, FailureClass::None),
            (ServiceState::Stopped, 1, FailureClass::OperatorStop),
            (ServiceState::Idle, 0, FailureClass::None),
        ]);
        let text = core::str::from_utf8(&line[..len]).expect("status utf8");
        assert!(text.contains("net=stopped/1/operator-stop"), "{text}");
        // Longest reachable status shape fits untruncated.
        let (line, len) = format_status_line(
            [(ServiceState::Stopping, 3, FailureClass::HeartbeatMissing); SERVICE_TABLE.len()],
        );
        assert!(len < NODE_LINE_BYTES, "status len {len}");
        assert_eq!(line[len - 1], b'\n');
        assert_eq!(OperatorCommand::NetStopped.code(), 29);
        assert_eq!(OperatorCommand::NetStopped.as_str(), "net-stopped");
        assert_eq!(parse_operator_command(b"device"), OperatorCommand::Device);
        assert_eq!(OperatorCommand::Device.code(), 34);
        assert_eq!(parse_operator_command(b"agent"), OperatorCommand::Agent);
        assert_eq!(OperatorCommand::Agent.code(), 35);
        assert_eq!(OperatorCommand::Agent.as_str(), "agent");
        assert_eq!(parse_operator_command(b"fabric"), OperatorCommand::Fabric);
        assert_eq!(OperatorCommand::Fabric.code(), 36);
        assert_eq!(OperatorCommand::Fabric.as_str(), "fabric");
        // NET-02: tcp listen window and client target.
        assert_eq!(parse_operator_command(b"tcp"), OperatorCommand::TcpServer);
        assert_eq!(OperatorCommand::TcpServer.code(), 39);
        assert_eq!(OperatorCommand::TcpServer.as_str(), "tcp-server");
        assert_eq!(
            parse_operator_command(b"tcp 10.0.2.2:40001"),
            OperatorCommand::TcpClient
        );
        assert_eq!(OperatorCommand::TcpClient.code(), 40);
        assert_eq!(OperatorCommand::TcpClient.as_str(), "tcp-client");
        // NET-03: dhcp lease + dns A-record resolve.
        assert_eq!(parse_operator_command(b"dhcp"), OperatorCommand::Dhcp);
        assert_eq!(OperatorCommand::Dhcp.code(), 41);
        assert_eq!(OperatorCommand::Dhcp.as_str(), "dhcp");
        assert_eq!(
            parse_operator_command(b"dns example.test"),
            OperatorCommand::Dns
        );
        assert_eq!(OperatorCommand::Dns.code(), 42);
        assert_eq!(OperatorCommand::Dns.as_str(), "dns");
        // SEC-01: fabric key provisioning line.
        let key_line =
            b"fabric key 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(parse_operator_command(key_line), OperatorCommand::FabricKey);
        assert_eq!(OperatorCommand::FabricKey.code(), 43);
        assert_eq!(OperatorCommand::FabricKey.as_str(), "fabric-key");
        for bad in [
            b"fabric key".as_slice(),
            b"fabric key 0123".as_slice(),
            b"fabric key 0123456789ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef"
                .as_slice(),
        ] {
            assert_eq!(parse_operator_command(bad), OperatorCommand::Unknown);
        }
        assert_eq!(
            dns_name(b"dns a-b.example-1.test"),
            Some(b"a-b.example-1.test".as_slice())
        );
        for bad in [
            b"dns".as_slice(),
            b"dns ".as_slice(),
            b"dns -bad.test".as_slice(),
            b"dns bad-.test".as_slice(),
            b"dns bad..test".as_slice(),
            b"dns BAD.test".as_slice(),
            b"dns bad_test".as_slice(),
            b"dns .bad.test".as_slice(),
            b"dns bad.test.".as_slice(),
        ] {
            assert_eq!(
                parse_operator_command(bad),
                OperatorCommand::Unknown,
                "{bad:?}"
            );
        }
        assert_eq!(
            tcp_target(b"tcp 10.0.2.2:40001"),
            Some(([10, 0, 2, 2], 40001))
        );
        for bad in [
            b"tcp 10.0.2.2".as_slice(),
            b"tcp 10.0.2.2:0".as_slice(),
            b"tcp 10.0.2.2:65536".as_slice(),
            b"tcp 10.0.2.2:040".as_slice(),
            b"tcp 10.0.2.256:80".as_slice(),
            b"tcp :80".as_slice(),
        ] {
            assert_eq!(
                parse_operator_command(bad),
                OperatorCommand::Unknown,
                "{bad:?}"
            );
        }
        assert_eq!(
            (
                NODE_LINE_BYTES,
                NODE_OP_HEALTH,
                NODE_OP_STATUS,
                NODE_OP_DEVICE,
                NODE_OP_AGENT,
                NODE_OP_FABRIC
            ),
            (256, 0, 1, 2, 3, 4)
        );
        // ABI v0.5 numbers append, never renumber.
        assert_eq!((SYS_OPCMD, SYS_KILL, SYS_POWER), (10, 11, 12));
        assert_eq!((IMAGE_WAITER, ESRCH, KILL_SIGNAL), (9, 3, 9));
        assert_eq!(WAIT_KILL_BASE + KILL_SIGNAL, 265);
        assert_eq!(DEBUG_EXIT_PORT, 0x501);
    }

    #[test]
    fn operator_state_power_is_final() {
        let mut state = OperatorState::new();
        for command in [
            OperatorCommand::Unknown,
            OperatorCommand::Help,
            OperatorCommand::Status,
            OperatorCommand::Spawn,
            OperatorCommand::Kill,
            OperatorCommand::Shutdown,
        ] {
            assert!(state.note_command(command));
        }
        assert_eq!((state.commands(), state.unknown()), (6, 1));
        state.note_kill();
        assert_eq!(state.kills(), 1);
        assert!(state.note_power(POWER_SHUTDOWN));
        assert_eq!(state.power(), Some(POWER_SHUTDOWN));
        // No command or second power request past shutdown.
        assert!(!state.note_command(OperatorCommand::Help));
        assert!(!state.note_power(POWER_REBOOT));
        assert_eq!(state.commands(), 6);
        // Reboot is the same finality in the other direction.
        let mut state = OperatorState::new();
        assert!(state.note_command(OperatorCommand::Reboot));
        assert!(state.note_power(POWER_REBOOT));
        assert!(!state.note_command(OperatorCommand::Shutdown));
    }

    #[test]
    fn perf11_service_frame_and_ipc_quotas_enforced() {
        // Frame quota: exact claim at the quota passes, one
        // frame over is refused class `quota`, and an
        // unknown service is NoEnt. Every table quota is at
        // or below the global per-process quota.
        let sup = Supervisor::new();
        for def in SERVICE_TABLE {
            assert!(def.frame_quota <= PROCESS_FRAME_QUOTA);
            assert_eq!(sup.check_frame_quota(def.id, def.frame_quota), Ok(()));
            assert_eq!(
                sup.check_frame_quota(def.id, def.frame_quota + 1),
                Err(ServiceError::Quota)
            );
        }
        assert_eq!(sup.check_frame_quota(99, 1), Err(ServiceError::NoEnt));
        assert_eq!(ServiceError::Quota.as_str(), "quota");
        // IPC quota: oksvc may hold one queued message; the
        // second send is refused even though the channel
        // queue (depth 4) still has room, and draining the
        // first message frees the quota again.
        let oksvc = Supervisor::def(2).unwrap();
        assert_eq!(oksvc.ipc_quota, 1);
        let mut ipc = IpcTable::new();
        let grants = grant_send(CHAN_CONSOLE_IN);
        assert_eq!(
            ipc.send_with_quota(
                7,
                IpcCaller::ROOT,
                ServiceKey::new(2, 1),
                grants,
                CHAN_CONSOLE_IN,
                &[0xb0, 7],
                oksvc.ipc_quota
            ),
            Ok(0)
        );
        assert_eq!(ipc.queued_by_sender(7), 1);
        assert_eq!(
            ipc.send_with_quota(
                7,
                IpcCaller::ROOT,
                ServiceKey::new(2, 1),
                grants,
                CHAN_CONSOLE_IN,
                &[0xb0, 7],
                oksvc.ipc_quota
            ),
            Err(IpcError::Again)
        );
        assert_eq!(ipc.quota_rejects(), 1);
        assert_eq!(ipc.queue_len(CHAN_CONSOLE_IN), 1);
        // Another sender is not charged for oksvc's queue.
        assert_eq!(
            ipc.send_with_quota(
                8,
                IpcCaller::ROOT,
                ServiceKey::unsupervised(8),
                grants,
                CHAN_CONSOLE_IN,
                b"x",
                1
            ),
            Ok(0)
        );
        let msg = ipc
            .recv(1, IpcCaller::ROOT, INIT_GRANTS, CHAN_CONSOLE_IN)
            .unwrap();
        assert_eq!(msg.sender, 7);
        assert_eq!(ipc.queued_by_sender(7), 0);
        assert_eq!(
            ipc.send_with_quota(
                7,
                IpcCaller::ROOT,
                ServiceKey::new(2, 1),
                grants,
                CHAN_CONSOLE_IN,
                &[0xb0, 7],
                oksvc.ipc_quota
            ),
            Ok(0)
        );
    }

    #[test]
    fn fix03_spawn_claim_rollback_at_every_stage() {
        // Memory pressure: fewer free frames than needed
        // refuses before claiming anything.
        let refused = simulate_spawn_claim(9, 10, None).unwrap_err();
        assert_eq!(
            (refused.claimed, refused.rolled_back, refused.retained()),
            (0, 0, 0)
        );
        // Failure at each claim stage rolls back exactly
        // the frames claimed so far; nothing is retained
        // and no pid would be committed.
        for fail_at in 0..24u64 {
            let refused = simulate_spawn_claim(1024, 24, Some(fail_at)).unwrap_err();
            assert_eq!(refused.claimed, fail_at);
            assert_eq!(refused.rolled_back, fail_at);
            assert_eq!(refused.retained(), 0);
        }
        // Exact-fit and plentiful memory complete.
        assert_eq!(simulate_spawn_claim(10, 10, None).unwrap().retained(), 10);
        assert_eq!(simulate_spawn_claim(1024, 24, None).unwrap().retained(), 24);
        // A failure stage past the claim never triggers.
        assert!(simulate_spawn_claim(1024, 10, Some(10)).is_ok());
    }

    #[test]
    fn perf11_stability_1000_spawn_reap_cycles() {
        // Bounded stability proof (ADR-105): 1000 sequential
        // spawn/terminate/reap cycles return the table to
        // exactly init, with exact spawned/reaped accounting
        // and no zombie or slot leak. The long-run QEMU
        // script (scripts/stability-long-run.sh) is the
        // wall-clock counterpart.
        let mut table = SpawnTable::new();
        for cycle in 0..1000u64 {
            assert_eq!(table.check_spawn(IMAGE_EXIT7, 0), Ok(()));
            let (pid, _slot) = table.commit_spawn(1, IMAGE_EXIT7, 0).unwrap();
            assert_eq!(pid, cycle + 2);
            table.terminate(pid, 7, false).unwrap();
            assert_eq!(table.zombies(), 1);
            let (status, _slot, _killed) = table.reap(1, pid).unwrap();
            assert_eq!(status, 7);
            assert_eq!(table.live_or_zombie(), 1);
            assert_eq!(table.zombies(), 0);
        }
        assert_eq!(table.spawned(), 1000);
        assert_eq!(table.reaped(), 1000);
    }

    #[test]
    fn res01_ipc_quota_counts_across_restart_generations() {
        // RES-01: queued messages are attributed to
        // (service, generation); the quota sums over
        // generations, so a restarted service inherits
        // the previous generation's queued message and
        // cannot evade the quota by restarting (new pid,
        // new generation, same service).
        let netsvc = Supervisor::def(4).unwrap();
        let mut ipc = IpcTable::new();
        let grants = grant_send(CHAN_CONSOLE_IN);
        let gen1 = ServiceKey::new(4, 1);
        let gen2 = ServiceKey::new(4, 2);
        for index in 0..netsvc.ipc_quota {
            assert_eq!(
                ipc.send_with_quota(
                    20,
                    IpcCaller::ROOT,
                    gen1,
                    grants,
                    CHAN_CONSOLE_IN,
                    &[index as u8],
                    netsvc.ipc_quota
                ),
                Ok(0)
            );
        }
        assert_eq!(ipc.queued_by_service(4), netsvc.ipc_quota);
        assert_eq!(ipc.queued_by_key(gen1), netsvc.ipc_quota);
        assert_eq!(ipc.queued_by_key(gen2), 0);
        // Restarted as a new pid/generation: still full.
        assert_eq!(
            ipc.send_with_quota(
                31,
                IpcCaller::ROOT,
                gen2,
                grants,
                CHAN_CONSOLE_IN,
                b"x",
                netsvc.ipc_quota
            ),
            Err(IpcError::Again)
        );
        assert_eq!(ipc.quota_rejects(), 1);
        // Draining one old-generation message frees
        // exactly one slot for the new generation, and
        // the delivered message keeps its attribution.
        let msg = ipc
            .recv(1, IpcCaller::ROOT, INIT_GRANTS, CHAN_CONSOLE_IN)
            .unwrap();
        assert_eq!((msg.sender, msg.service, msg.generation), (20, 4, 1));
        assert_eq!(
            ipc.send_with_quota(
                31,
                IpcCaller::ROOT,
                gen2,
                grants,
                CHAN_CONSOLE_IN,
                b"x",
                netsvc.ipc_quota
            ),
            Ok(0)
        );
        assert_eq!(ipc.queued_by_key(gen1), netsvc.ipc_quota - 1);
        assert_eq!(ipc.queued_by_key(gen2), 1);
        // Another service is not charged for netsvc's queue.
        assert_eq!(ipc.queued_by_service(2), 0);
    }

    #[test]
    fn res01_supervisor_generation_increments_on_restart() {
        let mut sup = Supervisor::new();
        assert_eq!(sup.generation(1), 0);
        assert_eq!(sup.service_key_of_pid(9), None);
        let def = Supervisor::def(1).unwrap();
        sup.check_start(1, def.image, def.grants, 0).unwrap();
        sup.commit_start(1, 9, 0).unwrap();
        assert_eq!(sup.generation(1), 1);
        assert_eq!(sup.service_key_of_pid(9), Some(ServiceKey::new(1, 1)));
        // Fault exit -> backoff -> restart as a new pid.
        let (_, action, _, ready) = sup.terminate(9, 270, false, 10).unwrap();
        assert_eq!(action, ServiceAction::Restart);
        assert_eq!(sup.service_key_of_pid(9), None);
        sup.check_start(1, def.image, def.grants, ready).unwrap();
        sup.commit_start(1, 12, ready).unwrap();
        assert_eq!(sup.generation(1), 2);
        assert_eq!(sup.service_key_of_pid(12), Some(ServiceKey::new(1, 2)));
    }

    #[test]
    fn res01_child_quota_and_cpu_budgets() {
        // Child quota: seven concurrent unreaped children
        // admissible (the demo cap proof), the eighth
        // refused before any claim; reaping one frees
        // exactly one slot. The bound is the geometry
        // maximum: MAX_PROCESSES minus init.
        assert_eq!(quotas::CHILD_QUOTA_PER_PARENT, MAX_PROCESSES as u64 - 1);
        let mut table = SpawnTable::new();
        let mut pids = [0u64; 7];
        for pid in pids.iter_mut() {
            assert!(QuotaTable::child_admissible(table.unreaped_children(1)));
            *pid = table.commit_spawn(1, IMAGE_EXIT7, 0).unwrap().0;
        }
        assert_eq!(table.unreaped_children(1), quotas::CHILD_QUOTA_PER_PARENT);
        assert!(!QuotaTable::child_admissible(table.unreaped_children(1)));
        table.terminate(pids[0], 7, false).unwrap();
        // A zombie still counts until reaped.
        assert!(!QuotaTable::child_admissible(table.unreaped_children(1)));
        table.reap(1, pids[0]).unwrap();
        assert!(QuotaTable::child_admissible(table.unreaped_children(1)));
        // CPU budgets: every service bounded, netsvc the
        // widest, none above the documented ceiling and
        // none covering the whole window (throttling
        // must be reachable in principle).
        for def in SERVICE_TABLE {
            assert!(def.cpu_budget_ticks > 0);
            assert!(def.cpu_budget_ticks <= quotas::CPU_BUDGET_MAX_TICKS);
            assert!(def.cpu_budget_ticks < quotas::CPU_WINDOW_TICKS);
        }
        assert_eq!(Supervisor::def(4).unwrap().cpu_budget_ticks, 192);
    }
}
