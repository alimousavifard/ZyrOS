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
#[cfg(zyros_unified)]
mod drivers;
#[cfg(any(
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    zyros_runtime
))]
mod execution;
/// STO-03 (ADR-136): bounded read-only FAT32 inspection model.
#[cfg(zyros_unified)]
mod fat;
#[cfg(not(feature = "qemu-cr3-rollback-test"))]
mod gate;
/// STO-02 (ADR-135): bounded read-only GPT discovery model.
#[cfg(zyros_unified)]
mod gpt;
/// STO-05 (ADR-138): target identity + dry-run install plan.
#[cfg(zyros_unified)]
mod install;
mod memory;
/// NW-02 (ADR-095): net protocol model declared in the
/// production guest for the kernel virtio-net adapter's
/// raw ARP self-test; same cfg as `storage`/`unified`.
#[cfg(zyros_unified)]
mod net;
#[cfg(any(
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    zyros_runtime
))]
mod process;
/// GATE-02a (ADR-084): production runtime state machine, normal
/// profile only. Every QEMU test feature implies one of the three
/// features above (asserted by tests/test_runtime_gate.py), so
/// this cfg is exactly "no isolated test profile" while the
/// telemetry-only normal boot still runs the runtime.
#[cfg(zyros_runtime)]
mod runtime;
#[cfg(feature = "qemu-kernel-sched-test")]
mod sched;
#[cfg(any(feature = "qemu-kernel-sched-policy-test", zyros_runtime))]
mod schedpol;
/// NV-07 (ADR-092): block layer, ramdisk and tiny append-slot
/// filesystem model; the guest virtio-blk adapter lives in the
/// unified production engine, so the cfg matches `unified`.
#[cfg(zyros_unified)]
mod storage;
#[cfg(any(
    feature = "qemu-kernel-threads-test",
    feature = "qemu-kernel-sched-test",
    feature = "qemu-kernel-sched-policy-test",
    zyros_runtime
))]
mod thread;
/// NV-01 (ADR-086): unified dispatcher model, isolated
/// `unified-sched` profile and normal boot (NV-01b).
#[cfg(zyros_unified)]
mod unified;
#[cfg(any(
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    zyros_runtime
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
    // PERF-03: flush queued records before the panic
    // record, then drain it (Error auto-drains too).
    arch::x86_64::serial::drain();
    arch::x86_64::serial::write_str("\r\n[PANIC] ZyrOS kernel halted.\r\n");
    arch::x86_64::serial::drain();
    arch::x86_64::halt_forever()
}
