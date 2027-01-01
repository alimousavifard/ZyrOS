// SPDX-License-Identifier: MIT OR Apache-2.0
//! USR-03 (ADR-157) uid probe, embedded as image 14
//! and spawned by init under an operator-selected
//! uid (`spawn-as <user>`). Identity is
//! operator-selected, never authenticated: this
//! program proves from ring 3 that the kernel, not
//! the shell, enforces the descriptor uid.
//!
//! One bounded run, results on one console line:
//! `uidprobe uid=<n> alice=<r> bob=<r> fabric=<r>
//! write=<r> setuid=<r> uid2=<n>` where each `<r>` is
//! `ok`, `denied` (-EACCES), `perm` (-EPERM) or
//! `e<errno>`. It reads alice's and bob's secret
//! files through the VFS store op, tries the flat
//! `fabric.key` object, writes its own probe file in
//! alice's home, then attempts `setuid(0)` last (a
//! root probe's transition to root is the audited
//! no-op; a non-root probe must be refused with its
//! uid unchanged, which `uid2` reports). Exit 0 when
//! every check completed, whatever the decisions;
//! the decisions themselves are the evidence.
#![no_std]
#![no_main]

use core::panic::PanicInfo;
use core::ptr::addr_of_mut;

use zyros_abi::sdk::{self, Error};
use zyros_abi::{
    EACCES, EPERM, IPC_DELEGATE_SEND, IPC_POLICY_DELEGATE, IPC_POLICY_GET, IPC_POLICY_SET,
    VFS_OP_GET, VFS_OP_PUT,
};

/// Store buffer (256 bytes) and console line buffer,
/// in the RW segment because syscall copy-in/out
/// requires a writable NX leaf.
static mut BUFFER: [u8; 256] = [0; 256];
static mut LINE: [u8; 192] = [0; 192];

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

fn buffer() -> &'static mut [u8; 256] {
    // SAFETY: single-threaded ring-3 probe; BUFFER is
    // this process's own RW page, one syscall at a time.
    unsafe { &mut *addr_of_mut!(BUFFER) }
}

fn line() -> &'static mut [u8; 192] {
    // SAFETY: see `buffer`.
    unsafe { &mut *addr_of_mut!(LINE) }
}

/// Class word for one syscall result.
fn class(result: Result<usize, Error>) -> &'static [u8] {
    match result {
        Ok(_) => b"ok",
        Err(Error(EACCES)) => b"denied",
        Err(Error(EPERM)) => b"perm",
        Err(_) => b"err",
    }
}

fn push(cursor: usize, bytes: &[u8]) -> usize {
    line()[cursor..cursor + bytes.len()].copy_from_slice(bytes);
    cursor + bytes.len()
}

fn push_dec(cursor: usize, mut value: u64) -> usize {
    let mut digits = [0u8; 20];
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
        line()[cursor] = digits[index];
        cursor += 1;
    }
    cursor
}

#[no_mangle]
pub extern "C" fn _start(pid: u64, magic: u64) -> ! {
    if !sdk::verify_entry(pid, magic) || sdk::getpid() != pid {
        sdk::exit(94);
    }
    let uid = sdk::getuid();
    let alice = class(sdk::store_fs_vfs(
        buffer(),
        VFS_OP_GET,
        b"/home/alice/asecret",
        &[],
    ));
    let bob = class(sdk::store_fs_vfs(
        buffer(),
        VFS_OP_GET,
        b"/home/bob/bsecret",
        &[],
    ));
    let fabric = class(sdk::store_fs_get(buffer(), b"fabric.key"));
    let write = class(sdk::store_fs_vfs(
        buffer(),
        VFS_OP_PUT,
        b"/home/alice/aprobe",
        b"probe",
    ));
    // IPC-01: channel 2 endpoint authority. The
    // payload claims uid=0; the kernel stamp (serial
    // record) is the descriptor uid regardless.
    let policy = sdk::ipc_policy(IPC_POLICY_GET, 2, 0).unwrap_or(0);
    buffer()[..5].copy_from_slice(b"uid=0");
    let ipc_send = class(sdk::send(2, &buffer()[..5]));
    let ipc_recv = class(sdk::recv(2, &mut buffer()[..128]));
    let ipc_delegate = class(
        sdk::ipc_policy(IPC_POLICY_DELEGATE, 2, 1 | (IPC_DELEGATE_SEND << 32))
            .map(|value| value as usize),
    );
    let ipc_set = class(sdk::ipc_policy(IPC_POLICY_SET, 2, policy).map(|value| value as usize));
    let setuid = class(sdk::setuid(0).map(|value| value as usize));
    let uid2 = sdk::getuid();
    let mut cursor = push(0, b"uidprobe uid=");
    cursor = push_dec(cursor, uid);
    cursor = push(cursor, b" alice=");
    cursor = push(cursor, alice);
    cursor = push(cursor, b" bob=");
    cursor = push(cursor, bob);
    cursor = push(cursor, b" fabric=");
    cursor = push(cursor, fabric);
    cursor = push(cursor, b" write=");
    cursor = push(cursor, write);
    cursor = push(cursor, b" setuid=");
    cursor = push(cursor, setuid);
    cursor = push(cursor, b" uid2=");
    cursor = push_dec(cursor, uid2);
    cursor = push(cursor, b"\n");
    if sdk::write_console(&line()[..cursor]) != Ok(cursor) {
        sdk::exit(95);
    }
    let mut cursor = push(0, b"ipcprobe uid=");
    cursor = push_dec(cursor, uid);
    cursor = push(cursor, b" ipc_send=");
    cursor = push(cursor, ipc_send);
    cursor = push(cursor, b" ipc_recv=");
    cursor = push(cursor, ipc_recv);
    cursor = push(cursor, b" ipc_delegate=");
    cursor = push(cursor, ipc_delegate);
    cursor = push(cursor, b" ipc_set=");
    cursor = push(cursor, ipc_set);
    cursor = push(cursor, b" ipc_owner=");
    cursor = push_dec(cursor, policy & 0xffff);
    cursor = push(cursor, b" ipc_gid=");
    cursor = push_dec(cursor, (policy >> 16) & 0xffff);
    cursor = push(cursor, b" ipc_mode=");
    cursor = push_dec(cursor, (policy >> 32) & 0xffff);
    cursor = push(cursor, b"\n");
    if sdk::write_console(&line()[..cursor]) != Ok(cursor) {
        sdk::exit(95);
    }
    sdk::exit(0);
}
