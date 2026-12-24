// SPDX-License-Identifier: MIT OR Apache-2.0
//! Capacity-only recovery from the final reversible PMM-to-Buddy handoff.
//!
//! This module is called only when complete Buddy preparation reports a pure
//! workspace-capacity shortage. It releases every temporary zone claim,
//! recovers the still-untransferred physical domain, reconstructs the original
//! PMM over its reserved BSS workspace, and verifies allocation/release parity.
//! Corruption, layout errors, arithmetic overflow and ownership failures remain
//! fail-closed at the caller. This module must never run after Buddy commit.

use core::sync::atomic::{AtomicUsize, Ordering};

use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
use crate::{arch, memory};

/// Drop the reversible final claim set only after its complete claim-word
/// accounting reports no outstanding claims. Consuming this value ends the
/// exclusive workspace borrow, allowing the caller to perform the independent
/// post-drop atomic-word audit before the handoff domain is consumed.
#[inline(never)]
pub(crate) fn release_and_audit_claim_set<S: memory::MemoryRegionSource>(
    final_claim_set: memory::frame::BuddyZonePlanClaimSet<'_, '_, S>,
) {
    if final_claim_set.claimed_count() != 0 {
        arch::x86_64::serial::write_str(
            "[FAIL] Buddy capacity fallback found outstanding zone claims.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    drop(final_claim_set);
}

/// Independently audit the atomic claim workspace after the claim-set value
/// has been consumed and its exclusive borrow has ended.
#[inline(never)]
pub(crate) fn audit_released_claim_words_or_halt(claim_words: &[AtomicUsize]) {
    if claim_words
        .iter()
        .any(|word| word.load(Ordering::Acquire) != 0)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Buddy capacity fallback found nonzero claim words after claim-set drop.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
}

/// Reconstruct PMM only after a pure final Buddy workspace-capacity shortage.
///
/// The one-way Buddy commit has not occurred on this branch. The original
/// domain, reservation source, frame size and quiescent accounting must match
/// the late-PMM snapshot exactly before a new allocator can be constructed.
#[inline(never)]
pub(crate) fn restore_pmm_after_capacity_failure<'a, S: memory::MemoryRegionSource>(
    final_handoff_domain: memory::PhysicalMemoryHandoffDomain<'a, S>,
    fallback_storage: &'a mut [u64],
    late_pmm_accounting: memory::PhysicalFrameAccounting,
    late_expected_frames: u64,
    frame_size: memory::FrameSize,
    handoff_reservation_count: usize,
    fault_workspace: Option<&'static str>,
    retained_addresses: &'a [u64],
) -> memory::PhysicalFrameAllocator<'a, S> {
    let (restored_domain, restored_reservations, restored_frame_size, restored_accounting) =
        match final_handoff_domain.into_domain_parts() {
            Ok(parts) => parts,
            Err(_) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Buddy capacity fallback could not recover the untransferred physical domain.\r\n",
                );
                debugcon_write_str("[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

    if restored_accounting.total_frames() != late_pmm_accounting.total_frames()
        || restored_accounting.retained_frames() != late_pmm_accounting.retained_frames()
        || late_pmm_accounting.retained_frames() != retained_addresses.len() as u64
        || !restored_accounting.is_consistent()
        || !restored_accounting.is_quiescent()
        || restored_accounting.total_frames() != late_expected_frames
        || restored_frame_size.bytes() != frame_size.bytes()
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Recovered Buddy domain differs from the final quiescent PMM snapshot.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let reservations = match restored_reservations {
        Some(reservations) => reservations,
        None => {
            arch::x86_64::serial::write_str(
                "[FAIL] Buddy capacity fallback lost the PMM reservation source.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    if reservations.reservation_count() != handoff_reservation_count {
        arch::x86_64::serial::write_str(
            "[FAIL] Buddy capacity fallback reservation inventory changed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let mut restored_pmm = match memory::PhysicalFrameAllocator::new_with_reservations(
        restored_domain,
        restored_frame_size,
        fallback_storage,
        reservations,
    ) {
        Ok(allocator) => allocator,
        Err(error) => {
            arch::x86_64::serial::write_str(
                "[FAIL] PMM reconstruction after Buddy capacity shortage: ",
            );
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if !restored_pmm.set_excluded_addresses(retained_addresses) {
        arch::x86_64::serial::write_str(
            "[FAIL] Reconstructed PMM could not exclude retained table frames.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    let restored_pmm_accounting = restored_pmm.accounting_snapshot();
    if !restored_pmm_accounting.is_consistent()
        || !restored_pmm_accounting.is_quiescent()
        || restored_pmm_accounting.total_frames() != late_expected_frames
        || restored_pmm_accounting.allocated_frames() != 0
        || restored_pmm_accounting.issued_frames() != 0
        || restored_pmm_accounting.reusable_frames() != 0
        || restored_pmm_accounting.never_issued_frames() != Some(late_expected_frames)
        || restored_pmm.frame_size().bytes() != frame_size.bytes()
        || restored_pmm.reservation_count() != handoff_reservation_count
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Reconstructed PMM does not match the final physical-memory inventory.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let pmm_probe_frame = match restored_pmm.allocate_frame() {
        Ok(Some(frame)) => frame,
        Ok(None) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Reconstructed PMM could not allocate a probe frame.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Reconstructed PMM probe allocation: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    if pmm_probe_frame.start_address() % restored_frame_size.bytes() != 0 {
        arch::x86_64::serial::write_str(
            "[FAIL] Reconstructed PMM probe frame is not frame-aligned.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    if let Err(failure) = restored_pmm.free_frame(pmm_probe_frame) {
        arch::x86_64::serial::write_str("[FAIL] Reconstructed PMM probe release: ");
        arch::x86_64::serial::write_str(failure.reason().as_str());
        arch::x86_64::serial::write_str("\r\n");
        let _retained_probe = failure.into_frame();
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let pmm_probe_accounting = restored_pmm.accounting_snapshot();
    if !pmm_probe_accounting.is_consistent()
        || !pmm_probe_accounting.is_quiescent()
        || pmm_probe_accounting.total_frames() != late_expected_frames
        || pmm_probe_accounting.allocated_frames() != 0
        || pmm_probe_accounting.issued_frames() != 1
        || pmm_probe_accounting.reusable_frames() != 1
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Reconstructed PMM allocation/release probe did not restore its accounting.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let fallback_workspace = fault_workspace.unwrap_or("runtime-capacity");
    arch::x86_64::serial::write_str("[BUDDY-CAPACITY-FALLBACK] workspace=");
    arch::x86_64::serial::write_str(fallback_workspace);
    arch::x86_64::serial::write_str(" frames=");
    arch::x86_64::serial::write_dec_u64(restored_pmm.total_frames());
    arch::x86_64::serial::write_str(" reservations=");
    arch::x86_64::serial::write_dec_u64(restored_pmm.reservation_count() as u64);
    arch::x86_64::serial::write_str(" pmm_probe=1 committed=0 restored=1\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BUDDY_CAPACITY_FALLBACK_PASSED\r\n");

    restored_pmm
}
