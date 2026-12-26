// SPDX-License-Identifier: MIT OR Apache-2.0
pub mod activation;
pub mod activation_readiness;
pub mod address_space;
pub mod borrowed_frame;
// The one-shot integration experiment and its 136 KiB workspaces are QEMU-only.
#[cfg(feature = "qemu-buddy-page-table-test")]
pub mod buddy_page_table;
pub mod cpu;
pub mod debugcon;
pub mod descriptor_tables;
pub mod direct_map;
pub mod entry;
pub mod exceptions;
pub mod frame_provider;
pub mod interrupts;
pub mod kernel_address_space;
pub mod kernel_image;
pub mod kernel_mapping;
pub mod kernel_region;
pub mod memory_inventory;
pub mod paging_build;
pub mod paging_inspect;
pub mod pat;
#[cfg(any(
    feature = "qemu-pm-clock-test",
    feature = "qemu-lapic-calibration-test",
    feature = "qemu-lapic-prediction-test",
    feature = "qemu-lapic-expiry-test",
    feature = "qemu-lapic-delivery-prep-test",
    feature = "qemu-lapic-delivery-test",
    feature = "qemu-lapic-periodic-test",
    feature = "qemu-kernel-sched-test",
    feature = "qemu-kernel-sched-policy-test",
    feature = "qemu-user-preempt-test",
    zyros_runtime
))]
pub mod pm_clock;
pub mod serial;
pub mod stack;
pub mod tlb;

/// Base physical allocation granularity selected by the x86-64 backend.
pub const BASE_PAGE_SIZE: u64 = 4096;

use core::arch::asm;

/// Stop the bootstrap processor without enabling interrupts.
#[inline(never)]
pub fn halt_forever() -> ! {
    // PERF-03: isolated profiles terminate here without
    // reaching the dispatcher/terminal drain points;
    // flush queued log records (incl. stack telemetry)
    // before halting.
    serial::drain();
    loop {
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}

#[cfg(zyros_unified)]
pub(crate) mod port_io;
