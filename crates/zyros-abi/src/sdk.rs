// SPDX-License-Identifier: MIT OR Apache-2.0
//! AD-09 (ADR-107): the typed userspace SDK over the
//! frozen ABI (v0.17 since D-01, ADR-119, which adds
//! the device inventory selector; FS-01, ADR-118, adds
//! the named-object store wrappers below). Enabled with the `sdk` cargo
//! feature; the kernel builds this crate without it and
//! sees only the numeric contract in `numbers`.
//!
//! Every wrapper is exactly one `int 0x80` syscall with
//! the documented register convention (rax = number,
//! rdi/rsi/rdx = arguments, rax = result); the SDK adds
//! no syscalls, no allocation and no hidden state, so a
//! program's syscall/resume accounting is identical to
//! hand-written gates. Negative results decode to
//! [`Error`] carrying the frozen errno value.

use crate::*;

/// A frozen ABI errno (see `numbers`): the kernel
/// returns `-errno` in rax, the SDK surfaces `errno`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Error(pub i64);

impl Error {
    /// Decode a raw syscall result: non-negative is the
    /// value, negative is `-errno`.
    pub fn decode(raw: u64) -> Result<u64, Error> {
        let signed = raw as i64;
        if signed < 0 {
            Err(Error(-signed))
        } else {
            Ok(raw)
        }
    }
}

/// One raw `int 0x80` gate. Prefer the typed wrappers;
/// this exists for syscalls without one yet.
///
/// # Safety
/// Arguments must satisfy the ABI contract for
/// `number` (valid user pointers for copy-in/out,
/// bounded lengths); the kernel validates and returns
/// `-errno` on violation, never trusting the caller.
#[cfg(target_arch = "x86_64")]
pub unsafe fn raw_syscall(number: u64, arg0: u64, arg1: u64, arg2: u64) -> u64 {
    let result: u64;
    // SAFETY: the gate is the documented syscall entry;
    // rcx/r11 are clobbered by the transition.
    unsafe {
        core::arch::asm!(
            "int 0x80",
            inlateout("rax") number => result,
            in("rdi") arg0,
            in("rsi") arg1,
            in("rdx") arg2,
            lateout("rcx") _,
            lateout("r11") _,
        );
    }
    result
}

/// Terminate this process with `code`. Never returns.
pub fn exit(code: u64) -> ! {
    // SAFETY: exit takes a plain integer, no pointers.
    unsafe {
        raw_syscall(SYS_EXIT, code, 0, 0);
    }
    loop {
        core::hint::spin_loop();
    }
}

/// This process's pid.
pub fn getpid() -> u64 {
    // SAFETY: no arguments, no pointers.
    unsafe { raw_syscall(SYS_GETPID, 0, 0, 0) }
}

/// USR-03 (ADR-157): this process's uid (init and
/// legacy services are root, 0; a child inherits its
/// parent's uid unless init spawned it with
/// [`spawn_as`]).
pub fn getuid() -> u64 {
    // SAFETY: no arguments, no pointers.
    unsafe { raw_syscall(SYS_GETUID, 0, 0, 0) }
}

/// USR-03: root-only audited uid transition. A
/// non-root caller is `-EPERM` with its uid
/// unchanged; the target must be an enabled user
/// (`-ENOENT` unknown, `-EACCES` disabled). Identity
/// is operator-selected, never authenticated.
pub fn setuid(uid: u64) -> Result<u64, Error> {
    // SAFETY: plain integer argument.
    Error::decode(unsafe { raw_syscall(SYS_SETUID, uid, 0, 0) })
}

/// USR-03: spawn embedded image `image` with grant
/// mask `grants` under enabled user `uid`.
/// Init/root-only and unsupervised; refusals mirror
/// [`spawn`] plus `-ENOENT`/`-EACCES` for an
/// unknown/disabled uid. Returns the child pid.
pub fn spawn_as(image: u64, grants: u64, uid: u64) -> Result<u64, Error> {
    // SAFETY: plain integer arguments.
    Error::decode(unsafe { raw_syscall(SYS_SPAWN_AS, image, grants, uid) })
}

/// Write `bytes` (1..=IPC_MSG_BYTES) to the console
/// service. The slice must live in a writable NX leaf:
/// syscall copy-in rejects rodata, so copy constants
/// into a RW buffer first (as `hello` does).
pub fn write_console(bytes: &[u8]) -> Result<usize, Error> {
    // SAFETY: ptr/len describe the caller's own slice;
    // the kernel copy-in validates the leaf.
    let raw = unsafe { raw_syscall(SYS_WRITE, bytes.as_ptr() as u64, bytes.len() as u64, 0) };
    Error::decode(raw).map(|value| value as usize)
}

/// Voluntarily yield the rest of this dispatch.
/// Returns the raw result (0 on success) so a caller
/// with an exactness obligation (init) can check it;
/// ignoring it is fine.
pub fn yield_now() -> u64 {
    // SAFETY: no arguments, no pointers.
    unsafe { raw_syscall(SYS_YIELD, 0, 0, 0) }
}

/// Sleep for `ticks` scheduler ticks. Returns the raw
/// result (0 on wake) for exactness-checking callers.
pub fn sleep(ticks: u64) -> u64 {
    // SAFETY: plain integer argument.
    unsafe { raw_syscall(SYS_SLEEP, ticks, 0, 0) }
}

/// Send one IPC message (1..=IPC_MSG_BYTES) on
/// `channel`; the caller must hold the send grant.
/// Same writable-leaf rule as [`write_console`].
pub fn send(channel: u64, bytes: &[u8]) -> Result<usize, Error> {
    // SAFETY: ptr/len describe the caller's own slice.
    let raw = unsafe { raw_syscall(SYS_SEND, channel, bytes.as_ptr() as u64, bytes.len() as u64) };
    Error::decode(raw).map(|value| value as usize)
}

/// Receive one IPC message on `channel` into `buffer`
/// (cap must equal IPC_MSG_BYTES exactly); blocks
/// until a message arrives. Returns the message
/// length.
pub fn recv(channel: u64, buffer: &mut [u8]) -> Result<usize, Error> {
    // SAFETY: ptr/len describe the caller's own buffer.
    let raw = unsafe {
        raw_syscall(
            SYS_RECV,
            channel,
            buffer.as_mut_ptr() as u64,
            buffer.len() as u64,
        )
    };
    Error::decode(raw).map(|value| value as usize)
}

/// IPC-01 (ADR-162): one `ipc_policy` operation
/// (set/get/delegate/audit-drain; see numbers for
/// the packed argument contract). Channel authority
/// is grant plus owner/group/other mode bits,
/// enforced in the kernel.
pub fn ipc_policy(op: u64, channel: u64, arg: u64) -> Result<u64, Error> {
    // SAFETY: plain integer arguments.
    Error::decode(unsafe { raw_syscall(SYS_IPC_POLICY, op, channel, arg) })
}

/// NET-01 (ADR-112) frame-pipe wrappers for the
/// GRANT_NET holder. Each is exactly one gate, like
/// every wrapper above; the writable-leaf rule for
/// copy-in applies to `net_send`'s slice.

/// Send one raw Ethernet frame (14..=1514 bytes).
/// `-EAGAIN` is the bounded TX queue refusing (every
/// buffer device-owned, or link down): counted
/// classed in the kernel, retry is the caller's.
pub fn net_send(frame: &[u8]) -> Result<usize, Error> {
    // SAFETY: ptr/len describe the caller's own slice.
    let raw = unsafe { raw_syscall(SYS_NET_SEND, frame.as_ptr() as u64, frame.len() as u64, 0) };
    Error::decode(raw).map(|value| value as usize)
}

/// Block for one inbound frame into `buffer` (cap
/// must be the 1514-byte maximum frame), at most
/// `deadline_ticks` ticks (0 = 64 default, 1..=512
/// explicit, above is `-EINVAL`). `-EAGAIN` is the
/// per-wait deadline expiring with no frame.
pub fn net_recv(buffer: &mut [u8], deadline_ticks: u64) -> Result<usize, Error> {
    // SAFETY: ptr/len describe the caller's own buffer.
    let raw = unsafe {
        raw_syscall(
            SYS_NET_RECV,
            buffer.as_mut_ptr() as u64,
            buffer.len() as u64,
            deadline_ticks,
        )
    };
    Error::decode(raw).map(|value| value as usize)
}

/// This node's MAC packed little-endian, or
/// `-ENOENT` when no NIC is present.
pub fn net_mac() -> Result<u64, Error> {
    // SAFETY: no arguments, no pointers.
    Error::decode(unsafe { raw_syscall(SYS_NET_MAC, 0, 0, 0) })
}

/// One NET-01 `net_info` selector value (link state,
/// tick clock, backpressure counters). Unknown
/// selector is `-EINVAL`; no grant is `-EPERM`.
pub fn net_info(selector: u64) -> Result<u64, Error> {
    // SAFETY: plain integer argument.
    Error::decode(unsafe { raw_syscall(SYS_NET_INFO, selector, 0, 0) })
}

/// USR-01 (ADR-116) init-only wrappers. Each is
/// exactly one gate over an existing frozen number;
/// the kernel refuses non-init callers with `-EPERM`.
/// Negative results decode to [`Error`] as everywhere
/// in this SDK, so a refused spawn can never be
/// mistaken for a pid (FIX-07 signed handling).

/// Spawn embedded image `image` with grant mask
/// `grants`; `service` is 0 for unsupervised or a
/// supervisor table id whose image/grants must match
/// exactly. Returns the child pid.
pub fn spawn(image: u64, grants: u64, service: u64) -> Result<u64, Error> {
    // SAFETY: plain integer arguments.
    Error::decode(unsafe { raw_syscall(SYS_SPAWN, image, grants, service) })
}

/// Block until child `pid` is a zombie, reap it and
/// return its exit status (exit code, or 256 + fault
/// vector for a killed child). `-ECHILD` when `pid`
/// is not an unreaped child of the caller.
pub fn wait(pid: u64) -> Result<u64, Error> {
    // SAFETY: plain integer argument.
    Error::decode(unsafe { raw_syscall(SYS_WAIT, pid, 0, 0) })
}

/// Packed supervisor status word for service `id`
/// (state | restarts<<8 | starts<<16 |
/// heartbeats<<24 | last_status<<32).
pub fn svc_status(id: u64) -> Result<u64, Error> {
    // SAFETY: plain integer argument.
    Error::decode(unsafe { raw_syscall(SYS_SVC_STATUS, id, 0, 0) })
}

/// Block for one operator console line into `buffer`
/// (cap must equal IPC_MSG_BYTES exactly) and return
/// the parsed command code. An unknown/empty line is
/// `Err(Error(EINVAL))` with the line still copied.
pub fn opcmd(buffer: &mut [u8]) -> Result<u64, Error> {
    // SAFETY: ptr/len describe the caller's own buffer.
    let raw = unsafe {
        raw_syscall(
            SYS_OPCMD,
            buffer.as_mut_ptr() as u64,
            buffer.len() as u64,
            0,
        )
    };
    Error::decode(raw)
}

/// Terminate child `pid` (zombie status 256 + 9),
/// blocking until delivery when needed.
pub fn kill(pid: u64) -> Result<u64, Error> {
    // SAFETY: plain integer argument.
    Error::decode(unsafe { raw_syscall(SYS_KILL, pid, 0, 0) })
}

/// Record a power request (`POWER_SHUTDOWN` or
/// `POWER_REBOOT`); the mechanism runs after init
/// stops the console service and exits clean.
pub fn power(request: u64) -> Result<u64, Error> {
    // SAFETY: plain integer argument.
    Error::decode(unsafe { raw_syscall(SYS_POWER, request, 0, 0) })
}

/// Write the persistent note (1..=64 printable ASCII,
/// appended and flushed before returning its length).
/// `-EPERM` is a recovery-mount refusal, `-EAGAIN`
/// the storage quota, `-EIO`/`-ETIMEDOUT` contained
/// device failure (FIX-06/REC-01).
pub fn store_write_note(bytes: &[u8]) -> Result<usize, Error> {
    // SAFETY: ptr/len describe the caller's own slice.
    let raw = unsafe {
        raw_syscall(
            SYS_STORE,
            STORE_WRITE_NOTE,
            bytes.as_ptr() as u64,
            bytes.len() as u64,
        )
    };
    Error::decode(raw).map(|value| value as usize)
}

/// Read the persistent note into `buffer` (cap 64),
/// returning its length or `-ENOENT` when none is
/// stored.
pub fn store_read_note(buffer: &mut [u8]) -> Result<usize, Error> {
    // SAFETY: ptr/len describe the caller's own buffer.
    let raw = unsafe {
        raw_syscall(
            SYS_STORE,
            STORE_READ_NOTE,
            buffer.as_mut_ptr() as u64,
            buffer.len() as u64,
        )
    };
    Error::decode(raw).map(|value| value as usize)
}

/// FS-01 (ADR-118) named objects over `store`, init-only.
/// `buffer` must be exactly `FS_BUFFER_BYTES` writable
/// bytes (the kernel validates the whole span); the
/// wrappers pack the documented input shape into it.
/// A wrong buffer length is `-EINVAL` from the SDK
/// without a syscall, so accounting stays exact.

/// Create or replace object `name` with `data`
/// (0..=192 arbitrary bytes), appended and flushed
/// before returning the data length. `-EPERM`
/// recovery/read-only mount, `-ENOSPC` capacity,
/// `-EAGAIN` storage quota, `-EIO`/`-ETIMEDOUT`
/// contained device failure.
pub fn store_fs_put(buffer: &mut [u8], name: &[u8], data: &[u8]) -> Result<usize, Error> {
    if buffer.len() != FS_BUFFER_BYTES
        || name.is_empty()
        || name.len() > OBJECT_NAME_MAX_BYTES
        || data.len() > OBJECT_DATA_MAX_BYTES
    {
        return Err(Error(EINVAL));
    }
    buffer[0] = name.len() as u8;
    buffer[1..1 + name.len()].copy_from_slice(name);
    buffer[1 + name.len()..1 + name.len() + data.len()].copy_from_slice(data);
    // SAFETY: ptr/len describe the caller's own buffer.
    let raw = unsafe {
        raw_syscall(
            SYS_STORE,
            STORE_FS_PUT,
            buffer.as_mut_ptr() as u64,
            (1 + name.len() + data.len()) as u64,
        )
    };
    Error::decode(raw).map(|value| value as usize)
}

/// Read object `name` into `buffer` (data at the buffer
/// start), returning its length or `-ENOENT`.
pub fn store_fs_get(buffer: &mut [u8], name: &[u8]) -> Result<usize, Error> {
    if buffer.len() != FS_BUFFER_BYTES || name.is_empty() || name.len() > OBJECT_NAME_MAX_BYTES {
        return Err(Error(EINVAL));
    }
    buffer[..name.len()].copy_from_slice(name);
    // SAFETY: ptr/len describe the caller's own buffer.
    let raw = unsafe {
        raw_syscall(
            SYS_STORE,
            STORE_FS_GET,
            buffer.as_mut_ptr() as u64,
            name.len() as u64,
        )
    };
    Error::decode(raw).map(|value| value as usize)
}

/// List objects into `buffer` as `name:len` entries
/// joined by single spaces, returning that length
/// (0 when no objects are stored).
pub fn store_fs_list(buffer: &mut [u8]) -> Result<usize, Error> {
    if buffer.len() != FS_BUFFER_BYTES {
        return Err(Error(EINVAL));
    }
    // SAFETY: ptr describes the caller's own buffer.
    let raw = unsafe { raw_syscall(SYS_STORE, STORE_FS_LIST, buffer.as_mut_ptr() as u64, 0) };
    Error::decode(raw).map(|value| value as usize)
}

/// Delete object `name`, appended and flushed before
/// returning 0; `-ENOENT` when it is not present.
pub fn store_fs_delete(buffer: &mut [u8], name: &[u8]) -> Result<usize, Error> {
    if buffer.len() != FS_BUFFER_BYTES || name.is_empty() || name.len() > OBJECT_NAME_MAX_BYTES {
        return Err(Error(EINVAL));
    }
    buffer[..name.len()].copy_from_slice(name);
    // SAFETY: ptr/len describe the caller's own buffer.
    let raw = unsafe {
        raw_syscall(
            SYS_STORE,
            STORE_FS_DELETE,
            buffer.as_mut_ptr() as u64,
            name.len() as u64,
        )
    };
    Error::decode(raw).map(|value| value as usize)
}

/// STO-19: store a multi-sector generated-pattern
/// object of `total_len` bytes (1..=3840); chunk
/// sectors flush before the header record, which is
/// flushed and read back before returning total_len.
pub fn store_fs_put_big(buffer: &mut [u8], name: &[u8], total_len: usize) -> Result<usize, Error> {
    if buffer.len() != FS_BUFFER_BYTES
        || name.is_empty()
        || name.len() > OBJECT_NAME_MAX_BYTES
        || total_len == 0
        || total_len > BIG_OBJECT_MAX_BYTES
    {
        return Err(Error(EINVAL));
    }
    buffer[0] = name.len() as u8;
    buffer[1..1 + name.len()].copy_from_slice(name);
    buffer[1 + name.len()..3 + name.len()].copy_from_slice(&(total_len as u16).to_le_bytes());
    // SAFETY: ptr/len describe the caller's own buffer.
    let raw = unsafe {
        raw_syscall(
            SYS_STORE,
            STORE_FS_PUT_BIG,
            buffer.as_mut_ptr() as u64,
            (3 + name.len()) as u64,
        )
    };
    Error::decode(raw).map(|value| value as usize)
}

/// STO-19: validate the big object `name`; on success
/// returns total_len and the buffer holds
/// `[total_len u16 LE][total_crc u32 LE][chunks u8]`.
pub fn store_fs_get_big(buffer: &mut [u8], name: &[u8]) -> Result<usize, Error> {
    if buffer.len() != FS_BUFFER_BYTES || name.is_empty() || name.len() > OBJECT_NAME_MAX_BYTES {
        return Err(Error(EINVAL));
    }
    buffer[..name.len()].copy_from_slice(name);
    // SAFETY: ptr/len describe the caller's own buffer.
    let raw = unsafe {
        raw_syscall(
            SYS_STORE,
            STORE_FS_GET_BIG,
            buffer.as_mut_ptr() as u64,
            name.len() as u64,
        )
    };
    Error::decode(raw).map(|value| value as usize)
}

/// VFS-01 (ADR-154): one directory/path operation
/// over the named-object store. `subop` is a
/// `VFS_OP_*` constant; `payload` is the put data,
/// rename target path, or putbig `total_len u16 LE`
/// (empty for the other subops). List/stat/get/
/// getbig results land at the buffer start.
pub fn store_fs_vfs(
    buffer: &mut [u8],
    subop: u8,
    path: &[u8],
    payload: &[u8],
) -> Result<usize, Error> {
    if buffer.len() != FS_BUFFER_BYTES
        || path.is_empty()
        || path.len() > VFS_PATH_MAX_BYTES
        || 2 + path.len() + payload.len() > FS_BUFFER_BYTES
    {
        return Err(Error(EINVAL));
    }
    buffer[0] = subop;
    buffer[1] = path.len() as u8;
    buffer[2..2 + path.len()].copy_from_slice(path);
    buffer[2 + path.len()..2 + path.len() + payload.len()].copy_from_slice(payload);
    // SAFETY: ptr/len describe the caller's own buffer.
    let raw = unsafe {
        raw_syscall(
            SYS_STORE,
            STORE_FS_VFS,
            buffer.as_mut_ptr() as u64,
            (2 + path.len() + payload.len()) as u64,
        )
    };
    Error::decode(raw).map(|value| value as usize)
}

/// USR-02 (ADR-155): one user/owner/mode operation
/// over the named-object store. `subop` is a
/// `USER_OP_*` constant; `arg` is a user name, an
/// absolute path, or empty for list; `payload` is
/// the per-subop input documented in the numbers
/// module. List/meta/read-as results land at the
/// buffer start. Identity is operator-selected,
/// never authenticated.
pub fn store_users(
    buffer: &mut [u8],
    subop: u8,
    arg: &[u8],
    payload: &[u8],
) -> Result<usize, Error> {
    if buffer.len() != FS_BUFFER_BYTES
        || arg.len() > VFS_PATH_MAX_BYTES
        || 2 + arg.len() + payload.len() > FS_BUFFER_BYTES
    {
        return Err(Error(EINVAL));
    }
    buffer[0] = subop;
    buffer[1] = arg.len() as u8;
    buffer[2..2 + arg.len()].copy_from_slice(arg);
    buffer[2 + arg.len()..2 + arg.len() + payload.len()].copy_from_slice(payload);
    // SAFETY: ptr/len describe the caller's own buffer.
    let raw = unsafe {
        raw_syscall(
            SYS_STORE,
            STORE_USERS,
            buffer.as_mut_ptr() as u64,
            (2 + arg.len() + payload.len()) as u64,
        )
    };
    Error::decode(raw).map(|value| value as usize)
}

/// SVC-02 (ADR-159): one service-unit operation
/// over the named-object store, init-only. `subop`
/// is a `UNIT_OP_*` constant; `arg` is the unit
/// name (empty for list); `payload` is the
/// per-subop input documented in the numbers
/// module. List results land at the buffer start.
pub fn store_units(
    buffer: &mut [u8],
    subop: u8,
    arg: &[u8],
    payload: &[u8],
) -> Result<usize, Error> {
    if buffer.len() != FS_BUFFER_BYTES
        || arg.len() > 12
        || 2 + arg.len() + payload.len() > FS_BUFFER_BYTES
    {
        return Err(Error(EINVAL));
    }
    buffer[0] = subop;
    buffer[1] = arg.len() as u8;
    buffer[2..2 + arg.len()].copy_from_slice(arg);
    buffer[2 + arg.len()..2 + arg.len() + payload.len()].copy_from_slice(payload);
    // SAFETY: ptr/len describe the caller's own buffer.
    let raw = unsafe {
        raw_syscall(
            SYS_STORE,
            STORE_UNITS,
            buffer.as_mut_ptr() as u64,
            (2 + arg.len() + payload.len()) as u64,
        )
    };
    Error::decode(raw).map(|value| value as usize)
}

/// LOG-01 (ADR-160): one system-log operation,
/// init-only. `subop` is a `LOG_OP_*` constant;
/// `payload` is the per-subop input documented in
/// the numbers module. List results land at the
/// buffer start.
pub fn store_log(buffer: &mut [u8], subop: u8, payload: &[u8]) -> Result<usize, Error> {
    if buffer.len() != FS_BUFFER_BYTES || 2 + payload.len() > FS_BUFFER_BYTES {
        return Err(Error(EINVAL));
    }
    buffer[0] = subop;
    buffer[1] = 0;
    buffer[2..2 + payload.len()].copy_from_slice(payload);
    // SAFETY: ptr/len describe the caller's own buffer.
    let raw = unsafe {
        raw_syscall(
            SYS_STORE,
            STORE_LOG,
            buffer.as_mut_ptr() as u64,
            (2 + payload.len()) as u64,
        )
    };
    Error::decode(raw).map(|value| value as usize)
}

/// STO-01 (ADR-124) confirmed disk format/repair,
/// init-only. Erases every storage slot and writes a
/// fresh record (new node identity) before returning
/// 0; only a recovery mount (corrupt,
/// unsupported-version, read-only) is eligible.
/// `-EPERM` is a writable/fresh/absent mount refusal,
/// `-EIO`/`-ETIMEDOUT` contained device failure. The
/// caller is responsible for explicit operator
/// confirmation before this destructive call.
pub fn store_format() -> Result<u64, Error> {
    // SAFETY: plain integer arguments.
    Error::decode(unsafe { raw_syscall(SYS_STORE, STORE_FORMAT, 0, 0) })
}

/// STO-07 (ADR-140) consent-gated journaled format of
/// the ready plan's data partition, init-only.
/// `suffix` is the 8 lowercase hex digits from the
/// boot install-plan record; the caller is responsible
/// for explicit operator consent (the exact
/// `install INSTALL ZYROS <suffix>` line) before this
/// destructive call. `-EPERM` blocked plan or wrong
/// suffix (zero writes), `-EBUSY` already formatted
/// or corrupt journal (zero writes),
/// `-EIO`/`-ETIMEDOUT` contained device failure.
pub fn store_install_format(suffix: &[u8]) -> Result<u64, Error> {
    if suffix.len() != 8 {
        return Err(Error(EINVAL));
    }
    // SAFETY: ptr/len describe the caller's own buffer.
    Error::decode(unsafe {
        raw_syscall(
            SYS_STORE,
            STORE_INSTALL_FORMAT,
            suffix.as_ptr() as u64,
            suffix.len() as u64,
        )
    })
}

/// STO-17 (ADR-150) consent-gated primary-GPT repair
/// from a validated backup GPT, init-only. `suffix`
/// is the 8 lowercase hex digits from the boot
/// install-plan record; the caller is responsible for
/// explicit operator consent (the exact
/// `repair-gpt REPAIR GPT <suffix>` line) before this
/// destructive call. `-EPERM` blocked plan or wrong
/// suffix (zero writes), `-EBUSY` primary already
/// valid or no repair facts (zero writes),
/// `-EIO`/`-ETIMEDOUT` contained device failure.
pub fn store_gpt_repair(suffix: &[u8]) -> Result<u64, Error> {
    if suffix.len() != 8 {
        return Err(Error(EINVAL));
    }
    // SAFETY: ptr/len describe the caller's own buffer.
    Error::decode(unsafe {
        raw_syscall(
            SYS_STORE,
            STORE_GPT_REPAIR,
            suffix.as_ptr() as u64,
            suffix.len() as u64,
        )
    })
}

/// Format one node line into `buffer` (cap must equal
/// NODE_LINE_BYTES exactly): selector
/// `NODE_OP_HEALTH`, `NODE_OP_STATUS`,
/// `NODE_OP_DEVICE`, `NODE_OP_AGENT` or
/// `NODE_OP_FABRIC` (binary summary). Returns the
/// variable line length, never truncated (FIX-05).
pub fn node_line(buffer: &mut [u8], selector: u64) -> Result<usize, Error> {
    // SAFETY: ptr/len describe the caller's own buffer.
    let raw = unsafe {
        raw_syscall(
            SYS_NODE,
            buffer.as_mut_ptr() as u64,
            buffer.len() as u64,
            selector,
        )
    };
    Error::decode(raw).map(|value| value as usize)
}

/// Operator lifecycle intent for service `id`:
/// `SVC_CONTROL_START`/`STOP`/`RESTART`. The
/// supervisor validates and records it; init then
/// executes the accepted intent.
pub fn svc_control(op: u64, id: u64) -> Result<u64, Error> {
    // SAFETY: plain integer arguments.
    Error::decode(unsafe { raw_syscall(SYS_SVC_CONTROL, op, id, 0) })
}

/// Versioned `net_status` query (NW-04): version 2
/// selectors return the header word or one full
/// 64-bit counter; version 0 selector 0 is the legacy
/// packed word. Absent NIC answers present=0 with
/// zero counters, never an error.
pub fn net_status(version: u64, selector: u64) -> Result<u64, Error> {
    // SAFETY: plain integer arguments.
    Error::decode(unsafe { raw_syscall(SYS_NET_STATUS, version, selector, 0) })
}

/// The init boot-flags word the kernel published at
/// `DATA_VA + INIT_BOOT_FLAGS_OFFSET` (USR-01). Only
/// init's data page carries it; other processes read
/// the zero their loader left there.
pub fn init_boot_flags() -> u64 {
    // SAFETY: DATA_VA is the loader-published data page
    // in every process window (entry ABI v1).
    unsafe { core::ptr::read_volatile((DATA_VA + INIT_BOOT_FLAGS_OFFSET) as *const u64) }
}

/// Entry ABI v1 check every program performs first:
/// the loader-published magic/pid slots at `DATA_VA`
/// must agree with the entry registers.
pub fn verify_entry(pid: u64, magic: u64) -> bool {
    if magic == 0 {
        return false;
    }
    // SAFETY: DATA_VA is the loader-published data page
    // in every process window (entry ABI v1).
    unsafe {
        core::ptr::read_volatile(DATA_VA as *const u64) == magic
            && core::ptr::read_volatile((DATA_VA + 8) as *const u64) == pid
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_decode_is_exact() {
        assert_eq!(Error::decode(0), Ok(0));
        assert_eq!(Error::decode(43), Ok(43));
        assert_eq!(Error::decode((-EPERM) as u64), Err(Error(EPERM)));
        assert_eq!(Error::decode((-EAGAIN) as u64), Err(Error(EAGAIN)));
        assert_eq!(Error::decode((-ENOSYS) as u64), Err(Error(ENOSYS)));
    }
}
