// SPDX-License-Identifier: MIT OR Apache-2.0
//! Boot-time diagnostics for normalized, ZyrOS-owned boot information.

use crate::arch;
use crate::arch::x86_64::{debugcon, serial};
use crate::memory::{MemoryRegionKind, MemoryRegionSource};

/// Print normalized memory-region data without coupling the memory core to
/// COM1 or any particular hardware backend.
pub(crate) fn report_memory_map(source: &impl MemoryRegionSource) -> bool {
    serial::write_str("[ OK ] ZyrOS-owned boot memory map validated\r\n");
    serial::write_str("[MEM] provider=ZyrOS-owned snapshot source=Limine\r\n");
    serial::write_str("[MEM] entries=");
    serial::write_dec_u64(source.region_count() as u64);
    serial::write_str("\r\n");

    let mut usable_regions = 0u64;
    let mut usable_bytes = Some(0u64);

    for index in 0..source.region_count() {
        let region = match source.region_at(index) {
            Some(region) => region,
            None => return false,
        };

        serial::write_str("[MEM] #");
        serial::write_dec_u64(index as u64);
        serial::write_str(" base=");
        serial::write_hex_u64(region.base);
        serial::write_str(" length=");
        serial::write_hex_u64(region.length);
        serial::write_str(" type=");
        serial::write_str(region.kind.as_str());
        serial::write_str("\r\n");

        if region.kind == MemoryRegionKind::Usable {
            usable_regions += 1;
            usable_bytes = usable_bytes.and_then(|total| total.checked_add(region.length));
        }
    }

    serial::write_str("[MEM] usable_regions=");
    serial::write_dec_u64(usable_regions);
    serial::write_str(" usable_bytes=");
    match usable_bytes {
        Some(total) => serial::write_hex_u64(total),
        None => serial::write_str("OVERFLOW"),
    }
    serial::write_str("\r\n");

    true
}

/// Emit PMM high-water telemetry retained by the one-shot domain owner.
///
/// This reporter and the underlying counters exist only in QEMU validation
/// builds. Production builds have neither the counters nor this serial path.
#[cfg(feature = "qemu-runtime-memory-telemetry")]
pub(crate) fn report_pmm_runtime_telemetry(
    owner: &crate::memory::PhysicalMemoryDomainOwner,
    scope: &'static str,
) {
    let telemetry = owner.runtime_telemetry_snapshot();
    serial::write_str("[ALLOCATOR-TELEMETRY] backend=pmm scope=");
    serial::write_str(scope);
    serial::write_str(" current_allocated_frames=");
    serial::write_dec_u64(telemetry.current_allocated_frames());
    serial::write_str(" peak_allocated_frames=");
    serial::write_dec_u64(telemetry.peak_allocated_frames());
    serial::write_str(" peak_reusable_slots=");
    serial::write_dec_u64(telemetry.peak_reusable_slots() as u64);
    serial::write_str(" peak_instance_issued_frames=");
    serial::write_dec_u64(telemetry.peak_issued_frames());
    serial::write_str(" allocations=");
    serial::write_dec_u64(telemetry.successful_allocations());
    serial::write_str(" releases=");
    serial::write_dec_u64(telemetry.successful_releases());
    serial::write_str(" valid=1\r\n");
}

/// Emit aggregate and per-zone Buddy high-water telemetry for a claimed manager.
#[cfg(feature = "qemu-runtime-memory-telemetry")]
pub(crate) fn report_buddy_runtime_telemetry<S: crate::memory::MemoryRegionSource>(
    manager: &crate::memory::ClaimedBuddyZoneManager<'_, '_, '_, '_, '_, S>,
    scope: &'static str,
) {
    let telemetry = manager.runtime_telemetry_snapshot();
    serial::write_str("[ALLOCATOR-TELEMETRY] backend=buddy scope=");
    serial::write_str(scope);
    serial::write_str(" zones=");
    serial::write_dec_u64(manager.zone_count() as u64);
    let total_frames = manager.total_frames();
    serial::write_str(" total_frames=");
    serial::write_dec_u64(total_frames.unwrap_or(u64::MAX));
    serial::write_str(" current_allocated_frames=");
    serial::write_dec_u64(telemetry.current_allocated_frames());
    serial::write_str(" current_allocated_blocks=");
    serial::write_dec_u64(telemetry.current_allocated_blocks());
    serial::write_str(" current_free_block_slots=");
    serial::write_dec_u64(telemetry.current_free_block_slots_occupied() as u64);
    serial::write_str(" peak_allocated_frames=");
    serial::write_dec_u64(telemetry.peak_allocated_frames());
    serial::write_str(" peak_allocated_blocks=");
    serial::write_dec_u64(telemetry.peak_allocated_blocks());
    serial::write_str(" peak_free_block_slots=");
    serial::write_dec_u64(telemetry.peak_free_block_slots_occupied() as u64);
    serial::write_str(" allocations=");
    serial::write_dec_u64(telemetry.successful_allocations());
    serial::write_str(" releases=");
    serial::write_dec_u64(telemetry.successful_releases());
    serial::write_str(" valid=");
    serial::write_dec_u64((telemetry.is_valid() && total_frames.is_some()) as u64);
    serial::write_str("\r\n");

    for index in 0..manager.zone_count() {
        let Some(zone) = manager.zone_runtime_telemetry(index) else {
            serial::write_str("[ALLOCATOR-TELEMETRY] backend=buddy scope=");
            serial::write_str(scope);
            serial::write_str(" zone=");
            serial::write_dec_u64(index as u64);
            serial::write_str(" valid=0\r\n");
            continue;
        };
        let free_frames = manager.zone_free_frames(index).unwrap_or(u64::MAX);
        let allocated_frames = manager.zone_allocated_frames(index).unwrap_or(u64::MAX);
        let total_frames = free_frames
            .checked_add(allocated_frames)
            .unwrap_or(u64::MAX);
        let base_address = manager.zone_base_address(index).unwrap_or(0);

        serial::write_str("[ALLOCATOR-TELEMETRY] backend=buddy scope=");
        serial::write_str(scope);
        serial::write_str(" zone=");
        serial::write_dec_u64(index as u64);
        serial::write_str(" base=");
        serial::write_hex_u64(base_address);
        serial::write_str(" total_frames=");
        serial::write_dec_u64(total_frames);
        serial::write_str(" current_allocated_frames=");
        serial::write_dec_u64(zone.current_allocated_frames());
        serial::write_str(" current_allocated_blocks=");
        serial::write_dec_u64(zone.current_allocated_blocks());
        serial::write_str(" current_free_block_slots=");
        serial::write_dec_u64(zone.current_free_block_slots_occupied() as u64);
        serial::write_str(" peak_allocated_frames=");
        serial::write_dec_u64(zone.peak_allocated_frames());
        serial::write_str(" peak_allocated_blocks=");
        serial::write_dec_u64(zone.peak_allocated_blocks());
        serial::write_str(" peak_free_block_slots=");
        serial::write_dec_u64(zone.peak_free_block_slots_occupied() as u64);
        serial::write_str(" allocations=");
        serial::write_dec_u64(zone.successful_allocations());
        serial::write_str(" releases=");
        serial::write_dec_u64(zone.successful_releases());
        serial::write_str(" valid=");
        let valid = zone.is_valid() && base_address != 0 && total_frames != u64::MAX;
        serial::write_dec_u64(valid as u64);
        serial::write_str("\r\n");
    }
}

/// Report a bootstrap-stack audit failure with the exact RSP and linker bounds.
/// This deliberately fails closed: diagnostics never relax the stack check.
#[inline(always)]
pub(crate) fn report_bootstrap_stack_audit_failure(
    context: &'static str,
    error: arch::x86_64::stack::BootstrapStackAuditFailure,
) -> ! {
    arch::x86_64::serial::write_str("[FAIL] Bootstrap stack watermark audit ");
    arch::x86_64::serial::write_str(context);
    arch::x86_64::serial::write_str(": ");
    arch::x86_64::serial::write_str(error.as_str());
    arch::x86_64::serial::write_str("\r\n");

    if let Some(pointer) = error.pointer_diagnostic() {
        let current_rsp = pointer.current_rsp();
        let start = pointer.start();
        let end = pointer.end();
        let canary_end = pointer.canary_end();

        arch::x86_64::serial::write_str("[STACK-DIAG] rsp=");
        arch::x86_64::serial::write_hex_u64(current_rsp);
        arch::x86_64::serial::write_str(" start=");
        arch::x86_64::serial::write_hex_u64(start);
        arch::x86_64::serial::write_str(" end=");
        arch::x86_64::serial::write_hex_u64(end);
        arch::x86_64::serial::write_str(" canary_end=");
        arch::x86_64::serial::write_hex_u64(canary_end);
        arch::x86_64::serial::write_str(" stack_bytes=");
        arch::x86_64::serial::write_dec_u64(end - start);
        arch::x86_64::serial::write_str("\r\n");

        arch::x86_64::serial::write_str("[STACK-DIAG] relation=");
        if current_rsp < start {
            arch::x86_64::serial::write_str("below_start bytes_below_start=");
            arch::x86_64::serial::write_dec_u64(start - current_rsp);
        } else if current_rsp <= canary_end {
            arch::x86_64::serial::write_str("inside_canary bytes_into_canary=");
            arch::x86_64::serial::write_dec_u64(current_rsp - start);
        } else if current_rsp >= end {
            arch::x86_64::serial::write_str("above_end bytes_above_end=");
            arch::x86_64::serial::write_dec_u64(current_rsp - end);
        } else {
            arch::x86_64::serial::write_str("inside_usable_range offset_from_start=");
            arch::x86_64::serial::write_dec_u64(current_rsp - start);
        }
        arch::x86_64::serial::write_str("\r\n");

        if current_rsp <= end {
            arch::x86_64::serial::write_str("[STACK-DIAG] depth_from_top_bytes=");
            arch::x86_64::serial::write_dec_u64(end - current_rsp);
            arch::x86_64::serial::write_str("\r\n");
        }
    }

    debugcon::write_str("[DEBUG] ZYROS_BOOTSTRAP_STACK_WATERMARK_FAILED\r\n");
    arch::x86_64::halt_forever();
}

/// Emit a named, low-overhead bootstrap-stack watermark checkpoint.
///
/// PERF-03: out-of-line on purpose. Inlining the reporter
/// into deep boot paths (buddy experiment) grew caller
/// frames by ~1.9 KiB once serial logging gained its ring,
/// breaching the 32 KiB headroom gate; one small call
/// frame is far cheaper than the inlined spill area.
#[inline(never)]
pub(crate) fn report_bootstrap_stack_checkpoint(phase: &'static str, start: u64, end: u64) {
    let report = match arch::x86_64::stack::audit_bootstrap_stack(start, end) {
        Ok(report) => report,
        Err(error) => report_bootstrap_stack_audit_failure(phase, error),
    };
    let current_depth_bytes = end - report.current_rsp();

    serial::write_str("[STACK-CHECKPOINT] phase=");
    serial::write_str(phase);
    serial::write_str(" start=");
    serial::write_hex_u64(report.start());
    serial::write_str(" end=");
    serial::write_hex_u64(report.end());
    serial::write_str(" stack_bytes=");
    serial::write_dec_u64(report.stack_bytes());
    serial::write_str(" current_rsp=");
    serial::write_hex_u64(report.current_rsp());
    serial::write_str(" current_depth_bytes=");
    serial::write_dec_u64(current_depth_bytes);
    serial::write_str(" high_water_bytes=");
    serial::write_dec_u64(report.high_water_bytes());
    serial::write_str(" headroom_bytes=");
    serial::write_dec_u64(report.headroom_bytes());
    serial::write_str(" canary_bytes=");
    serial::write_dec_u64(report.canary_bytes());
    serial::write_str("\r\n");
}
