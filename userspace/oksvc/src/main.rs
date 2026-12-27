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

use core::panic::PanicInfo;
use core::ptr::addr_of_mut;

/// Heartbeat frame, in the RW segment because syscall
/// copy-in requires a writable NX leaf.
static mut FRAME: [u8; 8] = [0; 8];

const HEARTBEAT_TAG: u8 = 0xb0;

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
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
        if !zyros_abi::sdk::verify_entry(pid, magic) || zyros_abi::sdk::getpid() != pid {
            zyros_abi::sdk::exit(94);
        }
        let frame = addr_of_mut!(FRAME);
        (*frame)[0] = HEARTBEAT_TAG;
        (*frame)[1] = pid as u8;
        if zyros_abi::sdk::send(zyros_abi::CHAN_CONSOLE_IN, &*frame) != Ok(8) {
            // Distinct failure status: the wait status names
            // the broken heartbeat obligation.
            zyros_abi::sdk::exit(95);
        }
        zyros_abi::sdk::exit(0);
    }
}
