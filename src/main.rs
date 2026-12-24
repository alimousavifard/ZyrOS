// SPDX-License-Identifier: MIT OR Apache-2.0
#![no_std]
#![no_main]

use core::panic::PanicInfo;

mod arch;
mod boot;
#[cfg(feature = "qemu-cr3-sustained-test")]
mod cr3s;
#[cfg(feature = "qemu-cr3-scheduler-test")]
mod cr3sched;
#[cfg(not(feature = "qemu-cr3-rollback-test"))]
mod gate;
mod memory;
#[cfg(any(feature = "qemu-user-process-test", feature = "qemu-user-preempt-test"))]
mod process;
#[cfg(feature = "qemu-kernel-sched-test")]
mod sched;
#[cfg(feature = "qemu-kernel-sched-policy-test")]
mod schedpol;
#[cfg(any(
    feature = "qemu-kernel-threads-test",
    feature = "qemu-kernel-sched-test",
    feature = "qemu-kernel-sched-policy-test"
))]
mod thread;
#[cfg(any(
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test"
))]
mod usermode;

/// Stable assembly-to-Rust kernel entry symbol.
#[no_mangle]
pub extern "C" fn zyros_kernel_main() -> ! {
    boot::orchestrator::run()
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    arch::x86_64::debugcon::write_str("[PANIC] ZYROS_KERNEL_PANIC\r\n");
    arch::x86_64::serial::write_str("\r\n[PANIC] ZyrOS kernel halted.\r\n");
    arch::x86_64::halt_forever()
}
