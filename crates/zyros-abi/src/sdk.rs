// SPDX-License-Identifier: MIT OR Apache-2.0
//! AD-09 (ADR-107): the typed userspace SDK over the
//! frozen ABI v0.11. Enabled with the `sdk` cargo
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
pub fn yield_now() {
    // SAFETY: no arguments, no pointers.
    unsafe {
        raw_syscall(SYS_YIELD, 0, 0, 0);
    }
}

/// Sleep for `ticks` scheduler ticks.
pub fn sleep(ticks: u64) {
    // SAFETY: plain integer argument.
    unsafe {
        raw_syscall(SYS_SLEEP, ticks, 0, 0);
    }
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
/// (at most IPC_MSG_BYTES); blocks until a message
/// arrives. Returns the message length.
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
