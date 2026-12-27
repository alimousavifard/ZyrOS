// SPDX-License-Identifier: MIT OR Apache-2.0
//! PERF-10 (ADR-105): oksvc, the first supervised service
//! migrated from a hand-laid blob image to an independent
//! Rust userspace program. It keeps image id 8, the
//! supervisor table entry, grants and wire format of the
//! blob it replaces: one heartbeat message
//! `[0xb0, pid, 0, ...]` on the console-in channel
//! (channel 1), then exit 0. The supervisor counts the
//! heartbeat, init receives the message and checks the pid
//! byte, and the restart policy (`always`, one restart)
//! is unchanged. Entry ABI v1: `rdi = pid`,
//! `rsi = process magic`, `rsp = STACK_TOP`.
#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;
use core::ptr::{addr_of, addr_of_mut, read_volatile};

/// Heartbeat frame, in the RW segment because syscall
/// copy-in requires a writable NX leaf.
static mut FRAME: [u8; 8] = [0; 8];

/// Console-in channel: the heartbeat channel the
/// supervisor grant (`grant_send(CHAN_CONSOLE_IN)`) names.
const CHAN_CONSOLE_IN: u64 = 1;
/// Data-page slots the loader publishes for every process:
/// magic at `DATA_VA`, pid at `DATA_VA + 8` (as the blob
/// checked before its heartbeat).
const DATA_VA: u64 = 0x401000;
const HEARTBEAT_TAG: u8 = 0xb0;

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

/// One `int 0x80` syscall: rax = number, rdi/rsi/rdx =
/// arguments, rax = result.
unsafe fn syscall(number: u64, arg0: u64, arg1: u64, arg2: u64) -> u64 {
    let result: u64;
    // SAFETY: the gate is the documented syscall entry;
    // rcx/r11 are clobbered by the transition.
    unsafe {
        asm!(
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

unsafe fn exit(code: u64) -> ! {
    // SAFETY: exit never returns; the loop only satisfies
    // the diverging type if the gate ever did.
    unsafe {
        syscall(zyros_abi::SYS_EXIT, code, 0, 0);
    }
    loop {
        core::hint::spin_loop();
    }
}

#[no_mangle]
pub extern "C" fn _start(pid: u64, magic: u64) -> ! {
    // SAFETY: single-threaded ring-3 entry; FRAME is this
    // process's own RW page and the syscall copies from it
    // synchronously.
    unsafe {
        // Blob parity (PERF-10): verify the loader-published
        // magic/pid and getpid before the heartbeat, so the
        // migration keeps the exact syscall/resume accounting
        // the validation totals pin.
        if magic == 0
            || read_volatile(DATA_VA as *const u64) != magic
            || read_volatile((DATA_VA + 8) as *const u64) != pid
            || syscall(zyros_abi::SYS_GETPID, 0, 0, 0) != pid
        {
            exit(94);
        }
        let frame = addr_of_mut!(FRAME);
        (*frame)[0] = HEARTBEAT_TAG;
        (*frame)[1] = pid as u8;
        let sent = syscall(
            zyros_abi::SYS_SEND,
            CHAN_CONSOLE_IN,
            addr_of!(FRAME) as u64,
            8,
        );
        if sent != 8 {
            // Distinct failure status: the wait status names
            // the broken heartbeat obligation.
            exit(95);
        }
        exit(0);
    }
}
