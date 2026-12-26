// SPDX-License-Identifier: MIT OR Apache-2.0
//! Final Bootstrap Stack audit and profile-specific terminal checks.

use core::sync::atomic::{AtomicU8, Ordering};

use crate::arch;
use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
use crate::boot::diagnostics::report_bootstrap_stack_audit_failure;
use zyros_abi::{DEBUG_EXIT_PORT, DEBUG_EXIT_VALUE};

/// Recorded NV-06 power request: 0 none, 1 shutdown
/// (debug-exit), 2 reboot (keyboard-controller reset pulse).
/// Set by the runtime only on a clean terminal; executed
/// here after the final boot marker, with a halt fallback
/// when the mechanism has no effect (device absent).
static POWER_EXIT: AtomicU8 = AtomicU8::new(0);

pub(super) fn request_power_exit(kind: u8) {
    POWER_EXIT.store(kind, Ordering::SeqCst);
}

fn out_u8(port: u16, value: u8) {
    // SAFETY: fixed power-mechanism ports (keyboard
    // controller command port); CPL0, IF clear at finalize.
    unsafe {
        core::arch::asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack));
    }
}

fn in_u8(port: u16) -> u8 {
    let value: u8;
    // SAFETY: keyboard controller status port read; CPL0.
    unsafe {
        core::arch::asm!("in al, dx", out("al") value, in("dx") port, options(nomem, nostack));
    }
    value
}

/// Execute the recorded power mechanism, if any. Shutdown
/// writes the QEMU isa-debug-exit port (labelled in the
/// `[RT-POWER]` record; ACPI S5 is not constructible from
/// the current FADT snapshot). Reboot pulses the keyboard
/// controller reset line after its input buffer drains
/// (bounded wait). Either way control falls through to the
/// halt loop when the mechanism has no effect.
fn execute_power_exit() {
    match POWER_EXIT.load(Ordering::SeqCst) {
        1 => {
            debugcon_write_str("[DEBUG] ZYROS_DEBUG_EXIT\r\n");
            // SAFETY: isa-debug-exit port; QEMU exits with
            // status (value << 1) | 1 when the device is
            // present, the write is ignored otherwise.
            unsafe {
                core::arch::asm!(
                    "out dx, eax",
                    in("dx") DEBUG_EXIT_PORT,
                    in("eax") DEBUG_EXIT_VALUE,
                    options(nomem, nostack)
                );
            }
        }
        2 => {
            debugcon_write_str("[DEBUG] ZYROS_KEYBOARD_RESET\r\n");
            for _ in 0..100_000 {
                if in_u8(0x64) & 0x02 == 0 {
                    break;
                }
            }
            out_u8(0x64, 0xfe);
        }
        _ => {}
    }
}

/// Perform the final Stack watermark and terminate through the selected test profile.
///
/// This is the terminal phase of the single-BSP bootstrap. The CR3 rollback
/// probe, when enabled, must already have completed its post-resume retention
/// audit before this function is called.
#[inline(never)]
pub(crate) fn finalize_bootstrap(stack_start: u64, stack_end: u64) -> ! {
    #[cfg(feature = "qemu-irq-entry-test")]
    arch::x86_64::exceptions::irq::run();

    let final_stack_report =
        match arch::x86_64::stack::audit_bootstrap_stack(stack_start, stack_end) {
            Ok(report) => report,
            Err(error) => report_bootstrap_stack_audit_failure("final runtime ready", error),
        };
    arch::x86_64::serial::write_str("[STACK] phase=final_runtime_ready stack_bytes=");
    arch::x86_64::serial::write_dec_u64(final_stack_report.stack_bytes());
    arch::x86_64::serial::write_str(" high_water_bytes=");
    arch::x86_64::serial::write_dec_u64(final_stack_report.high_water_bytes());
    arch::x86_64::serial::write_str(" headroom_bytes=");
    arch::x86_64::serial::write_dec_u64(final_stack_report.headroom_bytes());
    arch::x86_64::serial::write_str(" canary_bytes=");
    arch::x86_64::serial::write_dec_u64(final_stack_report.canary_bytes());
    arch::x86_64::serial::write_str("\r\n");
    debugcon_write_str("[DEBUG] ZYROS_BOOTSTRAP_STACK_FINAL_WATERMARK_PASSED\r\n");
    #[cfg(feature = "qemu-cr3-rollback-test")]
    {
        debugcon_write_str("[DEBUG] ZYROS_CR3_ROLLBACK_RESUMED\r\n");
    }

    #[cfg(feature = "qemu-ist-test")]
    {
        arch::x86_64::serial::write_str("[TEST] Triggering INT3 through the IST1 test gate...\r\n");
        unsafe {
            core::arch::asm!("int3");
        }
        arch::x86_64::serial::write_str(
            "[FAIL] IST1 test interrupt returned without exception dispatch.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_IST_STACK_TEST_FAILED\r\n");
    }

    #[cfg(all(
        feature = "qemu-exception-test",
        not(feature = "qemu-cr3-rollback-test")
    ))]
    {
        arch::x86_64::serial::write_str("[TEST] Triggering controlled INT3 breakpoint...\r\n");
        unsafe {
            core::arch::asm!("int3");
        }
        arch::x86_64::serial::write_str(
            "[FAIL] INT3 returned without reaching the exception handler.\r\n",
        );
    }

    #[cfg(not(any(
        feature = "qemu-exception-test",
        feature = "qemu-cr3-rollback-test",
        feature = "qemu-ist-test"
    )))]
    {
        arch::x86_64::serial::write_str("[ OK ] ZyrOS is alive. CPU halted safely.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_BOOT_MESSAGE_COMPLETE\r\n");
    }

    // PERF-03: the post-runtime stack telemetry
    // (post_allocator_pre_transition, final_runtime_ready)
    // is enqueued after the runtime's terminal drain;
    // flush the ring before the power mechanism exits.
    arch::x86_64::serial::drain();
    execute_power_exit();
    arch::x86_64::halt_forever();
}
