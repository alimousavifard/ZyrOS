// SPDX-License-Identifier: MIT OR Apache-2.0
//! USR-01 (ADR-116) init: pid 1 as a Rust userspace
//! program, replacing the hand-written assembly blob
//! that lived in `src/execution/programs.rs`. It is a
//! freestanding ring-3 ELF (image 13, never spawnable:
//! the kernel loads it at boot through the same
//! `parse_elf` quota path as every Rust program) and
//! runs entirely on the typed SDK.
//!
//! The syscall sequence is the blob's, step for step,
//! so the demo accounting (init syscalls, resumes,
//! console bytes, spawn/wait/IPC totals) is unchanged:
//! entry checks, the validation script (error probes,
//! compute/sleep/yield, net probes, spawn/wait/cap,
//! IPC, ELF proofs, supervised phase), console and
//! service bring-up, then the operator loop over
//! `SYS_OPCMD` until shutdown/reboot. Which scenario
//! runs is the kernel-published boot-flags word
//! (`INIT_BOOT_FLAG_DEMO`); production skips straight
//! to console + heartbeat + netsvc + operator loop.
//!
//! Exactness failures are `bad()`: a `ud2` fault, the
//! blob's failure shape, classed by the kernel as an
//! init fault rather than a clean exit. Expected
//! operator-visible errnos (FIX-06 note replies,
//! FIX-07 signed spawn, SVC-01 lifecycle refusals,
//! FIX-08 `net: stopped`) are replies, never faults,
//! and init keeps serving after each.
//!
//! Data-page evidence slots (validation script): the
//! kernel audits +16 yield count, +24 error mask,
//! +32 spin counter and +40 sleep request in init's
//! data page after a clean demo, exactly as it did
//! for the blob, so this program publishes them.
#![no_std]
#![no_main]

use core::panic::PanicInfo;
use core::ptr::{addr_of_mut, read_volatile, write_volatile};

use zyros_abi::sdk::{self, Error};
use zyros_abi::{
    DATA_VA, EACCES, EAGAIN, EBUSY, ECHILD, EEXIST, EINVAL, EISDIR, ENOENT, ENOMEM, ENOSPC,
    ENOTDIR, ENOTEMPTY, EPERM, EPIPE, INIT_BOOT_FLAG_DEMO, IPC_POLICY_AUDIT_DRAIN, LOG_OP_APPEND,
    LOG_OP_LIST, NODE_OP_AGENT, NODE_OP_DEVICE, NODE_OP_HEALTH, NODE_OP_STATUS, POWER_REBOOT,
    POWER_SHUTDOWN, SVC_CONTROL_RESTART, SVC_CONTROL_START, SVC_CONTROL_STOP, UNIT_OP_DEFINE,
    UNIT_OP_LIST, UNIT_OP_RECORD_EXIT, UNIT_OP_SET_AUTOSTART, USER_OP_AUTH, USER_OP_CHECK,
    USER_OP_CHGRP, USER_OP_CHMOD, USER_OP_CHOWN, USER_OP_CREATE, USER_OP_DISABLE,
    USER_OP_GROUPS_OF, USER_OP_GROUP_ADD, USER_OP_GROUP_CREATE, USER_OP_GROUP_LIST,
    USER_OP_GROUP_PRIMARY, USER_OP_GROUP_REMOVE, USER_OP_LIST, USER_OP_META_GROUP, USER_OP_PASSWD,
    USER_OP_READ_AS, USER_OP_SECRET_NEXT, USER_OP_WRITE_AS, VFS_OP_DELETE, VFS_OP_GET,
    VFS_OP_GET_BIG, VFS_OP_LIST, VFS_OP_MKDIR, VFS_OP_PUT, VFS_OP_PUT_BIG, VFS_OP_RENAME,
    VFS_OP_RMDIR, VFS_OP_STAT,
};

/// Operator reply texts, byte-exact with the blob's
/// kernel-written data-page slots (ADR-091..093,
/// AD-08, FIX-02/06/07/08, SVC-01). The cross-layer
/// contract test pins this table against the kernel
/// supervisor/operator model.
const REPLY_UNKNOWN: &[u8] = b"unknown command\n";
const REPLY_HELP: &[u8] =
    b"commands: help health status device agent fabric spawn kill svc net ping udp tcp dhcp dns read write fs format reboot shutdown\n";
const REPLY_SPAWN_ERROR: &[u8] = b"spawn: error\n";
const REPLY_SPAWN_EXIT: &[u8] = b"spawn: exit=42\n";
const REPLY_KILL: &[u8] = b"kill: status=265 restarted=1\n";
const REPLY_NOTE_STORED: &[u8] = b"note: stored\n";
const REPLY_NOTE_EMPTY: &[u8] = b"note: empty\n";
const REPLY_KILL_NET: &[u8] = b"kill net: status=265 restarted=1\n";
const REPLY_UDP_WAITING: &[u8] = b"udp: waiting port=7777 echoes=4\n";
const REPLY_FABRIC_WAITING: &[u8] = b"fabric: waiting port=7778\n";
/// SEC-01 (ADR-132) provisioning replies; the key
/// itself is never echoed.
const REPLY_FABRIC_KEY_STORED: &[u8] = b"fabric: key provisioned\n";
const REPLY_FABRIC_NO_KEY: &[u8] = b"fabric: no key provisioned\n";
const REPLY_FABRIC_KEY_ERROR: &[u8] = b"fabric: key error\n";
/// Reserved object holding the provisioned key;
/// fs commands refuse it so the key is never
/// printed or overwritten through the fs surface.
const FABRIC_KEY_OBJECT: &[u8] = b"fabric.key";
const REPLY_TCP_WAITING: &[u8] = b"tcp: waiting port=7779\n";
const REPLY_SVC_STOP_NET: &[u8] = b"svc stop net: stopped\n";
const REPLY_SVC_START_NET: &[u8] = b"svc start net: running\n";
const REPLY_SVC_RESTART_NET: &[u8] = b"svc restart net: running\n";
const REPLY_SVC_ERROR: &[u8] = b"svc: error\n";
const REPLY_NOTE_REFUSED: &[u8] = b"note: refused\n";
const REPLY_SVC_OK: &[u8] = b"svc: ok\n";
const REPLY_NOTE_BUSY: &[u8] = b"note: busy\n";
const REPLY_NOTE_ERROR: &[u8] = b"note: error\n";
const REPLY_NET_STOPPED: &[u8] = b"net: stopped\n";
const REPLY_FS_STORED: &[u8] = b"fs: stored\n";
const REPLY_FS_REMOVED: &[u8] = b"fs: removed\n";
const REPLY_FS_EMPTY: &[u8] = b"fs: empty\n";
const REPLY_FS_MISSING: &[u8] = b"fs: missing\n";
const REPLY_FS_REFUSED: &[u8] = b"fs: refused\n";
const REPLY_FS_BUSY: &[u8] = b"fs: busy\n";
const REPLY_FS_FULL: &[u8] = b"fs: full\n";
const REPLY_FS_ERROR: &[u8] = b"fs: error\n";
/// VFS-01 (ADR-154) path refusal replies.
const REPLY_FS_EXISTS: &[u8] = b"fs: exists\n";
const REPLY_FS_NOT_DIR: &[u8] = b"fs: not-dir\n";
const REPLY_FS_IS_DIR: &[u8] = b"fs: is-dir\n";
const REPLY_FS_NOT_EMPTY: &[u8] = b"fs: not-empty\n";
const REPLY_FS_RENAMED: &[u8] = b"fs: renamed\n";
/// USR-02 (ADR-155) user/owner/mode replies.
const REPLY_FS_OK: &[u8] = b"fs: ok\n";
const REPLY_FS_DENIED: &[u8] = b"fs: denied\n";
const REPLY_USER_DISABLED: &[u8] = b"user: disabled\n";
const REPLY_USER_EXISTS: &[u8] = b"user: exists\n";
const REPLY_USER_MISSING: &[u8] = b"user: missing\n";
const REPLY_USER_DENIED: &[u8] = b"user: denied\n";
const REPLY_USER_FULL: &[u8] = b"user: full\n";
const REPLY_USER_REFUSED: &[u8] = b"user: refused\n";
const REPLY_USER_ERROR: &[u8] = b"user: error\n";
const REPLY_AS_ALLOWED: &[u8] = b"as: allowed\n";
const REPLY_AS_DENIED: &[u8] = b"as: denied\n";
const REPLY_FORMAT_CONFIRM: &[u8] = b"format: type 'format confirm' to erase disk\n";
const REPLY_FORMAT_DONE: &[u8] = b"format: done\n";
const REPLY_FORMAT_REFUSED: &[u8] = b"format: refused\n";
const REPLY_FORMAT_ERROR: &[u8] = b"format: error\n";
/// STO-07 consent-gated install format replies.
const REPLY_INSTALL_FORMATTED: &[u8] = b"install: formatted\n";
const REPLY_INSTALL_REFUSED: &[u8] = b"install: refused\n";
const REPLY_INSTALL_BUSY: &[u8] = b"install: busy\n";
const REPLY_INSTALL_ERROR: &[u8] = b"install: error\n";
/// STO-17 consent-gated GPT repair replies.
const REPLY_REPAIR_DONE: &[u8] = b"repair: done\n";
const REPLY_REPAIR_REFUSED: &[u8] = b"repair: refused\n";
const REPLY_REPAIR_BUSY: &[u8] = b"repair: busy\n";
const REPLY_REPAIR_ERROR: &[u8] = b"repair: error\n";
const BANNER: &[u8] = b"ZYROS-INIT\n";
const CONSOLE_OK: &[u8] = b"ZYROS-CONSOLE-OK\n";
/// Net/ping/udp reply templates; digits and the arp
/// word are patched in the RW buffer before writing.
const TEMPLATE_PING: &[u8] = b"ping: replies=4/4 arp=ok drops=0 timeout=0\n";
const TEMPLATE_UDP: &[u8] = b"udp: echoes=0/4 drops=0 timeout=0\n";
const TEMPLATE_FABRIC: &[u8] = b"fabric: accepted=0 rejected=0 peer=0 health=0 drops=0 timeout=0\n";
/// NET-02 tcp reply template; mode word (server/
/// client, same length) and digits patched in place.
const TEMPLATE_TCP: &[u8] = b"tcp: mode=server result=0 bytes=0000 rtx=0 drops=0 timeout=0\n";

/// Embedded image ids init spawns (process model).
const IMAGE_EXIT7: u64 = 1;
const IMAGE_FAULT: u64 = 2;
const IMAGE_CONSOLE: u64 = 3;
const IMAGE_PING: u64 = 4;
const IMAGE_PONG: u64 = 5;
const IMAGE_ELF: u64 = 6;
const IMAGE_ELF_MALFORMED: u64 = 7;
const IMAGE_SVC_OK: u64 = 8;
const IMAGE_WAITER: u64 = 9;
const IMAGE_NET: u64 = 10;
const IMAGE_HELLO: u64 = 11;
const IMAGE_ELF_QUOTA: u64 = 12;
const IMAGE_UIDPROBE: u64 = 14;

/// Supervisor service ids (SERVICE_TABLE order).
const SVC_FAULT: u64 = 1;
const SVC_OK: u64 = 2;
const SVC_ONCE: u64 = 3;
const SVC_NET: u64 = 4;
const SVC_KILL: u64 = 5;

/// SVC-01 operator-code service order: codes 14..=28
/// are (service, op) blocks in this order, ops in
/// start/stop/restart order (kernel `OperatorCommand`
/// codes; pinned by the cross-layer contract test).
const SVC_CODE_ORDER: [u64; 5] = [SVC_NET, SVC_FAULT, SVC_OK, SVC_ONCE, SVC_KILL];

/// Validation compute size (preemption proof).
const COMPUTE_ITERS: u64 = 24_000_000;

/// RW buffers. Syscall copy-in/out requires a writable
/// NX leaf, so every message, line and reply rides in
/// these, never in rodata directly.
static mut LINE: [u8; 128] = [0; 128];
static mut MSG: [u8; 128] = [0; 128];
static mut OUT: [u8; 256] = [0; 256];
static mut REQ: [u8; 8] = [0; 8];
/// NET-03: address/gateway init reports on
/// `net status`; defaults match netsvc's static
/// config and a successful `dhcp` updates them
/// from the lease reply, so the line never claims
/// the old address after a lease.
static mut CFG_IP: [u8; 4] = [10, 0, 2, 15];
static mut CFG_GATEWAY: [u8; 4] = [10, 0, 2, 2];
/// SHL-01 shell session state (init-local, never
/// persisted): active flag, cwd, operator-selected
/// user and a bounded 8-entry history ring (each
/// entry truncated to 28 bytes so the whole listing
/// is one console write).
static mut SH_ACTIVE: bool = false;
static mut SH_CWD: [u8; 64] = [0; 64];
static mut SH_CWD_LEN: usize = 1;
static mut SH_USER: [u8; 16] = [0; 16];
static mut SH_USER_LEN: usize = 8;
static mut SH_HIST: [[u8; 28]; 8] = [[0; 28]; 8];
static mut SH_HIST_LEN: [usize; 8] = [0; 8];
static mut SH_HIST_COUNT: usize = 0;
static mut SH_HIST_NEXT: usize = 0;
/// USR-04 (ADR-158) pending password prompt:
/// kind 0 none, 1 login, 2 su, 3 passwd-new,
/// 4 passwd-confirm; target user; failed attempts
/// in this prompt sequence; lockout commands left
/// after 3 failures; first passwd entry held only
/// until the confirm line, then zeroed.
static mut SH_PENDING: u8 = 0;
static mut SH_PENDING_USER: [u8; 16] = [0; 16];
static mut SH_PENDING_USER_LEN: usize = 0;
static mut SH_ATTEMPTS: usize = 0;
static mut SH_LOCKOUT: usize = 0;
static mut SH_SECRET: [u8; 64] = [0; 64];
static mut SH_SECRET_LEN: usize = 0;

fn line() -> &'static mut [u8; 128] {
    // SAFETY: single-threaded ring-3 init; LINE is this
    // process's own RW page, used one syscall at a time.
    unsafe { &mut *addr_of_mut!(LINE) }
}

fn msg() -> &'static mut [u8; 128] {
    // SAFETY: see `line`.
    unsafe { &mut *addr_of_mut!(MSG) }
}

fn out() -> &'static mut [u8; 256] {
    // SAFETY: see `line`.
    unsafe { &mut *addr_of_mut!(OUT) }
}

fn req() -> &'static mut [u8; 8] {
    // SAFETY: see `line`.
    unsafe { &mut *addr_of_mut!(REQ) }
}

/// Exactness failure: the blob's `ud2`. The kernel
/// classes it as an init fault (terminal failure),
/// never a clean exit or a silent hang.
fn bad() -> ! {
    // SAFETY: deliberate fault, the documented failure
    // shape for a broken init obligation.
    unsafe {
        core::arch::asm!("ud2", options(noreturn));
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    bad()
}

/// Publish one validation evidence slot in the data
/// page (see the module docs for the slot contract).
fn publish_slot(offset: u64, value: u64) {
    // SAFETY: DATA_VA is init's loader-published data
    // page; slots +16..+40 are init's evidence words.
    unsafe { write_volatile((DATA_VA + offset) as *mut u64, value) }
}

fn read_slot(offset: u64) -> u64 {
    // SAFETY: see `publish_slot`.
    unsafe { read_volatile((DATA_VA + offset) as *const u64) }
}

/// Tracked supervised services init can be running at
/// the operator phase, with the pid of the current
/// incarnation (REC-01: a kernel auto-restart may
/// leave the tracked oksvc pid one incarnation behind,
/// which `wait_slot`'s `-ECHILD` acceptance covers).
#[derive(Default)]
struct Services {
    console_pid: u64,
    ok_pid: u64,
    ok_running: bool,
    kill_pid: u64,
    kill_running: bool,
    net_pid: u64,
    net_running: bool,
}

/// Write `bytes` through the console service; the
/// write must return exactly its length.
fn write_exact(bytes: &[u8]) {
    if sdk::write_console(bytes) != Ok(bytes.len()) {
        bad();
    }
}

/// Copy a reply text into the RW buffer and write it
/// whole (one console write, as the blob's slots).
fn reply(text: &[u8]) {
    out()[..text.len()].copy_from_slice(text);
    write_exact(&out()[..text.len()]);
}

fn sleep_exact(ticks: u64) {
    if sdk::sleep(ticks) != 0 {
        bad();
    }
}

/// Spawn image/grants/service. FIX-07: a resource
/// refusal (`-ENOMEM`/`-EAGAIN`) is returned signed to
/// the caller; any other errno is an exactness fault,
/// and a pid below 2 is never a success.
fn spawn_child(image: u64, grants: u64, service: u64) -> Result<u64, Error> {
    match sdk::spawn(image, grants, service) {
        Ok(pid) if pid >= 2 => Ok(pid),
        Err(error @ Error(ENOMEM)) | Err(error @ Error(EAGAIN)) => Err(error),
        _ => bad(),
    }
}

/// Spawn and wait for the exact status (validation
/// paths: a refusal here is a fault, not a reply).
fn spawn_wait(image: u64, grants: u64, service: u64, status: u64) {
    let pid = match spawn_child(image, grants, service) {
        Ok(pid) => pid,
        Err(_) => bad(),
    };
    if sdk::wait(pid) != Ok(status) {
        bad();
    }
}

/// Receive one exact 8-byte message on channel 1 and
/// verify its tag byte.
fn recv8(tag: u8) {
    if sdk::recv(1, msg()) != Ok(8) || msg()[0] != tag {
        bad();
    }
}

/// Receive the `[tag, pid]` ack and verify the pid.
fn ack_pid(tag: u8, pid: u64) {
    recv8(tag);
    if msg()[1] != pid as u8 {
        bad();
    }
}

/// Send one netsvc request `[0xe0, op, args..]` on
/// channel 3.
fn net_req(op: u8, args: [u8; 4]) {
    net_req_port(op, args, 0);
}

/// NET-02: netsvc request with a big-endian port in
/// req[6..8] (tcp-client op 7); other ops pass 0.
fn net_req_port(op: u8, args: [u8; 4], port: u16) {
    req().copy_from_slice(&[
        0xe0,
        op,
        args[0],
        args[1],
        args[2],
        args[3],
        (port >> 8) as u8,
        port as u8,
    ]);
    if sdk::send(3, req()) != Ok(8) {
        bad();
    }
}

/// kill(pid) must return exactly `expected`
/// (0, `-ESRCH` or `-EPERM` in the probes).
fn kill_exact(pid: u64, expected: i64) {
    let result = match sdk::kill(pid) {
        Ok(value) => value as i64,
        Err(Error(errno)) => -errno,
    };
    if result != expected {
        bad();
    }
}

/// Wait a tracked pid for the killed status 265.
/// REC-01: `-ECHILD` is also exact -- the kernel
/// already reaped that incarnation for a heartbeat
/// auto-restart, so init's tracked pid lags.
fn wait_slot(pid: u64) {
    match sdk::wait(pid) {
        Ok(265) | Err(Error(ECHILD)) => {}
        _ => bad(),
    }
}

/// Supervised spawn of oksvc/killsvc/netsvc (image,
/// grants, ack tag, tracked pid/running flag). FIX-07:
/// a resource refusal clears every running flag and
/// reports `svc: error`; the caller returns to the
/// operator loop (at boot this is the degraded path:
/// console already up, operator can retry). Returns
/// false when the refusal reply was already sent.
fn spawn_service(services: &mut Services, service: u64) -> bool {
    let (image, grants, ack) = match service {
        SVC_OK => (IMAGE_SVC_OK, 2, None),
        SVC_KILL => (IMAGE_WAITER, 66, Some(0xc0)),
        SVC_NET => (IMAGE_NET, 386, Some(0xd0)),
        _ => bad(),
    };
    let pid = match spawn_child(image, grants, service) {
        Ok(pid) => pid,
        Err(_) => {
            services.net_running = false;
            services.ok_running = false;
            services.kill_running = false;
            reply(REPLY_SVC_ERROR);
            return false;
        }
    };
    match service {
        SVC_OK => services.ok_pid = pid,
        SVC_KILL => services.kill_pid = pid,
        _ => services.net_pid = pid,
    }
    if let Some(tag) = ack {
        ack_pid(tag, pid);
    }
    match service {
        SVC_OK => services.ok_running = true,
        SVC_KILL => services.kill_running = true,
        _ => services.net_running = true,
    }
    true
}

/// Three faultsvc runs (image 2, svc 1, wait 270)
/// sleeping the given backoffs between restarts:
/// the supervised demo phase (4 then 8, SVC-01
/// exponential) and the operator fault start (16 then
/// 16, covering the manual-start backoffs 8 then 16).
fn fault_all(first_backoff: u64, second_backoff: u64) {
    for run in 0..3 {
        spawn_wait(IMAGE_FAULT, 0, SVC_FAULT, 270);
        match run {
            0 => sleep_exact(first_backoff),
            1 => sleep_exact(second_backoff),
            _ => {}
        }
    }
}

/// The four exact packed status words after the demo
/// supervised phase (fault failed/2 restarts/3 starts/
/// status 270, ok running/starts 1/heartbeats 1, once
/// stopped/starts 1/status 7, net running/starts 1).
fn svc_status_exact() {
    for (service, word) in [
        (SVC_FAULT, 0x10e_0003_0204u64),
        (SVC_OK, 0x101_0001),
        (SVC_ONCE, 0x700_0100_03),
        (SVC_NET, 0x1_0001),
    ] {
        if sdk::svc_status(service) != Ok(word) {
            bad();
        }
    }
}

/// Netsvc clean stop: request op 3, reap exit 0
/// (clean) or 265 (stop deadline escalated while a
/// frame wait was in flight).
fn stop_net(services: &Services) {
    net_req(3, [0; 4]);
    match sdk::wait(services.net_pid) {
        // ECHILD: the tracked incarnation was already
        // reaped (agent restart resync normally prevents
        // this; the clean-stop request still landed).
        Ok(0) | Ok(265) | Err(Error(ECHILD)) => {}
        _ => bad(),
    }
}

/// SVC-01 shutdown order for tracked running
/// services: killsvc (dependent) first, then netsvc
/// (clean stop), then oksvc (escalation wait) -- the
/// supervisor shutdown order restricted to services
/// that can be running at the operator phase. Each
/// stop records the svc_control intent first, arming
/// the graceful deadline; a refusal skips the wait
/// and the power quiescence gate fails closed if the
/// service is actually non-terminal.
fn stop_all(services: &mut Services) {
    for service in [SVC_KILL, SVC_NET, SVC_OK] {
        let running = match service {
            SVC_KILL => services.kill_running,
            SVC_NET => services.net_running,
            _ => services.ok_running,
        };
        if !running {
            continue;
        }
        if sdk::svc_control(SVC_CONTROL_STOP, service).is_ok() {
            match service {
                SVC_NET => stop_net(services),
                SVC_KILL => wait_slot(services.kill_pid),
                _ => wait_slot(services.ok_pid),
            }
        }
        match service {
            SVC_KILL => services.kill_running = false,
            SVC_NET => services.net_running = false,
            _ => services.ok_running = false,
        }
    }
}

/// FIX-06 note errno mapping: recovery-mount refusal
/// and storage-quota refusal are distinct replies,
/// every other errno is the classed note error; init
/// keeps serving after each.
fn note_error_reply(error: Error) {
    match error {
        Error(EPERM) => reply(REPLY_NOTE_REFUSED),
        Error(EAGAIN) => reply(REPLY_NOTE_BUSY),
        _ => reply(REPLY_NOTE_ERROR),
    }
}

/// One saturated ASCII digit for a reply drops byte.
fn drops_digit(value: u8) -> u8 {
    b'0' + value.min(9)
}

fn hex_digit(nibble: u8) -> u8 {
    if nibble < 10 {
        b'0' + nibble
    } else {
        b'a' + nibble - 10
    }
}

/// AGT-01: parse ` <key>=<pid>` from the agent line.
fn agent_line_pid(text: &[u8], key: &[u8]) -> Option<u64> {
    let mut index = 0usize;
    while index + key.len() <= text.len() {
        if &text[index..index + key.len()] == key {
            let mut value = 0u64;
            let mut digits = 0usize;
            let mut cursor = index + key.len();
            while cursor < text.len() && text[cursor].is_ascii_digit() {
                value = value * 10 + u64::from(text[cursor] - b'0');
                digits += 1;
                cursor += 1;
            }
            return (digits > 0).then_some(value);
        }
        index += 1;
    }
    None
}

/// AGT-01: resync tracked service pids/running flags
/// from the kernel agent line. An agent restart spawns
/// a new incarnation init did not start; without this,
/// kill/stop/shutdown would act on a stale pid. Only
/// operational boots run the agent; the validation
/// script keeps its exact syscall accounting.
fn sync_services(services: &mut Services) {
    let len = match sdk::node_line(out(), NODE_OP_AGENT) {
        Ok(len) if (1..=256).contains(&len) => len,
        _ => bad(),
    };
    let text = &out()[..len];
    if let Some(pid) = agent_line_pid(text, b" ok=") {
        services.ok_pid = pid;
        services.ok_running = pid != 0;
    }
    if let Some(pid) = agent_line_pid(text, b" net=") {
        services.net_pid = pid;
        services.net_running = pid != 0;
    }
    if let Some(pid) = agent_line_pid(text, b" kill=") {
        services.kill_pid = pid;
        services.kill_running = pid != 0;
    }
}

/// LOG-01: best-effort persistent event. A refused
/// append (read-only mount, full packed region,
/// quota) drops the event and never fails the
/// operation being logged. Messages are sanitized
/// in the kernel; callers pass only fixed words and
/// validated names, never a secret.
fn log_event(level: u8, source: u8, msg: &[u8]) {
    let mut payload = [0u8; 24];
    payload[0] = level;
    payload[1] = source;
    let len = msg.len().min(20);
    payload[2..2 + len].copy_from_slice(&msg[..len]);
    let _ = sdk::store_log(out(), LOG_OP_APPEND, &payload[..2 + len]);
}

/// LOG-01: event message `prefix + name` (both
/// already validated/sanitized shapes).
fn log_event_name(level: u8, source: u8, prefix: &[u8], name: &[u8]) {
    let mut msg = [0u8; 20];
    let mut len = prefix.len().min(20);
    msg[..len].copy_from_slice(&prefix[..len]);
    let take = name.len().min(20 - len);
    msg[len..len + take].copy_from_slice(&name[..take]);
    len += take;
    log_event(level, source, &msg[..len]);
}

/// The operator loop: park in opcmd for one console
/// line at a time and execute the parsed command
/// until shutdown/reboot. Command codes are the
/// kernel `OperatorCommand::code` values.
fn operator_loop(services: &mut Services, demo: bool) -> ! {
    // SVC-02: autostart persisted units on
    // production boots. The demo boot is gated out
    // entirely: even the one list read would move
    // its exact store-read accounting, and zero
    // units must be zero behavior change there.
    if !demo {
        service_autostart();
    }
    loop {
        let code = match sdk::opcmd(line()) {
            Ok(code) => code,
            Err(Error(EINVAL)) => {
                if sh_active() {
                    sh_history_push();
                    reply(b"sh: unknown\n");
                    sh_prompt();
                } else {
                    reply(REPLY_UNKNOWN);
                }
                continue;
            }
            Err(_) => bad(),
        };
        if !demo && matches!(code, 4 | 5 | 6 | 12 | 14..=28) {
            sync_services(services);
        }
        // Code 74 (spawn-as) is an operator command,
        // not a shell command, despite sitting inside
        // the shell code range.
        if matches!(code, 59..=73 | 75..=81 | 83..=85) && (code != 81 || sh_active())
            || (sh_active() && code == 1)
        {
            shell_command(code);
            continue;
        }
        if sh_active() {
            sh_history_push();
            reply(b"sh: unknown\n");
            sh_prompt();
            continue;
        }
        match code {
            1 => reply(REPLY_HELP),
            9 => node_line_reply(NODE_OP_HEALTH),
            2 => {
                // FIX-08: validation re-verifies the exact
                // packed words first; the reported line is
                // generated by the kernel from live
                // supervisor state, never a template.
                if demo {
                    svc_status_exact();
                }
                node_line_reply(NODE_OP_STATUS);
            }
            3 => {
                // FIX-07: a negative spawn result is
                // checked signed before any PID use,
                // reported, and init keeps serving; only
                // a real pid is waited on, for exit 42.
                match sdk::spawn(IMAGE_ELF, 1, 0) {
                    Ok(pid) => {
                        if sdk::wait(pid) != Ok(42) {
                            bad();
                        }
                        reply(REPLY_SPAWN_EXIT);
                    }
                    Err(_) => reply(REPLY_SPAWN_ERROR),
                }
            }
            4 => kill_command(services),
            10 => net_status_command(),
            11 => ping_command(),
            12 => {
                // Kill netsvc: terminate, reap, sleep the
                // 2-tick backoff, supervisor restart with
                // a clean ARP cache, ack, report.
                kill_exact(services.net_pid, 0);
                wait_slot(services.net_pid);
                sleep_exact(2);
                if spawn_service(services, SVC_NET) {
                    reply(REPLY_KILL_NET);
                }
            }
            13 => udp_command(),
            7 => write_note_command(),
            8 => read_note_command(),
            5 => power_command(services, POWER_REBOOT),
            6 => power_command(services, POWER_SHUTDOWN),
            14..=28 => svc_command(services, code),
            // FIX-08: net request while netsvc is stopped
            // (kernel-mapped from supervisor state).
            29 => reply(REPLY_NET_STOPPED),
            // FS-01 named-object commands (codes 30..=33).
            30 => fs_put_command(),
            31 => fs_get_command(),
            32 => fs_list_command(),
            33 => fs_delete_command(),
            // D-01 device-model inventory (code 34).
            34 => node_line_reply(NODE_OP_DEVICE),
            // AGT-01 agent line (code 35); also resyncs
            // tracked pids after an agent restart.
            35 => {
                if !demo {
                    sync_services(services);
                }
                node_line_reply(NODE_OP_AGENT);
            }
            // FAB-02 fabric listen window (code 36);
            // netsvc stopped is kernel-mapped to 29.
            36 => fabric_command(),
            // STO-01 (ADR-124): bare `format` (37) only
            // prompts; the exact `format confirm` (38)
            // executes, and the kernel still refuses a
            // non-recovery mount classed.
            37 => reply(REPLY_FORMAT_CONFIRM),
            38 => format_command(),
            // NET-02 tcp listen window (39) and client
            // exchange (40); netsvc stopped is
            // kernel-mapped to 29.
            39 => tcp_server_command(),
            40 => tcp_client_command(),
            // NET-03 dhcp lease (41) and dns resolve
            // (42); netsvc stopped is kernel-mapped
            // to 29.
            41 => dhcp_command(),
            42 => dns_command(),
            // SEC-01 fabric key provisioning (43);
            // works while netsvc is stopped.
            43 => fabric_key_command(),
            // STO-07 consent-gated install format (44):
            // exact `install INSTALL ZYROS <suffix>`
            // line; kernel checks suffix/state zero-write.
            44 => install_format_command(),
            // STO-17 consent-gated GPT repair (45):
            // exact `repair-gpt REPAIR GPT <suffix>`
            // line; kernel checks suffix/state zero-write.
            45 => repair_gpt_command(),
            // STO-19 multi-sector object commands (46/47).
            46 => fs_putbig_command(),
            47 => fs_getbig_command(),
            // VFS-01 directory commands (48..=51).
            48 => fs_mkdir_command(),
            49 => fs_rmdir_command(),
            50 => fs_stat_command(),
            51 => fs_rename_command(),
            // USR-02 user/owner/mode commands (52..=58).
            52 => user_create_command(),
            53 => user_list_command(),
            54 => user_disable_command(),
            55 => fs_chmod_command(),
            56 => fs_chown_command(),
            57 => as_read_command(),
            58 => as_write_command(),
            // USR-03 spawn-as uid probe (code 74).
            74 => spawn_as_command(),
            // USR-05 group commands (81/82).
            81 => group_command(false),
            82 => fs_chgrp_command(),
            _ => bad(),
        }
    }
}

/// FIX-05 node line (health/status): accept any
/// positive variable length up to the 256-byte cap
/// and write it whole; a negative errno or over-cap
/// length is an init fault, never a truncated line.
fn node_line_reply(selector: u64) {
    match sdk::node_line(out(), selector) {
        Ok(len) if (1..=256).contains(&len) => write_exact(&out()[..len]),
        _ => bad(),
    }
}

/// Operator `kill`: two killsvc cycles (spawn, ack,
/// kill, reap 265; sleep the backoff; the supervisor
/// restart is killed again, exhausting the budget).
/// Kill error probes run on the first cycle only.
fn kill_command(services: &mut Services) {
    for cycle in 0..2 {
        if !spawn_service(services, SVC_KILL) {
            return;
        }
        if cycle == 0 {
            kill_exact(999, -3);
            kill_exact(1, -1);
        }
        kill_exact(services.kill_pid, 0);
        wait_slot(services.kill_pid);
        if cycle == 0 {
            sleep_exact(2);
        }
    }
    services.kill_running = false;
    reply(REPLY_KILL);
}

fn net_status_command() {
    net_req(1, [0; 4]);
    recv8(0xe1);
    if msg()[1] > 3 {
        bad();
    }
    // NET-03: format dynamically so a DHCP lease is
    // reported truthfully (ip/gw from the tracked
    // config, updated by dhcp_command).
    let mac_bytes: [u8; 6] = msg()[2..8].try_into().unwrap();
    let present = msg()[1] & 1;
    let link = msg()[1] >> 1;
    let mut cursor = 0usize;
    cursor = push_bytes(cursor, b"net: mac=");
    for (index, byte) in mac_bytes.iter().enumerate() {
        if index > 0 {
            cursor = push_bytes(cursor, b":");
        }
        out()[cursor] = hex_digit(byte >> 4);
        out()[cursor + 1] = hex_digit(byte & 15);
        cursor += 2;
    }
    cursor = push_bytes(cursor, b" ip=");
    // SAFETY: single-threaded init statics.
    cursor = push_ipv4(cursor, unsafe { *addr_of_mut!(CFG_IP) });
    cursor = push_bytes(cursor, b" gw=");
    // SAFETY: single-threaded init statics.
    cursor = push_ipv4(cursor, unsafe { *addr_of_mut!(CFG_GATEWAY) });
    cursor = push_bytes(cursor, b" present=");
    out()[cursor] = b'0' + present;
    cursor += 1;
    cursor = push_bytes(cursor, b" link=");
    out()[cursor] = b'0' + link;
    cursor += 1;
    out()[cursor] = b'\n';
    write_exact(&out()[..cursor + 1]);
}

/// Append `bytes` to the reply buffer at `cursor`.
fn push_bytes(cursor: usize, bytes: &[u8]) -> usize {
    out()[cursor..cursor + bytes.len()].copy_from_slice(bytes);
    cursor + bytes.len()
}

/// Append a decimal u32 (no padding).
fn push_dec(cursor: usize, mut value: u32) -> usize {
    let mut digits = [0u8; 10];
    let mut count = 0usize;
    loop {
        digits[count] = b'0' + (value % 10) as u8;
        count += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    let mut cursor = cursor;
    for index in (0..count).rev() {
        out()[cursor] = digits[index];
        cursor += 1;
    }
    cursor
}

/// Append a dotted quad.
fn push_ipv4(cursor: usize, address: [u8; 4]) -> usize {
    let mut cursor = cursor;
    for (index, octet) in address.iter().enumerate() {
        if index > 0 {
            cursor = push_bytes(cursor, b".");
        }
        cursor = push_dec(cursor, u32::from(*octet));
    }
    cursor
}

fn ping_command() {
    // Parse the dotted quad after "ping " in the opcmd
    // line (the kernel model already validated the
    // exact shape).
    let mut target = [0u8; 4];
    let mut cursor = 5usize;
    for (index, octet) in target.iter_mut().enumerate() {
        let mut value = 0u32;
        while line()[cursor].is_ascii_digit() {
            value = value * 10 + u32::from(line()[cursor] - b'0');
            cursor += 1;
        }
        if value > 255 {
            bad();
        }
        *octet = value as u8;
        if index < 3 {
            if line()[cursor] != b'.' {
                bad();
            }
            cursor += 1;
        }
    }
    net_req(2, target);
    recv8(0xe2);
    // NET-01 reply [0xe2, replies, arp_ok, drops,
    // timeout]: partial replies and the ETIMEDOUT
    // class are operator-visible, not init faults.
    if msg()[1] > 4 || msg()[2] > 1 || msg()[4] > 1 {
        bad();
    }
    out()[..TEMPLATE_PING.len()].copy_from_slice(TEMPLATE_PING);
    out()[14] = b'0' + msg()[1];
    if msg()[2] != 1 {
        out()[22] = b'n';
        out()[23] = b'o';
    }
    out()[31] = drops_digit(msg()[3]);
    out()[41] = b'0' + msg()[4];
    write_exact(&out()[..TEMPLATE_PING.len()]);
}

fn udp_command() {
    // Announce readiness first so a host peer knows the
    // service is about to wait on port 7777.
    reply(REPLY_UDP_WAITING);
    net_req(4, [0; 4]);
    recv8(0xe3);
    if msg()[1] > 4 || msg()[2] > 1 || msg()[4] > 1 {
        bad();
    }
    out()[..TEMPLATE_UDP.len()].copy_from_slice(TEMPLATE_UDP);
    out()[12] = b'0' + msg()[1];
    out()[22] = drops_digit(msg()[3]);
    out()[32] = b'0' + msg()[4];
    write_exact(&out()[..TEMPLATE_UDP.len()]);
}

/// FAB-02/SEC-01: one bounded fabric listen window
/// in netsvc (UDP 7778) with the provisioned key.
/// Reply [0xe4, accepted,
/// rejected, peer_known, peer_health_code, drops,
/// timeout, present]; counts are window deltas
/// capped at 9 for the single-digit template.
fn fabric_command() {
    // SEC-01: load the provisioned key; without one
    // refuse before opening any window (no compiled
    // -in key exists to fall back to).
    let mut key = [0u8; 32];
    match sdk::store_fs_get(out(), FABRIC_KEY_OBJECT) {
        Ok(32) => key.copy_from_slice(&out()[..32]),
        Ok(_) => {
            reply(REPLY_FABRIC_NO_KEY);
            return;
        }
        Err(Error(ENOENT)) => {
            reply(REPLY_FABRIC_NO_KEY);
            return;
        }
        Err(_) => {
            reply(REPLY_FABRIC_KEY_ERROR);
            return;
        }
    }
    reply(REPLY_FABRIC_WAITING);
    msg()[0] = 0xe0;
    msg()[1] = 5;
    msg()[2..34].copy_from_slice(&key);
    if sdk::send(3, &msg()[..34]) != Ok(34) {
        bad();
    }
    recv8(0xe4);
    if msg()[3] > 1 || msg()[4] > 5 || msg()[6] > 1 || msg()[7] > 1 {
        bad();
    }
    out()[..TEMPLATE_FABRIC.len()].copy_from_slice(TEMPLATE_FABRIC);
    out()[17] = b'0' + msg()[1].min(9);
    out()[28] = b'0' + msg()[2].min(9);
    out()[35] = b'0' + msg()[3];
    out()[44] = b'0' + msg()[4];
    out()[52] = drops_digit(msg()[5]);
    out()[62] = b'0' + msg()[6];
    write_exact(&out()[..TEMPLATE_FABRIC.len()]);
}

/// SEC-01: `fabric key <64 hex>` provisions the
/// pre-shared key into the persistent object store
/// (crash-safe append+flush like every fs put).
/// The kernel model already validated the shape;
/// the key is decoded here and never echoed.
fn fabric_key_command() {
    let total = line_len();
    if total != 11 + 64 {
        bad();
    }
    let mut key = [0u8; 32];
    for index in 0..32 {
        let hi = hex_value(line()[11 + index * 2]);
        let lo = hex_value(line()[12 + index * 2]);
        match (hi, lo) {
            (Some(hi), Some(lo)) => key[index] = (hi << 4) | lo,
            _ => bad(),
        }
    }
    match sdk::store_fs_put(out(), FABRIC_KEY_OBJECT, &key) {
        Ok(32) => reply(REPLY_FABRIC_KEY_STORED),
        Ok(_) => bad(),
        Err(_) => reply(REPLY_FABRIC_KEY_ERROR),
    }
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

/// NET-02: one bounded TCP echo listen window in
/// netsvc (port 7779). Reply [0xe5, result,
/// bytes_lo, bytes_hi, rtx, drops, timeout,
/// present]; result 0 ok / 1 timeout / 2 reset /
/// 3 absent.
fn tcp_server_command() {
    reply(REPLY_TCP_WAITING);
    net_req(6, [0; 4]);
    recv8(0xe5);
    tcp_reply_line(b"server");
}

/// NET-02: one bounded TCP client exchange to the
/// `tcp <a.b.c.d>:<port>` target in the opcmd line
/// (kernel model already validated the shape).
fn tcp_client_command() {
    let mut target = [0u8; 4];
    let mut cursor = 4usize;
    for (index, octet) in target.iter_mut().enumerate() {
        let mut value = 0u32;
        while line()[cursor].is_ascii_digit() {
            value = value * 10 + u32::from(line()[cursor] - b'0');
            cursor += 1;
        }
        if value > 255 {
            bad();
        }
        *octet = value as u8;
        if index < 3 {
            if line()[cursor] != b'.' {
                bad();
            }
            cursor += 1;
        }
    }
    if line()[cursor] != b':' {
        bad();
    }
    cursor += 1;
    let mut port = 0u32;
    while line()[cursor].is_ascii_digit() {
        port = port * 10 + u32::from(line()[cursor] - b'0');
        cursor += 1;
    }
    if port == 0 || port > 65535 {
        bad();
    }
    net_req_port(7, target, port as u16);
    recv8(0xe5);
    tcp_reply_line(b"client");
}

fn tcp_reply_line(mode: &[u8; 6]) {
    if msg()[1] > 3 || msg()[6] > 1 || msg()[7] > 1 {
        bad();
    }
    let bytes = usize::from(msg()[2]) | (usize::from(msg()[3]) << 8);
    if bytes > 1024 {
        bad();
    }
    out()[..TEMPLATE_TCP.len()].copy_from_slice(TEMPLATE_TCP);
    out()[10..16].copy_from_slice(mode);
    out()[24] = b'0' + msg()[1];
    out()[32] = b'0' + (bytes / 1000) as u8;
    out()[33] = b'0' + (bytes / 100 % 10) as u8;
    out()[34] = b'0' + (bytes / 10 % 10) as u8;
    out()[35] = b'0' + (bytes % 10) as u8;
    out()[41] = drops_digit(msg()[4]);
    out()[49] = drops_digit(msg()[5]);
    out()[59] = b'0' + msg()[6];
    write_exact(&out()[..TEMPLATE_TCP.len()]);
}

/// Receive one exact-length netsvc reply and verify
/// its tag byte (NET-03 dhcp/dns replies are longer
/// than the 8-byte shape).
fn recv_reply(tag: u8, len: usize) {
    if sdk::recv(1, msg()) != Ok(len) || msg()[0] != tag {
        bad();
    }
}

/// NET-03: one bounded DHCP DORA exchange in
/// netsvc (op 8). Reply [0xe6, result, ip, gw,
/// dns, lease_secs_be, drops, timeout, present];
/// result 0 ok / 1 timeout / 2 nak / 3 absent. On
/// success init tracks the leased ip/gw for
/// `net status`.
fn dhcp_command() {
    net_req(8, [0; 4]);
    recv_reply(0xe6, 21);
    if msg()[1] > 3 || msg()[19] > 1 || msg()[20] > 1 {
        bad();
    }
    let result = msg()[1];
    let address: [u8; 4] = msg()[2..6].try_into().unwrap();
    let gateway: [u8; 4] = msg()[6..10].try_into().unwrap();
    let dns: [u8; 4] = msg()[10..14].try_into().unwrap();
    let lease = u32::from_be_bytes(msg()[14..18].try_into().unwrap());
    if result == 0 {
        // SAFETY: single-threaded init statics.
        unsafe {
            *addr_of_mut!(CFG_IP) = address;
            *addr_of_mut!(CFG_GATEWAY) = gateway;
        }
    }
    let mut cursor = push_bytes(0, b"dhcp: result=");
    out()[cursor] = b'0' + result;
    cursor += 1;
    cursor = push_bytes(cursor, b" ip=");
    cursor = push_ipv4(cursor, address);
    cursor = push_bytes(cursor, b" gw=");
    cursor = push_ipv4(cursor, gateway);
    cursor = push_bytes(cursor, b" dns=");
    cursor = push_ipv4(cursor, dns);
    cursor = push_bytes(cursor, b" lease=");
    cursor = push_dec(cursor, lease);
    cursor = push_bytes(cursor, b" drops=");
    out()[cursor] = drops_digit(msg()[18]);
    cursor += 1;
    cursor = push_bytes(cursor, b" timeout=");
    out()[cursor] = b'0' + msg()[19];
    cursor += 1;
    out()[cursor] = b'\n';
    write_exact(&out()[..cursor + 1]);
}

/// NET-03: resolve one A record (op 9, name in
/// req[2..]). Reply [0xe7, result, ip, drops,
/// timeout, present]; result 0 ok / 1 timeout /
/// 2 nxdomain-or-no-A / 3 absent.
fn dns_command() {
    let total = line_len();
    if total <= 4 || total - 4 > 63 {
        bad();
    }
    let name_len = total - 4;
    let mut name = [0u8; 63];
    name[..name_len].copy_from_slice(&line()[4..total]);
    msg()[0] = 0xe0;
    msg()[1] = 9;
    msg()[2..2 + name_len].copy_from_slice(&name[..name_len]);
    if sdk::send(3, &msg()[..2 + name_len]) != Ok(2 + name_len) {
        bad();
    }
    recv_reply(0xe7, 9);
    if msg()[1] > 3 || msg()[7] > 1 || msg()[8] > 1 {
        bad();
    }
    let result = msg()[1];
    let address: [u8; 4] = msg()[2..6].try_into().unwrap();
    let mut cursor = push_bytes(0, b"dns: result=");
    out()[cursor] = b'0' + result;
    cursor += 1;
    cursor = push_bytes(cursor, b" ip=");
    cursor = push_ipv4(cursor, address);
    cursor = push_bytes(cursor, b" drops=");
    out()[cursor] = drops_digit(msg()[6]);
    cursor += 1;
    cursor = push_bytes(cursor, b" timeout=");
    out()[cursor] = b'0' + msg()[7];
    cursor += 1;
    out()[cursor] = b'\n';
    write_exact(&out()[..cursor + 1]);
}

fn write_note_command() {
    // Note text follows "write note " (11 bytes) in the
    // zero-padded opcmd line buffer.
    let mut len = 0usize;
    while line()[11 + len] != 0 {
        len += 1;
        if len > 64 {
            bad();
        }
    }
    if len == 0 {
        bad();
    }
    // The slice rides in the RW line buffer; copy the
    // length out before the call so no reference to the
    // buffer is held across it.
    let note_ptr = line().as_ptr();
    // SAFETY: note_ptr/len describe the line buffer's
    // note bytes, inside this process's RW page.
    let note = unsafe { core::slice::from_raw_parts(note_ptr.add(11), len) };
    match sdk::store_write_note(note) {
        Ok(written) if written == len => reply(REPLY_NOTE_STORED),
        Ok(_) => bad(),
        Err(error) => note_error_reply(error),
    }
}

fn read_note_command() {
    out()[..6].copy_from_slice(b"note: ");
    // Store-read into the reply buffer past the prefix;
    // the cap argument is exactly 64.
    let out_ptr = out().as_mut_ptr();
    // SAFETY: out_ptr+6 with cap 64 stays inside the
    // 256-byte RW reply buffer.
    let buffer = unsafe { core::slice::from_raw_parts_mut(out_ptr.add(6), 64) };
    match sdk::store_read_note(buffer) {
        Ok(len) if (1..=64).contains(&len) => {
            out()[6 + len] = b'\n';
            write_exact(&out()[..7 + len]);
        }
        Ok(_) => bad(),
        Err(Error(ENOENT)) => reply(REPLY_NOTE_EMPTY),
        Err(error) => note_error_reply(error),
    }
}

/// FS-01 errno mapping, mirroring the note replies:
/// missing, recovery-mount refusal, storage-quota
/// refusal and capacity are distinct replies, every
/// other errno is the classed fs error; init keeps
/// serving after each.
fn fs_error_reply(error: Error) {
    match error {
        Error(ENOENT) => reply(REPLY_FS_MISSING),
        Error(EPERM) => reply(REPLY_FS_REFUSED),
        Error(EAGAIN) => reply(REPLY_FS_BUSY),
        Error(ENOSPC) => reply(REPLY_FS_FULL),
        Error(EEXIST) => reply(REPLY_FS_EXISTS),
        Error(ENOTDIR) => reply(REPLY_FS_NOT_DIR),
        Error(EISDIR) => reply(REPLY_FS_IS_DIR),
        Error(ENOTEMPTY) => reply(REPLY_FS_NOT_EMPTY),
        Error(EACCES) => reply(REPLY_FS_DENIED),
        _ => reply(REPLY_FS_ERROR),
    }
}

/// The zero-padded opcmd line length (the kernel model
/// already validated the exact command shape).
fn line_len() -> usize {
    let mut len = 0usize;
    while len < 128 && line()[len] != 0 {
        len += 1;
    }
    len
}

/// VFS-01: basename of a path target (the whole
/// target for a flat name).
fn target_basename(target: &[u8]) -> &[u8] {
    match target.iter().rposition(|&byte| byte == b'/') {
        Some(at) => &target[at + 1..],
        None => target,
    }
}

/// VFS-01: copy the line slice `start..end` into a
/// 64-byte stack buffer; the kernel already validated
/// the exact command shape.
fn line_arg(start: usize, end: usize) -> ([u8; 64], usize) {
    let mut arg = [0u8; 64];
    let len = end - start;
    if len == 0 || len > arg.len() {
        bad();
    }
    arg[..len].copy_from_slice(&line()[start..end]);
    (arg, len)
}

fn fs_mkdir_command() {
    let total = line_len();
    let (path, len) = line_arg(9, total);
    match sdk::store_fs_vfs(out(), VFS_OP_MKDIR, &path[..len], &[]) {
        Ok(0) => reply(REPLY_FS_STORED),
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

fn fs_rmdir_command() {
    let total = line_len();
    let (path, len) = line_arg(9, total);
    match sdk::store_fs_vfs(out(), VFS_OP_RMDIR, &path[..len], &[]) {
        Ok(0) => reply(REPLY_FS_REMOVED),
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

fn fs_stat_command() {
    let total = line_len();
    let (path, len) = line_arg(8, total);
    match sdk::store_fs_vfs(out(), VFS_OP_STAT, &path[..len], &[]) {
        Ok(reply_len) if reply_len <= 16 => {
            // Buffer holds `kind:size`; USR-05 meta adds
            // `uid:gid:mode` (mode three octal digits).
            let mut stat = [0u8; 16];
            stat[..reply_len].copy_from_slice(&out()[..reply_len]);
            match sdk::store_users(out(), USER_OP_META_GROUP, &path[..len], &[]) {
                Ok(meta_len) if meta_len <= 16 => {
                    let mut meta = [0u8; 16];
                    meta[..meta_len].copy_from_slice(&out()[..meta_len]);
                    let mut colons = meta[..meta_len]
                        .iter()
                        .enumerate()
                        .filter(|(_, &byte)| byte == b':')
                        .map(|(at, _)| at);
                    let colon = colons.next().unwrap_or_else(|| bad());
                    let colon2 = colons.next().unwrap_or_else(|| bad());
                    let mut cursor = push_bytes(0, b"fs: ");
                    cursor = push_bytes(cursor, &path[..len]);
                    cursor = push_bytes(cursor, b" ");
                    cursor = push_bytes(cursor, &stat[..reply_len]);
                    cursor = push_bytes(cursor, b" uid=");
                    cursor = push_bytes(cursor, &meta[..colon]);
                    cursor = push_bytes(cursor, b" gid=");
                    cursor = push_bytes(cursor, &meta[colon + 1..colon2]);
                    cursor = push_bytes(cursor, b" mode=");
                    cursor = push_bytes(cursor, &meta[colon2 + 1..meta_len]);
                    out()[cursor] = b'\n';
                    write_exact(&out()[..cursor + 1]);
                }
                Ok(_) => bad(),
                Err(error) => fs_error_reply(error),
            }
        }
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

fn fs_rename_command() {
    // "fs mv <from> <to>".
    let total = line_len();
    let mut split = 6usize;
    while split < total && line()[split] != b' ' {
        split += 1;
    }
    if split >= total || split == 6 {
        bad();
    }
    let (from, from_len) = line_arg(6, split);
    let (to, to_len) = line_arg(split + 1, total);
    if target_basename(&from[..from_len]) == FABRIC_KEY_OBJECT
        || target_basename(&to[..to_len]) == FABRIC_KEY_OBJECT
    {
        reply(REPLY_FS_REFUSED);
        return;
    }
    match sdk::store_fs_vfs(out(), VFS_OP_RENAME, &from[..from_len], &to[..to_len]) {
        Ok(0) => reply(REPLY_FS_RENAMED),
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

fn fs_put_command() {
    // "fs put <name> <text>": name up to the next
    // space, text is the rest of the line.
    let total = line_len();
    let mut split = 7usize;
    while split < total && line()[split] != b' ' {
        split += 1;
    }
    if split >= total || split == 7 {
        bad();
    }
    // Name/text slices ride in the RW line buffer; the
    // SDK packs them into the reply buffer.
    let line_ptr = line().as_ptr();
    // SAFETY: both slices describe line-buffer bytes
    // inside this process's RW page, lengths checked
    // against the line the kernel validated.
    let name = unsafe { core::slice::from_raw_parts(line_ptr.add(7), split - 7) };
    if target_basename(name) == FABRIC_KEY_OBJECT {
        reply(REPLY_FS_REFUSED);
        return;
    }
    // SAFETY: see above.
    let text = unsafe { core::slice::from_raw_parts(line_ptr.add(split + 1), total - split - 1) };
    let result = if name.first() == Some(&b'/') {
        sdk::store_fs_vfs(out(), VFS_OP_PUT, name, text)
    } else {
        sdk::store_fs_put(out(), name, text)
    };
    match result {
        Ok(written) if written == text.len() => reply(REPLY_FS_STORED),
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

fn fs_get_command() {
    // "fs get <name>": data lands at the reply buffer
    // start; shift it right and prefix `fs: <name>=`.
    let total = line_len();
    if total <= 7 {
        bad();
    }
    let mut name = [0u8; 64];
    let name_len = total - 7;
    if name_len > name.len() {
        bad();
    }
    name[..name_len].copy_from_slice(&line()[7..total]);
    if target_basename(&name[..name_len]) == FABRIC_KEY_OBJECT {
        reply(REPLY_FS_REFUSED);
        return;
    }
    let result = if name[0] == b'/' {
        sdk::store_fs_vfs(out(), VFS_OP_GET, &name[..name_len], &[])
    } else {
        sdk::store_fs_get(out(), &name[..name_len])
    };
    match result {
        Ok(len) if len <= 192 => {
            let prefix = 4 + name_len + 1;
            if prefix + len + 1 <= 256 {
                out().copy_within(0..len, prefix);
                out()[..4].copy_from_slice(b"fs: ");
                out()[4..4 + name_len].copy_from_slice(&name[..name_len]);
                out()[4 + name_len] = b'=';
                out()[prefix + len] = b'\n';
                write_exact(&out()[..prefix + len + 1]);
            } else {
                // Split writes: a 63-byte path plus 192
                // data bytes cannot share the buffer.
                let mut data = [0u8; 192];
                data[..len].copy_from_slice(&out()[..len]);
                let mut cursor = push_bytes(0, b"fs: ");
                cursor = push_bytes(cursor, &name[..name_len]);
                cursor = push_bytes(cursor, b"=");
                write_exact(&out()[..cursor]);
                out()[..len].copy_from_slice(&data[..len]);
                out()[len] = b'\n';
                write_exact(&out()[..len + 1]);
            }
        }
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

fn fs_putbig_command() {
    // "fs putbig <name> <len>": kernel materialises the
    // deterministic pattern payload chunk by chunk.
    let total = line_len();
    let mut split = 10usize;
    while split < total && line()[split] != b' ' {
        split += 1;
    }
    if split >= total || split == 10 {
        bad();
    }
    let mut name = [0u8; 64];
    let name_len = split - 10;
    if name_len > name.len() {
        bad();
    }
    name[..name_len].copy_from_slice(&line()[10..split]);
    if target_basename(&name[..name_len]) == FABRIC_KEY_OBJECT {
        reply(REPLY_FS_REFUSED);
        return;
    }
    let mut len = 0usize;
    for &digit in &line()[split + 1..total] {
        if !digit.is_ascii_digit() {
            bad();
        }
        len = len * 10 + usize::from(digit - b'0');
    }
    let result = if name[0] == b'/' {
        sdk::store_fs_vfs(
            out(),
            VFS_OP_PUT_BIG,
            &name[..name_len],
            &(len as u16).to_le_bytes(),
        )
    } else {
        sdk::store_fs_put_big(out(), &name[..name_len], len)
    };
    match result {
        Ok(written) if written == len => reply(REPLY_FS_STORED),
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

fn fs_getbig_command() {
    // "fs getbig <name>": kernel validates the chain
    // and returns len/crc/chunks in the reply buffer.
    let total = line_len();
    if total <= 10 {
        bad();
    }
    let mut name = [0u8; 64];
    let name_len = total - 10;
    if name_len > name.len() {
        bad();
    }
    name[..name_len].copy_from_slice(&line()[10..total]);
    if target_basename(&name[..name_len]) == FABRIC_KEY_OBJECT {
        reply(REPLY_FS_REFUSED);
        return;
    }
    let result = if name[0] == b'/' {
        sdk::store_fs_vfs(out(), VFS_OP_GET_BIG, &name[..name_len], &[])
    } else {
        sdk::store_fs_get_big(out(), &name[..name_len])
    };
    match result {
        Ok(len) if (1..=3840).contains(&len) => {
            let crc = u32::from_le_bytes(out()[2..6].try_into().unwrap());
            big_reply(&name[..name_len], len, crc, out()[6]);
        }
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

/// Shared `fs: <path> len= crc= chunks=` reply.
fn big_reply(path: &[u8], len: usize, crc: u32, chunks: u8) {
    let mut cursor = push_bytes(0, b"fs: ");
    cursor = push_bytes(cursor, path);
    cursor = push_bytes(cursor, b" len=");
    cursor = push_dec(cursor, len as u32);
    cursor = push_bytes(cursor, b" crc=");
    for shift in (0..8).rev() {
        out()[cursor] = hex_digit((crc >> (shift * 4)) as u8 & 15);
        cursor += 1;
    }
    cursor = push_bytes(cursor, b" chunks=");
    cursor = push_dec(cursor, u32::from(chunks));
    out()[cursor] = b'\n';
    write_exact(&out()[..cursor + 1]);
}

/// Paginated whole-entry list shared by `fs ls
/// <path>` (path given) and `user list` (USR-02, no
/// path): `[returned][entries]` pages streamed with
/// the prefix on the first page.
fn paginated_list(prefix: &[u8], path: Option<&[u8]>) {
    paginated_list_empty(prefix, path, REPLY_FS_EMPTY);
}

fn paginated_list_empty(prefix: &[u8], path: Option<&[u8]>, empty: &[u8]) {
    let mut offset = 0u8;
    let mut first = true;
    loop {
        let result = match path {
            Some(path) => sdk::store_fs_vfs(out(), VFS_OP_LIST, path, &[offset]),
            None => sdk::store_users(out(), USER_OP_LIST, &[], &[offset]),
        };
        match result {
            Ok(1) => {
                if first {
                    if path.is_some() {
                        reply(empty);
                    } else {
                        bad();
                    }
                } else {
                    reply(b"\n");
                }
                return;
            }
            Ok(page_len) if page_len <= 256 => {
                let returned = out()[0];
                if returned == 0 {
                    bad();
                }
                if first {
                    out().copy_within(1..page_len, prefix.len());
                    out()[..prefix.len()].copy_from_slice(prefix);
                    write_exact(&out()[..page_len + prefix.len() - 1]);
                } else {
                    out().copy_within(1..page_len, 2);
                    out()[1] = b' ';
                    write_exact(&out()[..page_len + 1]);
                }
                first = false;
                offset += returned;
            }
            Ok(_) => bad(),
            Err(error) => {
                if path.is_some() {
                    fs_error_reply(error);
                } else {
                    user_error_reply(error);
                }
                return;
            }
        }
    }
}

fn fs_list_command() {
    // "fs ls" (flat) or "fs ls <path>" (VFS-01,
    // paginated whole entries streamed page by page).
    let total = line_len();
    if total > 5 {
        let (path, len) = line_arg(6, total);
        paginated_list(b"fs: ", Some(&path[..len]));
        return;
    }
    match sdk::store_fs_list(out()) {
        Ok(0) => reply(REPLY_FS_EMPTY),
        Ok(len) if len <= 190 => {
            out().copy_within(0..len, 4);
            out()[..4].copy_from_slice(b"fs: ");
            out()[4 + len] = b'\n';
            write_exact(&out()[..5 + len]);
        }
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

fn fs_delete_command() {
    // "fs rm <name>".
    let total = line_len();
    if total <= 6 {
        bad();
    }
    let mut name = [0u8; 64];
    let name_len = total - 6;
    if name_len > name.len() {
        bad();
    }
    name[..name_len].copy_from_slice(&line()[6..total]);
    if target_basename(&name[..name_len]) == FABRIC_KEY_OBJECT {
        reply(REPLY_FS_REFUSED);
        return;
    }
    let result = if name[0] == b'/' {
        sdk::store_fs_vfs(out(), VFS_OP_DELETE, &name[..name_len], &[])
    } else {
        sdk::store_fs_delete(out(), &name[..name_len])
    };
    match result {
        Ok(0) => reply(REPLY_FS_REMOVED),
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

/// USR-02 errno mapping for the user surface.
fn user_error_reply(error: Error) {
    match error {
        Error(EEXIST) => reply(REPLY_USER_EXISTS),
        Error(ENOENT) => reply(REPLY_USER_MISSING),
        Error(EACCES) => reply(REPLY_USER_DENIED),
        Error(ENOSPC) => reply(REPLY_USER_FULL),
        Error(EPERM) | Error(EAGAIN) => reply(REPLY_USER_REFUSED),
        _ => reply(REPLY_USER_ERROR),
    }
}

/// USR-02: normalise a chmod/chown/as target to an
/// absolute path (flat name -> root path).
fn target_path(target: &[u8]) -> ([u8; 64], usize) {
    let mut path = [0u8; 64];
    if target.first() == Some(&b'/') {
        path[..target.len()].copy_from_slice(target);
        (path, target.len())
    } else {
        path[0] = b'/';
        path[1..1 + target.len()].copy_from_slice(target);
        (path, target.len() + 1)
    }
}

fn user_create_command() {
    // "user create <name> [home]".
    let total = line_len();
    let mut split = 12usize;
    while split < total && line()[split] != b' ' {
        split += 1;
    }
    let (name, name_len) = line_arg(12, split);
    let (home, home_len) = if split < total {
        line_arg(split + 1, total)
    } else {
        ([0u8; 64], 0)
    };
    match sdk::store_users(out(), USER_OP_CREATE, &name[..name_len], &home[..home_len]) {
        Ok(uid) => {
            let mut cursor = push_bytes(0, b"user: created uid=");
            cursor = push_dec(cursor, uid as u32);
            out()[cursor] = b'\n';
            write_exact(&out()[..cursor + 1]);
        }
        Err(error) => user_error_reply(error),
    }
}

fn user_list_command() {
    paginated_list(b"user: ", None);
}

fn user_disable_command() {
    let total = line_len();
    let (name, len) = line_arg(13, total);
    match sdk::store_users(out(), USER_OP_DISABLE, &name[..len], &[]) {
        Ok(0) => reply(REPLY_USER_DISABLED),
        Ok(_) => bad(),
        Err(error) => user_error_reply(error),
    }
}

fn fs_chmod_command() {
    // "fs chmod <mode> <target>".
    let total = line_len();
    let mut mode = 0u16;
    for &digit in &line()[9..12] {
        mode = mode * 8 + u16::from(digit - b'0');
    }
    let (target, target_len) = line_arg(13, total);
    if target_basename(&target[..target_len]) == FABRIC_KEY_OBJECT {
        reply(REPLY_FS_REFUSED);
        return;
    }
    let (path, len) = target_path(&target[..target_len]);
    match sdk::store_users(out(), USER_OP_CHMOD, &path[..len], &mode.to_le_bytes()) {
        Ok(0) => reply(REPLY_FS_OK),
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

fn fs_chown_command() {
    // "fs chown <user> <target>".
    let total = line_len();
    let mut split = 9usize;
    while split < total && line()[split] != b' ' {
        split += 1;
    }
    if split >= total || split == 9 {
        bad();
    }
    let (user, user_len) = line_arg(9, split);
    let (target, target_len) = line_arg(split + 1, total);
    if target_basename(&target[..target_len]) == FABRIC_KEY_OBJECT {
        reply(REPLY_FS_REFUSED);
        return;
    }
    let (path, len) = target_path(&target[..target_len]);
    match sdk::store_users(out(), USER_OP_CHOWN, &path[..len], &user[..user_len]) {
        Ok(0) => reply(REPLY_FS_OK),
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

/// USR-05 errno mapping for the group surface.
fn group_error_reply(error: Error) {
    match error {
        Error(EEXIST) => reply(b"group: exists\n"),
        Error(ENOENT) => reply(b"group: missing\n"),
        Error(EACCES) => reply(b"group: denied\n"),
        Error(ENOSPC) => reply(b"group: full\n"),
        Error(EPERM) | Error(EAGAIN) => reply(b"group: refused\n"),
        _ => reply(b"group: error\n"),
    }
}

/// USR-05 paginated `group list`: whole
/// `gid:name:members:primary` entries, streamed
/// page by page like `user list`.
fn group_list_command() {
    let mut offset = 0u8;
    let mut first = true;
    loop {
        match sdk::store_users(out(), USER_OP_GROUP_LIST, &[], &[offset]) {
            Ok(1) => {
                if first {
                    bad();
                }
                reply(b"\n");
                return;
            }
            Ok(page_len) if page_len <= 256 => {
                let returned = out()[0];
                if returned == 0 {
                    bad();
                }
                if first {
                    out().copy_within(1..page_len, 7);
                    out()[..7].copy_from_slice(b"group: ");
                    write_exact(&out()[..page_len + 6]);
                } else {
                    out().copy_within(1..page_len, 2);
                    out()[1] = b' ';
                    write_exact(&out()[..page_len + 1]);
                }
                first = false;
                offset += returned;
            }
            Ok(_) => bad(),
            Err(error) => {
                group_error_reply(error);
                return;
            }
        }
    }
}

/// USR-05 `group create|list|add|remove|primary`
/// (code 81): operator surface, or a root/operator
/// shell session. The kernel re-validates every
/// edit and appends one v10 record.
fn group_command(session: bool) {
    if session {
        let (user, user_len) = sh_user();
        if &user[..user_len] != b"root" && &user[..user_len] != b"operator" {
            sh_denied();
            return;
        }
    }
    let total = line_len();
    let mut text = [0u8; 128];
    text[..total].copy_from_slice(&line()[..total]);
    let mut tokens = text[..total].split(|&byte| byte == b' ');
    let _ = tokens.next();
    let verb = tokens.next().unwrap_or(&[]);
    match verb {
        b"list" => group_list_command(),
        b"create" => {
            let name = tokens.next().unwrap_or(&[]);
            let mut arg = [0u8; 16];
            arg[..name.len()].copy_from_slice(name);
            match sdk::store_users(out(), USER_OP_GROUP_CREATE, &arg[..name.len()], &[]) {
                Ok(gid) => {
                    let mut cursor = push_bytes(0, b"group: created gid=");
                    cursor = push_dec(cursor, gid as u32);
                    out()[cursor] = b'\n';
                    write_exact(&out()[..cursor + 1]);
                }
                Err(error) => group_error_reply(error),
            }
        }
        b"add" | b"remove" | b"primary" => {
            let user = tokens.next().unwrap_or(&[]);
            let group = tokens.next().unwrap_or(&[]);
            let mut arg = [0u8; 16];
            arg[..user.len()].copy_from_slice(user);
            let mut payload = [0u8; 16];
            payload[..group.len()].copy_from_slice(group);
            let subop = match verb {
                b"add" => USER_OP_GROUP_ADD,
                b"remove" => USER_OP_GROUP_REMOVE,
                _ => USER_OP_GROUP_PRIMARY,
            };
            match sdk::store_users(out(), subop, &arg[..user.len()], &payload[..group.len()]) {
                Ok(0) => reply(b"group: ok\n"),
                Ok(_) => bad(),
                Err(error) => group_error_reply(error),
            }
        }
        _ => bad(),
    }
}

/// USR-05 operator `fs chgrp <group> <target>`
/// (code 82): preserves owner/mode.
fn fs_chgrp_command() {
    let total = line_len();
    let mut split = 9usize;
    while split < total && line()[split] != b' ' {
        split += 1;
    }
    if split >= total || split == 9 {
        bad();
    }
    let (group, group_len) = line_arg(9, split);
    let (target, target_len) = line_arg(split + 1, total);
    if target_basename(&target[..target_len]) == FABRIC_KEY_OBJECT {
        reply(REPLY_FS_REFUSED);
        return;
    }
    let (path, len) = target_path(&target[..target_len]);
    match sdk::store_users(out(), USER_OP_CHGRP, &path[..len], &group[..group_len]) {
        Ok(0) => reply(REPLY_FS_OK),
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

/// Parse `as <user> read|write <target> [text]` (the
/// kernel already validated the exact shape).
/// Returns (user, path, text range in the line).
fn as_parts(write: bool) -> ([u8; 64], usize, [u8; 64], usize, Option<(usize, usize)>) {
    let total = line_len();
    let mut split = 3usize;
    while split < total && line()[split] != b' ' {
        split += 1;
    }
    let (user, user_len) = line_arg(3, split);
    let start = split + 1 + if write { 6 } else { 5 };
    if start >= total {
        bad();
    }
    let mut end = start;
    while end < total && line()[end] != b' ' {
        end += 1;
    }
    let (target, target_len) = line_arg(start, end);
    let (path, path_len) = target_path(&target[..target_len]);
    let text = (end < total).then_some((end + 1, total));
    (user, user_len, path, path_len, text)
}

fn as_read_command() {
    let (user, user_len, path, path_len, _) = as_parts(false);
    if target_basename(&path[..path_len]) == FABRIC_KEY_OBJECT {
        reply(REPLY_FS_REFUSED);
        return;
    }
    match sdk::store_users(out(), USER_OP_READ_AS, &path[..path_len], &user[..user_len]) {
        Ok(len) if out()[0] == 0 && len <= 192 => {
            // Single write when it fits (the common
            // case), split only for a long path + data.
            let prefix = 4 + path_len + 1;
            if prefix + len + 1 <= 256 {
                out().copy_within(1..1 + len, prefix);
                out()[..4].copy_from_slice(b"fs: ");
                out()[4..4 + path_len].copy_from_slice(&path[..path_len]);
                out()[4 + path_len] = b'=';
                out()[prefix + len] = b'\n';
                write_exact(&out()[..prefix + len + 1]);
            } else {
                let mut data = [0u8; 192];
                data[..len].copy_from_slice(&out()[1..1 + len]);
                let mut cursor = push_bytes(0, b"fs: ");
                cursor = push_bytes(cursor, &path[..path_len]);
                cursor = push_bytes(cursor, b"=");
                write_exact(&out()[..cursor]);
                out()[..len].copy_from_slice(&data[..len]);
                out()[len] = b'\n';
                write_exact(&out()[..len + 1]);
            }
        }
        Ok(len) if out()[0] == 1 && (1..=3840).contains(&len) => {
            let crc = u32::from_le_bytes(out()[3..7].try_into().unwrap());
            big_reply(&path[..path_len], len, crc, out()[7]);
        }
        Ok(_) => bad(),
        Err(Error(EACCES)) => reply(REPLY_AS_DENIED),
        Err(error) => fs_error_reply(error),
    }
}

fn as_write_command() {
    let (user, user_len, path, path_len, text) = as_parts(true);
    if target_basename(&path[..path_len]) == FABRIC_KEY_OBJECT {
        reply(REPLY_FS_REFUSED);
        return;
    }
    match text {
        // Check form: allow/deny only, nothing written.
        None => {
            let mut payload = [0u8; 17];
            payload[0] = 1;
            payload[1..1 + user_len].copy_from_slice(&user[..user_len]);
            match sdk::store_users(
                out(),
                USER_OP_CHECK,
                &path[..path_len],
                &payload[..1 + user_len],
            ) {
                Ok(1) => reply(REPLY_AS_ALLOWED),
                Ok(0) => reply(REPLY_AS_DENIED),
                Ok(_) => bad(),
                Err(error) => fs_error_reply(error),
            }
        }
        Some((start, end)) => {
            let mut payload = [0u8; 256];
            payload[0] = user_len as u8;
            payload[1..1 + user_len].copy_from_slice(&user[..user_len]);
            payload[1 + user_len..1 + user_len + (end - start)]
                .copy_from_slice(&line()[start..end]);
            match sdk::store_users(
                out(),
                USER_OP_WRITE_AS,
                &path[..path_len],
                &payload[..1 + user_len + (end - start)],
            ) {
                Ok(len) if len == end - start => reply(REPLY_FS_STORED),
                Ok(_) => bad(),
                Err(Error(EACCES)) => reply(REPLY_AS_DENIED),
                Err(error) => fs_error_reply(error),
            }
        }
    }
}

/// SHL-01 (ADR-156) interactive shell over the
/// VFS-01 tree with USR-02 mode enforcement. The
/// session lives in init over the same operator
/// console line surface (serial and PS/2 both feed
/// it); cwd/user/history are init-local and never
/// persisted. Identity is operator-selected (`su`
/// checks existence/enabled state only): there is
/// no password or authentication, and root bypasses
/// mode bits exactly as in USR-02.
fn sh_active() -> bool {
    // SAFETY: single-threaded init statics.
    unsafe { *addr_of_mut!(SH_ACTIVE) }
}

fn sh_cwd() -> ([u8; 64], usize) {
    // SAFETY: single-threaded init statics.
    unsafe { (*addr_of_mut!(SH_CWD), *addr_of_mut!(SH_CWD_LEN)) }
}

fn sh_user() -> ([u8; 16], usize) {
    // SAFETY: single-threaded init statics.
    unsafe { (*addr_of_mut!(SH_USER), *addr_of_mut!(SH_USER_LEN)) }
}

fn sh_set_cwd(path: &[u8]) {
    // SAFETY: single-threaded init statics.
    unsafe {
        (&mut *addr_of_mut!(SH_CWD))[..path.len()].copy_from_slice(path);
        *addr_of_mut!(SH_CWD_LEN) = path.len();
    }
}

fn sh_set_user(name: &[u8]) {
    // SAFETY: single-threaded init statics.
    unsafe {
        (&mut *addr_of_mut!(SH_USER))[..name.len()].copy_from_slice(name);
        *addr_of_mut!(SH_USER_LEN) = name.len();
    }
}

fn sh_history_push() {
    let total = line_len().min(28);
    // SAFETY: single-threaded init statics.
    unsafe {
        let next = *addr_of_mut!(SH_HIST_NEXT);
        (&mut (*addr_of_mut!(SH_HIST))[next])[..total].copy_from_slice(&line()[..total]);
        (*addr_of_mut!(SH_HIST_LEN))[next] = total;
        *addr_of_mut!(SH_HIST_NEXT) = (next + 1) % 8;
        if *addr_of_mut!(SH_HIST_COUNT) < 8 {
            *addr_of_mut!(SH_HIST_COUNT) += 1;
        }
    }
}

fn sh_prompt() {
    let (user, user_len) = sh_user();
    let (cwd, cwd_len) = sh_cwd();
    let mut cursor = push_bytes(0, &user[..user_len]);
    out()[cursor] = b'@';
    cursor += 1;
    cursor = push_bytes(cursor, &cwd[..cwd_len]);
    cursor = push_bytes(cursor, b"$ ");
    write_exact(&out()[..cursor]);
}

/// Resolve a shell path token against the cwd,
/// lexically: `.` stays, `..` pops one component
/// (root stays root). The result is an absolute
/// VFS path within the 63-byte / 4-component caps,
/// or `None` when it would exceed them.
fn sh_resolve(token: &[u8]) -> Option<([u8; 64], usize)> {
    let mut path = [0u8; 64];
    let mut len = 0usize;
    let mut depth = 0usize;
    if token.first() != Some(&b'/') {
        let (cwd, cwd_len) = sh_cwd();
        path[..cwd_len].copy_from_slice(&cwd[..cwd_len]);
        len = cwd_len;
        depth = if cwd_len == 1 {
            0
        } else {
            cwd[..cwd_len].iter().filter(|&&b| b == b'/').count()
        };
    }
    for component in token.split(|&byte| byte == b'/') {
        match component {
            b"" | b"." => {}
            b".." => {
                if len > 1 {
                    let at = path[..len]
                        .iter()
                        .rposition(|&byte| byte == b'/')
                        .unwrap_or(0);
                    len = if at == 0 { 1 } else { at };
                    depth -= 1;
                }
            }
            _ => {
                depth += 1;
                let extra = component.len() + usize::from(len > 1);
                if depth > 4 || len + extra > 63 {
                    return None;
                }
                if len == 0 {
                    path[0] = b'/';
                    len = 1;
                }
                if len > 1 {
                    path[len] = b'/';
                    len += 1;
                }
                path[len..len + component.len()].copy_from_slice(component);
                len += component.len();
            }
        }
    }
    if len == 0 {
        path[0] = b'/';
        len = 1;
    }
    Some((path, len))
}

fn sh_parent(path: &[u8]) -> ([u8; 64], usize) {
    let mut parent = [0u8; 64];
    let at = path.iter().rposition(|&byte| byte == b'/').unwrap_or(0);
    let len = if at == 0 { 1 } else { at };
    parent[..len].copy_from_slice(&path[..len]);
    (parent, len)
}

/// USR-02 access decision for the session user.
/// `None` after replying the classed error.
fn sh_access(path: &[u8], write: bool) -> Option<bool> {
    let (user, user_len) = sh_user();
    let mut payload = [0u8; 17];
    payload[0] = u8::from(write);
    payload[1..1 + user_len].copy_from_slice(&user[..user_len]);
    match sdk::store_users(out(), USER_OP_CHECK, path, &payload[..1 + user_len]) {
        Ok(1) => Some(true),
        Ok(0) => Some(false),
        Ok(_) => bad(),
        Err(error) => {
            fs_error_reply(error);
            None
        }
    }
}

/// Stat kind for a resolved path: Some(true) dir,
/// Some(false) file, None after the error reply.
fn sh_stat_dir(path: &[u8]) -> Option<bool> {
    match sdk::store_fs_vfs(out(), VFS_OP_STAT, path, &[]) {
        Ok(len) if len <= 16 => Some(out().starts_with(b"dir:")),
        Ok(_) => bad(),
        Err(error) => {
            fs_error_reply(error);
            None
        }
    }
}

/// Look a user up in the paginated USER_OP_LIST:
/// (home, home_len, enabled) or None when absent.
fn sh_lookup_user(name: &[u8]) -> Option<(u64, [u8; 64], usize, bool)> {
    let mut offset = 0u8;
    loop {
        match sdk::store_users(out(), USER_OP_LIST, &[], &[offset]) {
            Ok(1) => return None,
            Ok(page_len) if page_len <= 256 => {
                let returned = out()[0];
                if returned == 0 {
                    bad();
                }
                let mut page = [0u8; 256];
                page[..page_len].copy_from_slice(&out()[..page_len]);
                for entry in page[1..page_len].split(|&byte| byte == b' ') {
                    // uid:name:home:state
                    let mut fields = entry.split(|&byte| byte == b':');
                    let uid_field = fields.next()?;
                    if fields.next()? != name {
                        continue;
                    }
                    let mut uid = 0u64;
                    for &digit in uid_field {
                        if !digit.is_ascii_digit() {
                            bad();
                        }
                        uid = uid * 10 + u64::from(digit - b'0');
                    }
                    let home = fields.next()?;
                    let state = fields.next()?;
                    if home.len() > 64 {
                        bad();
                    }
                    let mut buf = [0u8; 64];
                    buf[..home.len()].copy_from_slice(home);
                    return Some((uid, buf, home.len(), state == b"enabled"));
                }
                offset += returned;
            }
            Ok(_) => bad(),
            Err(_) => return None,
        }
    }
}

/// The single path argument of a shell command line
/// (`<verb> <path>`), resolved against the cwd.
fn sh_arg_path(verb_len: usize) -> Option<([u8; 64], usize)> {
    let total = line_len();
    if total <= verb_len + 1 {
        reply(b"sh: missing\n");
        return None;
    }
    let mut token = [0u8; 64];
    let token_len = total - verb_len - 1;
    if token_len > token.len() {
        reply(b"sh: refused\n");
        return None;
    }
    token[..token_len].copy_from_slice(&line()[verb_len + 1..total]);
    match sh_resolve(&token[..token_len]) {
        Some(resolved) => Some(resolved),
        None => {
            reply(b"sh: refused\n");
            None
        }
    }
}

fn sh_denied() {
    let (user, user_len) = sh_user();
    log_event_name(1, 4, b"deny_", &user[..user_len]);
    reply(b"sh: denied\n");
}

/// LOG-01 `log [tail <n>] [info|warn|error]`:
/// root/operator sessions only. Prints the last
/// `n` matching ring entries, oldest first.
fn sh_log() {
    let (user, user_len) = sh_user();
    if &user[..user_len] != b"root" && &user[..user_len] != b"operator" {
        sh_denied();
        return;
    }
    let total = line_len();
    let mut text = [0u8; 128];
    text[..total].copy_from_slice(&line()[..total]);
    let mut tail = 6usize;
    let mut filter = 255u8;
    let mut tokens = text[..total].split(|&byte| byte == b' ');
    let _ = tokens.next();
    while let Some(token) = tokens.next() {
        match token {
            b"tail" => {
                if let Some(count) = tokens.next() {
                    if count.len() == 1 && (b'1'..=b'6').contains(&count[0]) {
                        tail = usize::from(count[0] - b'0');
                    }
                }
            }
            b"info" => filter = 0,
            b"warn" => filter = 1,
            b"error" => filter = 2,
            _ => {}
        }
    }
    let len = match sdk::store_log(out(), LOG_OP_LIST, &[filter]) {
        Ok(len) if (1..=256).contains(&len) => len,
        Ok(_) => bad(),
        Err(error) => {
            fs_error_reply(error);
            return;
        }
    };
    let mut listing = [0u8; 256];
    listing[..len].copy_from_slice(&out()[..len]);
    let count = usize::from(listing[0]);
    if count == 0 {
        reply(b"log: empty\n");
        return;
    }
    // Entries are space-joined seq:boot:level:source:msg.
    let mut starts = [0usize; 6];
    let mut seen = 0usize;
    let mut at = 1usize;
    while at < len && seen < 6 {
        starts[seen] = at;
        seen += 1;
        while at < len && listing[at] != b' ' {
            at += 1;
        }
        at += 1;
    }
    let levels: [&[u8]; 3] = [b"info", b"warn", b"error"];
    let sources: [&[u8]; 6] = [
        b"kernel", b"boot", b"login", b"service", b"perm", b"install",
    ];
    let first = seen.saturating_sub(tail);
    for index in first..seen {
        let start = starts[index];
        let mut end = start;
        while end < len && listing[end] != b' ' {
            end += 1;
        }
        // Split seq:boot:level:source:msg.
        let mut fields = [(0usize, 0usize); 5];
        let mut field = 0usize;
        let mut field_start = start;
        let mut cursor = start;
        while cursor <= end && field < 5 {
            if cursor == end || listing[cursor] == b':' {
                fields[field] = (field_start, cursor);
                field += 1;
                field_start = cursor + 1;
            }
            cursor += 1;
        }
        if field != 5 {
            bad();
        }
        let level = listing[fields[2].0] - b'0';
        let source = listing[fields[3].0] - b'0';
        let mut out_at = push_bytes(0, b"log: ");
        out_at = push_bytes(out_at, &listing[fields[0].0..fields[0].1]);
        out_at = push_bytes(out_at, b" boot=");
        out_at = push_bytes(out_at, &listing[fields[1].0..fields[1].1]);
        out_at = push_bytes(out_at, b" ");
        out_at = push_bytes(out_at, levels[usize::from(level.min(2))]);
        out_at = push_bytes(out_at, b" ");
        out_at = push_bytes(out_at, sources[usize::from(source.min(5))]);
        out_at = push_bytes(out_at, b" ");
        out_at = push_bytes(out_at, &listing[fields[4].0..fields[4].1]);
        out()[out_at] = b'\n';
        write_exact(&out()[..out_at + 1]);
    }
}

fn shell_command(code: u64) {
    if code == 59 {
        if !sh_active() {
            // SAFETY: single-threaded init statics.
            unsafe { *addr_of_mut!(SH_ACTIVE) = true };
            sh_set_user(b"operator");
            sh_set_cwd(b"/");
            reply(b"sh: session (login/passwd authenticate; su needs password unless root)\n");
        }
        sh_prompt();
        return;
    }
    if !sh_active() {
        reply(b"sh: not active\n");
        return;
    }
    // USR-04: the secret line is never history.
    if code != 78 {
        sh_history_push();
    }
    // Lockout counts down on ordinary commands.
    if !matches!(code, 71 | 75 | 78) {
        // SAFETY: single-threaded init statics.
        unsafe {
            if *addr_of_mut!(SH_LOCKOUT) > 0 {
                *addr_of_mut!(SH_LOCKOUT) -= 1;
            }
        }
    }
    match code {
        1 => reply(
            b"sh: pwd cd ls cat echo mkdir rmdir rm mv stat whoami groups chmod chgrp group su login logout passwd service log history help exit\n",
        ),
        60 => {
            let (cwd, cwd_len) = sh_cwd();
            let cursor = push_bytes(0, &cwd[..cwd_len]);
            out()[cursor] = b'\n';
            write_exact(&out()[..cursor + 1]);
        }
        70 => {
            let (user, user_len) = sh_user();
            let cursor = push_bytes(0, &user[..user_len]);
            out()[cursor] = b'\n';
            write_exact(&out()[..cursor + 1]);
        }
        72 => {
            // SAFETY: single-threaded init statics.
            let (count, next) =
                unsafe { (*addr_of_mut!(SH_HIST_COUNT), *addr_of_mut!(SH_HIST_NEXT)) };
            let mut cursor = 0usize;
            for index in 0..count {
                let slot = (next + 8 - count + index) % 8;
                // SAFETY: single-threaded init statics.
                let (entry, entry_len) = unsafe {
                    (
                        (*addr_of_mut!(SH_HIST))[slot],
                        (*addr_of_mut!(SH_HIST_LEN))[slot],
                    )
                };
                cursor = push_dec(cursor, (index + 1) as u32);
                cursor = push_bytes(cursor, b" ");
                cursor = push_bytes(cursor, &entry[..entry_len]);
                out()[cursor] = b'\n';
                cursor += 1;
            }
            write_exact(&out()[..cursor]);
        }
        61 => sh_cd(),
        62 => sh_ls(),
        63 => sh_cat(),
        64 => sh_echo(),
        65 => sh_mkdir(),
        66 => sh_rmdir(),
        67 => sh_rm(),
        68 => sh_mv(),
        69 => sh_stat(),
        71 => sh_su(),
        75 => sh_login(),
        76 => {
            sh_clear_pending();
            sh_set_user(b"operator");
            sh_set_cwd(b"/");
            reply(b"sh: logout\n");
        }
        77 => sh_passwd(),
        78 => {
            // Secret line: handled (and zeroed) by
            // sh_secret; it prints its own prompt.
            sh_secret();
            return;
        }
        79 => service_command(),
        80 => sh_log(),
        81 => group_command(true),
        83 => sh_groups(),
        84 => sh_chmod(),
        85 => sh_chgrp(),
        73 => {
            sh_clear_pending();
            // SAFETY: single-threaded init statics.
            unsafe {
                *addr_of_mut!(SH_ACTIVE) = false;
                *addr_of_mut!(SH_ATTEMPTS) = 0;
                *addr_of_mut!(SH_LOCKOUT) = 0;
            }
            reply(b"sh: exit\n");
            return;
        }
        _ => reply(b"sh: unknown\n"),
    }
    sh_prompt();
}

/// USR-04: clear any pending password prompt and
/// zero the held first passwd entry.
fn sh_clear_pending() {
    // SAFETY: single-threaded init statics.
    unsafe {
        *addr_of_mut!(SH_PENDING) = 0;
        *addr_of_mut!(SH_PENDING_USER_LEN) = 0;
        *addr_of_mut!(SH_SECRET) = [0; 64];
        *addr_of_mut!(SH_SECRET_LEN) = 0;
    }
}

fn sh_pending() -> (u8, [u8; 16], usize) {
    // SAFETY: single-threaded init statics.
    unsafe {
        (
            *addr_of_mut!(SH_PENDING),
            *addr_of_mut!(SH_PENDING_USER),
            *addr_of_mut!(SH_PENDING_USER_LEN),
        )
    }
}

/// USR-04: arm the kernel secret-line mode and
/// print the password prompt. The next console
/// line arrives as code 78, unechoed.
fn sh_ask_password(kind: u8, name: &[u8], prompt: &[u8]) {
    // SAFETY: single-threaded init statics.
    unsafe {
        *addr_of_mut!(SH_PENDING) = kind;
        (&mut *addr_of_mut!(SH_PENDING_USER))[..name.len()].copy_from_slice(name);
        *addr_of_mut!(SH_PENDING_USER_LEN) = name.len();
    }
    match sdk::store_users(out(), USER_OP_SECRET_NEXT, &[], &[]) {
        Ok(_) => reply(prompt),
        Err(error) => {
            sh_clear_pending();
            fs_error_reply(error);
        }
    }
}

/// USR-04 lockout gate: after 3 failed attempts,
/// login/su refuse for the next 5 shell commands.
fn sh_locked() -> bool {
    // SAFETY: single-threaded init statics.
    unsafe { *addr_of_mut!(SH_LOCKOUT) > 0 }
}

fn sh_auth_failed() {
    // SAFETY: single-threaded init statics.
    let attempts = unsafe {
        *addr_of_mut!(SH_ATTEMPTS) += 1;
        *addr_of_mut!(SH_ATTEMPTS)
    };
    if attempts >= 3 {
        // SAFETY: single-threaded init statics.
        unsafe {
            *addr_of_mut!(SH_ATTEMPTS) = 0;
            *addr_of_mut!(SH_LOCKOUT) = 5;
        }
        reply(b"sh: locked\n");
    } else {
        reply(b"sh: denied\n");
    }
}

/// Land the session in `name`'s home when readable.
fn sh_land(name: &[u8]) {
    sh_set_user(name);
    match sh_lookup_user(name) {
        Some((_, home, home_len, _)) => {
            let home_ok = matches!(sh_stat_dir(&home[..home_len]), Some(true))
                && matches!(sh_access(&home[..home_len], false), Some(true));
            if home_ok {
                sh_set_cwd(&home[..home_len]);
            } else {
                sh_set_cwd(b"/");
            }
        }
        None => sh_set_cwd(b"/"),
    }
}

fn sh_login() {
    let total = line_len();
    let (name, name_len) = line_arg(6, total);
    if sh_locked() {
        reply(b"sh: locked\n");
        return;
    }
    match sh_lookup_user(&name[..name_len]) {
        None => reply(b"sh: missing\n"),
        Some((_, _, _, false)) => sh_denied(),
        Some(_) => sh_ask_password(1, &name[..name_len], b"password: "),
    }
}

fn sh_passwd() {
    let total = line_len();
    let (name, name_len) = line_arg(7, total);
    let (user, user_len) = sh_user();
    // The console operator (and root) may set any
    // password; a logged-in user only its own.
    if &user[..user_len] != b"root"
        && &user[..user_len] != b"operator"
        && &user[..user_len] != &name[..name_len]
    {
        sh_denied();
        return;
    }
    match sh_lookup_user(&name[..name_len]) {
        None => reply(b"sh: missing\n"),
        Some((_, _, _, false)) => sh_denied(),
        Some(_) => sh_ask_password(3, &name[..name_len], b"new password: "),
    }
}

/// USR-04: consume the secret line (code 78). The
/// line buffer is zeroed on every path; the
/// password is never printed or put in history.
fn sh_secret() {
    let (kind, name, name_len) = sh_pending();
    let total = line_len().min(64);
    let mut password = [0u8; 64];
    password[..total].copy_from_slice(&line()[..total]);
    line().fill(0);
    if kind == 0 {
        password.fill(0);
        reply(b"sh: unknown\n");
        sh_prompt();
        return;
    }
    match kind {
        1 | 2 => {
            let result =
                sdk::store_users(out(), USER_OP_AUTH, &name[..name_len], &password[..total]);
            password.fill(0);
            match result {
                Ok(_) => {
                    sh_clear_pending();
                    // SAFETY: single-threaded init statics.
                    unsafe { *addr_of_mut!(SH_ATTEMPTS) = 0 };
                    log_event_name(0, 2, b"login_ok_", &name[..name_len]);
                    sh_land(&name[..name_len]);
                    reply(b"sh: login ok\n");
                }
                Err(Error(EAGAIN)) => {
                    sh_clear_pending();
                    reply(b"sh: must-set\n");
                }
                Err(Error(ENOENT)) => {
                    sh_clear_pending();
                    reply(b"sh: missing\n");
                }
                Err(_) => {
                    sh_clear_pending();
                    log_event_name(1, 2, b"login_fail_", &name[..name_len]);
                    sh_auth_failed();
                }
            }
        }
        3 => {
            // SAFETY: single-threaded init statics.
            unsafe {
                *addr_of_mut!(SH_SECRET) = password;
                *addr_of_mut!(SH_SECRET_LEN) = total;
            }
            password.fill(0);
            sh_ask_password(4, &name[..name_len], b"confirm password: ");
            return;
        }
        _ => {
            // Confirm: compare, then set in the kernel.
            // SAFETY: single-threaded init statics.
            let (held, held_len) =
                unsafe { (*addr_of_mut!(SH_SECRET), *addr_of_mut!(SH_SECRET_LEN)) };
            if held_len != total || held[..held_len] != password[..total] {
                password.fill(0);
                sh_clear_pending();
                reply(b"sh: mismatch\n");
            } else {
                let result =
                    sdk::store_users(out(), USER_OP_PASSWD, &name[..name_len], &password[..total]);
                password.fill(0);
                sh_clear_pending();
                match result {
                    Ok(_) => reply(b"sh: passwd ok\n"),
                    Err(error) => fs_error_reply(error),
                }
            }
        }
    }
    sh_prompt();
}

fn sh_cd() {
    let total = line_len();
    let (path, len) = if total == 2 {
        let (user, user_len) = sh_user();
        match sh_lookup_user(&user[..user_len]) {
            Some((_, home, home_len, _)) => (home, home_len),
            None => {
                reply(b"sh: missing\n");
                return;
            }
        }
    } else {
        match sh_arg_path(2) {
            Some(resolved) => resolved,
            None => return,
        }
    };
    match sh_stat_dir(&path[..len]) {
        Some(true) => match sh_access(&path[..len], false) {
            Some(true) => sh_set_cwd(&path[..len]),
            Some(false) => sh_denied(),
            None => {}
        },
        Some(false) => reply(b"sh: not-dir\n"),
        None => {}
    }
}

fn sh_ls() {
    let total = line_len();
    let (path, len) = if total == 2 {
        sh_cwd()
    } else {
        match sh_arg_path(2) {
            Some(resolved) => resolved,
            None => return,
        }
    };
    match sh_stat_dir(&path[..len]) {
        Some(true) => match sh_access(&path[..len], false) {
            Some(true) => paginated_list_empty(b"", Some(&path[..len]), b"(empty)\n"),
            Some(false) => sh_denied(),
            None => {}
        },
        Some(false) => reply(b"sh: not-dir\n"),
        None => {}
    }
}

fn sh_cat() {
    let Some((path, len)) = sh_arg_path(3) else {
        return;
    };
    if target_basename(&path[..len]) == FABRIC_KEY_OBJECT {
        reply(b"sh: refused\n");
        return;
    }
    let (user, user_len) = sh_user();
    match sdk::store_users(out(), USER_OP_READ_AS, &path[..len], &user[..user_len]) {
        Ok(data_len) if out()[0] == 0 && data_len <= 192 => {
            let mut data = [0u8; 192];
            data[..data_len].copy_from_slice(&out()[1..1 + data_len]);
            out()[..data_len].copy_from_slice(&data[..data_len]);
            out()[data_len] = b'\n';
            write_exact(&out()[..data_len + 1]);
        }
        Ok(data_len) if out()[0] == 1 && (1..=3840).contains(&data_len) => {
            let crc = u32::from_le_bytes(out()[3..7].try_into().unwrap());
            big_reply(&path[..len], data_len, crc, out()[7]);
        }
        Ok(_) => bad(),
        Err(Error(EACCES)) => sh_denied(),
        Err(error) => fs_error_reply(error),
    }
}

fn sh_echo() {
    // "echo <text> > <path>" / "echo <text> ><path>"
    // (kernel validated the shape).
    let total = line_len();
    let mut at = 5usize;
    while at < total && line()[at] != b'>' {
        at += 1;
    }
    if at >= total || at < 7 {
        bad();
    }
    let text_start = 5;
    let text_end = at - 1;
    let path_start = if line().get(at + 1) == Some(&b' ') {
        at + 2
    } else {
        at + 1
    };
    let mut token = [0u8; 64];
    let token_len = total - path_start;
    if token_len == 0 || token_len > token.len() {
        bad();
    }
    token[..token_len].copy_from_slice(&line()[path_start..total]);
    let Some((path, len)) = sh_resolve(&token[..token_len]) else {
        reply(b"sh: refused\n");
        return;
    };
    if target_basename(&path[..len]) == FABRIC_KEY_OBJECT {
        reply(b"sh: refused\n");
        return;
    }
    let (user, user_len) = sh_user();
    let mut payload = [0u8; 128];
    payload[0] = user_len as u8;
    payload[1..1 + user_len].copy_from_slice(&user[..user_len]);
    payload[1 + user_len..1 + user_len + (text_end - text_start)]
        .copy_from_slice(&line()[text_start..text_end]);
    match sdk::store_users(
        out(),
        USER_OP_WRITE_AS,
        &path[..len],
        &payload[..1 + user_len + (text_end - text_start)],
    ) {
        Ok(written) if written == text_end - text_start => reply(b"sh: ok\n"),
        Ok(_) => bad(),
        Err(Error(EACCES)) => sh_denied(),
        Err(error) => fs_error_reply(error),
    }
}

/// Parent-directory write gate shared by the
/// mutating shell commands.
fn sh_parent_writable(path: &[u8]) -> bool {
    let (parent, parent_len) = sh_parent(path);
    match sh_access(&parent[..parent_len], true) {
        Some(true) => true,
        Some(false) => {
            sh_denied();
            false
        }
        None => false,
    }
}

fn sh_mkdir() {
    let Some((path, len)) = sh_arg_path(5) else {
        return;
    };
    if len == 1 || !sh_parent_writable(&path[..len]) {
        if len == 1 {
            reply(b"sh: refused\n");
        }
        return;
    }
    match sdk::store_fs_vfs(out(), VFS_OP_MKDIR, &path[..len], &[]) {
        Ok(0) => {
            // Own the new directory as the session
            // user (root keeps the legacy default).
            let (user, user_len) = sh_user();
            if &user[..user_len] != b"root" {
                match sdk::store_users(out(), USER_OP_CHOWN, &path[..len], &user[..user_len]) {
                    Ok(0) => reply(b"sh: ok\n"),
                    Ok(_) => bad(),
                    Err(error) => fs_error_reply(error),
                }
            } else {
                reply(b"sh: ok\n");
            }
        }
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

fn sh_rmdir() {
    let Some((path, len)) = sh_arg_path(5) else {
        return;
    };
    if len == 1 {
        reply(b"sh: refused\n");
        return;
    }
    match sh_stat_dir(&path[..len]) {
        Some(true) => {}
        Some(false) => {
            reply(b"sh: not-dir\n");
            return;
        }
        None => return,
    }
    if !sh_parent_writable(&path[..len]) {
        return;
    }
    match sdk::store_fs_vfs(out(), VFS_OP_RMDIR, &path[..len], &[]) {
        Ok(0) => reply(b"sh: ok\n"),
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

fn sh_rm() {
    let Some((path, len)) = sh_arg_path(2) else {
        return;
    };
    if target_basename(&path[..len]) == FABRIC_KEY_OBJECT {
        reply(b"sh: refused\n");
        return;
    }
    match sh_stat_dir(&path[..len]) {
        Some(false) => {}
        Some(true) => {
            reply(b"sh: is-dir\n");
            return;
        }
        None => return,
    }
    if !sh_parent_writable(&path[..len]) {
        return;
    }
    match sdk::store_fs_vfs(out(), VFS_OP_DELETE, &path[..len], &[]) {
        Ok(0) => reply(b"sh: ok\n"),
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

fn sh_mv() {
    // "mv <from> <to>" (kernel validated the shape);
    // rename stays within one directory (VFS-01).
    let total = line_len();
    let mut split = 3usize;
    while split < total && line()[split] != b' ' {
        split += 1;
    }
    if split >= total {
        bad();
    }
    let mut from_token = [0u8; 64];
    let mut to_token = [0u8; 64];
    let from_len = split - 3;
    let to_len = total - split - 1;
    if from_len > 64 || to_len > 64 {
        bad();
    }
    from_token[..from_len].copy_from_slice(&line()[3..split]);
    to_token[..to_len].copy_from_slice(&line()[split + 1..total]);
    let (Some((from, from_path_len)), Some((to, to_path_len))) = (
        sh_resolve(&from_token[..from_len]),
        sh_resolve(&to_token[..to_len]),
    ) else {
        reply(b"sh: refused\n");
        return;
    };
    if target_basename(&from[..from_path_len]) == FABRIC_KEY_OBJECT
        || target_basename(&to[..to_path_len]) == FABRIC_KEY_OBJECT
    {
        reply(b"sh: refused\n");
        return;
    }
    let (from_parent, from_parent_len) = sh_parent(&from[..from_path_len]);
    let (to_parent, to_parent_len) = sh_parent(&to[..to_path_len]);
    if from_parent[..from_parent_len] != to_parent[..to_parent_len] {
        reply(b"sh: refused\n");
        return;
    }
    if !sh_parent_writable(&from[..from_path_len]) {
        return;
    }
    match sdk::store_fs_vfs(
        out(),
        VFS_OP_RENAME,
        &from[..from_path_len],
        &to[..to_path_len],
    ) {
        Ok(0) => reply(b"sh: ok\n"),
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

fn sh_stat() {
    let Some((path, len)) = sh_arg_path(4) else {
        return;
    };
    match sh_access(&path[..len], false) {
        Some(true) => {}
        Some(false) => {
            sh_denied();
            return;
        }
        None => return,
    }
    match sdk::store_fs_vfs(out(), VFS_OP_STAT, &path[..len], &[]) {
        Ok(reply_len) if reply_len <= 16 => {
            let mut stat = [0u8; 16];
            stat[..reply_len].copy_from_slice(&out()[..reply_len]);
            match sdk::store_users(out(), USER_OP_META_GROUP, &path[..len], &[]) {
                Ok(meta_len) if meta_len <= 16 => {
                    let mut meta = [0u8; 16];
                    meta[..meta_len].copy_from_slice(&out()[..meta_len]);
                    let mut colons = meta[..meta_len]
                        .iter()
                        .enumerate()
                        .filter(|(_, &byte)| byte == b':')
                        .map(|(at, _)| at);
                    let colon = colons.next().unwrap_or_else(|| bad());
                    let colon2 = colons.next().unwrap_or_else(|| bad());
                    let mut cursor = push_bytes(0, &path[..len]);
                    cursor = push_bytes(cursor, b" ");
                    cursor = push_bytes(cursor, &stat[..reply_len]);
                    cursor = push_bytes(cursor, b" uid=");
                    cursor = push_bytes(cursor, &meta[..colon]);
                    cursor = push_bytes(cursor, b" gid=");
                    cursor = push_bytes(cursor, &meta[colon + 1..colon2]);
                    cursor = push_bytes(cursor, b" mode=");
                    cursor = push_bytes(cursor, &meta[colon2 + 1..meta_len]);
                    out()[cursor] = b'\n';
                    write_exact(&out()[..cursor + 1]);
                }
                Ok(_) => bad(),
                Err(error) => fs_error_reply(error),
            }
        }
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

/// USR-05 shell `groups`: the session user's
/// primary gid and additional gids.
fn sh_groups() {
    let (user, user_len) = sh_user();
    match sdk::store_users(out(), USER_OP_GROUPS_OF, &user[..user_len], &[]) {
        Ok(len) if (3..=64).contains(&len) => {
            let mut listing = [0u8; 64];
            listing[..len].copy_from_slice(&out()[..len]);
            let colon = listing[..len]
                .iter()
                .position(|&byte| byte == b':')
                .unwrap_or_else(|| bad());
            let mut cursor = push_bytes(0, b"groups: primary=");
            cursor = push_bytes(cursor, &listing[..colon]);
            cursor = push_bytes(cursor, b" additional=");
            cursor = push_bytes(cursor, &listing[colon + 1..len]);
            out()[cursor] = b'\n';
            write_exact(&out()[..cursor + 1]);
        }
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

/// USR-05: (owner uid, gid) of a path from the
/// meta-group subop, or None after the error reply.
fn sh_meta_owner_gid(path: &[u8]) -> Option<(u64, u64)> {
    match sdk::store_users(out(), USER_OP_META_GROUP, path, &[]) {
        Ok(len) if len <= 16 => {
            let mut meta = [0u8; 16];
            meta[..len].copy_from_slice(&out()[..len]);
            let mut fields = meta[..len].split(|&byte| byte == b':');
            let parse = |field: &[u8]| {
                let mut value = 0u64;
                for &digit in field {
                    if !digit.is_ascii_digit() {
                        bad();
                    }
                    value = value * 10 + u64::from(digit - b'0');
                }
                value
            };
            let owner = parse(fields.next()?);
            let gid = parse(fields.next()?);
            Some((owner, gid))
        }
        Ok(_) => bad(),
        Err(error) => {
            fs_error_reply(error);
            None
        }
    }
}

/// USR-05: gid of a group name from the paginated
/// group list, or None when absent.
fn sh_group_gid(name: &[u8]) -> Option<u64> {
    let mut offset = 0u8;
    loop {
        match sdk::store_users(out(), USER_OP_GROUP_LIST, &[], &[offset]) {
            Ok(1) => return None,
            Ok(page_len) if page_len <= 256 => {
                let returned = out()[0];
                if returned == 0 {
                    bad();
                }
                let mut page = [0u8; 256];
                page[..page_len].copy_from_slice(&out()[..page_len]);
                for entry in page[1..page_len].split(|&byte| byte == b' ') {
                    let mut fields = entry.split(|&byte| byte == b':');
                    let gid_field = fields.next()?;
                    if fields.next()? != name {
                        continue;
                    }
                    let mut gid = 0u64;
                    for &digit in gid_field {
                        if !digit.is_ascii_digit() {
                            bad();
                        }
                        gid = gid * 10 + u64::from(digit - b'0');
                    }
                    return Some(gid);
                }
                offset += returned;
            }
            Ok(_) => bad(),
            Err(_) => return None,
        }
    }
}

/// USR-05: whether the session user may administer
/// a path's mode/group: root, or the path owner.
/// Replies denied and returns false otherwise.
fn sh_owns(path: &[u8]) -> bool {
    let (user, user_len) = sh_user();
    if &user[..user_len] == b"root" {
        return true;
    }
    let Some((owner, _)) = sh_meta_owner_gid(path) else {
        return false;
    };
    match sh_lookup_user(&user[..user_len]) {
        Some((uid, _, _, true)) if uid == owner => true,
        _ => {
            sh_denied();
            false
        }
    }
}

/// USR-05 shell `chmod <mode> <path>`: owner (or
/// root) only; group bits then apply to members
/// through the kernel access decision.
fn sh_chmod() {
    let total = line_len();
    let mut mode = 0u16;
    for &digit in &line()[6..9] {
        mode = mode * 8 + u16::from(digit - b'0');
    }
    let mut token = [0u8; 64];
    let token_len = total - 10;
    if token_len == 0 || token_len > token.len() {
        reply(b"sh: refused\n");
        return;
    }
    token[..token_len].copy_from_slice(&line()[10..total]);
    let Some((path, len)) = sh_resolve(&token[..token_len]) else {
        reply(b"sh: refused\n");
        return;
    };
    if target_basename(&path[..len]) == FABRIC_KEY_OBJECT {
        reply(b"sh: refused\n");
        return;
    }
    if !sh_owns(&path[..len]) {
        return;
    }
    match sdk::store_users(out(), USER_OP_CHMOD, &path[..len], &mode.to_le_bytes()) {
        Ok(0) => reply(b"sh: ok\n"),
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

/// USR-05 shell `chgrp <group> <path>`: owner (or
/// root) only, and a non-root owner must be a
/// member of the target group.
fn sh_chgrp() {
    let total = line_len();
    let mut split = 6usize;
    while split < total && line()[split] != b' ' {
        split += 1;
    }
    if split >= total || split == 6 {
        bad();
    }
    let (group, group_len) = line_arg(6, split);
    let mut token = [0u8; 64];
    let token_len = total - split - 1;
    if token_len == 0 || token_len > token.len() {
        reply(b"sh: refused\n");
        return;
    }
    token[..token_len].copy_from_slice(&line()[split + 1..total]);
    let Some((path, len)) = sh_resolve(&token[..token_len]) else {
        reply(b"sh: refused\n");
        return;
    };
    if target_basename(&path[..len]) == FABRIC_KEY_OBJECT {
        reply(b"sh: refused\n");
        return;
    }
    if !sh_owns(&path[..len]) {
        return;
    }
    let (user, user_len) = sh_user();
    if &user[..user_len] != b"root" {
        // Membership: the target gid must appear in
        // the session user's primary/additional list.
        let Some(gid) = sh_group_gid(&group[..group_len]) else {
            reply(b"group: missing\n");
            return;
        };
        let member = match sdk::store_users(out(), USER_OP_GROUPS_OF, &user[..user_len], &[]) {
            Ok(list_len) if (3..=64).contains(&list_len) => {
                let mut listing = [0u8; 64];
                listing[..list_len].copy_from_slice(&out()[..list_len]);
                listing[..list_len]
                    .split(|&byte| byte == b':' || byte == b',')
                    .any(|field| {
                        let mut value = 0u64;
                        !field.is_empty() && field.iter().all(|&digit| digit.is_ascii_digit()) && {
                            for &digit in field {
                                value = value * 10 + u64::from(digit - b'0');
                            }
                            value == gid
                        }
                    })
            }
            _ => false,
        };
        if !member {
            sh_denied();
            return;
        }
    }
    match sdk::store_users(out(), USER_OP_CHGRP, &path[..len], &group[..group_len]) {
        Ok(0) => reply(b"sh: ok\n"),
        Ok(_) => bad(),
        Err(error) => fs_error_reply(error),
    }
}

fn sh_su() {
    let total = line_len();
    let (name, name_len) = line_arg(3, total);
    let (user, user_len) = sh_user();
    match sh_lookup_user(&name[..name_len]) {
        None => reply(b"sh: missing\n"),
        Some((_, _, _, false)) => sh_denied(),
        Some(_) if &user[..user_len] == b"root" => {
            // Root su needs no password (USR-04).
            sh_land(&name[..name_len]);
        }
        Some(_) => {
            if sh_locked() {
                reply(b"sh: locked\n");
                return;
            }
            sh_ask_password(2, &name[..name_len], b"password: ");
        }
    }
}

/// SVC-02 (ADR-159) service units in init. The
/// persisted table lives in the kernel store
/// (`STORE_UNITS`); init holds only the runtime
/// pid/state table below (4 slots, keyed by the
/// append-only unit index) and supervises
/// short-lived units inline. Grants are fixed per
/// image here, never user-controlled: ok=2,
/// fault/once=0, hello=1, waiter=66.
static mut UNIT_PIDS: [u64; 4] = [0; 4];
/// Runtime state per unit slot: 0 unknown (derive
/// from persisted last_exit), 1 running, 2 stopped,
/// 3 failed, 4 exited.
static mut UNIT_STATE: [u8; 4] = [0; 4];

#[derive(Clone, Copy)]
struct Unit {
    name: [u8; 12],
    name_len: usize,
    owner: u64,
    image: u64,
    policy: u64,
    restarts: u64,
    autostart: bool,
    dep: i32,
    last_exit: i32,
}

impl Unit {
    const EMPTY: Self = Self {
        name: [0; 12],
        name_len: 0,
        owner: 0,
        image: 0,
        policy: 0,
        restarts: 0,
        autostart: false,
        dep: -1,
        last_exit: -1,
    };
    fn name_bytes(&self) -> &[u8] {
        &self.name[..self.name_len]
    }
}

fn unit_pid(index: usize) -> u64 {
    // SAFETY: single-threaded init statics.
    unsafe { (*addr_of_mut!(UNIT_PIDS))[index] }
}

fn unit_set_runtime(index: usize, pid: u64, state: u8) {
    // SAFETY: single-threaded init statics.
    unsafe {
        (*addr_of_mut!(UNIT_PIDS))[index] = pid;
        (*addr_of_mut!(UNIT_STATE))[index] = state;
    }
}

fn unit_image_name(image: u64) -> &'static [u8] {
    match image {
        1 => b"once",
        2 => b"fault",
        8 => b"ok",
        9 => b"waiter",
        11 => b"hello",
        _ => b"?",
    }
}

fn unit_image_grants(image: u64) -> u64 {
    match image {
        8 => 2,
        11 => 1,
        9 => 66,
        _ => 0,
    }
}

fn unit_long_running(image: u64) -> bool {
    matches!(image, 8 | 9)
}

fn parse_dec(field: &[u8]) -> Option<u64> {
    if field.is_empty() {
        return None;
    }
    let mut value = 0u64;
    for &digit in field {
        if !digit.is_ascii_digit() {
            return None;
        }
        value = value * 10 + u64::from(digit - b'0');
    }
    Some(value)
}

/// Fetch the persisted unit table. `None` on a
/// classed store refusal (the caller replies).
fn fetch_units() -> Option<([Unit; 4], usize)> {
    let len = match sdk::store_units(out(), UNIT_OP_LIST, &[], &[]) {
        Ok(len) if (1..=256).contains(&len) => len,
        _ => return None,
    };
    let mut page = [0u8; 256];
    page[..len].copy_from_slice(&out()[..len]);
    let count = usize::from(page[0]);
    if count > 4 {
        bad();
    }
    let mut units = [Unit::EMPTY; 4];
    if count == 0 {
        return Some((units, 0));
    }
    let mut seen = 0usize;
    for entry in page[1..len].split(|&byte| byte == b' ') {
        if seen >= count {
            bad();
        }
        let mut fields = entry.split(|&byte| byte == b':');
        let name = fields.next()?;
        if name.len() > 12 {
            bad();
        }
        let mut unit = Unit::EMPTY;
        unit.name[..name.len()].copy_from_slice(name);
        unit.name_len = name.len();
        unit.owner = parse_dec(fields.next()?)?;
        unit.image = parse_dec(fields.next()?)?;
        unit.policy = parse_dec(fields.next()?)?;
        unit.restarts = parse_dec(fields.next()?)?;
        unit.autostart = parse_dec(fields.next()?)? == 1;
        let dep = fields.next()?;
        unit.dep = if dep == b"-" {
            -1
        } else {
            parse_dec(dep)? as i32
        };
        let last = fields.next()?;
        unit.last_exit = if last == b"-" {
            -1
        } else {
            parse_dec(last)? as i32
        };
        if fields.next().is_some() {
            bad();
        }
        units[seen] = unit;
        seen += 1;
    }
    if seen != count {
        bad();
    }
    Some((units, count))
}

fn service_error_reply(error: Error) {
    match error {
        Error(EEXIST) => reply(b"service: exists\n"),
        Error(ENOENT) => reply(b"service: missing\n"),
        Error(EACCES) => reply(b"service: denied\n"),
        Error(ENOSPC) => reply(b"service: full\n"),
        Error(EINVAL) => reply(b"service: invalid\n"),
        Error(EPERM) => reply(b"service: refused\n"),
        Error(EAGAIN) => reply(b"service: busy\n"),
        _ => reply(b"service: error\n"),
    }
}

/// One `service: <name> ...` line into the reply
/// buffer: name plus a fixed suffix.
fn service_line(name: &[u8], suffix: &[u8]) {
    let mut cursor = push_bytes(0, b"service: ");
    cursor = push_bytes(cursor, name);
    cursor = push_bytes(cursor, suffix);
    write_exact(&out()[..cursor]);
}

fn unit_state_name(index: usize, unit: &Unit) -> &'static [u8] {
    // SAFETY: single-threaded init statics.
    let state = unsafe { (*addr_of_mut!(UNIT_STATE))[index] };
    match state {
        1 => b"running",
        2 => b"stopped",
        3 => b"failed",
        4 => b"exited",
        _ if unit_pid(index) != 0 => b"running",
        _ if unit.last_exit < 0 => b"never",
        _ if unit.last_exit == 0 => b"exited",
        _ => b"failed",
    }
}

fn print_unit(index: usize, units: &[Unit; 4]) {
    let unit = &units[index];
    let mut cursor = push_bytes(0, b"service: ");
    cursor = push_bytes(cursor, unit.name_bytes());
    cursor = push_bytes(cursor, b" owner=");
    cursor = push_dec(cursor, unit.owner as u32);
    cursor = push_bytes(cursor, b" image=");
    cursor = push_bytes(cursor, unit_image_name(unit.image));
    cursor = push_bytes(cursor, b" policy=");
    cursor = push_bytes(
        cursor,
        if unit.policy == 1 {
            b"on-failure"
        } else {
            b"never"
        },
    );
    cursor = push_bytes(cursor, b" restarts=");
    cursor = push_dec(cursor, unit.restarts as u32);
    cursor = push_bytes(cursor, b" autostart=");
    cursor = push_dec(cursor, u32::from(unit.autostart));
    cursor = push_bytes(cursor, b" dep=");
    if unit.dep >= 0 && (unit.dep as usize) < 4 {
        cursor = push_bytes(cursor, units[unit.dep as usize].name_bytes());
    } else {
        cursor = push_bytes(cursor, b"-");
    }
    cursor = push_bytes(cursor, b" state=");
    cursor = push_bytes(cursor, unit_state_name(index, unit));
    if unit_pid(index) != 0 {
        cursor = push_bytes(cursor, b" pid=");
        cursor = push_dec(cursor, unit_pid(index) as u32);
    }
    cursor = push_bytes(cursor, b" last_exit=");
    if unit.last_exit < 0 {
        cursor = push_bytes(cursor, b"-");
    } else {
        cursor = push_dec(cursor, unit.last_exit as u32);
    }
    out()[cursor] = b'\n';
    write_exact(&out()[..cursor + 1]);
}

/// Persist one exit status; a classed refusal is
/// reported, never hidden, and supervision goes on.
fn record_unit_exit(unit: &Unit, status: u64) {
    let payload = (status as u16).to_le_bytes();
    if sdk::store_units(out(), UNIT_OP_RECORD_EXIT, unit.name_bytes(), &payload).is_err() {
        service_line(unit.name_bytes(), b" exit-not-recorded\n");
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StartOutcome {
    Running,
    Exited,
    Failed,
    AlreadyRunning,
}

/// Start one unit, dependency first (its lines
/// print first). Short-lived images are supervised
/// inline: wait, persist the exit, and on a failure
/// exit with policy on-failure restart with backoff
/// `min(2<<n, 16)` ticks, at most `max_restarts`
/// times; the shell blocks for that bounded span.
/// Long-running images record their pid and reply
/// running. `visited` bounds the recursion even if
/// a cycle somehow existed (the kernel refuses to
/// persist one).
fn start_unit(
    index: usize,
    units: &[Unit; 4],
    count: usize,
    visited: &mut u8,
    autostart_mode: bool,
) -> StartOutcome {
    let unit = units[index];
    if *visited & (1u8 << index) != 0 {
        return StartOutcome::Failed;
    }
    *visited |= 1u8 << index;
    if unit.dep >= 0 && (unit.dep as usize) < count {
        let dep_index = unit.dep as usize;
        match start_unit(dep_index, units, count, visited, autostart_mode) {
            StartOutcome::Running | StartOutcome::Exited | StartOutcome::AlreadyRunning => {}
            StartOutcome::Failed => {
                let mut cursor = push_bytes(0, b"service: ");
                cursor = push_bytes(cursor, unit.name_bytes());
                cursor = push_bytes(cursor, b" dep-failed ");
                cursor = push_bytes(cursor, units[dep_index].name_bytes());
                out()[cursor] = b'\n';
                write_exact(&out()[..cursor + 1]);
                return StartOutcome::Failed;
            }
        }
    }
    if unit_pid(index) != 0 {
        service_line(unit.name_bytes(), b" already-running\n");
        return StartOutcome::AlreadyRunning;
    }
    if autostart_mode && unit.autostart {
        let mut cursor = push_bytes(0, b"service: autostart ");
        cursor = push_bytes(cursor, unit.name_bytes());
        out()[cursor] = b'\n';
        write_exact(&out()[..cursor + 1]);
    }
    let grants = unit_image_grants(unit.image);
    if unit_long_running(unit.image) {
        return match sdk::spawn_as(unit.image, grants, unit.owner) {
            Ok(pid) if pid >= 2 => {
                if unit.image == IMAGE_WAITER {
                    // Drain the waiter ack, discarding
                    // any queued ok-unit heartbeats
                    // ahead of it (bounded).
                    for _ in 0..8 {
                        if sdk::recv(1, msg()) != Ok(8) {
                            bad();
                        }
                        if msg()[0] == 0xc0 {
                            if msg()[1] != pid as u8 {
                                bad();
                            }
                            break;
                        }
                    }
                }
                unit_set_runtime(index, pid, 1);
                log_event_name(0, 3, b"start_", unit.name_bytes());
                let mut cursor = push_bytes(0, b"service: ");
                cursor = push_bytes(cursor, unit.name_bytes());
                cursor = push_bytes(cursor, b" running pid=");
                cursor = push_dec(cursor, pid as u32);
                out()[cursor] = b'\n';
                write_exact(&out()[..cursor + 1]);
                StartOutcome::Running
            }
            Ok(_) => bad(),
            Err(error) => {
                service_error_reply(error);
                StartOutcome::Failed
            }
        };
    }
    let mut restarts_used = 0u64;
    loop {
        let pid = match sdk::spawn_as(unit.image, grants, unit.owner) {
            Ok(pid) if pid >= 2 => pid,
            Ok(_) => bad(),
            Err(error) => {
                service_error_reply(error);
                unit_set_runtime(index, 0, 3);
                return StartOutcome::Failed;
            }
        };
        let status = match sdk::wait(pid) {
            Ok(status) => status,
            Err(_) => bad(),
        };
        record_unit_exit(&unit, status);
        let failed = status != 0;
        if failed && unit.policy == 1 && restarts_used < unit.restarts {
            log_event_name(2, 3, b"crash_", unit.name_bytes());
            let mut cursor = push_bytes(0, b"service: ");
            cursor = push_bytes(cursor, unit.name_bytes());
            cursor = push_bytes(cursor, b" restart=");
            cursor = push_dec(cursor, (restarts_used + 1) as u32);
            cursor = push_bytes(cursor, b" status=");
            cursor = push_dec(cursor, status as u32);
            out()[cursor] = b'\n';
            write_exact(&out()[..cursor + 1]);
            sleep_exact((2u64 << restarts_used).min(16));
            restarts_used += 1;
            continue;
        }
        unit_set_runtime(index, 0, if failed { 3 } else { 4 });
        log_event_name(
            if failed { 2 } else { 0 },
            3,
            if failed { b"failed_" } else { b"exited_" },
            unit.name_bytes(),
        );
        let mut cursor = push_bytes(0, b"service: ");
        cursor = push_bytes(cursor, unit.name_bytes());
        cursor = push_bytes(cursor, if failed { b" failed" } else { b" exited" });
        cursor = push_bytes(cursor, b" status=");
        cursor = push_dec(cursor, status as u32);
        cursor = push_bytes(cursor, b" restarts=");
        cursor = push_dec(cursor, restarts_used as u32);
        out()[cursor] = b'\n';
        write_exact(&out()[..cursor + 1]);
        return if failed {
            StartOutcome::Failed
        } else {
            StartOutcome::Exited
        };
    }
}

/// Stop one long-running unit: kill, wait, persist
/// the exit. A unit that already died on its own
/// classes by its real wait status, never a
/// fabricated kill status.
fn stop_unit(index: usize, units: &[Unit; 4]) {
    let unit = units[index];
    let pid = unit_pid(index);
    if pid == 0 {
        service_line(unit.name_bytes(), b" not-running\n");
        return;
    }
    let killed = match sdk::kill(pid) {
        Ok(_) => true,
        Err(Error(zyros_abi::ESRCH)) => false,
        Err(error) => {
            service_error_reply(error);
            return;
        }
    };
    match sdk::wait(pid) {
        Ok(status) => {
            record_unit_exit(&unit, status);
            let state = if killed {
                2
            } else if status == 0 {
                4
            } else {
                3
            };
            unit_set_runtime(index, 0, state);
            log_event_name(0, 3, b"stop_", unit.name_bytes());
            let mut cursor = push_bytes(0, b"service: ");
            cursor = push_bytes(cursor, unit.name_bytes());
            cursor = push_bytes(
                cursor,
                if killed {
                    b" stopped status="
                } else {
                    b" exited status="
                },
            );
            cursor = push_dec(cursor, status as u32);
            out()[cursor] = b'\n';
            write_exact(&out()[..cursor + 1]);
        }
        Err(Error(ECHILD)) => {
            // Already reaped by the kernel; no status
            // exists to persist, so none is invented.
            unit_set_runtime(index, 0, 2);
            service_line(unit.name_bytes(), b" stopped\n");
        }
        Err(_) => bad(),
    }
}

/// SVC-02 autostart at operator-loop entry
/// (production boots only; the caller gates the
/// demo so its exact accounting is untouched).
/// Zero units is zero behavior change beyond the
/// one list read. Autostart units start in
/// dependency order; a dependency starts first
/// even when it is not itself autostart.
fn service_autostart() {
    let Some((units, count)) = fetch_units() else {
        reply(b"service: autostart error\n");
        return;
    };
    let mut visited = 0u8;
    for index in 0..count {
        if units[index].autostart && visited & (1u8 << index) == 0 {
            start_unit(index, &units, count, &mut visited, true);
        }
    }
}

/// SVC-02 `service ...` shell command (code 79).
/// Permission, enforced here in the session: a
/// root session may act on any unit; any other
/// session only on units it owns (define creates
/// units owned by the session user). `list` is
/// visible to every session. A denied command
/// spawns and writes nothing.
fn service_command() {
    let total = line_len();
    let mut text = [0u8; 128];
    text[..total].copy_from_slice(&line()[..total]);
    let mut tokens = [(0usize, 0usize); 7];
    let mut token_count = 0usize;
    let mut at = 0usize;
    while at < total && token_count < tokens.len() {
        let start = at;
        while at < total && text[at] != b' ' {
            at += 1;
        }
        tokens[token_count] = (start, at);
        token_count += 1;
        at += 1;
    }
    let token = |index: usize| -> &[u8] {
        let (start, end) = tokens[index];
        &text[start..end]
    };
    if token_count < 2 {
        reply(b"service: invalid\n");
        return;
    }
    let verb = token(1);
    let (user, user_len) = sh_user();
    let session_uid = match sh_lookup_user(&user[..user_len]) {
        Some((uid, _, _, true)) => uid,
        _ => {
            reply(b"service: denied\n");
            return;
        }
    };
    if verb == b"list" {
        match fetch_units() {
            Some((_, 0)) => reply(b"service: empty\n"),
            Some((units, count)) => {
                for index in 0..count {
                    print_unit(index, &units);
                }
            }
            None => reply(b"service: error\n"),
        }
        return;
    }
    if verb == b"define" {
        // service define <name> <image> <policy>
        // <restarts> [dep]; owner is the session user.
        if token_count < 6 {
            reply(b"service: invalid\n");
            return;
        }
        let image: u8 = match token(3) {
            b"once" => 1,
            b"fault" => 2,
            b"ok" => 8,
            b"waiter" => 9,
            b"hello" => 11,
            _ => {
                reply(b"service: invalid\n");
                return;
            }
        };
        let policy: u8 = if token(4) == b"on-failure" { 1 } else { 0 };
        let restarts = token(5)[0] - b'0';
        let mut payload = [0u8; 17];
        payload[..2].copy_from_slice(&(session_uid as u16).to_le_bytes());
        payload[2] = image;
        payload[3] = policy;
        payload[4] = restarts;
        let dep_len = if token_count >= 7 {
            let dep = token(6);
            payload[5..5 + dep.len()].copy_from_slice(dep);
            dep.len()
        } else {
            0
        };
        match sdk::store_units(out(), UNIT_OP_DEFINE, token(2), &payload[..5 + dep_len]) {
            Ok(0) => service_line(token(2), b" defined\n"),
            Ok(_) => bad(),
            Err(error) => service_error_reply(error),
        }
        return;
    }
    // status|start|stop|restart|enable|disable <name>
    if token_count < 3 {
        reply(b"service: invalid\n");
        return;
    }
    let name = token(2);
    let Some((units, count)) = fetch_units() else {
        reply(b"service: error\n");
        return;
    };
    let Some(index) = (0..count).find(|&index| units[index].name_bytes() == name) else {
        reply(b"service: missing\n");
        return;
    };
    if session_uid != 0 && units[index].owner != session_uid {
        reply(b"service: denied\n");
        return;
    }
    match verb {
        b"status" => print_unit(index, &units),
        b"enable" | b"disable" => {
            let value = u8::from(verb == b"enable");
            match sdk::store_units(out(), UNIT_OP_SET_AUTOSTART, name, &[value]) {
                Ok(0) => {
                    let mut cursor = push_bytes(0, b"service: ");
                    cursor = push_bytes(cursor, name);
                    cursor = push_bytes(cursor, b" autostart=");
                    cursor = push_dec(cursor, u32::from(value));
                    out()[cursor] = b'\n';
                    write_exact(&out()[..cursor + 1]);
                }
                Ok(_) => bad(),
                Err(error) => service_error_reply(error),
            }
        }
        b"start" | b"restart" => {
            // The whole dependency chain must be the
            // session's to start (root: any), checked
            // before anything spawns.
            let mut chain = index;
            loop {
                if session_uid != 0 && units[chain].owner != session_uid {
                    reply(b"service: denied\n");
                    return;
                }
                let dep = units[chain].dep;
                if dep < 0 || dep as usize >= count {
                    break;
                }
                chain = dep as usize;
            }
            if verb == b"restart" && unit_pid(index) != 0 {
                stop_unit(index, &units);
            }
            let mut visited = 0u8;
            start_unit(index, &units, count, &mut visited, false);
        }
        b"stop" => stop_unit(index, &units),
        _ => reply(b"service: invalid\n"),
    }
}

/// USR-03 (ADR-157): `spawn-as <user>` runs the
/// uid-probe image under that user's uid (init/root
/// only in the kernel; identity operator-selected,
/// never authenticated). The probe prints its own
/// decision line; init reports the exit status.
fn spawn_as_command() {
    let total = line_len();
    let (name, name_len) = line_arg(9, total);
    let uid = match sh_lookup_user(&name[..name_len]) {
        None => {
            reply(b"spawn-as: missing\n");
            return;
        }
        Some((_, _, _, false)) => {
            reply(b"spawn-as: denied\n");
            return;
        }
        Some((uid, _, _, true)) => uid,
    };
    // Grants: console-out send plus channel-2
    // send/recv for the IPC-01 endpoint probe; the
    // kernel mode bits still decide allow/deny.
    match sdk::spawn_as(IMAGE_UIDPROBE, 69, uid) {
        Ok(pid) => match sdk::wait(pid) {
            Ok(status) => {
                // IPC-01 audit: persist kernel-recorded
                // denials through the system log.
                for _ in 0..4 {
                    match sdk::ipc_policy(IPC_POLICY_AUDIT_DRAIN, 0, 0) {
                        Ok(0) => break,
                        Ok(packed) => {
                            let deny_uid = (packed & 0xffff) as u32;
                            let mut msg = [0u8; 20];
                            msg[..9].copy_from_slice(b"ipc_deny_");
                            let mut digits = [0u8; 5];
                            let mut value = deny_uid;
                            let mut count = 0usize;
                            loop {
                                digits[count] = b'0' + (value % 10) as u8;
                                count += 1;
                                value /= 10;
                                if value == 0 {
                                    break;
                                }
                            }
                            for index in 0..count {
                                msg[9 + index] = digits[count - 1 - index];
                            }
                            log_event(1, 4, &msg[..9 + count]);
                        }
                        Err(_) => break,
                    }
                }
                let mut cursor = push_bytes(0, b"spawn-as: exit=");
                cursor = push_dec(cursor, status as u32);
                out()[cursor] = b'\n';
                write_exact(&out()[..cursor + 1]);
            }
            Err(_) => bad(),
        },
        Err(Error(ENOENT)) => reply(b"spawn-as: missing\n"),
        Err(Error(EACCES)) => reply(b"spawn-as: denied\n"),
        Err(_) => reply(b"spawn-as: error\n"),
    }
}

/// STO-01 confirmed format: recovery mounts only
/// (kernel-decided). Refusal (healthy/fresh/absent)
/// and contained device failure are replies; init
/// keeps serving after each.
fn format_command() {
    match sdk::store_format() {
        Ok(0) => {
            log_event(1, 5, b"format_ok");
            reply(REPLY_FORMAT_DONE);
        }
        Ok(_) => bad(),
        Err(Error(EPERM)) => reply(REPLY_FORMAT_REFUSED),
        Err(_) => reply(REPLY_FORMAT_ERROR),
    }
}

/// STO-07: pass the consent suffix (last 8 bytes of
/// the exact line) to the kernel journal format.
fn install_format_command() {
    let total = line_len();
    if total < 8 {
        bad();
    }
    let mut suffix = [0u8; 8];
    suffix.copy_from_slice(&line()[total - 8..total]);
    match sdk::store_install_format(&suffix) {
        Ok(0) => {
            log_event(0, 5, b"install_ok");
            reply(REPLY_INSTALL_FORMATTED);
        }
        Ok(_) => bad(),
        Err(Error(EPERM)) => reply(REPLY_INSTALL_REFUSED),
        Err(Error(EBUSY)) => reply(REPLY_INSTALL_BUSY),
        Err(_) => reply(REPLY_INSTALL_ERROR),
    }
}

/// STO-17: pass the consent suffix (last 8 bytes of
/// the exact line) to the kernel GPT repair.
fn repair_gpt_command() {
    let total = line_len();
    if total < 8 {
        bad();
    }
    let mut suffix = [0u8; 8];
    suffix.copy_from_slice(&line()[total - 8..total]);
    match sdk::store_gpt_repair(&suffix) {
        Ok(0) => {
            log_event(0, 5, b"repair_ok");
            reply(REPLY_REPAIR_DONE);
        }
        Ok(_) => bad(),
        Err(Error(EPERM)) => reply(REPLY_REPAIR_REFUSED),
        Err(Error(EBUSY)) => reply(REPLY_REPAIR_BUSY),
        Err(_) => reply(REPLY_REPAIR_ERROR),
    }
}

/// SVC-01 generic lifecycle command, codes 14..=28:
/// svc_control decides legality first (classed record
/// either way); init then executes the accepted
/// intent. Net replies stay exact; other services
/// reply the generic svc lines. Fault/once stop and
/// restart are unreachable (svc_control refused them:
/// those services are never running at the operator
/// phase in a shape that accepts), so they fault.
fn svc_command(services: &mut Services, code: u64) {
    let index = code - 14;
    let service = SVC_CODE_ORDER[(index / 3) as usize];
    let op = index % 3;
    if sdk::svc_control(op, service).is_err() {
        reply(REPLY_SVC_ERROR);
        return;
    }
    match (service, op) {
        (SVC_NET, SVC_CONTROL_START) => {
            if spawn_service(services, SVC_NET) {
                reply(REPLY_SVC_START_NET);
            }
        }
        (SVC_NET, SVC_CONTROL_STOP) => {
            stop_net(services);
            services.net_running = false;
            reply(REPLY_SVC_STOP_NET);
        }
        (SVC_NET, SVC_CONTROL_RESTART) => {
            stop_net(services);
            sleep_exact(2);
            if spawn_service(services, SVC_NET) {
                reply(REPLY_SVC_RESTART_NET);
            }
        }
        (SVC_FAULT, SVC_CONTROL_START) => {
            // Validation-only execution (production was
            // refused above): three fault runs covering
            // the manual-start backoffs; ends failed.
            fault_all(16, 16);
            reply(REPLY_SVC_OK);
        }
        (SVC_OK, SVC_CONTROL_START) => {
            if spawn_service(services, SVC_OK) {
                reply(REPLY_SVC_OK);
            }
        }
        (SVC_OK, SVC_CONTROL_STOP) => {
            // No clean-stop channel: the stop deadline
            // escalates to a kill, wait returns 265.
            wait_slot(services.ok_pid);
            services.ok_running = false;
            reply(REPLY_SVC_OK);
        }
        (SVC_OK, SVC_CONTROL_RESTART) => {
            wait_slot(services.ok_pid);
            sleep_exact(2);
            if spawn_service(services, SVC_OK) {
                reply(REPLY_SVC_OK);
            }
        }
        (SVC_ONCE, SVC_CONTROL_START) => {
            spawn_wait(IMAGE_EXIT7, 0, SVC_ONCE, 7);
            reply(REPLY_SVC_OK);
        }
        (SVC_KILL, SVC_CONTROL_START) => {
            if spawn_service(services, SVC_KILL) {
                reply(REPLY_SVC_OK);
            }
        }
        (SVC_KILL, SVC_CONTROL_STOP) => {
            wait_slot(services.kill_pid);
            services.kill_running = false;
            reply(REPLY_SVC_OK);
        }
        (SVC_KILL, SVC_CONTROL_RESTART) => {
            wait_slot(services.kill_pid);
            sleep_exact(2);
            if spawn_service(services, SVC_KILL) {
                reply(REPLY_SVC_OK);
            }
        }
        _ => bad(),
    }
}

/// Shutdown/reboot: stop services in order, record
/// the power request, final console write, stop the
/// console service, reap it, exit clean. The kernel
/// runs the mechanism after the controlled stop.
fn power_command(services: &mut Services, request: u64) -> ! {
    stop_all(services);
    if sdk::power(request) != Ok(0) {
        bad();
    }
    reply(CONSOLE_OK);
    req()[0] = 0xff;
    if sdk::send(0, &req()[..1]) != Ok(1) {
        bad();
    }
    if sdk::wait(services.console_pid) != Ok(0) {
        bad();
    }
    if read_slot(0) == 0 {
        bad();
    }
    sdk::exit(0)
}

/// The validation (demo) script before console
/// bring-up: error probes, compute/sleep/yield, net
/// probes, spawn/wait/cap proofs. Production never
/// runs any of this (PERF-02 separation).
fn validation_script(magic: u64) {
    // Write before the console service exists -> -EPIPE
    // (write is IPC to console, no ambient sink).
    out()[..BANNER.len()].copy_from_slice(BANNER);
    if sdk::write_console(&out()[..BANNER.len()]) != Err(Error(EPIPE)) {
        bad();
    }
    // Compute across preemptions, spin counter and
    // magic/canary verified per chunk.
    let canary = magic ^ 0xc0ff_ee12_3456_789a;
    let mut remaining = COMPUTE_ITERS;
    let mut spun = 0u64;
    while remaining > 0 {
        let chunk = remaining.min(65_536);
        remaining -= chunk;
        spun += chunk;
        publish_slot(32, spun);
        let mut count = chunk;
        while count > 0 {
            count -= 1;
            core::hint::black_box(count);
        }
        if read_slot(0) != magic || read_slot(0) ^ 0xc0ff_ee12_3456_789a != canary {
            bad();
        }
    }
    publish_slot(40, 32);
    sleep_exact(32);
    if read_slot(0) != magic {
        bad();
    }
    publish_slot(16, 1);
    if sdk::yield_now() != 0 || read_slot(16) != 1 {
        bad();
    }
    // -EFAULT bad-pointer write and -ENOSYS unknown
    // syscall must return and continue. Raw gates: no
    // typed wrapper can express either probe.
    // SAFETY: deliberate probes; the kernel validates
    // and returns -errno, never dereferencing the ptr.
    let efault = unsafe {
        sdk::raw_syscall(
            zyros_abi::SYS_WRITE,
            0xffff_ffff_8000_0000,
            BANNER.len() as u64,
            0,
        )
    };
    if efault as i64 != -zyros_abi::EFAULT {
        bad();
    }
    // SAFETY: unknown number probe, see above.
    let enosys = unsafe { sdk::raw_syscall(99, 0, 0, 0) };
    if enosys as i64 != -zyros_abi::ENOSYS {
        bad();
    }
    publish_slot(24, 3);
    net_probes();
    // Spawn unknown image -> -ENOENT; wait unknown pid
    // -> -ECHILD.
    if sdk::spawn(99, 0, 0) != Err(Error(ENOENT)) {
        bad();
    }
    if sdk::wait(999) != Err(Error(ECHILD)) {
        bad();
    }
    for _ in 0..8 {
        spawn_wait(IMAGE_EXIT7, 0, 0, 7);
    }
    // Fault child: killed, status 256+14.
    spawn_wait(IMAGE_FAULT, 0, 0, 270);
    // Cap: 7 concurrent children (init + 7 = 8), next
    // spawn -> -EAGAIN, then wait all 7 for status 7.
    let mut children = [0u64; 7];
    for child in &mut children {
        match spawn_child(IMAGE_EXIT7, 0, 0) {
            Ok(pid) => *child = pid,
            Err(_) => bad(),
        }
    }
    if sdk::spawn(IMAGE_EXIT7, 0, 0) != Err(Error(EAGAIN)) {
        bad();
    }
    for pid in children {
        if sdk::wait(pid) != Ok(7) {
            bad();
        }
    }
}

/// NW-04 versioned net_status probes (init-only) and
/// the frame-pipe grant probes: init never touches
/// frames, so net_send/net_recv refuse `-EPERM`.
fn net_probes() {
    let header = match sdk::net_status(2, 0) {
        Ok(word) => word,
        Err(_) => bad(),
    };
    let present = header & 1;
    if header >> 1 != 0x0100_0000_0000_0000 {
        bad();
    }
    // After the demo kernel ARP self-test tx=rx=1 with
    // a NIC; absent reads zero counters and still
    // passes. Drops are zero either way.
    for selector in 1..=3u64 {
        let expected = if selector == 3 { 0 } else { present };
        if sdk::net_status(2, selector) != Ok(expected) {
            bad();
        }
    }
    if sdk::net_status(99, 0) != Err(Error(EINVAL)) {
        bad();
    }
    if sdk::net_send(&out()[..60]) != Err(Error(zyros_abi::EPERM)) {
        bad();
    }
    // Grant probe with the exact 1514-byte cap
    // argument; the kernel refuses on the grant before
    // any copy-out, so the buffer is never written.
    // SAFETY: deliberate probe, see validation_script.
    let refused =
        unsafe { sdk::raw_syscall(zyros_abi::SYS_NET_RECV, out().as_mut_ptr() as u64, 1514, 0) };
    if refused as i64 != -zyros_abi::EPERM {
        bad();
    }
}

/// The validation script after console bring-up: IPC
/// scenarios, malformed/quota/hello ELF proofs and
/// the faultsvc/oksvc/oncesvc supervised phase.
/// Returns false when the oksvc spawn was refused
/// (svc: error already replied): the blob jumps
/// straight to the operator loop from there.
fn validation_services(services: &mut Services) -> bool {
    // Fill channel 2 queue (depth 4) before its
    // receiver exists; the fifth send is -EAGAIN.
    for index in 0..4u8 {
        req().copy_from_slice(&[0xf0, index, 0, 0, 0, 0, 0, 0]);
        if sdk::send(2, req()) != Ok(8) {
            bad();
        }
    }
    if sdk::send(2, req()) != Err(Error(EAGAIN)) {
        bad();
    }
    // Pong/consumer (send ch1+ch3, recv ch2) drains
    // the fill and acks the count on ch1.
    let pong = match spawn_child(IMAGE_PONG, 74, 0) {
        Ok(pid) => pid,
        Err(_) => bad(),
    };
    recv8(0xa0);
    if msg()[1] != 4 {
        bad();
    }
    // Ping/producer (send ch2, recv ch3): ping-pong +
    // producer/consumer run, reap exact 21/22.
    let ping = match spawn_child(IMAGE_PING, 132, 0) {
        Ok(pid) => pid,
        Err(_) => bad(),
    };
    if sdk::wait(ping) != Ok(21) || sdk::wait(pong) != Ok(22) {
        bad();
    }
    // Receiver of channel 2 is dead: send -> -EPIPE.
    if sdk::send(2, req()) != Err(Error(EPIPE)) {
        bad();
    }
    // Console input line (injected script) arrives on
    // channel 1: "status".
    if sdk::recv(1, msg()) != Ok(6) || &msg()[..6] != b"status" {
        bad();
    }
    // Malformed ELF (RWX text) -> -EINVAL, init
    // survives; ELF workload writes through the
    // console and exits 42 computed.
    if sdk::spawn(IMAGE_ELF_MALFORMED, 0, 0) != Err(Error(EINVAL)) {
        bad();
    }
    spawn_wait(IMAGE_ELF, 1, 0, 42);
    // Over-quota ELF -> -ENOMEM, no frames claimed;
    // then the Rust hello program (multi-page ELF)
    // writes rust-ok through the console, exits 43.
    if sdk::spawn(IMAGE_ELF_QUOTA, 0, 0) != Err(Error(ENOMEM)) {
        bad();
    }
    spawn_wait(IMAGE_HELLO, 1, 0, 43);
    // Supervised phase: faultsvc faults every run, 3
    // starts then failed; a 4th start is refused
    // -EAGAIN and the node stays up.
    fault_all(4, 8);
    if sdk::spawn(IMAGE_FAULT, 0, SVC_FAULT) != Err(Error(EAGAIN)) {
        bad();
    }
    // oksvc heartbeat service: spawn once, leave
    // running; sleep 64 so the boot heartbeat lands
    // before the exact status words pin heartbeats=1
    // (1024-tick period: no second beat in the demo).
    if !spawn_service(services, SVC_OK) {
        return false;
    }
    sleep_exact(64);
    // oncesvc (never): one run exits 7, restart
    // refused -EPERM (policy-never).
    spawn_wait(IMAGE_EXIT7, 0, SVC_ONCE, 7);
    if sdk::spawn(IMAGE_EXIT7, 0, SVC_ONCE) != Err(Error(EPERM)) {
        bad();
    }
    true
}

#[no_mangle]
pub extern "C" fn _start(pid: u64, magic: u64) -> ! {
    if pid != 1 || !sdk::verify_entry(pid, magic) || sdk::getpid() != 1 {
        bad();
    }
    let demo = sdk::init_boot_flags() & INIT_BOOT_FLAG_DEMO != 0;
    let mut services = Services::default();
    if demo {
        validation_script(magic);
    }
    // Console service (recv grant channel 0), then the
    // banner write is IPC to it. A refused console
    // spawn still attempts the banner (the blob's
    // sequence) and faults on its -EPIPE.
    match spawn_child(IMAGE_CONSOLE, 16, 0) {
        Ok(console_pid) => services.console_pid = console_pid,
        Err(_) => services.console_pid = 0,
    }
    out()[..BANNER.len()].copy_from_slice(BANNER);
    write_exact(&out()[..BANNER.len()]);
    if services.console_pid == 0 {
        bad();
    }
    if demo {
        if !validation_services(&mut services) {
            operator_loop(&mut services, demo);
        }
    } else if !spawn_service(&mut services, SVC_OK) {
        // Degraded boot: svc: error already replied;
        // serve the operator loop without services.
        operator_loop(&mut services, demo);
    }
    // netsvc (supervised ring-3 net service): acks
    // [0xd0, pid, present] and stays running for the
    // operator net commands.
    if !spawn_service(&mut services, SVC_NET) {
        operator_loop(&mut services, demo);
    }
    if msg()[2] > 1 {
        bad();
    }
    if demo {
        svc_status_exact();
    }
    operator_loop(&mut services, demo)
}
