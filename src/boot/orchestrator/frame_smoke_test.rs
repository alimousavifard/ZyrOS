// SPDX-License-Identifier: MIT OR Apache-2.0
//! Real-PMM frame allocation, reuse, and HHDM smoke tests.

use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
use crate::{arch, boot, memory};

/// Exercise the live PMM and return the three retained test-frame tokens.
///
/// The allocator's physical-memory-domain lifetime is preserved in the
/// returned tokens; callers retain ownership and must release them only
/// after their final page-table and alias consumers have completed.
pub(super) fn run<'allocator, S: memory::MemoryRegionSource>(
    direct_map: &arch::x86_64::direct_map::DirectMapView,
    frame_allocator: &mut memory::PhysicalFrameAllocator<'allocator, S>,
) -> [Option<memory::PhysicalFrame<'allocator>>; 3] {
    // The frame token is move-only: it cannot be copied or cloned in safe Rust.
    let mut frames: [Option<memory::PhysicalFrame<'allocator>>; 3] = [None, None, None];
    let mut original_addresses = [0u64; 3];
    let mut previous_address = 0u64;

    for index in 0..3usize {
        let frame = match frame_allocator.allocate_frame() {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Physical frame allocator ran out during smoke test.\r\n",
                );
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

        let address = frame.start_address();
        if address % frame_allocator.frame_size().bytes() != 0
            || (index > 0 && address <= previous_address)
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Physical frame alignment or uniqueness check failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_FRAME_ALLOCATION_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        arch::x86_64::serial::write_str("[PMM] allocated[");
        arch::x86_64::serial::write_dec_u64(index as u64);
        arch::x86_64::serial::write_str("]=");
        arch::x86_64::serial::write_hex_u64(address);
        arch::x86_64::serial::write_str("\r\n");

        original_addresses[index] = address;
        previous_address = address;
        frames[index] = Some(frame);
    }

    // Release the middle frame and verify that the next allocation reuses it.
    let middle_address = frames[1].as_ref().unwrap().start_address();
    let middle_frame = frames[1].take().unwrap();
    if let Err(failure) = frame_allocator.free_frame(middle_frame) {
        arch::x86_64::serial::write_str("[FAIL] Physical frame release: ");
        arch::x86_64::serial::write_str(failure.reason().as_str());
        arch::x86_64::serial::write_str("\r\n");
        let _returned_frame = failure.into_frame();
        debugcon_write_str("[DEBUG] ZYROS_FRAME_RELEASE_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    if frame_allocator.allocated_frames() != 2 || frame_allocator.reusable_frames() != 1 {
        arch::x86_64::serial::write_str(
            "[FAIL] Frame counters are inconsistent after release.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_FRAME_RELEASE_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let reused_middle = match frame_allocator.allocate_frame() {
        Ok(Some(frame)) => frame,
        Ok(None) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Released frame was not available for reuse.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Reusing a released frame: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if reused_middle.start_address() != middle_address {
        arch::x86_64::serial::write_str("[FAIL] Allocator did not reuse the released frame.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    frames[1] = Some(reused_middle);

    // Return all three frames, then allocate again and verify uniqueness.
    for slot in frames.iter_mut() {
        let frame = slot.take().unwrap();
        if let Err(failure) = frame_allocator.free_frame(frame) {
            arch::x86_64::serial::write_str("[FAIL] Returning frame to reuse workspace: ");
            arch::x86_64::serial::write_str(failure.reason().as_str());
            arch::x86_64::serial::write_str("\r\n");
            let _returned_frame = failure.into_frame();
            debugcon_write_str("[DEBUG] ZYROS_FRAME_RELEASE_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    }

    if frame_allocator.allocated_frames() != 0 || frame_allocator.reusable_frames() != 3 {
        arch::x86_64::serial::write_str(
            "[FAIL] Frame counters are inconsistent after returning all frames.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_FRAME_RELEASE_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // This audit proves that every PMM-issued token has been returned to the
    // bounded reuse workspace. It does not prove that external mappings,
    // aliases, or device references have been removed; those remain separate
    // platform ownership obligations before any future allocator handoff.
    let pmm_quiescence = frame_allocator.accounting_snapshot();
    if !pmm_quiescence.is_consistent() || !pmm_quiescence.is_quiescent() {
        arch::x86_64::serial::write_str("[FAIL] PMM token-quiescence accounting audit failed.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_PMM_QUIESCENCE_AUDIT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[PMM-AUDIT] quiescent=1 issued=");
    arch::x86_64::serial::write_dec_u64(pmm_quiescence.issued_frames());
    arch::x86_64::serial::write_str(" reusable=");
    arch::x86_64::serial::write_dec_u64(pmm_quiescence.reusable_frames() as u64);
    arch::x86_64::serial::write_str(" never_issued=");
    arch::x86_64::serial::write_dec_u64(pmm_quiescence.never_issued_frames().unwrap_or(0));
    arch::x86_64::serial::write_str("\r\n");
    arch::x86_64::serial::write_str(
        "[ OK ] PMM frame-token quiescence accounting audit passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_PMM_QUIESCENCE_AUDIT_PASSED\r\n");

    let mut reused_frames: [Option<memory::PhysicalFrame<'allocator>>; 3] = [None, None, None];
    let mut reused_addresses = [0u64; 3];
    for index in 0..3usize {
        let frame = match frame_allocator.allocate_frame() {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                arch::x86_64::serial::write_str("[FAIL] Reuse workspace unexpectedly empty.\r\n");
                debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Reallocating released frame: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        let address = frame.start_address();
        if !original_addresses.contains(&address) || reused_addresses[..index].contains(&address) {
            arch::x86_64::serial::write_str("[FAIL] Reused frame is unknown or duplicated.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        reused_addresses[index] = address;
        reused_frames[index] = Some(frame);
    }

    if reused_frames.iter().any(|slot| slot.is_none()) {
        arch::x86_64::serial::write_str(
            "[FAIL] Reallocated frame ownership tokens were not retained.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    if frame_allocator.allocated_frames() != 3
        || frame_allocator.reusable_frames() != 0
        || frame_allocator.issued_frames() != 3
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Frame allocator counters failed the reuse test.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_FRAME_REUSE_TEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let pmm_live_accounting = frame_allocator.accounting_snapshot();
    if !pmm_live_accounting.is_consistent()
        || pmm_live_accounting.is_quiescent()
        || pmm_live_accounting.allocated_frames() != 3
    {
        arch::x86_64::serial::write_str("[FAIL] PMM live-token accounting audit failed.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_PMM_LIVE_ACCOUNTING_AUDIT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // Access only an allocated frame from the validated Limine Usable map.
    // The bounded window performs volatile byte access without exposing a
    // raw pointer or changing the active page tables.
    {
        let test_frame = reused_frames[0].as_mut().unwrap();
        let mut window = match unsafe { direct_map.view_frame(test_frame) } {
            Ok(window) => window,
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Physical frame direct-map view: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_DIRECT_MAP_TEST_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

        if window.is_empty() || window.len() < 2 {
            arch::x86_64::serial::write_str(
                "[FAIL] Physical frame is too small for direct-map test.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_DIRECT_MAP_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        let frame_length = window.len();
        let last_offset = frame_length - 1;
        let out_of_bounds = frame_length;

        // Seed every byte so the test proves that zero_fill covers the entire
        // frame, not just the first and last locations.
        for offset in 0..frame_length {
            if window.write_byte(offset, 0xA5).is_err() {
                arch::x86_64::serial::write_str(
                    "[FAIL] Physical frame zero-fill seed write failed.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_FRAME_ZERO_FILL_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        }

        window.zero_fill();
        for offset in 0..frame_length {
            if window.read_byte(offset) != Ok(0) {
                arch::x86_64::serial::write_str(
                    "[FAIL] Physical frame zero-fill left non-zero data.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_FRAME_ZERO_FILL_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        }

        if window.write_byte(0, 0xA5).is_err()
            || window.write_byte(last_offset, 0x5A).is_err()
            || window.read_byte(0) != Ok(0xA5)
            || window.read_byte(last_offset) != Ok(0x5A)
            || window.read_byte(out_of_bounds).is_ok()
            || window.write_byte(out_of_bounds, 0).is_ok()
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Physical frame direct-map read/write test failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_DIRECT_MAP_TEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }

        // Leave the smoke-test frame clean for subsequent page-table tests.
        window.zero_fill();
    }

    if !boot::contract_tests::test_kernel_frame_provider_contract(direct_map, frame_allocator)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Kernel physical-frame provider contract test failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_KERNEL_FRAME_PROVIDER_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[ OK ] Kernel physical-frame provider allocation, zero-fill, and release contract passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_KERNEL_FRAME_PROVIDER_PASSED\r\n");

    arch::x86_64::serial::write_str(
        "[ OK ] Physical frame zero-fill initialization test passed\r\n",
    );
    debugcon_write_str("[DEBUG] ZYROS_FRAME_ZERO_FILL_PASSED\r\n");
    arch::x86_64::serial::write_str("[ OK ] Physical frame direct-map access test passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_DIRECT_MAP_TEST_PASSED\r\n");

    reused_frames
}
