// SPDX-License-Identifier: MIT OR Apache-2.0
//! PERF-10 (ADR-105) oksvc, made the production
//! heartbeat service by SVC-01 (ADR-111). It keeps
//! image id 8, the supervisor table entry, grants and
//! heartbeat wire format `[0xb0, pid, 0, ...]` on the
//! console-in channel (channel 1), but no longer exits
//! after one beat: it sends a heartbeat, sleeps one
//! period, and repeats until stopped. The kernel
//! consumes heartbeat sends from a heartbeat service
//! (recorded, never queued to init), and the
//! supervisor stall deadline is four periods. There
//! is no clean-stop channel: an operator stop arms
//! the graceful-stop deadline and the dispatcher
//! escalates to a kill when it expires, which is the
//! designed stop path for this service. Entry ABI v1:
//! `rdi = pid`, `rsi = process magic`,
//! `rsp = STACK_TOP`.
#![no_std]
#![no_main]

use core::panic::PanicInfo;
use core::ptr::addr_of_mut;

/// Heartbeat frame, in the RW segment because syscall
/// copy-in requires a writable NX leaf.
static mut FRAME: [u8; 8] = [0; 8];

const HEARTBEAT_TAG: u8 = 0xb0;
/// SVC-01 heartbeat period in ticks. Must match
/// `HEARTBEAT_PERIOD_TICKS` in the kernel process
/// model (pinned by a source-audit test); the
/// supervisor window is four periods, and a boot
/// shorter than one period sees exactly one beat.
const HEARTBEAT_PERIOD_TICKS: u64 = 1024;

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
        // Verify the loader-published magic/pid and
        // getpid before the first heartbeat, so a
        // misloaded image fails classed instead of
        // beating under a wrong identity.
        if !zyros_abi::sdk::verify_entry(pid, magic) || zyros_abi::sdk::getpid() != pid {
            zyros_abi::sdk::exit(94);
        }
        let frame = addr_of_mut!(FRAME);
        (*frame)[0] = HEARTBEAT_TAG;
        (*frame)[1] = pid as u8;
        loop {
            if zyros_abi::sdk::send(zyros_abi::CHAN_CONSOLE_IN, &*frame) != Ok(8) {
                // Distinct failure status: the wait status
                // names the broken heartbeat obligation.
                zyros_abi::sdk::exit(95);
            }
            zyros_abi::sdk::sleep(HEARTBEAT_PERIOD_TICKS);
        }
    }
}
