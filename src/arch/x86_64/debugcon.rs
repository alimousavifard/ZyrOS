// SPDX-License-Identifier: MIT OR Apache-2.0
//! Minimal x86 debug-console output for early boot and QEMU diagnostics.

use core::arch::asm;

/// Write directly to QEMU's x86 debug console (I/O port 0xE9).
///
/// This path is independent of COM1 initialization and is available from the
/// earliest Rust boot code. It is intended for deterministic CI markers.
#[inline]
pub(crate) fn write_str(message: &str) {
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
