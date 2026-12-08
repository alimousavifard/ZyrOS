// SPDX-License-Identifier: MIT OR Apache-2.0
//! Fail-closed frame acquisition helpers used by boot-time contract exercises.

use crate::{arch, memory};
use crate::arch::x86_64::debugcon;

/// Allocate one frame for a bounded boot-time smoke test or stop with a useful diagnostic.
pub(crate) fn allocate_frame_or_halt<'a, S: memory::MemoryRegionSource>(
    allocator: &mut memory::PhysicalFrameAllocator<'a, S>,
    context: &'static str,
    debug_marker: &'static str,
) -> memory::PhysicalFrame<'a> {
    match allocator.allocate_frame() {
        Ok(Some(frame)) => frame,
        Ok(None) => {
            arch::x86_64::serial::write_str("[FAIL] ");
            arch::x86_64::serial::write_str(context);
            arch::x86_64::serial::write_str(": no allocatable frame available\r\n");
            debugcon::write_str(debug_marker);
            arch::x86_64::halt_forever();
        }
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] ");
            arch::x86_64::serial::write_str(context);
            arch::x86_64::serial::write_str(": ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon::write_str(debug_marker);
            arch::x86_64::halt_forever();
        }
    }
}
