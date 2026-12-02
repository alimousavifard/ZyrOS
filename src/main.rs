#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

mod arch;
mod boot;
mod memory;

// Limine protocol markers and base revision tag.
#[used]
#[link_section = ".limine_requests_start"]
static LIMINE_REQUESTS_START: [u64; 4] = [
    0xf6b8_f4b3_9de7_d1ae,
    0xfab9_1a69_40fc_b9cf,
    0x785c_6ed0_15d3_e316,
    0x181e_920a_7852_b9d9,
];

#[used]
#[link_section = ".limine_requests"]
static LIMINE_BASE_REVISION: [u64; 3] = [
    0xf956_2b2d_5c95_a6c8,
    0x6a7b_3849_4453_6bdc,
    5,
];

#[used]
#[link_section = ".limine_requests_end"]
static LIMINE_REQUESTS_END: [u64; 2] = [
    0xadc0_e053_1bb1_0d03,
    0x9572_709f_3176_4c62,
];

/// Write directly to QEMU's x86 debug console (I/O port 0xE9).
/// This is independent of COM1 initialization and gives CI an early marker.
#[inline]
fn debugcon_write_str(message: &str) {
    for byte in message.bytes() {
        unsafe {
            asm!(
                "out dx, al",
                in("dx") 0x00e9u16,
                in("al") byte,
                options(nomem, nostack, preserves_flags)
            );
        }
    }
}

/// Kernel entry point. Limine enters in 64-bit mode and provides an initial stack.
#[no_mangle]
pub extern "C" fn _start() -> ! {
    debugcon_write_str("[DEBUG] ZYROS_KERNEL_ENTRY\r\n");

    arch::x86_64::serial::initialize();
    debugcon_write_str("[DEBUG] COM1_INITIALIZED\r\n");

    arch::x86_64::exceptions::initialize();

    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str("================================\r\n");
    arch::x86_64::serial::write_str("             ZyrOS\r\n");
    arch::x86_64::serial::write_str("       Kernel 0.0.3 (CPU exceptions)\r\n");
    arch::x86_64::serial::write_str("================================\r\n");
    arch::x86_64::serial::write_str("[ OK ] Bootloader handoff received\r\n");
    arch::x86_64::serial::write_str("[ OK ] Rust kernel entry reached\r\n");
    arch::x86_64::serial::write_str("[ OK ] COM1 serial output initialized\r\n");

    arch::x86_64::serial::write_str("[INFO] Reading Limine memory map...\r\n");

    let memory_map = match unsafe { memory::MemoryMapView::from_limine() } {
        Ok(map) => map,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Memory map validation: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MEMMAP_VALIDATION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if !memory_map.write_to_serial() {
        arch::x86_64::serial::write_str("[FAIL] Could not read a validated memory-map entry.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_MEMMAP_READ_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    debugcon_write_str("[DEBUG] ZYROS_MEMMAP_VALIDATED\r\n");
    arch::x86_64::serial::write_str("[INFO] No memory allocation or reclamation is performed yet.\r\n");

    #[cfg(feature = "qemu-exception-test")]
    {
        arch::x86_64::serial::write_str("[TEST] Triggering controlled INT3 breakpoint...\r\n");
        unsafe {
            asm!("int3");
        }
        arch::x86_64::serial::write_str("[FAIL] INT3 returned without reaching the exception handler.\r\n");
        arch::x86_64::halt_forever();
    }

    arch::x86_64::serial::write_str("[ OK ] ZyrOS is alive. CPU halted safely.\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE\r\n");

    arch::x86_64::halt_forever();
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    debugcon_write_str("[PANIC] ZYROS_KERNEL_PANIC\r\n");
    arch::x86_64::serial::write_str("\r\n[PANIC] ZyrOS kernel halted.\r\n");
    arch::x86_64::halt_forever()
}
