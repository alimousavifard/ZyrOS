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
/// The reporter is forced inline so the checkpoint itself does not add a
/// separate Rust call frame to the measured bootstrap stack. The watermark
/// audit remains the same fail-closed implementation used by the original
/// pre-reclaim and final-runtime checkpoints.
#[inline(always)]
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
