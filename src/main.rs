#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

mod arch;

// Limine protocol markers and base revision tag.
// Base revision 5 gives x86-64 a well-defined entry state.
// These values are kept in the ELF image and ordered by linker.ld.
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

/// Kernel entry point. Limine enters in 64-bit mode and provides an initial stack.
#[no_mangle]
pub extern "C" fn _start() -> ! {
    arch::x86_64::serial::initialize();

    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str("================================\r\n");
    arch::x86_64::serial::write_str("             ZyrOS\r\n");
    arch::x86_64::serial::write_str("       Kernel 0.0.1 (early)\r\n");
    arch::x86_64::serial::write_str("================================\r\n");
    arch::x86_64::serial::write_str("[ OK ] Bootloader handoff received\r\n");
    arch::x86_64::serial::write_str("[ OK ] Rust kernel entry reached\r\n");
    arch::x86_64::serial::write_str("[ OK ] COM1 serial output initialized\r\n");
    arch::x86_64::serial::write_str("[INFO] No heap, scheduler, drivers or AI services yet.\r\n");
    arch::x86_64::serial::write_str("[ OK ] ZyrOS is alive. CPU halted safely.\r\n");

    arch::x86_64::halt_forever();
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    arch::x86_64::serial::write_str("\r\n[PANIC] ZyrOS kernel halted.\r\n");
    arch::x86_64::halt_forever()
}

// Keep the asm import explicit in this first kernel milestone: the halt path
// intentionally uses HLT and does not enable interrupts.
#[allow(dead_code)]
fn cpu_relax() {
    unsafe { asm!("pause", options(nomem, nostack, preserves_flags)); }
}
