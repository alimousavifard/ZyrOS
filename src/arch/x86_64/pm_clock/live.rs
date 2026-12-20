// SPDX-License-Identifier: MIT OR Apache-2.0
use super::{Clock, Gas};
use crate::arch::x86_64::{activation, debugcon, halt_forever, serial};
use crate::boot::BootInfoSnapshot;

#[inline(never)]
pub(crate) fn run(info: &BootInfoSnapshot) {
    if observe(info).is_none() {
        serial::write_str("[FAIL] ACPI PM clock unavailable or outside observation bounds\r\n");
        debugcon::write_str("[DEBUG] ZYROS_PM_CLOCK_FAILED\r\n");
        halt_forever();
    }
}

fn observe(info: &BootInfoSnapshot) -> Option<()> {
    let snapshot = info.acpi_discovery().snapshot()?;
    let fadt = snapshot.platform().fadt()?;
    let extended = fadt.extended_pm_timer().map(|gas| Gas {
        space: gas.address_space_id(),
        bits: gas.bit_width(),
        offset: gas.bit_offset(),
        access: gas.access_size(),
        address: gas.address(),
    });
    let width = fadt.pm_timer_width_bits();
    let clock = Clock::select(
        fadt.hardware_reduced_acpi(),
        width,
        fadt.legacy_pm_timer_block(),
        fadt.legacy_pm_timer_length(),
        extended,
    )?;
    if activation::interrupts_enabled() {
        return None;
    }
    let (start, first, second) = clock.sample(|port| {
        let raw: u32;
        // SAFETY: isolated q35 image on the BSP with IF clear. The
        // checksummed FADT and profile agree on the 32-bit PM timer
        // I/O port. IN reads one dword and does not change the device.
        unsafe {
            core::arch::asm!("in eax, dx", in("dx") port, out("eax") raw,
                options(nomem, nostack, preserves_flags));
        }
        raw
    })?;
    if activation::interrupts_enabled() {
        return None;
    }
    serial::write_str("[PM-CLOCK] port=");
    serial::write_hex_u64(u64::from(clock.port));
    for (label, value) in [
        (" width=", u32::from(width)),
        (" gas=", u32::from(extended.is_some())),
        (" start=", start),
        (" mid=", first.end),
        (" end=", second.end),
        (" ticks1=", first.ticks),
        (" ticks2=", second.ticks),
        (" polls1=", first.polls),
        (" polls2=", second.polls),
    ] {
        serial::write_str(label);
        serial::write_dec_u64(u64::from(value));
    }
    serial::write_str(" writes=0 if=0 status=passed\r\n");
    debugcon::write_str("[DEBUG] ZYROS_PM_CLOCK_PASSED\r\n");
    Some(())
}
