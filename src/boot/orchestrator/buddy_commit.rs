// SPDX-License-Identifier: MIT OR Apache-2.0
//! One-way PMM-to-Buddy ownership commit and post-commit runtime validation.
//!
//! All fallible inventory, claim and workspace preflight must complete before
//! this phase is called. Once `PreparedClaimedBuddyZoneManager::commit` runs,
//! PMM reconstruction is forbidden; every subsequent failure is fail-closed.

use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
use crate::boot::diagnostics::report_bootstrap_stack_checkpoint;
use crate::{arch, memory};

/// Commit the fully prepared multi-zone Buddy manager and validate its runtime
/// behavior without returning ownership to PMM.
///
/// The caller retains the handoff domain and claim-set borrows for the returned
/// manager's lifetime. This function never restores PMM and never activates CR3.
#[inline(never)]
pub(crate) fn commit_and_validate_runtime<'zones, 'claim, 'set, 'workspace, 'source, S>(
    prepared_manager: memory::PreparedClaimedBuddyZoneManager<
        'zones,
        'claim,
        'set,
        'workspace,
        'source,
        S,
    >,
    expected_zone_count: usize,
    expected_frames: u64,
    frame_size: memory::FrameSize,
    bootstrap_stack_start: u64,
    bootstrap_stack_end: u64,
    retained_addresses: &[u64],
) -> memory::ClaimedBuddyZoneManager<'zones, 'claim, 'set, 'workspace, 'source, S>
where
    S: memory::MemoryRegionSource,
{
    // This is the one-way boundary. `commit()` is infallible: it moves all
    // already-audited zone allocators into the reserved output prefix and
    // publishes the domain's transferred bit once, after the full prefix
    // has been initialized. No PMM restoration is permitted beyond here.
    let mut boot_buddy_manager = prepared_manager.commit();
    arch::x86_64::serial::write_str("[BUDDY-OWNERSHIP-COMMIT] zones=");
    arch::x86_64::serial::write_dec_u64(boot_buddy_manager.zone_count() as u64);
    arch::x86_64::serial::write_str(" frames=");
    arch::x86_64::serial::write_dec_u64(boot_buddy_manager.total_frames().unwrap_or(0));
    arch::x86_64::serial::write_str(" claims=");
    arch::x86_64::serial::write_dec_u64(expected_zone_count as u64);
    arch::x86_64::serial::write_str(" committed=1 pmm_restoration=forbidden\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_OWNERSHIP_COMMITTED\r\n");
    report_bootstrap_stack_checkpoint(
        "post_buddy_ownership_commit",
        bootstrap_stack_start,
        bootstrap_stack_end,
    );

    // GATE-01: exclude live page-table frames before any Buddy
    // allocation can hand them out. Tokens are forgotten: the
    // frames stay allocated to the kernel root owner permanently.
    let retained_count = retained_addresses.len() as u64;
    for &address in retained_addresses {
        match boot_buddy_manager.reserve_exact(address) {
            Ok(Some(allocation)) => {
                if allocation.physical_start() != address {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Buddy reserve-exact returned a different frame.\r\n",
                    );
                    debugcon_write_str("[DEBUG] ZYROS_BUDDY_POST_COMMIT_AUDIT_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
                // Intentional permanent retention of a
                // non-Drop ownership token (QUAL-01).
                #[allow(clippy::forget_non_drop)]
                core::mem::forget(allocation);
            }
            _ => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Buddy reserve-exact failed for a retained table frame.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_POST_COMMIT_AUDIT_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        }
    }
    arch::x86_64::serial::write_str("[BUDDY-RETAINED-TABLES] retained=");
    arch::x86_64::serial::write_dec_u64(retained_count);
    arch::x86_64::serial::write_str(" reserve_exact=1\r\n");

    let committed_accounting = match boot_buddy_manager.audit() {
        Ok(accounting) => accounting,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Post-commit Buddy manager audit failed; ownership remains with Buddy.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_POST_COMMIT_AUDIT_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    if committed_accounting.zone_count() != expected_zone_count
        || committed_accounting.total_frames() != expected_frames
        || committed_accounting.free_frames() + retained_count != expected_frames
        || committed_accounting.allocated_frames() != retained_count
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Post-commit Buddy accounting differs from the full free inventory.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_POST_COMMIT_AUDIT_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    // Exercise the actual multi-zone runtime allocator once. The returned
    // token retains the claim-set lifetime and must be returned to the same
    // manager before the boot-time ownership proof is considered complete.
    let buddy_probe_frame = match boot_buddy_manager.allocate_frame(None) {
        Ok(Some(frame)) => frame,
        Ok(None) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Committed Buddy manager could not allocate a probe frame.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_SELFTEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Committed Buddy allocation: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_SELFTEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let buddy_probe_address = buddy_probe_frame.start_address();
    if buddy_probe_address % frame_size.bytes() != 0 {
        arch::x86_64::serial::write_str(
            "[FAIL] Committed Buddy probe frame is not aligned to the domain frame size.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_SELFTEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    if let Err(failure) = boot_buddy_manager.free_frame(buddy_probe_frame) {
        arch::x86_64::serial::write_str("[FAIL] Committed Buddy probe release: ");
        arch::x86_64::serial::write_str(failure.reason().as_str());
        arch::x86_64::serial::write_str("\r\n");
        let _retained_probe = failure.into_frame();
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_SELFTEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    let post_probe_accounting = match boot_buddy_manager.audit() {
        Ok(accounting) => accounting,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Buddy manager audit failed after probe-frame return.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_SELFTEST_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    if post_probe_accounting.total_frames() != expected_frames
        || post_probe_accounting.free_frames() + retained_count != expected_frames
        || post_probe_accounting.allocated_frames() != retained_count
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Buddy probe did not restore the complete free-frame inventory.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_SELFTEST_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[BUDDY-RUNTIME-SELFTEST] allocated=1 freed=1 frame=");
    arch::x86_64::serial::write_hex_u64(buddy_probe_address);
    arch::x86_64::serial::write_str(" free_frames=");
    arch::x86_64::serial::write_dec_u64(post_probe_accounting.free_frames());
    arch::x86_64::serial::write_str(" committed=1\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_SELFTEST_PASSED\r\n");

    // Exercise multi-order allocation across the complete committed multi-zone manager.
    // Tokens remain live simultaneously so overlap, alignment and aggregate
    // accounting are checked before reverse-order release and coalescing.
    let stress_orders = [0u8, 1, 2, 3];
    let mut stress_allocations: [Option<memory::ClaimedBuddyZoneAllocation<'_, '_, '_, '_, _>>; 4] =
        [None, None, None, None];
    let stress_frame_size = boot_buddy_manager.frame_size().bytes();
    let mut stress_allocated_frames = 0u64;
    for (index, order) in stress_orders.iter().copied().enumerate() {
        let allocation = match boot_buddy_manager.allocate(order, None) {
            Ok(Some(allocation)) => allocation,
            Ok(None) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Buddy stress allocation exhausted at order ",
                );
                arch::x86_64::serial::write_dec_u64(order as u64);
                arch::x86_64::serial::write_str(".\r\n");
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
            Err(error) => {
                arch::x86_64::serial::write_str("[FAIL] Buddy stress allocation failed: ");
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        let expected_frames = 1u64 << order;
        let alignment = match stress_frame_size.checked_mul(expected_frames) {
            Some(alignment) => alignment,
            None => {
                arch::x86_64::serial::write_str("[FAIL] Buddy stress alignment overflowed.\r\n");
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        if allocation.order() != order
            || allocation.frame_count() != expected_frames
            || allocation.frame_size_bytes() != stress_frame_size
            || allocation.physical_start() == 0
            || allocation.physical_start() % alignment != 0
        {
            arch::x86_64::serial::write_str(
                "[FAIL] Buddy stress allocation has invalid order, size, or alignment.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        let allocation_end = match allocation
            .frame_count()
            .checked_mul(stress_frame_size)
            .and_then(|bytes| allocation.physical_start().checked_add(bytes))
        {
            Some(end) => end,
            None => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Buddy stress allocation range overflowed.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        for previous_index in 0..index {
            let Some(previous) = stress_allocations[previous_index].as_ref() else {
                arch::x86_64::serial::write_str(
                    "[FAIL] Earlier Buddy stress allocation token is missing.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                arch::x86_64::halt_forever();
            };
            let previous_end = match previous
                .frame_count()
                .checked_mul(stress_frame_size)
                .and_then(|bytes| previous.physical_start().checked_add(bytes))
            {
                Some(end) => end,
                None => {
                    arch::x86_64::serial::write_str(
                        "[FAIL] Existing Buddy stress allocation range overflowed.\r\n",
                    );
                    debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                    arch::x86_64::halt_forever();
                }
            };
            if allocation.physical_start() < previous_end
                && previous.physical_start() < allocation_end
            {
                arch::x86_64::serial::write_str(
                    "[FAIL] Buddy stress allocations overlap physically.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        }
        stress_allocated_frames = match stress_allocated_frames.checked_add(expected_frames) {
            Some(total) => total,
            None => {
                arch::x86_64::serial::write_str("[FAIL] Buddy stress frame total overflowed.\r\n");
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };
        stress_allocations[index] = Some(allocation);
    }

    let stress_live_accounting = match boot_buddy_manager.audit() {
        Ok(accounting) => accounting,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Buddy audit failed with multi-order allocations live.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    if stress_live_accounting.total_frames() != expected_frames
        || stress_live_accounting.allocated_frames() != stress_allocated_frames + retained_count
        || stress_live_accounting.free_frames() + stress_allocated_frames + retained_count
            != expected_frames
        || stress_allocated_frames != 15
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Buddy multi-order live-allocation accounting is inconsistent.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let mut stress_freed_allocations = 0u64;
    for index in (0..stress_allocations.len()).rev() {
        let Some(allocation) = stress_allocations[index].take() else {
            arch::x86_64::serial::write_str(
                "[FAIL] Buddy stress allocation token disappeared before release.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
            arch::x86_64::halt_forever();
        };
        if let Err(failure) = boot_buddy_manager.free(allocation) {
            arch::x86_64::serial::write_str("[FAIL] Buddy stress allocation release: ");
            arch::x86_64::serial::write_str(failure.reason().as_str());
            arch::x86_64::serial::write_str("\r\n");
            let _retained_allocation = failure.into_allocation();
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        stress_freed_allocations += 1;
    }

    let stress_final_accounting = match boot_buddy_manager.audit() {
        Ok(accounting) => accounting,
        Err(_) => {
            arch::x86_64::serial::write_str("[FAIL] Final Buddy stress audit failed.\r\n");
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    if stress_allocations.iter().any(Option::is_some)
        || stress_freed_allocations != 4
        || stress_final_accounting.total_frames() != expected_frames
        || stress_final_accounting.free_frames() + retained_count != expected_frames
        || stress_final_accounting.allocated_frames() != retained_count
        || stress_final_accounting.largest_free_order() != committed_accounting.largest_free_order()
    {
        arch::x86_64::serial::write_str("[FAIL] Buddy stress release did not restore the original fully coalesced inventory.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    arch::x86_64::serial::write_str("[BUDDY-RUNTIME-STRESS] orders=0,1,2,3 allocations=4 allocated_frames=15 aligned=1 disjoint=1 freed=4 free_frames=");
    arch::x86_64::serial::write_dec_u64(stress_final_accounting.free_frames());
    arch::x86_64::serial::write_str(" coalesced=1 committed=1\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_RUNTIME_STRESS_PASSED\r\n");

    // Emit every committed zone's post-stress inventory. The manager audit
    // above proves non-overlap and accounting; these records make physical
    // layout and profile differences directly comparable in CI artifacts.
    for index in 0..boot_buddy_manager.zone_count() {
        let base = boot_buddy_manager.zone_base_address(index).unwrap_or(0);
        let free = boot_buddy_manager
            .zone_free_frames(index)
            .unwrap_or(u64::MAX);
        let allocated = boot_buddy_manager
            .zone_allocated_frames(index)
            .unwrap_or(u64::MAX);
        let class = boot_buddy_manager
            .zone_class(index)
            .map(|value| value.value())
            .unwrap_or(0) as u64;
        if base == 0 || free == u64::MAX || allocated == u64::MAX {
            arch::x86_64::serial::write_str(
                "[FAIL] Committed Buddy zone inventory is incomplete after stress test.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_ZONE_INVENTORY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        arch::x86_64::serial::write_str("[BUDDY-COMMITTED-ZONE] index=");
        arch::x86_64::serial::write_dec_u64(index as u64);
        arch::x86_64::serial::write_str(" base=");
        arch::x86_64::serial::write_hex_u64(base);
        arch::x86_64::serial::write_str(" free=");
        arch::x86_64::serial::write_dec_u64(free);
        arch::x86_64::serial::write_str(" allocated=");
        arch::x86_64::serial::write_dec_u64(allocated);
        arch::x86_64::serial::write_str(" class=");
        arch::x86_64::serial::write_dec_u64(class);
        arch::x86_64::serial::write_str("\r\n");
    }
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_COMMITTED_ZONE_INVENTORY_PASSED\r\n");
    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    crate::boot::diagnostics::report_buddy_runtime_telemetry(&boot_buddy_manager, "boot_manager");
    report_bootstrap_stack_checkpoint(
        "post_buddy_runtime",
        bootstrap_stack_start,
        bootstrap_stack_end,
    );

    boot_buddy_manager
}
