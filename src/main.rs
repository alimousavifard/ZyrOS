#![no_std]
#![no_main]

use core::arch::asm;
use core::panic::PanicInfo;

mod arch;
mod boot;
mod memory;

use memory::MemoryRegionSource;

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
    arch::x86_64::serial::write_str("       Kernel 0.0.5 (memory source boundary)\r\n");
    arch::x86_64::serial::write_str("================================\r\n");
    arch::x86_64::serial::write_str("[ OK ] Bootloader handoff received\r\n");
    arch::x86_64::serial::write_str("[ OK ] Rust kernel entry reached\r\n");
    arch::x86_64::serial::write_str("[ OK ] COM1 serial output initialized\r\n");

    arch::x86_64::serial::write_str("[INFO] Reading Limine memory map...\r\n");

    let memory_map = match unsafe { boot::limine::LimineMemoryMap::from_handoff() } {
        Ok(map) => map,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Limine memory-map adapter: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_MEMMAP_VALIDATION_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if !report_memory_map(&memory_map) {
        arch::x86_64::serial::write_str("[FAIL] Could not read a normalized memory-region entry.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_MEMMAP_READ_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    debugcon_write_str("[DEBUG] ZYROS_MEMMAP_VALIDATED\r\n");

    arch::x86_64::serial::write_str("[INFO] Initializing physical frame allocator...\r\n");
    let frame_size = match memory::FrameSize::new(arch::x86_64::BASE_PAGE_SIZE) {
        Ok(size) => size,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Architecture frame size: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let mut frame_allocator = match memory::PhysicalFrameAllocator::new(&memory_map, frame_size) {
        Ok(allocator) => allocator,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Physical frame allocator: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_FRAME_ALLOCATOR_INIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    arch::x86_64::serial::write_str("[ OK ] Physical frame allocator initialized\r\n");
    arch::x86_64::serial::write_str("[PMM] frame_size=");
    arch::x86_64::serial::write_hex_u64(frame_allocator.frame_size().bytes());
    arch::x86_64::serial::write_str(" total_frames=");
    arch::x86_64::serial::write_dec_u64(frame_allocator.total_frames());
    arch::x86_64::serial::write_str("\r\n");

    // This smoke test intentionally allocates three frames and does not free
    // them. It verifies page alignment, uniqueness, and ordered traversal.
    let mut previous_address = 0u64;
    for index in 0..3u64 {
        let frame = match frame_allocator.allocate_frame() {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                arch::x86_64::serial::write_str("[FAIL] Physical frame allocator ran out during smoke test.\r\n");
                debugcon_write_str("[DEBUG] ZYROS_FRAME_ALLOCATION_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Physical frame allocation: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_FRAME_ALLOCATION_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        if frame.start_address % frame_allocator.frame_size().bytes() != 0
            || (index > 0 && frame.start_address <= previous_address)
        {
            arch::x86_64::serial::write_str("[FAIL] Physical frame alignment or uniqueness check failed.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_FRAME_ALLOCATION_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        arch::x86_64::serial::write_str("[PMM] allocated[");
        arch::x86_64::serial::write_dec_u64(index);
        arch::x86_64::serial::write_str("]=");
        arch::x86_64::serial::write_hex_u64(frame.start_address);
        arch::x86_64::serial::write_str("\r\n");

        previous_address = frame.start_address;
    }

    arch::x86_64::serial::write_str("[PMM] allocated_frames=");
    arch::x86_64::serial::write_dec_u64(frame_allocator.allocated_frames());
    arch::x86_64::serial::write_str(" remaining_frames=");
    arch::x86_64::serial::write_dec_u64(frame_allocator.remaining_frames());
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str("[ OK ] Physical frame allocation smoke test passed\r\n");
    arch::x86_64::serial::write_str("[INFO] Frames are tracked as physical addresses; no mapping, clearing, or freeing is performed.\r\n");
    debugcon_write_str("[DEBUG] ZYROS_FRAME_ALLOCATOR_TEST_PASSED\r\n");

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


/// Print normalized memory-region data without coupling the memory core to
/// COM1 or any particular hardware backend.
fn report_memory_map(source: &impl MemoryRegionSource) -> bool {
    use memory::MemoryRegionKind;

    arch::x86_64::serial::write_str("[ OK ] Limine memory map validated\r\n");
    arch::x86_64::serial::write_str("[MEM] provider=Limine -> ZyrOS MemoryRegionSource\r\n");
    arch::x86_64::serial::write_str("[MEM] entries=");
    arch::x86_64::serial::write_dec_u64(source.region_count() as u64);
    arch::x86_64::serial::write_str("\r\n");

    let mut usable_regions = 0u64;
    let mut usable_bytes = Some(0u64);

    for index in 0..source.region_count() {
        let region = match source.region_at(index) {
            Some(region) => region,
            None => return false,
        };

        arch::x86_64::serial::write_str("[MEM] #");
        arch::x86_64::serial::write_dec_u64(index as u64);
        arch::x86_64::serial::write_str(" base=");
        arch::x86_64::serial::write_hex_u64(region.base);
        arch::x86_64::serial::write_str(" length=");
        arch::x86_64::serial::write_hex_u64(region.length);
        arch::x86_64::serial::write_str(" type=");
        arch::x86_64::serial::write_str(region.kind.as_str());
        arch::x86_64::serial::write_str("\r\n");

        if region.kind == MemoryRegionKind::Usable {
            usable_regions += 1;
            usable_bytes = usable_bytes.and_then(|total| total.checked_add(region.length));
        }
    }

    arch::x86_64::serial::write_str("[MEM] usable_regions=");
    arch::x86_64::serial::write_dec_u64(usable_regions);
    arch::x86_64::serial::write_str(" usable_bytes=");
    match usable_bytes {
        Some(total) => arch::x86_64::serial::write_hex_u64(total),
        None => arch::x86_64::serial::write_str("OVERFLOW"),
    }
    arch::x86_64::serial::write_str("\r\n");

    true
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    debugcon_write_str("[PANIC] ZYROS_KERNEL_PANIC\r\n");
    arch::x86_64::serial::write_str("\r\n[PANIC] ZyrOS kernel halted.\r\n");
    arch::x86_64::halt_forever()
}
