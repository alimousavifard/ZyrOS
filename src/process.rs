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

/// Maximum raw frame length for the NW-02 frame pipe
/// (Ethernet II header + MTU, FCS excluded; mirrors the
/// net model's MAX_FRAME_BYTES, duplicated standalone).
#[allow(dead_code)]
pub const NET_FRAME_MAX_BYTES: u64 = 1514;
/// Copyin/copyout range validation for one raw frame:
/// same containment as `validate_write_range` with the
/// frame-length bound instead of the write bound. The
/// guest walks the caller's root for every spanned page.
#[allow(dead_code)]
pub fn validate_frame_range(ptr: u64, len: u64) -> Result<(), WriteRangeError> {
    if len == 0 || len > NET_FRAME_MAX_BYTES {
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
/// PCB: exact RPL3 selectors, CR3 exactly the PCB root, rip in an
/// executable region of the user window (the blob code page or a
/// multi-page ELF text segment above the stack; never the data,
/// guard or stack pages -- the guest additionally walks the
/// caller's root and requires an executable user leaf at rip),
/// rsp inside the stack, IF as expected, and the hardware frame
/// on the dedicated entry stack. Any mismatch is a classed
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
        && event.frame.rip >= WINDOW_BASE
        && event.frame.rip < WINDOW_END
        && !(event.frame.rip >= DATA_VA && event.frame.rip < STACK_TOP)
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
    /// NV-03 channel grant mask granted at spawn (init holds
    /// INIT_GRANTS). The only channel authority a process has.
    pub grants: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpawnError {
    NoEnt,
    Again,
    NoChild,
    Illegal,
    InvalidGrant,
    ReceiverBusy,
}

/// FIX-03 (ADR-108) transactional spawn claim accounting.
/// The guest claims a child's frames one by one; genuine
/// memory exhaustion at any stage must roll every claimed
/// frame back and refuse the spawn `-ENOMEM`, never halt
/// the node. This model pins that accounting for every
/// failure stage; the guest loop mirrors it exactly
/// (pre-check free frames, claim, roll back on failure,
/// commit the pid only after the claim completes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpawnClaim {
    pub needed: u64,
    pub claimed: u64,
    pub rolled_back: u64,
}

impl SpawnClaim {
    /// Net frames retained after the transaction.
    pub const fn retained(self) -> u64 {
        self.claimed - self.rolled_back
    }
}

/// Simulate one spawn claim: `free_frames` available,
/// `needed` frames, allocation failing at stage
/// `fail_at` (0-based claim index) when given. `Ok` is a
/// completed claim; `Err` is a fully rolled-back refusal.
pub fn simulate_spawn_claim(
    free_frames: u64,
    needed: u64,
    fail_at: Option<u64>,
) -> Result<SpawnClaim, SpawnClaim> {
    if free_frames < needed {
        // Pre-check refusal: nothing claimed.
        return Err(SpawnClaim {
            needed,
            claimed: 0,
            rolled_back: 0,
        });
    }
    let mut claimed = 0u64;
    while claimed < needed {
        if fail_at == Some(claimed) {
            return Err(SpawnClaim {
                needed,
                claimed,
                rolled_back: claimed,
            });
        }
        claimed += 1;
    }
    Ok(SpawnClaim {
        needed,
        claimed,
        rolled_back: 0,
    })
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
            grants: INIT_GRANTS,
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

    pub fn grants_of(&self, pid: u64) -> u64 {
        self.entry(pid).map_or(0, |entry| entry.grants)
    }

    pub fn slot_of(&self, pid: u64) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| matches!(e, Some(entry) if entry.pid == pid))
    }

    /// Validate a spawn without mutating: image known, cap not
    /// reached. The guest constructs frames only after this passes,
    /// then calls `commit_spawn` with the same arguments.
    pub fn check_spawn(&self, image: u64, grants: u64) -> Result<(), SpawnError> {
        if !matches!(
            image,
            IMAGE_EXIT7
                | IMAGE_FAULT
                | IMAGE_CONSOLE
                | IMAGE_PING
                | IMAGE_PONG
                | IMAGE_ELF
                | IMAGE_ELF_MALFORMED
                | IMAGE_SVC_OK
                | IMAGE_WAITER
                | IMAGE_NET
                | IMAGE_HELLO
                | IMAGE_ELF_QUOTA
        ) {
            return Err(SpawnError::NoEnt);
        }
        if grants & !0x1ff != 0 {
            return Err(SpawnError::InvalidGrant);
        }
        // A recv grant may not name a channel whose receiver is
        // a live process (init included): one receiver per
        // directed channel. The net grant is likewise single-
        // holder: one live frame-pipe owner. A terminated
        // holder's slot may be reclaimed by a later spawn.
        for entry in self.entries.iter().filter_map(|e| *e) {
            if entry.state == SpawnState::Live && grants & entry.grants & (0xf0 | GRANT_NET) != 0 {
                return Err(SpawnError::ReceiverBusy);
            }
        }
        if self.live_or_zombie() >= MAX_PROCESSES {
            return Err(SpawnError::Again);
        }
        Ok(())
    }

    /// Insert a constructed child; returns (pid, slot). Slot is the
    /// lowest free slot, so a reaped child's slot is reused by the
    /// next spawn while pids keep increasing.
    pub fn commit_spawn(
        &mut self,
        parent: u64,
        image: u64,
        grants: u64,
    ) -> Result<(u64, usize), SpawnError> {
        self.check_spawn(image, grants)?;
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
            grants,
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

/// NV-04 embedded ELF image ids (ADR-089): a valid static
/// ELF64 workload and a deliberately malformed twin whose text
/// segment is RWX, so spawn-time rejection is proven in normal
/// boot without killing init. Blob images remain for
/// kernel-adjacent services; ELF images load through
/// `parse_elf` plus the guest segment copy.
pub const IMAGE_ELF: u64 = 6;
pub const IMAGE_ELF_MALFORMED: u64 = 7;
/// ELF loader caps: file size, program headers and PT_LOAD
/// segments. AD-07 (ADR-099) widens placement from the two
/// blob pages to the whole user window (guard/stack pages
/// excluded) so a segment may span many pages, and replaces
/// the flat mapped-memory cap with a per-process quota:
/// total segment `memsz`, distinct segment pages, and the
/// resulting child frame claim are all quota-checked before
/// any frame is claimed. Allocation is proportional: a
/// child claims its page tables, its stack, the data page
/// (magic/pid slots, when no segment covers it) and exactly
/// the distinct pages its segments cover -- 10 frames for a
/// blob or the hand-laid ELF, more for a multi-page Rust
/// program, never a flat reservation.
pub const ELF_MAX_FILE_BYTES: usize = 65536;
pub const ELF_MAX_PHDRS: usize = 8;
pub const ELF_MAX_SEGMENTS: usize = 4;
/// Per-process quota: total mapped segment bytes.
pub const ELF_QUOTA_MEM_BYTES: u64 = 32768;
/// Per-process quota: distinct mapped segment pages.
pub const ELF_QUOTA_PAGES: u64 = 15;
/// Per-process quota: total Buddy frames one child may
/// claim (tables + stack + data page + segment pages).
pub const PROCESS_FRAME_QUOTA: u64 = 24;
/// Frames every child claims for its cloned page tables
/// (root, PDPT, PD, PT).
pub const PROCESS_TABLE_FRAMES: u64 = 4;
/// Frames every child claims for its user stack.
pub const PROCESS_STACK_FRAMES: u64 = 4;
/// Frames a blob child claims: tables + code + data +
/// stack. The proportional identity every spawn/reap pair
/// is audited against.
pub const BLOB_CHILD_FRAMES: u64 = PROCESS_TABLE_FRAMES + PROCESS_STACK_FRAMES + 2;
/// Exit code the embedded ELF workload computes (sum 1..=8,
/// plus 6) after getpid and a console write.
#[allow(dead_code)]
pub const ELF_EXPECTED_EXIT: u64 = 42;
/// Message the ELF workload writes through the console
/// service from its RW segment.
pub const ELF_MESSAGE: &[u8] = b"elf-ok\n";

/// Why an ELF image was rejected. Every class is a spawn-time
/// `-EINVAL` with an `[RT-ELF-REJECT]` record; no frames are
/// claimed and init survives. Validation order is fixed so a
/// malformed image always reports the same first class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElfError {
    /// Shorter than an ELF64 header, or above the file cap.
    Size,
    /// Missing `\x7fELF` magic.
    Magic,
    /// EI_CLASS is not ELFCLASS64.
    Class,
    /// EI_DATA is not little-endian.
    Data,
    /// EI_VERSION / e_version / EI_OSABI / e_flags unsupported.
    Version,
    /// e_type is not ET_EXEC (PIE/shared objects rejected).
    Type,
    /// e_machine is not EM_X86_64.
    Machine,
    /// Program-header table bounds, entry size or count.
    Phdr,
    /// Non-PT_LOAD header other than PT_NULL (no PT_INTERP or
    /// PT_DYNAMIC: static images only), or no PT_LOAD at all.
    PhdrType,
    /// More PT_LOAD segments than the cap.
    Segments,
    /// Segment field violation: flags outside R/W/X, missing
    /// read, filesz above memsz, zero memsz, file range past
    /// the image, bad p_align or alignment congruence.
    Segment,
    /// Writable and executable segment (W^X violation).
    Wx,
    /// Two PT_LOAD memory ranges overlap.
    Overlap,
    /// Entry point outside the file-backed part of an
    /// executable segment.
    Entry,
    /// Segment outside the user window, overlapping the
    /// guard/stack pages or the reserved data-page slots,
    /// or two segments sharing a page with different flags.
    Placement,
    /// Mapped memory, segment pages or the resulting frame
    /// claim above the per-process quota (AD-07). The one
    /// `-ENOMEM` rejection; every other class is `-EINVAL`.
    Quota,
}

impl ElfError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Size => "size",
            Self::Magic => "magic",
            Self::Class => "class",
            Self::Data => "data",
            Self::Version => "version",
            Self::Type => "type",
            Self::Machine => "machine",
            Self::Phdr => "phdr",
            Self::PhdrType => "phdr-type",
            Self::Segments => "segments",
            Self::Segment => "segment",
            Self::Wx => "wx",
            Self::Overlap => "overlap",
            Self::Entry => "entry",
            Self::Placement => "placement",
            Self::Quota => "quota",
        }
    }

    /// Spawn errno for this class: quota is `-ENOMEM`,
    /// every other rejection is `-EINVAL`.
    pub const fn errno(self) -> i64 {
        match self {
            Self::Quota => ENOMEM,
            _ => EINVAL,
        }
    }
}

/// One validated PT_LOAD segment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ElfSegment {
    pub offset: u64,
    pub vaddr: u64,
    pub filesz: u64,
    pub memsz: u64,
    /// PF_R=4, PF_W=2, PF_X=1; only R, RX and RW survive.
    pub flags: u32,
}

/// A validated ELF64 image: entry point plus PT_LOAD segments
/// in program-header order. Entry ABI v1 (versioned with this
/// loader): rsp = STACK_TOP, rdi = pid, rsi = process magic,
/// no argv/envp/auxv on the stack; other registers zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ElfImage {
    pub entry: u64,
    pub segments: [Option<ElfSegment>; ELF_MAX_SEGMENTS],
    pub segment_count: usize,
    /// PERF-08 (ADR-104): distinct segment pages, computed
    /// once by `parse_elf`. `page_count`/`child_frames` and
    /// the quota check used to rescan every segment page
    /// (quadratic via `page_at`) on each call.
    pub pages: u64,
}

impl ElfImage {
    #[allow(dead_code)]
    pub fn filesz_total(&self) -> u64 {
        self.segments
            .iter()
            .filter_map(|segment| *segment)
            .map(|segment| segment.filesz)
            .sum()
    }

    #[allow(dead_code)]
    pub fn memsz_total(&self) -> u64 {
        self.segments
            .iter()
            .filter_map(|segment| *segment)
            .map(|segment| segment.memsz)
            .sum()
    }

    /// Distinct pages the segments cover (AD-07): a
    /// multi-page segment contributes every page it spans,
    /// a page shared by two segments counts once.
    pub fn page_count(&self) -> u64 {
        self.pages
    }

    /// Every distinct segment page as (page base VA,
    /// flags) in segment order, computed in one pass
    /// (PERF-08): the guest leaf plan used to call
    /// `page_at(index)` per page, rescanning all earlier
    /// segments each time. Slots past `pages` are zero.
    pub fn page_plan(&self) -> [(u64, u32); ELF_QUOTA_PAGES as usize] {
        let mut plan = [(0u64, 0u32); ELF_QUOTA_PAGES as usize];
        let mut count = 0usize;
        for (position, segment) in self
            .segments
            .iter()
            .filter_map(|segment| *segment)
            .enumerate()
        {
            let first = segment.vaddr & !0xfff;
            let last = (segment.vaddr + segment.memsz - 1) & !0xfff;
            let mut page = first;
            loop {
                if !elf_page_seen_before(&self.segments, position, page) && count < plan.len() {
                    plan[count] = (page, segment.flags);
                    count += 1;
                }
                if page == last {
                    break;
                }
                page += 4096;
            }
        }
        plan
    }

    /// True when segment file bytes cover every byte of
    /// `page` (PERF-08): the guest segment copy then
    /// overwrites the whole claimed frame, so pre-zeroing
    /// it is redundant. Partial pages (bss tail, segment
    /// edges) still need the zero for the uncovered part,
    /// so this is exact-cover only, never approximate.
    pub fn page_fully_file_backed(&self, page: u64) -> bool {
        self.segments
            .iter()
            .filter_map(|segment| *segment)
            .any(|segment| segment.vaddr <= page && page + 4096 <= segment.vaddr + segment.filesz)
    }

    /// The `index`-th distinct segment page as
    /// (page base VA, segment flags), in segment order.
    /// The guest claims and maps exactly these pages.
    pub fn page_at(&self, index: u64) -> Option<(u64, u32)> {
        let mut seen = 0u64;
        for (position, segment) in self
            .segments
            .iter()
            .filter_map(|segment| *segment)
            .enumerate()
        {
            let first = segment.vaddr & !0xfff;
            let last = (segment.vaddr + segment.memsz - 1) & !0xfff;
            let mut page = first;
            loop {
                if !elf_page_seen_before(&self.segments, position, page) {
                    if seen == index {
                        return Some((page, segment.flags));
                    }
                    seen += 1;
                }
                if page == last {
                    break;
                }
                page += 4096;
            }
        }
        None
    }

    /// Buddy frames this image's child claims (AD-07
    /// proportional allocation): page tables + stack +
    /// the data page when no segment covers it + distinct
    /// segment pages. Quota-checked in `parse_elf`.
    pub fn child_frames(&self) -> u64 {
        let data_covered = self
            .segments
            .iter()
            .filter_map(|segment| *segment)
            .any(|segment| {
                segment.vaddr & !0xfff <= DATA_VA
                    && DATA_VA <= (segment.vaddr + segment.memsz - 1) & !0xfff
            });
        PROCESS_TABLE_FRAMES + PROCESS_STACK_FRAMES + u64::from(!data_covered) + self.page_count()
    }
}

/// True when an earlier segment (program-header order)
/// already covers `page`, so distinct-page accounting
/// counts a shared page once, under the first segment's
/// flags (a flags conflict is a placement rejection).
fn elf_page_seen_before(
    segments: &[Option<ElfSegment>; ELF_MAX_SEGMENTS],
    current_position: usize,
    page: u64,
) -> bool {
    for segment in segments
        .iter()
        .filter_map(|segment| *segment)
        .take(current_position)
    {
        if segment.vaddr & !0xfff <= page && page <= (segment.vaddr + segment.memsz - 1) & !0xfff {
            return true;
        }
    }
    false
}

fn elf_page_count(segments: &[Option<ElfSegment>; ELF_MAX_SEGMENTS], segment_count: usize) -> u64 {
    let image = ElfImage {
        entry: 0,
        segments: *segments,
        segment_count,
        pages: 0,
    };
    let mut count = 0u64;
    while image.page_at(count).is_some() {
        count += 1;
    }
    count
}

fn elf_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn elf_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn elf_u64(bytes: &[u8], offset: usize) -> u64 {
    let mut value = [0u8; 8];
    value.copy_from_slice(&bytes[offset..offset + 8]);
    u64::from_le_bytes(value)
}

/// Parse and validate a static, non-PIE ELF64 x86-64 image.
/// Pure and allocation-free: the guest claims exactly the
/// distinct segment pages (plus tables, stack and the data
/// page), copies each segment's file bytes into the claimed
/// frames and zeroes the memsz tail (bss). Validation order
/// is fixed: header classes, per-segment classes, quota,
/// overlap, placement, entry -- so an over-quota image is
/// classed `quota` even when its span would also fail
/// placement, and no rejection claims a frame.
pub fn parse_elf(bytes: &[u8]) -> Result<ElfImage, ElfError> {
    if bytes.len() < 64 || bytes.len() > ELF_MAX_FILE_BYTES {
        return Err(ElfError::Size);
    }
    if bytes[0..4] != [0x7f, b'E', b'L', b'F'] {
        return Err(ElfError::Magic);
    }
    if bytes[4] != 2 {
        return Err(ElfError::Class);
    }
    if bytes[5] != 1 {
        return Err(ElfError::Data);
    }
    if bytes[6] != 1 || bytes[7] != 0 || elf_u32(bytes, 20) != 1 || elf_u32(bytes, 48) != 0 {
        return Err(ElfError::Version);
    }
    if elf_u16(bytes, 16) != 2 {
        return Err(ElfError::Type);
    }
    if elf_u16(bytes, 18) != 62 {
        return Err(ElfError::Machine);
    }
    let entry = elf_u64(bytes, 24);
    let phoff = elf_u64(bytes, 32);
    let ehsize = elf_u16(bytes, 52);
    let phentsize = elf_u16(bytes, 54);
    let phnum = elf_u16(bytes, 56) as usize;
    if ehsize != 64 || phentsize != 56 || phnum == 0 || phnum > ELF_MAX_PHDRS {
        return Err(ElfError::Phdr);
    }
    let phdr_end = phoff
        .checked_add((phnum as u64) * 56)
        .ok_or(ElfError::Phdr)?;
    if phoff < 64 || phdr_end > bytes.len() as u64 {
        return Err(ElfError::Phdr);
    }
    let mut segments: [Option<ElfSegment>; ELF_MAX_SEGMENTS] = [None; ELF_MAX_SEGMENTS];
    let mut segment_count = 0usize;
    let mut mem_total = 0u64;
    for index in 0..phnum {
        let base = phoff as usize + index * 56;
        let p_type = elf_u32(bytes, base);
        if p_type == 0 {
            continue; // PT_NULL: ignored, documented.
        }
        if p_type != 1 {
            return Err(ElfError::PhdrType);
        }
        if segment_count >= ELF_MAX_SEGMENTS {
            return Err(ElfError::Segments);
        }
        let segment = ElfSegment {
            flags: elf_u32(bytes, base + 4),
            offset: elf_u64(bytes, base + 8),
            vaddr: elf_u64(bytes, base + 16),
            filesz: elf_u64(bytes, base + 32),
            memsz: elf_u64(bytes, base + 40),
        };
        let align = elf_u64(bytes, base + 48);
        if segment.flags & !0x7 != 0 || segment.flags & 0x4 == 0 {
            return Err(ElfError::Segment);
        }
        if segment.flags & 0x3 == 0x3 {
            return Err(ElfError::Wx);
        }
        if segment.memsz == 0 || segment.filesz > segment.memsz {
            return Err(ElfError::Segment);
        }
        let file_end = segment
            .offset
            .checked_add(segment.filesz)
            .ok_or(ElfError::Segment)?;
        if file_end > bytes.len() as u64 {
            return Err(ElfError::Segment);
        }
        if segment.vaddr.checked_add(segment.memsz).is_none() {
            return Err(ElfError::Segment);
        }
        if align > 4096 || (align > 1 && !align.is_power_of_two()) {
            return Err(ElfError::Segment);
        }
        if align > 1 && segment.vaddr % align != segment.offset % align {
            return Err(ElfError::Segment);
        }
        mem_total = mem_total.saturating_add(segment.memsz);
        segments[segment_count] = Some(segment);
        segment_count += 1;
    }
    if segment_count == 0 {
        return Err(ElfError::PhdrType);
    }
    // AD-07 per-process quota, before overlap/placement:
    // mapped bytes, distinct pages and the proportional
    // frame claim must all fit, or the spawn is a classed
    // `-ENOMEM` with no frame claimed.
    let candidate = ElfImage {
        entry,
        segments,
        segment_count,
        pages: elf_page_count(&segments, segment_count),
    };
    if mem_total > ELF_QUOTA_MEM_BYTES
        || candidate.page_count() > ELF_QUOTA_PAGES
        || candidate.child_frames() > PROCESS_FRAME_QUOTA
    {
        return Err(ElfError::Quota);
    }
    for left in 0..segment_count {
        for right in left + 1..segment_count {
            let a = segments[left].unwrap();
            let b = segments[right].unwrap();
            if a.vaddr < b.vaddr + b.memsz && b.vaddr < a.vaddr + a.memsz {
                return Err(ElfError::Overlap);
            }
        }
    }
    for segment in segments.iter().filter_map(|segment| *segment) {
        let end = segment.vaddr + segment.memsz;
        // AD-07 placement: anywhere in the user window
        // except the guard/stack pages, which stay the
        // loader's, and except the first 16 data-page
        // bytes (the reserved magic/pid slots the guest
        // writes after loading). A segment may span many
        // pages; W^X was already enforced per segment.
        let placed = segment.vaddr >= WINDOW_BASE
            && end <= WINDOW_END
            && (end <= GUARD_VA || segment.vaddr >= STACK_TOP)
            && (end <= DATA_VA || segment.vaddr >= DATA_VA + 16)
            && (segment.flags & 0x1 == 0 || end <= DATA_VA || segment.vaddr >= GUARD_VA);
        if !placed {
            return Err(ElfError::Placement);
        }
    }
    // Two segments sharing a page must agree on its flags:
    // one leaf carries one permission set, so a conflict
    // is a placement rejection, never a silent widening.
    for left in 0..segment_count {
        for right in left + 1..segment_count {
            let a = segments[left].unwrap();
            let b = segments[right].unwrap();
            let a_first = a.vaddr & !0xfff;
            let a_last = (a.vaddr + a.memsz - 1) & !0xfff;
            let b_first = b.vaddr & !0xfff;
            let b_last = (b.vaddr + b.memsz - 1) & !0xfff;
            if a_first <= b_last && b_first <= a_last && a.flags != b.flags {
                return Err(ElfError::Placement);
            }
        }
    }
    let entry_ok = segments
        .iter()
        .filter_map(|segment| *segment)
        .any(|segment| {
            segment.flags & 0x1 != 0
                && entry >= segment.vaddr
                && entry < segment.vaddr + segment.filesz
        });
    if !entry_ok {
        return Err(ElfError::Entry);
    }
    Ok(candidate)
}

/// Embedded ELF image table: image id to file bytes. The
/// workload source is the assembly documented in ADR-089
/// (getpid verified, RW-segment magic and bss verified,
/// console write of `elf-ok\n`, exit 42 computed); the bytes
/// below are that program in a hand-laid-out ELF64 container
/// (RX text at CODE_VA, RW data at DATA_VA + 0x200), checked
/// with readelf at authoring time. The malformed twin differs
/// only in its text segment flags (RWX).
pub fn elf_image_bytes(image: u64) -> Option<&'static [u8]> {
    match image {
        IMAGE_ELF => Some(&ELF_WORKLOAD_IMAGE),
        IMAGE_ELF_MALFORMED => Some(&ELF_MALFORMED_IMAGE),
        IMAGE_ELF_QUOTA => Some(&ELF_QUOTA_IMAGE),
        // IMAGE_HELLO/IMAGE_INIT bytes are built by the
        // userspace workspace and embedded by the kernel
        // build; the guest resolves them beside this
        // table so this model stays host-testable.
        _ => None,
    }
}

/// Valid embedded ELF64 workload (image 6), 535 bytes.
pub static ELF_WORKLOAD_IMAGE: [u8; 535] = [
    0x7f, 0x45, 0x4c, 0x46, 0x02, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x3e, 0x00, 0x01, 0x00, 0x00, 0x00, 0xb0, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x38, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x3b, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3b, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00,
    0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x12, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x17, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x48, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x48, 0x39, 0x34, 0x25, 0x00, 0x10, 0x40, 0x00, 0x75, 0x7f, 0x48, 0x39, 0x3c, 0x25, 0x08, 0x10,
    0x40, 0x00, 0x75, 0x75, 0x49, 0x89, 0xfd, 0xb8, 0x03, 0x00, 0x00, 0x00, 0xcd, 0x80, 0x4c, 0x39,
    0xe8, 0x75, 0x66, 0x48, 0xb8, 0x46, 0x4c, 0x45, 0x53, 0x4f, 0x52, 0x59, 0x5a, 0x48, 0x39, 0x04,
    0x25, 0x00, 0x12, 0x40, 0x00, 0x75, 0x52, 0x48, 0x83, 0x3c, 0x25, 0x40, 0x12, 0x40, 0x00, 0x00,
    0x75, 0x47, 0x4c, 0x89, 0x2c, 0x25, 0x40, 0x12, 0x40, 0x00, 0x4c, 0x39, 0x2c, 0x25, 0x40, 0x12,
    0x40, 0x00, 0x75, 0x35, 0xb8, 0x01, 0x00, 0x00, 0x00, 0xbf, 0x10, 0x12, 0x40, 0x00, 0xbe, 0x07,
    0x00, 0x00, 0x00, 0xcd, 0x80, 0x48, 0x83, 0xf8, 0x07, 0x75, 0x1e, 0x31, 0xc0, 0xb9, 0x01, 0x00,
    0x00, 0x00, 0x48, 0x01, 0xc8, 0x48, 0xff, 0xc1, 0x48, 0x83, 0xf9, 0x09, 0x75, 0xf4, 0x48, 0x83,
    0xc0, 0x06, 0x48, 0x89, 0xc7, 0x31, 0xc0, 0xcd, 0x80, 0x0f, 0x0b, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x46, 0x4c, 0x45, 0x53, 0x4f, 0x52, 0x59, 0x5a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x65, 0x6c, 0x66, 0x2d, 0x6f, 0x6b, 0x0a,
];

/// Malformed twin (image 7): text segment flags RWX.
pub static ELF_MALFORMED_IMAGE: [u8; 535] = [
    0x7f, 0x45, 0x4c, 0x46, 0x02, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x3e, 0x00, 0x01, 0x00, 0x00, 0x00, 0xb0, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x38, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x07, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x3b, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3b, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00,
    0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x12, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x17, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x48, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x48, 0x39, 0x34, 0x25, 0x00, 0x10, 0x40, 0x00, 0x75, 0x7f, 0x48, 0x39, 0x3c, 0x25, 0x08, 0x10,
    0x40, 0x00, 0x75, 0x75, 0x49, 0x89, 0xfd, 0xb8, 0x03, 0x00, 0x00, 0x00, 0xcd, 0x80, 0x4c, 0x39,
    0xe8, 0x75, 0x66, 0x48, 0xb8, 0x46, 0x4c, 0x45, 0x53, 0x4f, 0x52, 0x59, 0x5a, 0x48, 0x39, 0x04,
    0x25, 0x00, 0x12, 0x40, 0x00, 0x75, 0x52, 0x48, 0x83, 0x3c, 0x25, 0x40, 0x12, 0x40, 0x00, 0x00,
    0x75, 0x47, 0x4c, 0x89, 0x2c, 0x25, 0x40, 0x12, 0x40, 0x00, 0x4c, 0x39, 0x2c, 0x25, 0x40, 0x12,
    0x40, 0x00, 0x75, 0x35, 0xb8, 0x01, 0x00, 0x00, 0x00, 0xbf, 0x10, 0x12, 0x40, 0x00, 0xbe, 0x07,
    0x00, 0x00, 0x00, 0xcd, 0x80, 0x48, 0x83, 0xf8, 0x07, 0x75, 0x1e, 0x31, 0xc0, 0xb9, 0x01, 0x00,
    0x00, 0x00, 0x48, 0x01, 0xc8, 0x48, 0xff, 0xc1, 0x48, 0x83, 0xf9, 0x09, 0x75, 0xf4, 0x48, 0x83,
    0xc0, 0x06, 0x48, 0x89, 0xc7, 0x31, 0xc0, 0xcd, 0x80, 0x0f, 0x0b, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x46, 0x4c, 0x45, 0x53, 0x4f, 0x52, 0x59, 0x5a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x65, 0x6c, 0x66, 0x2d, 0x6f, 0x6b, 0x0a,
];

/// Over-quota twin (image 12, AD-07): one RX segment at
/// 0x410000 claiming 40,000 mapped bytes against the
/// 32,768-byte per-process quota. Spawn must reject it
/// classed `quota` (`-ENOMEM`) before any frame claim;
/// init survives and spawns the Rust hello program next.
pub static ELF_QUOTA_IMAGE: [u8; 192] = [
    0x7f, 0x45, 0x4c, 0x46, 0x02, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x3e, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x41, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x38, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0xb0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x41, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x41, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x10, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x9c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x31, 0xc0, 0x31, 0xff, 0xcd, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

/// NV-03 bounded directed-channel IPC model (ADR-088). Pure and
/// allocation-free: four channels, each a FIFO of at most
/// IPC_QUEUE_DEPTH fixed-capacity frames (1..=128 payload
/// bytes), exactly one receiver (claimed by the recv grant at
/// spawn; init pre-claims console-in), any number of granted
/// senders. Send is non-blocking: queue-full is -EAGAIN, a
/// terminated receiver is -EPIPE. Send before the receiver is
/// spawned queues (bounded) so init can prove queue-full
/// before spawning the consumer. Recv blocks (guest dispatcher
/// state) when the queue is empty. Rejected operations leave
/// the table unchanged except for their error counters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IpcMessage {
    pub sender: u64,
    /// RES-01 (ADR-110): stable service identity of the
    /// sender (never the pid, which changes on restart)
    /// and its supervisor generation. Quota accounting
    /// sums over generations; attribution keeps both.
    pub service: u64,
    pub generation: u64,
    pub len: usize,
    pub bytes: [u8; IPC_MSG_BYTES],
}

impl IpcMessage {
    pub const EMPTY: Self = Self {
        sender: 0,
        service: 0,
        generation: 0,
        len: 0,
        bytes: [0; IPC_MSG_BYTES],
    };

    #[allow(dead_code)]
    pub fn checksum(&self) -> u64 {
        checksum_fnv1a64(&self.bytes[..self.len])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpcError {
    Perm,
    Inval,
    Again,
    Pipe,
    /// Recv would block: queue empty, receiver granted.
    Block,
}

#[derive(Clone, Copy)]
struct IpcChannel {
    queue: [IpcMessage; IPC_QUEUE_DEPTH],
    head: usize,
    len: usize,
    receiver: u64,
    receiver_dead: bool,
    blocked_receiver: u64,
    /// PERF-06 (ADR-103): a wake notification is already
    /// outstanding (receiver woken, not yet re-blocked),
    /// so further sends coalesce instead of waking again.
    wake_pending: bool,
}

impl IpcChannel {
    const fn new() -> Self {
        Self {
            queue: [IpcMessage::EMPTY; IPC_QUEUE_DEPTH],
            head: 0,
            len: 0,
            receiver: 0,
            receiver_dead: false,
            blocked_receiver: 0,
            wake_pending: false,
        }
    }
}

pub struct IpcTable {
    channels: [IpcChannel; IPC_CHANNELS],
    send_ok: u64,
    recv_ok: u64,
    kernel_sends: u64,
    send_eagain: u64,
    send_epipe: u64,
    send_eperm: u64,
    send_einval: u64,
    recv_eperm: u64,
    recv_einval: u64,
    discarded: u64,
    /// PERF-06: sends whose wake notification coalesced
    /// into an already-runnable / already-notified
    /// receiver instead of waking it again.
    wake_coalesced: u64,
    /// PERF-11 (ADR-105): sends refused by a per-service
    /// IPC quota (distinct from a full channel queue).
    quota_rejects: u64,
}

impl Default for IpcTable {
    fn default() -> Self {
        Self::new()
    }
}

#[allow(dead_code)]
impl IpcTable {
    /// Fresh table with init (pid 1) as console-in receiver.
    pub const fn new() -> Self {
        let mut channels = [IpcChannel::new(); IPC_CHANNELS];
        channels[CHAN_CONSOLE_IN as usize].receiver = 1;
        Self {
            channels,
            send_ok: 0,
            recv_ok: 0,
            kernel_sends: 0,
            send_eagain: 0,
            send_epipe: 0,
            send_eperm: 0,
            send_einval: 0,
            recv_eperm: 0,
            recv_einval: 0,
            discarded: 0,
            wake_coalesced: 0,
            quota_rejects: 0,
        }
    }

    pub fn send_ok(&self) -> u64 {
        self.send_ok
    }
    pub fn recv_ok(&self) -> u64 {
        self.recv_ok
    }
    pub fn kernel_sends(&self) -> u64 {
        self.kernel_sends
    }
    pub fn send_eagain(&self) -> u64 {
        self.send_eagain
    }
    pub fn send_epipe(&self) -> u64 {
        self.send_epipe
    }
    pub fn send_eperm(&self) -> u64 {
        self.send_eperm
    }
    pub fn send_einval(&self) -> u64 {
        self.send_einval
    }
    pub fn recv_eperm(&self) -> u64 {
        self.recv_eperm
    }
    pub fn recv_einval(&self) -> u64 {
        self.recv_einval
    }
    pub fn discarded(&self) -> u64 {
        self.discarded
    }
    #[allow(dead_code)]
    pub fn wake_coalesced(&self) -> u64 {
        self.wake_coalesced
    }
    pub fn quota_rejects(&self) -> u64 {
        self.quota_rejects
    }

    /// PERF-11 (ADR-105): messages `sender` currently holds
    /// queued across every channel.
    pub fn queued_by_sender(&self, sender: u64) -> u64 {
        self.channels
            .iter()
            .flat_map(|chan| {
                (0..chan.len)
                    .map(move |index| chan.queue[(chan.head + index) % IPC_QUEUE_DEPTH].sender)
            })
            .filter(|queued_sender| *queued_sender == sender)
            .count() as u64
    }

    /// RES-01 (ADR-110): messages attributed to service
    /// `service` currently queued across every channel,
    /// summed over all generations. A restart therefore
    /// inherits the previous generation's queued messages
    /// against its IPC quota until they drain or are
    /// discarded on receiver claim: restart is not a
    /// quota evasion path.
    pub fn queued_by_service(&self, service: u64) -> u64 {
        self.channels
            .iter()
            .flat_map(|chan| {
                (0..chan.len)
                    .map(move |index| chan.queue[(chan.head + index) % IPC_QUEUE_DEPTH].service)
            })
            .filter(|queued_service| *queued_service == service)
            .count() as u64
    }

    /// RES-01: messages attributed to exactly one
    /// (service, generation) pair currently queued.
    pub fn queued_by_key(&self, key: ServiceKey) -> u64 {
        self.channels
            .iter()
            .flat_map(|chan| {
                (0..chan.len).map(move |index| {
                    let message = chan.queue[(chan.head + index) % IPC_QUEUE_DEPTH];
                    (message.service, message.generation)
                })
            })
            .filter(|queued| *queued == (key.service, key.generation))
            .count() as u64
    }

    pub fn receiver(&self, channel: u64) -> u64 {
        if channel as usize >= IPC_CHANNELS {
            return 0;
        }
        self.channels[channel as usize].receiver
    }

    pub fn receiver_live(&self, channel: u64) -> bool {
        if channel as usize >= IPC_CHANNELS {
            return false;
        }
        let chan = &self.channels[channel as usize];
        chan.receiver != 0 && !chan.receiver_dead
    }

    pub fn queue_len(&self, channel: u64) -> usize {
        if channel as usize >= IPC_CHANNELS {
            return 0;
        }
        self.channels[channel as usize].len
    }

    pub fn blocked_receiver(&self, channel: u64) -> u64 {
        if channel as usize >= IPC_CHANNELS {
            return 0;
        }
        self.channels[channel as usize].blocked_receiver
    }

    pub fn all_queues_empty(&self) -> bool {
        self.channels.iter().all(|chan| chan.len == 0)
    }

    /// Claim receiver slots for a freshly spawned process.
    /// A dead receiver's channel resets (queue discarded);
    /// claiming a live receiver is rejected by the spawn
    /// table before construction, so this cannot conflict.
    pub fn claim_receivers(&mut self, pid: u64, grants: u64) {
        for channel in 0..IPC_CHANNELS {
            if grants & grant_recv(channel as u64) == 0 {
                continue;
            }
            let chan = &mut self.channels[channel];
            if chan.receiver_dead {
                self.discarded += chan.len as u64;
                chan.head = 0;
                chan.len = 0;
            }
            chan.receiver = pid;
            chan.receiver_dead = false;
            chan.blocked_receiver = 0;
            chan.wake_pending = false;
        }
    }

    fn enqueue(&mut self, channel: usize, message: IpcMessage) -> Result<u64, IpcError> {
        let chan = &mut self.channels[channel];
        if chan.receiver_dead {
            return Err(IpcError::Pipe);
        }
        if chan.len >= IPC_QUEUE_DEPTH {
            return Err(IpcError::Again);
        }
        // PERF-06 wakeup coalescing: only a blocked
        // receiver is woken. If it is already runnable
        // with a notification outstanding or messages
        // already queued, this send coalesces into that
        // pending wake instead of notifying again.
        if chan.blocked_receiver == 0 && chan.receiver != 0 && (chan.wake_pending || chan.len > 0) {
            self.wake_coalesced += 1;
        }
        let tail = (chan.head + chan.len) % IPC_QUEUE_DEPTH;
        chan.queue[tail] = message;
        chan.len += 1;
        if chan.blocked_receiver != 0 {
            chan.wake_pending = true;
        }
        Ok(chan.blocked_receiver)
    }

    /// Granted send. Returns the blocked receiver pid to wake
    /// (0 when nobody is blocked; the message stays queued).
    /// The guest delivers to a woken receiver by dequeueing
    /// through `deliver_blocked`, preserving FIFO order.
    pub fn send(
        &mut self,
        sender: u64,
        key: ServiceKey,
        grants: u64,
        channel: u64,
        bytes: &[u8],
    ) -> Result<u64, IpcError> {
        if channel as usize >= IPC_CHANNELS || bytes.is_empty() || bytes.len() > IPC_MSG_BYTES {
            self.send_einval += 1;
            return Err(IpcError::Inval);
        }
        if grants & grant_send(channel) == 0 {
            self.send_eperm += 1;
            return Err(IpcError::Perm);
        }
        let mut message = IpcMessage::EMPTY;
        message.sender = sender;
        message.service = key.service;
        message.generation = key.generation;
        message.len = bytes.len();
        message.bytes[..bytes.len()].copy_from_slice(bytes);
        match self.enqueue(channel as usize, message) {
            Ok(wake) => {
                self.send_ok += 1;
                Ok(wake)
            }
            Err(IpcError::Again) => {
                self.send_eagain += 1;
                Err(IpcError::Again)
            }
            Err(error) => {
                self.send_epipe += 1;
                Err(error)
            }
        }
    }

    /// PERF-11 (ADR-105) granted send under a per-service
    /// IPC quota; RES-01 (ADR-110) keys the accounting by
    /// stable service identity instead of pid. When the
    /// service already holds `quota` messages queued
    /// across all channels and all generations the send
    /// is refused `-EAGAIN` and counted as a quota
    /// reject, even if the target channel still has
    /// room; the table is otherwise unchanged.
    pub fn send_with_quota(
        &mut self,
        sender: u64,
        key: ServiceKey,
        grants: u64,
        channel: u64,
        bytes: &[u8],
        quota: u64,
    ) -> Result<u64, IpcError> {
        if self.queued_by_service(key.service) >= quota {
            self.quota_rejects += 1;
            self.send_eagain += 1;
            return Err(IpcError::Again);
        }
        self.send(sender, key, grants, channel, bytes)
    }

    /// Kernel-originated send (console echo, completed input
    /// line): sender pid 0, no grant, same bounded queue.
    pub fn kernel_send(&mut self, channel: u64, bytes: &[u8]) -> Result<u64, IpcError> {
        if channel as usize >= IPC_CHANNELS || bytes.is_empty() || bytes.len() > IPC_MSG_BYTES {
            return Err(IpcError::Inval);
        }
        let mut message = IpcMessage::EMPTY;
        message.sender = 0;
        message.service = ServiceKey::KERNEL.service;
        message.generation = ServiceKey::KERNEL.generation;
        message.len = bytes.len();
        message.bytes[..bytes.len()].copy_from_slice(bytes);
        let wake = self.enqueue(channel as usize, message)?;
        self.kernel_sends += 1;
        Ok(wake)
    }

    /// Console write enqueue: a granted sender's bytes become
    /// a console-out message. Counted with kernel sends only
    /// in the guest's write counters, not send_ok, because it
    /// entered through the write syscall; the returned wake
    /// pid is the console service when it is recv-blocked.
    pub fn console_write(
        &mut self,
        sender: u64,
        key: ServiceKey,
        grants: u64,
        bytes: &[u8],
    ) -> Result<u64, IpcError> {
        if bytes.is_empty() || bytes.len() > IPC_MSG_BYTES {
            return Err(IpcError::Inval);
        }
        if grants & grant_send(CHAN_CONSOLE_OUT) == 0 {
            return Err(IpcError::Perm);
        }
        if !self.receiver_live(CHAN_CONSOLE_OUT) {
            return Err(IpcError::Pipe);
        }
        let mut message = IpcMessage::EMPTY;
        message.sender = sender;
        message.service = key.service;
        message.generation = key.generation;
        message.len = bytes.len();
        message.bytes[..bytes.len()].copy_from_slice(bytes);
        self.enqueue(CHAN_CONSOLE_OUT as usize, message)
    }

    fn dequeue(&mut self, channel: usize) -> Option<IpcMessage> {
        let chan = &mut self.channels[channel];
        if chan.len == 0 {
            return None;
        }
        let message = chan.queue[chan.head];
        chan.queue[chan.head] = IpcMessage::EMPTY;
        chan.head = (chan.head + 1) % IPC_QUEUE_DEPTH;
        chan.len -= 1;
        self.recv_ok += 1;
        Some(message)
    }

    /// Granted recv: a queued message, or Block (the guest
    /// parks the caller and records it via `note_blocked`).
    pub fn recv(&mut self, pid: u64, grants: u64, channel: u64) -> Result<IpcMessage, IpcError> {
        if channel as usize >= IPC_CHANNELS {
            self.recv_einval += 1;
            return Err(IpcError::Inval);
        }
        if grants & grant_recv(channel) == 0 || self.channels[channel as usize].receiver != pid {
            self.recv_eperm += 1;
            return Err(IpcError::Perm);
        }
        match self.dequeue(channel as usize) {
            Some(message) => Ok(message),
            None => Err(IpcError::Block),
        }
    }

    /// Record that the receiver is parked in a blocking recv.
    pub fn note_blocked(&mut self, pid: u64, channel: u64) {
        if (channel as usize) < IPC_CHANNELS {
            self.channels[channel as usize].blocked_receiver = pid;
            self.channels[channel as usize].wake_pending = false;
        }
    }

    /// Deliver the head message to the parked receiver after
    /// a send woke it. Exactly once: clears the parked mark.
    pub fn deliver_blocked(&mut self, channel: u64) -> Option<(u64, IpcMessage)> {
        if channel as usize >= IPC_CHANNELS {
            return None;
        }
        let pid = self.channels[channel as usize].blocked_receiver;
        if pid == 0 {
            return None;
        }
        let message = self.dequeue(channel as usize)?;
        self.channels[channel as usize].blocked_receiver = 0;
        Some((pid, message))
    }

    /// A process terminated: channels it received on become
    /// dead pipes (later sends -EPIPE, queued messages stay
    /// until a new receiver claims and discards them).
    pub fn terminate(&mut self, pid: u64) {
        for chan in self.channels.iter_mut() {
            if chan.receiver == pid {
                chan.receiver_dead = true;
                chan.blocked_receiver = 0;
                chan.wake_pending = false;
            }
        }
    }
}

/// NV-03 minimal console line discipline (ADR-088): printable
/// bytes append (bounded 128) and echo, backspace/DEL removes
/// one byte and echoes erase, CR/LF completes the line and
/// echoes CRLF, other control bytes are ignored. Pure model;
/// the guest owns COM1 polling and echo delivery to the
/// console service.
pub struct LineDiscipline {
    buffer: [u8; CONSOLE_LINE_BYTES],
    len: usize,
    dropped: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEvent {
    /// Echo these bytes through the console service.
    Echo([u8; 3], usize),
    /// Line complete; echo CRLF and deliver the line.
    Complete,
    /// Byte ignored (control byte, or backspace on empty).
    Ignored,
}

impl Default for LineDiscipline {
    fn default() -> Self {
        Self::new()
    }
}

impl LineDiscipline {
    pub const fn new() -> Self {
        Self {
            buffer: [0; CONSOLE_LINE_BYTES],
            len: 0,
            dropped: 0,
        }
    }

    pub fn line(&self) -> &[u8] {
        &self.buffer[..self.len]
    }

    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    #[allow(dead_code)]
    pub fn reset(&mut self) {
        self.len = 0;
    }

    pub fn feed(&mut self, byte: u8) -> LineEvent {
        match byte {
            b'\r' | b'\n' => LineEvent::Complete,
            0x08 | 0x7f => {
                if self.len == 0 {
                    LineEvent::Ignored
                } else {
                    self.len -= 1;
                    LineEvent::Echo([0x08, b' ', 0x08], 3)
                }
            }
            0x20..=0x7e => {
                if self.len >= CONSOLE_LINE_BYTES {
                    self.dropped += 1;
                    return LineEvent::Ignored;
                }
                self.buffer[self.len] = byte;
                self.len += 1;
                LineEvent::Echo([byte, 0, 0], 1)
            }
            _ => LineEvent::Ignored,
        }
    }
}

/// PERF-06 console echo batching (ADR-103): echo bytes
/// from one available input burst coalesce into a
/// single bounded console-out IPC message instead of
/// one message (and one console-service wake/dispatch
/// cycle) per byte. The byte stream is identical and
/// in order; only message boundaries move. The guest
/// flushes at safe points only: line completion, a
/// full batch, or the end of the available burst (so a
/// lone typed byte still echoes immediately, never
/// held waiting for more input).
pub struct EchoBatch {
    buffer: [u8; IPC_MSG_BYTES],
    len: usize,
    batches: u64,
    bytes: u64,
}

impl Default for EchoBatch {
    fn default() -> Self {
        Self::new()
    }
}

impl EchoBatch {
    pub const fn new() -> Self {
        Self {
            buffer: [0; IPC_MSG_BYTES],
            len: 0,
            batches: 0,
            bytes: 0,
        }
    }

    #[allow(dead_code)]
    pub fn batches(&self) -> u64 {
        self.batches
    }

    #[allow(dead_code)]
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Append one echo chunk. When the chunk does not
    /// fit, the pending batch is returned for flushing
    /// first and the chunk starts a fresh batch.
    pub fn push(&mut self, chunk: &[u8]) -> Option<([u8; IPC_MSG_BYTES], usize)> {
        let flushed = if self.len > 0 && self.len + chunk.len() > IPC_MSG_BYTES {
            self.take()
        } else {
            None
        };
        self.buffer[self.len..self.len + chunk.len()].copy_from_slice(chunk);
        self.len += chunk.len();
        flushed
    }

    /// Flush the pending batch, if any, counting it.
    pub fn take(&mut self) -> Option<([u8; IPC_MSG_BYTES], usize)> {
        if self.len == 0 {
            return None;
        }
        let batch = (self.buffer, self.len);
        self.batches += 1;
        self.bytes += self.len as u64;
        self.len = 0;
        Some(batch)
    }
}

/// NV-05 service supervision (ADR-090). Init is the supervisor:
/// it drives spawn/wait/sleep(backoff) from its script, while
/// this pure model owns the static service table and decides
/// legality and exact accounting, so policy, restart budget
/// and backoff are host-testable and enforced by the guest
/// before any frame claim. Health is exit watch (wait status)
/// for `faultsvc`/`oncesvc` and heartbeat IPC plus exit watch
/// for `oksvc`. A failure is a kill or a non-zero exit status.
/// Exceeding the restart budget on failure marks the service
/// `failed` (classed record, node stays up); exhausting it on
/// a clean exit, or policy `never`, marks it `stopped`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestartPolicy {
    Never,
    OnFailure,
    // Retained policy: no current table entry uses it
    // (SVC-01 made oksvc on-failure), but the supervisor
    // model keeps the restart-always semantics for
    // future services and host tests.
    #[allow(dead_code)]
    Always,
}

impl RestartPolicy {
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::OnFailure => "on-failure",
            Self::Always => "always",
        }
    }

    /// Whether a termination of this class may restart at all
    /// (budget and backoff are checked separately).
    pub const fn allows(self, failure: bool) -> bool {
        match self {
            Self::Never => false,
            Self::OnFailure => failure,
            Self::Always => true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceState {
    Idle,
    Running,
    Backoff,
    Stopped,
    Failed,
    /// AD-08: operator stop/restart requested; the
    /// service is still running and the termination
    /// decision is already recorded in `desired_running`.
    Stopping,
}

impl ServiceState {
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Backoff => "backoff",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
            Self::Stopping => "stopping",
        }
    }

    pub const fn code(self) -> u64 {
        match self {
            Self::Idle => 0,
            Self::Running => 1,
            Self::Backoff => 2,
            Self::Stopped => 3,
            Self::Failed => 4,
            Self::Stopping => 5,
        }
    }
}

/// AD-08 (ADR-106): why a service run ended, recorded
/// exactly and reported in `[RT-SVC-EXIT]`. The class
/// decides nothing by itself -- restart policy, budget
/// and operator intent decide the action -- but every
/// termination is named, so a clean operator stop is
/// never confused with a failure and a missing
/// heartbeat is never confused with a clean exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureClass {
    None,
    CleanExit,
    NonZeroExit,
    Killed,
    HeartbeatMissing,
    OperatorStop,
    OperatorRestart,
}

impl FailureClass {
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::CleanExit => "clean-exit",
            Self::NonZeroExit => "nonzero-exit",
            Self::Killed => "killed",
            Self::HeartbeatMissing => "heartbeat-missing",
            Self::OperatorStop => "operator-stop",
            Self::OperatorRestart => "operator-restart",
        }
    }

    /// Whether this class counts as a failure for restart
    /// policy. Operator intent never does.
    pub const fn is_failure(self) -> bool {
        matches!(
            self,
            Self::NonZeroExit | Self::Killed | Self::HeartbeatMissing
        )
    }
}

/// AD-08: one operator lifecycle operation, as carried
/// by `svc_control` and the `svc ... net` commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceControlOp {
    Start,
    Stop,
    Restart,
}

impl ServiceControlOp {
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
        }
    }

    pub const fn from_code(code: u64) -> Option<Self> {
        match code {
            SVC_CONTROL_START => Some(Self::Start),
            SVC_CONTROL_STOP => Some(Self::Stop),
            SVC_CONTROL_RESTART => Some(Self::Restart),
            _ => None,
        }
    }
}

/// One static service-table entry: name, image, grants the
/// spawn must carry, restart policy, restart budget, backoff
/// in ticks between a termination and the next start, and the
/// health channel (`heartbeat` services must send one
/// heartbeat message per run before exiting).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceDef {
    pub id: u64,
    pub name: &'static str,
    pub image: u64,
    pub grants: u64,
    pub policy: RestartPolicy,
    pub max_restarts: u64,
    pub backoff_ticks: u64,
    pub heartbeat: bool,
    /// PERF-02 (ADR-100): validation-only services
    /// (faultsvc/oksvc/oncesvc) exist to prove supervision
    /// semantics in the demo; operational boots never
    /// start them and they never block a later service's
    /// first start.
    pub validation_only: bool,
    /// PERF-11 (ADR-105): per-service frame quota. A
    /// supervised spawn whose exact frame claim exceeds
    /// this is refused `-ENOMEM` (class `quota`) before
    /// any frame is claimed, tighter than the global
    /// `PROCESS_FRAME_QUOTA` where the service is small.
    pub frame_quota: u64,
    /// PERF-11 (ADR-105): per-service IPC quota: the most
    /// messages this service may hold queued across all
    /// channels at once. Sends beyond it are `-EAGAIN`
    /// (class `quota`), counted separately from a full
    /// channel queue.
    pub ipc_quota: u64,
    /// AD-08 (ADR-106): dependency mask over service ids
    /// (bit `id` set = depends on that service). A start
    /// is refused `dependency` unless every dependency
    /// is Running; an operator stop is refused while a
    /// dependent is Running/Stopping, so services stop
    /// in reverse dependency order. Table order remains
    /// the first-start order.
    pub depends_on: u64,
    /// AD-08: heartbeat deadline in ticks for heartbeat
    /// services (0 = the caller's progress window). A
    /// running heartbeat service silent for this long is
    /// stalled, however busy the rest of the node is.
    pub heartbeat_window_ticks: u64,
    /// RES-01 (ADR-110): CPU budget in ticks per
    /// `quotas::CPU_WINDOW_TICKS` window. Exhaustion
    /// throttles dispatch until the window resets; it
    /// never kills the service. Init and the console
    /// service are not in this table and are critical
    /// (exempt) by `ServiceKey::is_critical`.
    pub cpu_budget_ticks: u64,
    /// SVC-01 (ADR-111): cap for the exponential restart
    /// backoff. The effective backoff before restart
    /// `n + 1` is `min(backoff_ticks << n,
    /// max_backoff_ticks)` where `n` is the restart
    /// count at termination, so a repeatedly failing
    /// service backs off geometrically to this bound
    /// instead of restarting at a fixed rate forever.
    pub max_backoff_ticks: u64,
    /// SVC-01 (ADR-111): graceful-stop deadline in
    /// ticks. An operator stop/restart arms it; a
    /// service still `Stopping` when it expires is
    /// escalated to a kill by the dispatcher
    /// (`[RT-SVC-STOP-TIMEOUT]`), so no service can
    /// wedge shutdown by ignoring its clean stop.
    pub stop_timeout_ticks: u64,
}

/// SVC-01 (ADR-111): oksvc heartbeat period in ticks.
/// The userspace program sends one heartbeat, sleeps
/// this long, and repeats; the table heartbeat window
/// is four periods, so one late or coalesced beat
/// never trips the stall deadline, and a demo/serial
/// boot shorter than one period sees exactly the boot
/// heartbeat.
pub const HEARTBEAT_PERIOD_TICKS: u64 = 1024;

/// SVC-01: effective restart backoff for a termination
/// whose restart count is `restarts`: exponential in
/// the restart count, capped at `max_backoff_ticks`.
/// The shift is clamped before shifting, so a large
/// restart count saturates at the cap instead of
/// overflowing.
pub const fn effective_backoff_ticks(def: &ServiceDef, restarts: u64) -> u64 {
    if def.backoff_ticks == 0 || def.max_backoff_ticks == 0 {
        return 0;
    }
    let shift = if restarts > 16 { 16 } else { restarts };
    let scaled = def.backoff_ticks << shift;
    if scaled > def.max_backoff_ticks {
        def.max_backoff_ticks
    } else {
        scaled
    }
}

/// The static service table, in start order. First starts must
/// follow this order; restarts of an earlier service do not
/// block a later service's first start once it has started.
/// `faultsvc` is the fault-injection demo: the fault image
/// dies with status 270 every run, is restarted twice after a
/// exponential backoff (4, then 8 ticks), then marked
/// failed. `oksvc` is the production heartbeat service
/// (SVC-01): it beats every `HEARTBEAT_PERIOD_TICKS`
/// and stays running until stopped, in every scenario.
/// `oncesvc` proves `never`: one run, no restart.
/// `netsvc` (NW-03) is the supervised ring-3 net service:
/// on-failure, one restart, 2-tick backoff, holding the
/// single `GRANT_NET` frame-pipe grant plus the channel-3
/// request receiver and channel-1 reply sender. It starts
/// in the supervised phase and stays running for operator
/// `net status`/`ping`; `kill net` terminates it, the
/// supervisor restarts it with a clean ARP cache, and the
/// shutdown path stops it cleanly over IPC. `killsvc`
/// (NV-08) is the operator-kill demo service: the waiter
/// image under supervision (on-failure, one restart,
/// 2-tick backoff), so `kill` terminates it, the supervisor
/// restarts it, and a second kill exhausts the budget.
pub const SERVICE_TABLE: [ServiceDef; 5] = [
    ServiceDef {
        id: 1,
        name: "faultsvc",
        image: IMAGE_FAULT,
        grants: 0,
        policy: RestartPolicy::OnFailure,
        max_restarts: 2,
        backoff_ticks: 4,
        heartbeat: false,
        validation_only: true,
        frame_quota: 10,
        ipc_quota: 0,
        depends_on: 0,
        heartbeat_window_ticks: 0,
        cpu_budget_ticks: 128,
        max_backoff_ticks: 32,
        stop_timeout_ticks: 64,
    },
    ServiceDef {
        id: 2,
        name: "oksvc",
        image: IMAGE_SVC_OK,
        grants: grant_send(CHAN_CONSOLE_IN),
        // SVC-01 (ADR-111): oksvc is the production
        // heartbeat service, not a validation fixture:
        // it starts in every scenario, beats once per
        // HEARTBEAT_PERIOD_TICKS, and restarts on
        // failure (a clean exit is itself a failure
        // for a heartbeat service that must not exit).
        policy: RestartPolicy::OnFailure,
        max_restarts: 3,
        backoff_ticks: 2,
        heartbeat: true,
        validation_only: false,
        frame_quota: 16,
        ipc_quota: 1,
        depends_on: 0,
        heartbeat_window_ticks: 4 * HEARTBEAT_PERIOD_TICKS,
        cpu_budget_ticks: 128,
        max_backoff_ticks: 16,
        stop_timeout_ticks: 64,
    },
    ServiceDef {
        id: 3,
        name: "oncesvc",
        image: IMAGE_EXIT7,
        grants: 0,
        policy: RestartPolicy::Never,
        max_restarts: 0,
        backoff_ticks: 0,
        heartbeat: false,
        validation_only: true,
        frame_quota: 10,
        ipc_quota: 0,
        depends_on: 0,
        heartbeat_window_ticks: 0,
        cpu_budget_ticks: 128,
        max_backoff_ticks: 0,
        stop_timeout_ticks: 64,
    },
    ServiceDef {
        id: 4,
        name: "netsvc",
        image: IMAGE_NET,
        grants: grant_send(CHAN_CONSOLE_IN) | grant_recv(CHAN_PONG) | GRANT_NET,
        policy: RestartPolicy::OnFailure,
        max_restarts: 1,
        backoff_ticks: 2,
        heartbeat: false,
        validation_only: false,
        // NET-01: Rust ELF image (multi-page), like oksvc.
        frame_quota: 16,
        ipc_quota: 4,
        depends_on: 0,
        heartbeat_window_ticks: 0,
        cpu_budget_ticks: 192,
        max_backoff_ticks: 16,
        stop_timeout_ticks: 64,
    },
    ServiceDef {
        id: 5,
        name: "killsvc",
        image: IMAGE_WAITER,
        grants: grant_send(CHAN_CONSOLE_IN) | grant_recv(CHAN_PING),
        policy: RestartPolicy::OnFailure,
        max_restarts: 1,
        backoff_ticks: 2,
        heartbeat: false,
        validation_only: false,
        frame_quota: 10,
        ipc_quota: 2,
        // Operator-phase services run with the net
        // service up: killsvc depends on netsvc (id 4).
        depends_on: 1 << 4,
        heartbeat_window_ticks: 0,
        cpu_budget_ticks: 128,
        max_backoff_ticks: 16,
        stop_timeout_ticks: 64,
    },
];

/// Why a supervised start was refused. Each class maps to one
/// errno at the guest boundary and one `[RT-SVC-REJECT]`
/// record; refused starts claim no frames and change nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceError {
    /// Unknown service id, or image/grants differ from table.
    NoEnt,
    /// A lower-order service has never started.
    Order,
    /// Service is already running.
    Busy,
    /// Backoff has not elapsed yet.
    Backoff,
    /// Policy `never` (or clean stop) forbids another start.
    Policy,
    /// Restart budget exhausted on failure (`failed` state).
    Budget,
    /// PERF-11 (ADR-105): frame claim above the service's
    /// per-service frame quota.
    Quota,
    /// AD-08: a dependency is not running, or a
    /// dependent is still running on operator stop.
    Dependency,
    /// AD-08: operator stop/restart of a service that
    /// is not running.
    NotRunning,
}

impl ServiceError {
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NoEnt => "noent",
            Self::Order => "start-order",
            Self::Busy => "busy",
            Self::Backoff => "backoff",
            Self::Policy => "policy-never",
            Self::Budget => "budget-exhausted",
            Self::Quota => "quota",
            Self::Dependency => "dependency",
            Self::NotRunning => "not-running",
        }
    }
}

/// What a termination decided: restart after backoff, clean
/// stop, or failed (budget exhausted on failure).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceAction {
    Restart,
    Stopped,
    Failed,
}

impl ServiceAction {
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Restart => "restart",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ServiceRuntime {
    state: ServiceState,
    pid: u64,
    starts: u64,
    restarts: u64,
    heartbeats: u64,
    last_status: u64,
    ready_tick: u64,
    started_tick: u64,
    /// PERF-04 (ADR-102): last tick this service made
    /// observable progress (start, heartbeat or
    /// termination). Only heartbeat services are
    /// stall-checked against it; see `Supervisor::stalled`.
    last_progress_tick: u64,
    /// AD-08: operator desired state. True after a
    /// manual start/restart, false after a manual stop;
    /// decides the termination action from `Stopping`.
    desired_running: bool,
    /// AD-08: heartbeat count when the current run
    /// started; a heartbeat service that exits without
    /// beating this run is `heartbeat-missing`.
    heartbeats_at_start: u64,
    /// AD-08: class of the most recent termination.
    last_failure: FailureClass,
    /// AD-08: operator control operations accepted.
    control_ops: u64,
    /// SVC-01: graceful-stop deadline tick while
    /// `Stopping` (0 = no stop in flight).
    stop_deadline_tick: u64,
    /// SVC-01: the stop deadline already escalated to
    /// a kill for this stop; escalation fires once.
    stop_escalated: bool,
    /// REC-01 (ADR-115): the progress watchdog found
    /// this heartbeat service stalled and a stall kill
    /// is in flight; the termination class is
    /// `heartbeat-missing`, never a plain kill.
    stall_pending: bool,
    /// REC-01: kernel-owned auto-restart is armed for
    /// this heartbeat service (failure termination in
    /// the operational scenario): the guest reaps the
    /// zombie and respawns after backoff without init,
    /// whose tracked pid then lags one incarnation
    /// (its wait accepts -ECHILD). Operator intent
    /// (start/stop/restart control) disarms it.
    auto_restart: bool,
    /// REC-01: zombie pid awaiting kernel reap after a
    /// heartbeat-service failure (0 = none). Set with
    /// `auto_restart`, and also when the budget is
    /// exhausted (`Failed`), so no zombie leaks.
    zombie_pid: u64,
}

impl ServiceRuntime {
    const fn new() -> Self {
        Self {
            state: ServiceState::Idle,
            pid: 0,
            starts: 0,
            restarts: 0,
            heartbeats: 0,
            last_status: 0,
            ready_tick: 0,
            started_tick: 0,
            last_progress_tick: 0,
            desired_running: false,
            heartbeats_at_start: 0,
            last_failure: FailureClass::None,
            control_ops: 0,
            stop_deadline_tick: 0,
            stop_escalated: false,
            stall_pending: false,
            auto_restart: false,
            zombie_pid: 0,
        }
    }
}

/// Supervisor accounting over `SERVICE_TABLE`. The guest calls
/// `check_start` before claiming frames, `commit_start` once
/// the child pid exists, `heartbeat` on a heartbeat message
/// from the running pid, and `terminate` on exit/kill.
pub struct Supervisor {
    /// Scenario class (ADR-100): validation starts every
    /// table service in order; operational refuses
    /// validation-only services outright.
    validation: bool,
    services: [ServiceRuntime; SERVICE_TABLE.len()],
    starts: u64,
    restarts: u64,
    rejects: u64,
    status_queries: u64,
}

impl Default for Supervisor {
    fn default() -> Self {
        Self::new()
    }
}

impl Supervisor {
    pub const fn new() -> Self {
        Self::for_scenario(true)
    }

    pub const fn for_scenario(validation: bool) -> Self {
        Self {
            validation,
            services: [ServiceRuntime::new(); SERVICE_TABLE.len()],
            starts: 0,
            restarts: 0,
            rejects: 0,
            status_queries: 0,
        }
    }

    pub fn def(id: u64) -> Option<ServiceDef> {
        SERVICE_TABLE.iter().copied().find(|def| def.id == id)
    }

    fn slot(id: u64) -> Option<usize> {
        SERVICE_TABLE.iter().position(|def| def.id == id)
    }

    pub fn state(&self, id: u64) -> Option<ServiceState> {
        Self::slot(id).map(|slot| self.services[slot].state)
    }

    pub fn starts(&self) -> u64 {
        self.starts
    }

    pub fn restarts(&self) -> u64 {
        self.restarts
    }

    pub fn rejects(&self) -> u64 {
        self.rejects
    }

    pub fn status_queries(&self) -> u64 {
        self.status_queries
    }

    pub fn heartbeats(&self) -> u64 {
        self.services.iter().map(|svc| svc.heartbeats).sum()
    }

    pub fn failed(&self) -> u64 {
        self.services
            .iter()
            .filter(|svc| svc.state == ServiceState::Failed)
            .count() as u64
    }

    #[allow(dead_code)]
    pub fn stopped(&self) -> u64 {
        self.services
            .iter()
            .filter(|svc| svc.state == ServiceState::Stopped)
            .count() as u64
    }

    /// Validate a supervised spawn of `id` with the exact table
    /// image/grants at tick `now`, without mutating. Start
    /// order, policy, budget and backoff are all decided here.
    pub fn check_start(
        &self,
        id: u64,
        image: u64,
        grants: u64,
        now: u64,
    ) -> Result<ServiceDef, ServiceError> {
        let def = Self::def(id).ok_or(ServiceError::NoEnt)?;
        if image != def.image || grants != def.grants {
            return Err(ServiceError::NoEnt);
        }
        if def.validation_only && !self.validation {
            return Err(ServiceError::Policy);
        }
        let slot = Self::slot(id).ok_or(ServiceError::NoEnt)?;
        let runtime = self.services[slot];
        match runtime.state {
            ServiceState::Idle => {
                // First starts follow table order.
                // Operationally, validation-only services
                // stay Idle forever and never block netsvc
                // or killsvc (ADR-100).
                if SERVICE_TABLE[..slot]
                    .iter()
                    .zip(&self.services[..slot])
                    .any(|(def, svc)| {
                        svc.state == ServiceState::Idle && (self.validation || !def.validation_only)
                    })
                {
                    return Err(ServiceError::Order);
                }
            }
            ServiceState::Running => return Err(ServiceError::Busy),
            ServiceState::Backoff => {
                if now < runtime.ready_tick {
                    return Err(ServiceError::Backoff);
                }
            }
            ServiceState::Stopped => return Err(ServiceError::Policy),
            ServiceState::Failed => return Err(ServiceError::Budget),
            ServiceState::Stopping => return Err(ServiceError::Busy),
        }
        // AD-08 dependency order: every dependency must
        // be Running for a start (first or restart).
        for (dep_def, dep_svc) in SERVICE_TABLE.iter().zip(self.services.iter()) {
            if def.depends_on & (1u64 << dep_def.id) != 0 && dep_svc.state != ServiceState::Running
            {
                return Err(ServiceError::Dependency);
            }
        }
        Ok(def)
    }

    /// PERF-11 (ADR-105): frame-quota gate for a supervised
    /// spawn claiming exactly `frames` Buddy frames. The
    /// guest computes the exact claim (blob or ELF page
    /// plan) and asks here before claiming any frame; an
    /// over-quota claim is refused and claims nothing.
    pub fn check_frame_quota(&self, id: u64, frames: u64) -> Result<(), ServiceError> {
        let def = Self::def(id).ok_or(ServiceError::NoEnt)?;
        if frames > def.frame_quota || frames > PROCESS_FRAME_QUOTA {
            return Err(ServiceError::Quota);
        }
        Ok(())
    }

    /// Record a refused start (exact reject accounting).
    pub fn note_reject(&mut self) {
        self.rejects += 1;
    }

    /// Commit a start whose child pid now exists. Returns the
    /// restart count for this start (0 for the first start).
    pub fn commit_start(&mut self, id: u64, pid: u64, now: u64) -> Result<u64, ServiceError> {
        let slot = Self::slot(id).ok_or(ServiceError::NoEnt)?;
        let runtime = &mut self.services[slot];
        if !matches!(runtime.state, ServiceState::Idle | ServiceState::Backoff) {
            return Err(ServiceError::Busy);
        }
        if runtime.starts > 0 {
            runtime.restarts += 1;
            self.restarts += 1;
        }
        runtime.starts += 1;
        self.starts += 1;
        runtime.state = ServiceState::Running;
        runtime.pid = pid;
        runtime.started_tick = now;
        runtime.last_progress_tick = now;
        runtime.heartbeats_at_start = runtime.heartbeats;
        runtime.stop_deadline_tick = 0;
        runtime.stop_escalated = false;
        // REC-01: a committed start (init or kernel
        // auto-respawn) disarms stall/auto state and
        // records that the service is wanted running;
        // only operator stop clears that desire.
        runtime.stall_pending = false;
        runtime.auto_restart = false;
        runtime.zombie_pid = 0;
        runtime.desired_running = true;
        Ok(runtime.restarts)
    }

    /// Service id currently running as `pid`, if any.
    pub fn service_of_pid(&self, pid: u64) -> Option<u64> {
        SERVICE_TABLE
            .iter()
            .zip(self.services.iter())
            .find(|(_, svc)| {
                matches!(svc.state, ServiceState::Running | ServiceState::Stopping)
                    && svc.pid == pid
            })
            .map(|(def, _)| def.id)
    }

    /// RES-01 (ADR-110): current generation of a service
    /// (its start count; 0 before the first start, 1 for
    /// the first run, incremented by every restart).
    pub fn generation(&self, id: u64) -> u64 {
        Self::slot(id).map_or(0, |slot| self.services[slot].starts)
    }

    /// RES-01: stable (service, generation) identity of
    /// the service currently running as `pid`, if any.
    /// IPC and CPU accounting key on this, never the pid.
    pub fn service_key_of_pid(&self, pid: u64) -> Option<ServiceKey> {
        let id = self.service_of_pid(pid)?;
        Some(ServiceKey::new(id, self.generation(id)))
    }

    /// One heartbeat message from the running service pid.
    /// Returns (service id, heartbeat count for that service).
    pub fn heartbeat(&mut self, pid: u64, now: u64) -> Option<(u64, u64)> {
        let id = self.service_of_pid(pid)?;
        let def = Self::def(id)?;
        if !def.heartbeat {
            return None;
        }
        let slot = Self::slot(id)?;
        self.services[slot].heartbeats += 1;
        self.services[slot].last_progress_tick = now;
        Some((id, self.services[slot].heartbeats))
    }

    /// Last progress tick of one service (PERF-04).
    pub fn last_progress_tick(&self, id: u64) -> Option<u64> {
        Self::slot(id).map(|slot| self.services[slot].last_progress_tick)
    }

    /// A running heartbeat service that has made no
    /// progress (start/heartbeat) for `window` ticks
    /// (PERF-04, ADR-102), however busy the rest of the
    /// node is: dispatch progress elsewhere must not mask
    /// a wedged service. Only heartbeat services are
    /// reported — they promise a heartbeat per run, so
    /// silence is meaningful. Non-heartbeat services
    /// (netsvc parked in `net_recv`, killsvc/the console
    /// service blocked on IPC) legitimately block for
    /// unbounded external waits and are never reported;
    /// their wedges are bounded by the progress watchdog
    /// and the storage I/O deadlines instead. SVC-01
    /// makes oksvc that production heartbeat service,
    /// so this deadline is operationally armed: a
    /// heartbeat service silent for its window is a
    /// wedged node component, not an idle one.
    pub fn stalled(&self, now: u64, window: u64) -> Option<u64> {
        SERVICE_TABLE
            .iter()
            .zip(self.services.iter())
            .find(|(def, svc)| {
                // AD-08: the service's own heartbeat
                // deadline wins over the caller's window.
                let window = if def.heartbeat_window_ticks > 0 {
                    def.heartbeat_window_ticks
                } else {
                    window
                };
                def.heartbeat
                    && svc.state == ServiceState::Running
                    && now.saturating_sub(svc.last_progress_tick) >= window
            })
            .map(|(def, _)| def.id)
    }

    /// REC-01 (ADR-115): record a stall verdict for a
    /// running heartbeat service and return the pid to
    /// kill, exactly once per stall. `None` when the
    /// service is not a running heartbeat service or a
    /// stall kill is already in flight, so the watchdog
    /// can consult this every pass without double-kill.
    /// The termination that lands is classed
    /// `heartbeat-missing` and arms kernel auto-restart
    /// (operational scenario) under the ordinary
    /// policy/budget/backoff decision.
    pub fn note_stall(&mut self, id: u64) -> Option<u64> {
        let def = Self::def(id)?;
        if !def.heartbeat {
            return None;
        }
        let slot = Self::slot(id)?;
        let runtime = &mut self.services[slot];
        if runtime.state != ServiceState::Running || runtime.stall_pending {
            return None;
        }
        runtime.stall_pending = true;
        Some(runtime.pid)
    }

    /// REC-01: zombie pid the kernel must reap now for
    /// service `id` (heartbeat-service failure in the
    /// operational scenario), if any. Reaping is not
    /// gated on the backoff: the slot frees immediately
    /// and init's stale tracked pid then waits -ECHILD.
    pub fn zombie_pid(&self, id: u64) -> u64 {
        Self::slot(id).map_or(0, |slot| self.services[slot].zombie_pid)
    }

    /// REC-01: the kernel reaped the zombie; clear it
    /// so the reap fires exactly once.
    pub fn note_zombie_reaped(&mut self, id: u64) {
        if let Some(slot) = Self::slot(id) {
            self.services[slot].zombie_pid = 0;
        }
    }

    /// REC-01: first heartbeat service whose kernel
    /// auto-restart is due at `now` (failure Backoff,
    /// backoff elapsed, operator still wants it
    /// running, dependencies up), as its table entry.
    /// The guest respawns it through the pending-spawn
    /// machinery; `commit_start` disarms the flag, so
    /// each failure respawns at most once.
    pub fn auto_restart_due(&self, now: u64) -> Option<ServiceDef> {
        SERVICE_TABLE
            .iter()
            .zip(self.services.iter())
            .find(|(def, svc)| {
                def.heartbeat
                    && svc.auto_restart
                    && svc.state == ServiceState::Backoff
                    && svc.desired_running
                    && now >= svc.ready_tick
                    && SERVICE_TABLE
                        .iter()
                        .zip(self.services.iter())
                        .all(|(dep_def, dep_svc)| {
                            def.depends_on & (1u64 << dep_def.id) == 0
                                || dep_svc.state == ServiceState::Running
                        })
            })
            .map(|(def, _)| *def)
    }

    /// REC-01: a kernel auto-respawn was refused after
    /// the claim check (memory exhaustion / quota):
    /// mark the service `Failed` and disarm, so the
    /// dispatcher does not retry every pass. The node
    /// stays up; an operator `svc start` recovers it
    /// (manual start resets the budget, AD-08).
    pub fn note_auto_spawn_refused(&mut self, id: u64, now: u64) {
        if let Some(slot) = Self::slot(id) {
            let runtime = &mut self.services[slot];
            runtime.auto_restart = false;
            runtime.state = ServiceState::Failed;
            runtime.ready_tick = now;
        }
    }

    /// AD-08: operator desired state of one service.
    pub fn desired_running(&self, id: u64) -> Option<bool> {
        Self::slot(id).map(|slot| self.services[slot].desired_running)
    }

    /// AD-08: class of the most recent termination.
    pub fn last_failure(&self, id: u64) -> Option<FailureClass> {
        Self::slot(id).map(|slot| self.services[slot].last_failure)
    }

    /// AD-08: accepted operator control operations,
    /// summed over the table (exact accounting).
    pub fn control_ops(&self) -> u64 {
        self.services.iter().map(|svc| svc.control_ops).sum()
    }

    /// SVC-01 graceful-stop escalation: the first
    /// service still `Stopping` at or past its stop
    /// deadline, as `(service id, pid, timeout ticks)`.
    /// Marks the stop escalated, so each stop fires
    /// exactly once; the guest kills the pid through
    /// the existing kill machinery and the termination
    /// class stays operator-stop/operator-restart.
    pub fn stop_escalation(&mut self, now: u64) -> Option<(u64, u64, u64)> {
        for (def, svc) in SERVICE_TABLE.iter().zip(self.services.iter_mut()) {
            if svc.state == ServiceState::Stopping
                && !svc.stop_escalated
                && svc.stop_deadline_tick != 0
                && now >= svc.stop_deadline_tick
            {
                svc.stop_escalated = true;
                return Some((def.id, svc.pid, def.stop_timeout_ticks));
            }
        }
        None
    }

    /// SVC-01 shutdown order: every service exactly
    /// once, dependents before their dependencies
    /// (reverse dependency order), ties broken by
    /// reverse table order. Generic over the table:
    /// repeatedly take the latest remaining service
    /// that no remaining service depends on. The
    /// power path records this order and init stops
    /// the running services in it before `SYS_POWER`.
    pub fn shutdown_order() -> [u64; SERVICE_TABLE.len()] {
        let mut order = [0u64; SERVICE_TABLE.len()];
        let mut remaining = [true; SERVICE_TABLE.len()];
        for slot in order.iter_mut() {
            let mut pick = None;
            for index in (0..SERVICE_TABLE.len()).rev() {
                if !remaining[index] {
                    continue;
                }
                let id = SERVICE_TABLE[index].id;
                let blocked = SERVICE_TABLE
                    .iter()
                    .zip(remaining.iter())
                    .any(|(def, &left)| left && def.depends_on & (1u64 << id) != 0);
                if !blocked {
                    pick = Some(index);
                    break;
                }
            }
            // The table is acyclic by construction; a
            // cycle would leave no pick, so fall back to
            // the latest remaining service rather than
            // dropping one from the shutdown sequence.
            let index = pick.unwrap_or_else(|| {
                (0..SERVICE_TABLE.len())
                    .rev()
                    .find(|&index| remaining[index])
                    .unwrap_or(0)
            });
            remaining[index] = false;
            *slot = SERVICE_TABLE[index].id;
        }
        order
    }

    /// AD-08 operator lifecycle control. Validates and
    /// records the intent; init executes it (spawn for
    /// start, clean stop for stop/restart, then spawn
    /// again for restart). A manual start resets the
    /// restart budget: the operator, not the policy,
    /// decided this service runs again. Returns the
    /// state the service is in after the intent is
    /// recorded (`Stopping` until the termination lands,
    /// `Idle` ready for the manual spawn).
    pub fn control(
        &mut self,
        id: u64,
        op: ServiceControlOp,
        now: u64,
    ) -> Result<ServiceState, ServiceError> {
        let def = Self::def(id).ok_or(ServiceError::NoEnt)?;
        if def.validation_only && !self.validation {
            return Err(ServiceError::Policy);
        }
        let slot = Self::slot(id).ok_or(ServiceError::NoEnt)?;
        match op {
            ServiceControlOp::Start => {
                match self.services[slot].state {
                    ServiceState::Running | ServiceState::Stopping => {
                        return Err(ServiceError::Busy)
                    }
                    ServiceState::Idle
                    | ServiceState::Backoff
                    | ServiceState::Stopped
                    | ServiceState::Failed => {}
                }
                // Dependencies must be up before the
                // manual spawn is authorized.
                for (dep_def, dep_svc) in SERVICE_TABLE.iter().zip(self.services.iter()) {
                    if def.depends_on & (1u64 << dep_def.id) != 0
                        && dep_svc.state != ServiceState::Running
                    {
                        return Err(ServiceError::Dependency);
                    }
                }
                let runtime = &mut self.services[slot];
                runtime.state = ServiceState::Idle;
                runtime.restarts = 0;
                runtime.ready_tick = 0;
                runtime.desired_running = true;
                runtime.stop_deadline_tick = 0;
                runtime.stop_escalated = false;
                // REC-01: manual start takes lifecycle
                // ownership back from kernel auto-restart.
                runtime.auto_restart = false;
                runtime.control_ops += 1;
                Ok(ServiceState::Idle)
            }
            ServiceControlOp::Stop | ServiceControlOp::Restart => {
                // REC-01: operator intent during a
                // kernel auto-restart Backoff wins over
                // the pending respawn. Stop parks the
                // service Stopped; restart hands the
                // respawn back to init (which waits,
                // sleeps the backoff and spawns). The
                // zombie was already kernel-reaped, so
                // init's wait answers -ECHILD.
                if self.services[slot].state == ServiceState::Backoff
                    && self.services[slot].auto_restart
                {
                    let runtime = &mut self.services[slot];
                    runtime.auto_restart = false;
                    runtime.control_ops += 1;
                    if op == ServiceControlOp::Stop {
                        runtime.state = ServiceState::Stopped;
                        runtime.desired_running = false;
                        return Ok(ServiceState::Stopped);
                    }
                    runtime.desired_running = true;
                    runtime.restarts = 0;
                    return Ok(ServiceState::Backoff);
                }
                if self.services[slot].state != ServiceState::Running {
                    return Err(ServiceError::NotRunning);
                }
                // Reverse dependency order (SVC-01
                // extends AD-08 from stop to restart):
                // refuse while a dependent still runs,
                // so a dependency is never bounced out
                // from under a live dependent either.
                for (other_def, other_svc) in SERVICE_TABLE.iter().zip(self.services.iter()) {
                    if other_def.depends_on & (1u64 << id) != 0
                        && matches!(
                            other_svc.state,
                            ServiceState::Running | ServiceState::Stopping
                        )
                    {
                        return Err(ServiceError::Dependency);
                    }
                }
                let runtime = &mut self.services[slot];
                runtime.state = ServiceState::Stopping;
                runtime.desired_running = op == ServiceControlOp::Restart;
                // SVC-01: arm the graceful-stop deadline.
                // The dispatcher escalates to a kill if
                // the service is still Stopping then.
                runtime.stop_deadline_tick = now + def.stop_timeout_ticks;
                runtime.stop_escalated = false;
                if op == ServiceControlOp::Restart {
                    // Manual restart resets the budget;
                    // the restart itself is counted by
                    // commit_start as usual.
                    runtime.restarts = 0;
                }
                runtime.control_ops += 1;
                Ok(ServiceState::Stopping)
            }
        }
    }

    /// Termination of a running service at tick `now`: decide
    /// restart (backoff from `now`), stopped or failed, and
    /// record the exact status. `None` when `pid` is not a
    /// running supervised service.
    pub fn terminate(
        &mut self,
        pid: u64,
        status: u64,
        killed: bool,
        now: u64,
    ) -> Option<(ServiceDef, ServiceAction, u64, u64)> {
        let id = self.service_of_pid(pid)?;
        let def = Self::def(id)?;
        let slot = Self::slot(id)?;
        let runtime = &mut self.services[slot];
        // AD-08 failure classes: operator intent first
        // (a requested stop/restart is never a failure),
        // then heartbeat obligation, then kill/exit.
        let class = if runtime.stall_pending {
            // REC-01: watchdog stall kill, classed by
            // the missed heartbeat, not the kill itself.
            FailureClass::HeartbeatMissing
        } else if runtime.state == ServiceState::Stopping {
            if runtime.desired_running {
                FailureClass::OperatorRestart
            } else {
                FailureClass::OperatorStop
            }
        } else if killed {
            FailureClass::Killed
        } else if def.heartbeat && runtime.heartbeats == runtime.heartbeats_at_start {
            // Health policy: a heartbeat service must
            // beat once per run, even on a clean exit.
            FailureClass::HeartbeatMissing
        } else if status != 0 {
            FailureClass::NonZeroExit
        } else {
            FailureClass::CleanExit
        };
        let failure = class.is_failure();
        runtime.stall_pending = false;
        runtime.last_failure = class;
        runtime.last_status = status;
        runtime.last_progress_tick = now;
        runtime.pid = 0;
        runtime.stop_deadline_tick = 0;
        runtime.stop_escalated = false;
        let action = if class == FailureClass::OperatorStop {
            runtime.state = ServiceState::Stopped;
            runtime.ready_tick = now;
            ServiceAction::Stopped
        } else if class == FailureClass::OperatorRestart {
            // Manual restart reset the restart count in
            // `control`, so the effective backoff is the
            // base backoff, never the exponential tail.
            runtime.state = ServiceState::Backoff;
            runtime.ready_tick = now + effective_backoff_ticks(&def, runtime.restarts);
            ServiceAction::Restart
        } else if def.policy.allows(failure) && runtime.restarts < def.max_restarts {
            runtime.state = ServiceState::Backoff;
            runtime.ready_tick = now + effective_backoff_ticks(&def, runtime.restarts);
            ServiceAction::Restart
        } else if failure && def.policy.allows(failure) {
            runtime.state = ServiceState::Failed;
            runtime.ready_tick = now;
            ServiceAction::Failed
        } else {
            runtime.state = ServiceState::Stopped;
            runtime.ready_tick = now;
            ServiceAction::Stopped
        };
        // REC-01: heartbeat-service failure in the
        // operational scenario is kernel-recovered:
        // reap the zombie immediately and, when the
        // policy decision is Restart, respawn after
        // backoff without init. Validation keeps the
        // init-driven lifecycle exactly (demo pins),
        // and non-heartbeat services keep theirs
        // (ack/clean-stop channels init owns).
        runtime.auto_restart =
            !self.validation && def.heartbeat && failure && action == ServiceAction::Restart;
        runtime.zombie_pid = if !self.validation && def.heartbeat && failure {
            pid
        } else {
            0
        };
        Some((def, action, runtime.restarts, runtime.ready_tick))
    }

    /// Packed `status` word for `svc_status`: state code in
    /// bits 0..8, restarts 8..16, starts 16..24, heartbeats
    /// 24..32, last status 32..64. Counts each query exactly.
    pub fn status_word(&mut self, id: u64) -> Option<u64> {
        let slot = Self::slot(id)?;
        self.status_queries += 1;
        let svc = self.services[slot];
        Some(
            svc.state.code()
                | svc.restarts << 8
                | svc.starts << 16
                | svc.heartbeats << 24
                | svc.last_status << 32,
        )
    }

    /// Health snapshot for one service (state, starts,
    /// restarts) without counting a status query; the
    /// NV-08 `health` data source.
    #[allow(dead_code)]
    pub fn service_health(&self, id: u64) -> Option<(ServiceState, u64, u64)> {
        let slot = Self::slot(id)?;
        let svc = self.services[slot];
        Some((svc.state, svc.starts, svc.restarts))
    }

    /// FIX-08 (ADR-113): live status snapshot for one
    /// service (state, restarts, last termination class)
    /// for the dynamic `status` line; no query counting.
    #[allow(dead_code)]
    pub fn service_snapshot(&self, id: u64) -> Option<(ServiceState, u64, FailureClass)> {
        let slot = Self::slot(id)?;
        let svc = self.services[slot];
        Some((svc.state, svc.restarts, svc.last_failure))
    }

    /// Exact end-of-script shape: every service terminal
    /// (stopped or failed), none running or in backoff.
    /// Optional services that never started have no resources to stop.
    pub fn quiescent(&self) -> bool {
        self.services.iter().all(|s| {
            matches!(
                s.state,
                ServiceState::Idle | ServiceState::Stopped | ServiceState::Failed
            )
        })
    }

    pub fn all_terminal(&self) -> bool {
        self.services
            .iter()
            .all(|svc| matches!(svc.state, ServiceState::Stopped | ServiceState::Failed))
    }
}

/// NV-06/NV-07 operator commands (ADR-091/092). Init is the
/// operator shell: it parks in `opcmd` for one console line,
/// this pure model parses the line, and init executes the
/// command with the existing spawn/wait/svc_status/write
/// machinery plus the kill/power/store syscalls. NV-07 adds
/// `write note <text>` and `read note` over the tiny
/// persistent filesystem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperatorCommand {
    Help,
    Health,
    Status,
    Spawn,
    Kill,
    Reboot,
    Shutdown,
    WriteNote,
    ReadNote,
    NetStatus,
    Ping,
    KillNet,
    Udp,
    /// SVC-01 operator lifecycle control of any table
    /// service: `svc start|stop|restart
    /// <fault|ok|once|net|kill>`. AD-08 wired only
    /// netsvc (codes 14/15/16, kept exact); the other
    /// services take codes 17..=28 in
    /// fault/ok/once/kill order. The supervisor model
    /// decides legality (validation-only services are
    /// refused `policy-never` operationally); init
    /// executes the accepted intent.
    SvcControl {
        op: ServiceControlOp,
        service: u64,
    },
    /// FIX-08 (ADR-113): a net request (`net status`,
    /// `ping`, `udp`, `kill net`) while netsvc is not
    /// running. The kernel maps the parsed command to
    /// this code from live supervisor state, so init
    /// replies `net: stopped` instead of sending a
    /// request nobody will answer.
    NetStopped,
    Unknown,
    Empty,
}

impl OperatorCommand {
    /// Code returned by `opcmd` for a known command; unknown
    /// and empty lines return -EINVAL at the guest boundary.
    pub const fn code(self) -> u64 {
        match self {
            Self::Help => 1,
            Self::Health => 9,
            Self::Status => 2,
            Self::Spawn => 3,
            Self::Kill => 4,
            Self::Reboot => 5,
            Self::Shutdown => 6,
            Self::WriteNote => 7,
            Self::ReadNote => 8,
            Self::NetStatus => 10,
            Self::Ping => 11,
            Self::KillNet => 12,
            Self::Udp => 13,
            Self::SvcControl { op, service } => {
                // Net keeps its AD-08 codes 14/15/16;
                // fault/ok/once/kill follow in blocks
                // of three (start/stop/restart).
                let base = match service {
                    4 => 14,
                    1 => 17,
                    2 => 20,
                    3 => 23,
                    5 => 26,
                    _ => 0,
                };
                if base == 0 {
                    0
                } else {
                    base + match op {
                        ServiceControlOp::Start => 0,
                        ServiceControlOp::Stop => 1,
                        ServiceControlOp::Restart => 2,
                    }
                }
            }
            Self::NetStopped => 29,
            Self::Unknown | Self::Empty => 0,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Help => "help",
            Self::Health => "health",
            Self::Status => "status",
            Self::Spawn => "spawn",
            Self::Kill => "kill",
            Self::Reboot => "reboot",
            Self::Shutdown => "shutdown",
            Self::WriteNote => "write-note",
            Self::ReadNote => "read-note",
            Self::NetStatus => "net-status",
            Self::Ping => "ping",
            Self::KillNet => "kill-net",
            Self::Udp => "udp",
            Self::SvcControl { op, service } => match (service, op) {
                (1, ServiceControlOp::Start) => "svc-start-fault",
                (1, ServiceControlOp::Stop) => "svc-stop-fault",
                (1, ServiceControlOp::Restart) => "svc-restart-fault",
                (2, ServiceControlOp::Start) => "svc-start-ok",
                (2, ServiceControlOp::Stop) => "svc-stop-ok",
                (2, ServiceControlOp::Restart) => "svc-restart-ok",
                (3, ServiceControlOp::Start) => "svc-start-once",
                (3, ServiceControlOp::Stop) => "svc-stop-once",
                (3, ServiceControlOp::Restart) => "svc-restart-once",
                (4, ServiceControlOp::Start) => "svc-start-net",
                (4, ServiceControlOp::Stop) => "svc-stop-net",
                (4, ServiceControlOp::Restart) => "svc-restart-net",
                (5, ServiceControlOp::Start) => "svc-start-kill",
                (5, ServiceControlOp::Stop) => "svc-stop-kill",
                (5, ServiceControlOp::Restart) => "svc-restart-kill",
                _ => "svc-control-unknown",
            },
            Self::NetStopped => "net-stopped",
            Self::Unknown => "unknown",
            Self::Empty => "empty",
        }
    }

    pub const fn is_known(self) -> bool {
        !matches!(self, Self::Unknown | Self::Empty)
    }
}

/// The note text of a `write note <text>` line, if the line
/// is exactly that shape with a bounded printable note
/// (the storage model's note contract, duplicated here so
/// this model stays standalone). Leading/trailing spaces
/// around the whole line are ignored by the caller shape:
/// this helper takes the already-trimmed line.
pub fn note_text(line: &[u8]) -> Option<&[u8]> {
    let text = line.strip_prefix(b"write note ".as_slice())?;
    if text.is_empty()
        || text.len() > 64
        || !text.iter().all(|&byte| (0x20..=0x7e).contains(&byte))
        || text.first() == Some(&b' ')
        || text.last() == Some(&b' ')
    {
        return None;
    }
    Some(text)
}

/// The IPv4 target of a `ping <a.b.c.d>` line, if the line
/// is exactly that shape: four decimal octets, 1-3 digits
/// each, no leading zeros unless the octet is exactly `0`,
/// each at most 255. Takes the already-trimmed line.
pub fn ping_target(line: &[u8]) -> Option<[u8; 4]> {
    let rest = line.strip_prefix(b"ping ".as_slice())?;
    let mut target = [0u8; 4];
    let mut parts = rest.split(|&byte| byte == b'.');
    for octet in target.iter_mut() {
        let part = parts.next()?;
        if part.is_empty()
            || part.len() > 3
            || !part.iter().all(|byte| byte.is_ascii_digit())
            || (part.len() > 1 && part[0] == b'0')
        {
            return None;
        }
        let mut value = 0u32;
        for &byte in part {
            value = value * 10 + u32::from(byte - b'0');
        }
        if value > 255 {
            return None;
        }
        *octet = value as u8;
    }
    if parts.next().is_some() {
        return None;
    }
    Some(target)
}

/// Parse one completed console line. Leading/trailing ASCII
/// spaces are ignored; the command must match exactly
/// (`spawn` runs the ELF workload, `kill` runs the waiter
/// kill demo, `write note <text>` / `read note` are the
/// NV-07 storage commands, `net status` / `ping <ipv4>` /
/// `kill net` are the NW-03 net commands, `udp` is
/// the NW-04 UDP echo command). Anything else
/// is `Unknown`.
pub fn operator_line(line: &[u8]) -> &[u8] {
    let mut start = 0;
    let mut end = line.len();
    while start < end && line[start] == b' ' {
        start += 1;
    }
    while end > start && line[end - 1] == b' ' {
        end -= 1;
    }
    &line[start..end]
}

const fn svc_command(op: ServiceControlOp, service: u64) -> OperatorCommand {
    OperatorCommand::SvcControl { op, service }
}

pub fn parse_operator_command(line: &[u8]) -> OperatorCommand {
    let trimmed = operator_line(line);
    match trimmed {
        b"" => OperatorCommand::Empty,
        b"help" => OperatorCommand::Help,
        b"health" => OperatorCommand::Health,
        b"status" => OperatorCommand::Status,
        b"spawn" => OperatorCommand::Spawn,
        b"kill" => OperatorCommand::Kill,
        b"reboot" => OperatorCommand::Reboot,
        b"shutdown" => OperatorCommand::Shutdown,
        b"read note" => OperatorCommand::ReadNote,
        b"net status" => OperatorCommand::NetStatus,
        b"kill net" => OperatorCommand::KillNet,
        b"udp" => OperatorCommand::Udp,
        b"svc start fault" => svc_command(ServiceControlOp::Start, 1),
        b"svc stop fault" => svc_command(ServiceControlOp::Stop, 1),
        b"svc restart fault" => svc_command(ServiceControlOp::Restart, 1),
        b"svc start ok" => svc_command(ServiceControlOp::Start, 2),
        b"svc stop ok" => svc_command(ServiceControlOp::Stop, 2),
        b"svc restart ok" => svc_command(ServiceControlOp::Restart, 2),
        b"svc start once" => svc_command(ServiceControlOp::Start, 3),
        b"svc stop once" => svc_command(ServiceControlOp::Stop, 3),
        b"svc restart once" => svc_command(ServiceControlOp::Restart, 3),
        b"svc start net" => svc_command(ServiceControlOp::Start, 4),
        b"svc stop net" => svc_command(ServiceControlOp::Stop, 4),
        b"svc restart net" => svc_command(ServiceControlOp::Restart, 4),
        b"svc start kill" => svc_command(ServiceControlOp::Start, 5),
        b"svc stop kill" => svc_command(ServiceControlOp::Stop, 5),
        b"svc restart kill" => svc_command(ServiceControlOp::Restart, 5),
        _ if ping_target(trimmed).is_some() => OperatorCommand::Ping,
        _ if note_text(trimmed).is_some() => OperatorCommand::WriteNote,
        _ => OperatorCommand::Unknown,
    }
}

/// FIX-05 (ADR-113): bounded node-line builder. The
/// 256-byte frame is provably sufficient and truncation
/// is impossible for supervisor-reachable values: full
/// 64-bit boot/uptime/RAM digits plus restart counts
/// bounded by the service table (max 3) and the longest
/// state/cause names stay under 180 bytes for both the
/// health and status lines (host tests pin the extremes).
struct NodeLine {
    out: [u8; NODE_LINE_BYTES],
    len: usize,
}

impl NodeLine {
    fn new() -> Self {
        Self {
            out: [0u8; NODE_LINE_BYTES],
            len: 0,
        }
    }
    fn push(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if self.len < NODE_LINE_BYTES {
                self.out[self.len] = byte;
                self.len += 1;
            }
        }
    }
    fn push_hex16(&mut self, value: u64) {
        for shift in (0..16).rev() {
            let digit = ((value >> (shift * 4)) & 0xf) as u8;
            self.push(&[if digit < 10 {
                b'0' + digit
            } else {
                b'a' + digit - 10
            }]);
        }
    }
    // FIX-04 (ADR-108): `width` is a minimum, never a
    // modulus; the full 64-bit decimal value is emitted.
    fn push_padded(&mut self, value: u64, width: usize) {
        let mut digits = [0u8; 20];
        let mut count = 0usize;
        let mut rest = value;
        loop {
            digits[count] = b'0' + (rest % 10) as u8;
            count += 1;
            rest /= 10;
            if rest == 0 {
                break;
            }
        }
        for _ in count..width {
            self.push(b"0");
        }
        for index in (0..count).rev() {
            self.push(&[digits[index]]);
        }
    }
    fn finish(self) -> ([u8; NODE_LINE_BYTES], usize) {
        (self.out, self.len)
    }
}

/// Format the NV-08 node health line; returns the line
/// and its variable length. Fixed minimum-width numeric
/// fields keep the demo shape exact (127 bytes) while
/// long uptime/boot/RAM values print in full (FIX-04)
/// and init accepts and writes the whole line (FIX-05).
/// Service states/restarts are in table order,
/// abbreviated (idle/run/back/stop/fail/stpg). Inventory
/// is the discovered single BSP, Buddy RAM frames and
/// the devices the node actually uses (virtio-blk store,
/// COM1 console, LAPIC timer, `net1`/`net0` NIC class).
pub fn format_health_line(
    node_id: u64,
    boot_count: u64,
    uptime_ticks: u64,
    services: [(ServiceState, u64); SERVICE_TABLE.len()],
    ram_frames: u64,
    net_present: bool,
) -> ([u8; NODE_LINE_BYTES], usize) {
    let mut line = NodeLine::new();
    line.push(b"health: id=");
    line.push_hex16(node_id);
    line.push(b" boot=");
    line.push_padded(boot_count, 4);
    line.push(b" up=");
    line.push_padded(uptime_ticks, 6);
    line.push(b" svc=");
    for (index, (state, restarts)) in services.iter().enumerate() {
        if index > 0 {
            line.push(b",");
        }
        line.push(match state {
            ServiceState::Idle => b"idle".as_slice(),
            ServiceState::Running => b"run".as_slice(),
            ServiceState::Backoff => b"back".as_slice(),
            ServiceState::Stopped => b"stop".as_slice(),
            ServiceState::Failed => b"fail".as_slice(),
            ServiceState::Stopping => b"stpg".as_slice(),
        });
        line.push(b"/");
        line.push_padded(*restarts, 1);
    }
    line.push(b" cpu=1 ram=");
    line.push_padded(ram_frames, 6);
    line.push(if net_present {
        b" dev=blk,com1,lapic,net1\n".as_slice()
    } else {
        b" dev=blk,com1,lapic,net0\n".as_slice()
    });
    line.finish()
}

/// FIX-08 (ADR-113): dynamic supervisor status line,
/// generated from live state at the call: per service
/// `name=state/restarts/last-cause` in table order with
/// short operator names (fault/ok/once/net/kill). This
/// replaces the static template that claimed netsvc was
/// running even after `svc stop net`.
pub fn format_status_line(
    services: [(ServiceState, u64, FailureClass); SERVICE_TABLE.len()],
) -> ([u8; NODE_LINE_BYTES], usize) {
    const NAMES: [&[u8]; SERVICE_TABLE.len()] = [b"fault", b"ok", b"once", b"net", b"kill"];
    let mut line = NodeLine::new();
    line.push(b"status:");
    for (index, (state, restarts, last)) in services.iter().enumerate() {
        line.push(b" ");
        line.push(NAMES[index]);
        line.push(b"=");
        line.push(state.as_str().as_bytes());
        line.push(b"/");
        line.push_padded(*restarts, 1);
        line.push(b"/");
        line.push(last.as_str().as_bytes());
    }
    line.push(b"\n");
    line.finish()
}

/// Operator-phase accounting: exact command counts and the
/// single recorded power request. A power request is final:
/// no further command is accepted after `shutdown`/`reboot`
/// is recorded, and a second power request is refused.
pub struct OperatorState {
    commands: u64,
    unknown: u64,
    kills: u64,
    power: Option<u64>,
}

impl Default for OperatorState {
    fn default() -> Self {
        Self::new()
    }
}

impl OperatorState {
    pub const fn new() -> Self {
        Self {
            commands: 0,
            unknown: 0,
            kills: 0,
            power: None,
        }
    }

    pub fn commands(&self) -> u64 {
        self.commands
    }

    pub fn unknown(&self) -> u64 {
        self.unknown
    }

    pub fn kills(&self) -> u64 {
        self.kills
    }

    pub fn power(&self) -> Option<u64> {
        self.power
    }

    /// Record one delivered command line. Returns false when
    /// a power request is already recorded (the line is not
    /// counted; the guest fails closed instead of executing
    /// past shutdown).
    pub fn note_command(&mut self, command: OperatorCommand) -> bool {
        if self.power.is_some() {
            return false;
        }
        self.commands += 1;
        if !command.is_known() {
            self.unknown += 1;
        }
        true
    }

    /// Record one delivered operator kill.
    pub fn note_kill(&mut self) {
        self.kills += 1;
    }

    /// Record the power request (`POWER_SHUTDOWN` or
    /// `POWER_REBOOT`). False when one is already recorded.
    pub fn note_power(&mut self, request: u64) -> bool {
        if self.power.is_some() || !matches!(request, POWER_REBOOT | POWER_SHUTDOWN) {
            return false;
        }
        self.power = Some(request);
        true
    }
}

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
    fn ipc_grants_queue_full_and_fifo() {
        let mut ipc = IpcTable::new();
        // No grant: -EPERM class, queue unchanged.
        assert_eq!(
            ipc.send(9, ServiceKey::unsupervised(9), 0, CHAN_PING, b"x"),
            Err(IpcError::Perm)
        );
        assert_eq!(ipc.recv(9, 0, CHAN_PING), Err(IpcError::Perm));
        // Unknown channel / bad lengths: -EINVAL class.
        assert_eq!(
            ipc.send(1, ServiceKey::INIT, INIT_GRANTS, 99, b"x"),
            Err(IpcError::Inval)
        );
        assert_eq!(
            ipc.send(1, ServiceKey::INIT, INIT_GRANTS, CHAN_PING, b""),
            Err(IpcError::Inval)
        );
        assert_eq!(
            ipc.send(1, ServiceKey::INIT, INIT_GRANTS, CHAN_PING, &[0u8; 129]),
            Err(IpcError::Inval)
        );
        // Fill before the receiver spawns: depth exactly 4.
        for seq in 0..4u8 {
            assert_eq!(
                ipc.send(1, ServiceKey::INIT, INIT_GRANTS, CHAN_PING, &[0xf0, seq]),
                Ok(0)
            );
        }
        assert_eq!(
            ipc.send(1, ServiceKey::INIT, INIT_GRANTS, CHAN_PING, b"full"),
            Err(IpcError::Again)
        );
        assert_eq!(ipc.queue_len(CHAN_PING), IPC_QUEUE_DEPTH);
        // Receiver claims and drains in FIFO order, then blocks.
        let pong_grants = grant_recv(CHAN_PING) | grant_send(CHAN_PONG);
        ipc.claim_receivers(20, pong_grants);
        for seq in 0..4u8 {
            let msg = ipc.recv(20, pong_grants, CHAN_PING).unwrap();
            assert_eq!(&msg.bytes[..msg.len], &[0xf0, seq]);
            assert_eq!(msg.sender, 1);
        }
        assert_eq!(ipc.recv(20, pong_grants, CHAN_PING), Err(IpcError::Block));
        // Blocked delivery exactly once.
        ipc.note_blocked(20, CHAN_PING);
        assert_eq!(
            ipc.send(1, ServiceKey::INIT, INIT_GRANTS, CHAN_PING, b"wake"),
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
        ipc.claim_receivers(19, grants);
        let sender = grant_send(CHAN_PONG);
        assert_eq!(
            ipc.send(20, ServiceKey::unsupervised(20), sender, CHAN_PONG, b"hi"),
            Ok(0)
        );
        ipc.terminate(19);
        assert_eq!(
            ipc.send(20, ServiceKey::unsupervised(20), sender, CHAN_PONG, b"hi"),
            Err(IpcError::Pipe)
        );
        assert_eq!(ipc.send_epipe(), 1);
        assert!(!ipc.receiver_live(CHAN_PONG));
        // A new receiver reclaims the slot; the stale queued
        // message is discarded, never delivered to it.
        ipc.claim_receivers(21, grants);
        assert_eq!(ipc.discarded(), 1);
        assert_eq!(ipc.recv(21, grants, CHAN_PONG), Err(IpcError::Block));
        assert_eq!(
            ipc.send(20, ServiceKey::unsupervised(20), sender, CHAN_PONG, b"yo"),
            Ok(0)
        );
        assert_eq!(ipc.recv(21, grants, CHAN_PONG).unwrap().len, 2);
    }

    #[test]
    fn ipc_console_write_requires_live_console() {
        let mut ipc = IpcTable::new();
        assert_eq!(
            ipc.console_write(1, ServiceKey::INIT, INIT_GRANTS, b"ZYROS-INIT\n"),
            Err(IpcError::Pipe)
        );
        assert_eq!(
            ipc.console_write(9, ServiceKey::unsupervised(9), 0, b"x"),
            Err(IpcError::Perm)
        );
        ipc.claim_receivers(18, grant_recv(CHAN_CONSOLE_OUT));
        ipc.note_blocked(18, CHAN_CONSOLE_OUT);
        assert_eq!(
            ipc.console_write(1, ServiceKey::INIT, INIT_GRANTS, b"ZYROS-INIT\n"),
            Ok(18)
        );
        let (pid, msg) = ipc.deliver_blocked(CHAN_CONSOLE_OUT).unwrap();
        assert_eq!(pid, 18);
        assert_eq!(&msg.bytes[..msg.len], b"ZYROS-INIT\n");
    }

    #[test]
    fn perf06_ipc_wake_coalescing() {
        let mut ipc = IpcTable::new();
        ipc.claim_receivers(18, grant_recv(CHAN_CONSOLE_OUT));
        // First send to a blocked console wakes it once.
        ipc.note_blocked(18, CHAN_CONSOLE_OUT);
        assert_eq!(
            ipc.console_write(1, ServiceKey::INIT, INIT_GRANTS, b"a"),
            Ok(18)
        );
        assert_eq!(ipc.wake_coalesced(), 0);
        let (pid, _) = ipc.deliver_blocked(CHAN_CONSOLE_OUT).unwrap();
        assert_eq!(pid, 18);
        // Receiver runnable with the wake outstanding:
        // further sends queue without another wake and
        // count as coalesced notifications.
        assert_eq!(
            ipc.console_write(1, ServiceKey::INIT, INIT_GRANTS, b"b"),
            Ok(0)
        );
        assert_eq!(
            ipc.console_write(1, ServiceKey::INIT, INIT_GRANTS, b"c"),
            Ok(0)
        );
        assert_eq!(ipc.wake_coalesced(), 2);
        // FIFO order is unchanged by coalescing.
        let grants = grant_recv(CHAN_CONSOLE_OUT);
        assert_eq!(
            ipc.recv(18, grants, CHAN_CONSOLE_OUT).unwrap().bytes[0],
            b'b'
        );
        assert_eq!(
            ipc.recv(18, grants, CHAN_CONSOLE_OUT).unwrap().bytes[0],
            b'c'
        );
        // Re-blocking re-arms the wake: next send wakes.
        ipc.note_blocked(18, CHAN_CONSOLE_OUT);
        assert_eq!(
            ipc.console_write(1, ServiceKey::INIT, INIT_GRANTS, b"d"),
            Ok(18)
        );
        assert_eq!(ipc.wake_coalesced(), 2);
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
        assert_eq!(parse_elf(&ELF_QUOTA_IMAGE), Err(ElfError::Quota));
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
        assert_eq!((SYS_STORE, STORE_WRITE_NOTE, STORE_READ_NOTE), (13, 0, 1));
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
        assert_eq!(
            (NODE_LINE_BYTES, NODE_OP_HEALTH, NODE_OP_STATUS),
            (256, 0, 1)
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
                ServiceKey::unsupervised(8),
                grants,
                CHAN_CONSOLE_IN,
                b"x",
                1
            ),
            Ok(0)
        );
        let msg = ipc.recv(1, INIT_GRANTS, CHAN_CONSOLE_IN).unwrap();
        assert_eq!(msg.sender, 7);
        assert_eq!(ipc.queued_by_sender(7), 0);
        assert_eq!(
            ipc.send_with_quota(
                7,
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
            ipc.send_with_quota(31, gen2, grants, CHAN_CONSOLE_IN, b"x", netsvc.ipc_quota),
            Err(IpcError::Again)
        );
        assert_eq!(ipc.quota_rejects(), 1);
        // Draining one old-generation message frees
        // exactly one slot for the new generation, and
        // the delivered message keeps its attribution.
        let msg = ipc.recv(1, INIT_GRANTS, CHAN_CONSOLE_IN).unwrap();
        assert_eq!((msg.sender, msg.service, msg.generation), (20, 4, 1));
        assert_eq!(
            ipc.send_with_quota(31, gen2, grants, CHAN_CONSOLE_IN, b"x", netsvc.ipc_quota),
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
