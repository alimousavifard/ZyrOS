// SPDX-License-Identifier: MIT OR Apache-2.0
pub mod borrowed_frame;
pub mod cpu;
pub mod activation;
pub mod activation_readiness;
pub mod address_space;
pub mod buddy_page_table;
pub mod direct_map;
pub mod frame_provider;
pub mod descriptor_tables;
pub mod exceptions;
pub mod kernel_mapping;
pub mod kernel_image;
pub mod kernel_address_space;
pub mod kernel_region;
pub mod paging_build;
pub mod paging_inspect;
pub mod memory_inventory;
pub mod serial;
pub mod stack;
pub mod tlb;

/// Base physical allocation granularity selected by the x86-64 backend.
pub const BASE_PAGE_SIZE: u64 = 4096;

use core::arch::asm;

/// Stop the bootstrap processor without enabling interrupts.
pub fn halt_forever() -> ! {
    loop {
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}
