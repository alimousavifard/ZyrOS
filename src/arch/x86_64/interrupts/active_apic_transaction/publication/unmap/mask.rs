// SPDX-License-Identifier: MIT OR Apache-2.0
//! ADR-059. No general register write API. Host tests use the same bit policy.

const FIELDS: u32 = 0xafff;
const MASK: u32 = 1 << 16;

fn masked_low(before: u32) -> u32 {
    // Never echo Delivery Status, Remote IRR or reserved bits.
    (before & FIELDS) | MASK
}

fn verified(before: u32, after: u32) -> bool {
    after & (MASK | FIELDS) == masked_low(before)
}

/// # Safety
/// The caller exclusively owns the published UC window on the sole BSP,
/// with IF clear, stable CPU state and the discovery selector restored.
#[cfg(not(test))]
pub(super) unsafe fn run(
    registry: &crate::arch::x86_64::interrupts::ApicResourceRegistry,
    sample: (u32, u32),
    saved: u32,
) -> Result<(), super::Error> {
    use super::{serial, Error, PAGE_BYTES};
    use crate::arch::x86_64::interrupts::{
        active_apic_mapping::APIC_MMIO_WINDOW_BASE,
        apic_discovery::{derive_io_apic_gsi_ranges, IoApicRegisterSnapshot},
    };
    use core::ptr::{read_volatile, without_provenance_mut, write_volatile};

    const FAILED: Error = Error::IoApicMaskFailed;
    const IO: usize = (APIC_MMIO_WINDOW_BASE + PAGE_BYTES) as usize;
    let snapshot = IoApicRegisterSnapshot::decode(sample.0, sample.1).map_err(|_| FAILED)?;
    let ranges = derive_io_apic_gsi_ranges(registry, &[snapshot]).map_err(|_| FAILED)?;
    let range = ranges.get(0).ok_or(FAILED)?;
    let count = snapshot.version().redirection_entry_count() as u32;
    if ranges.len() != 1 || range.first() != 0 || range.last_inclusive() != 23 || count != 24 {
        return Err(FAILED);
    }

    let selector = without_provenance_mut::<u32>(IO);
    let data = without_provenance_mut::<u32>(IO + 0x10);
    // SAFETY: the caller holds the aligned q35 registers outside Rust
    // allocations. The decoded count bounds every even selector to 0x3e.
    // No operation after selection may return before the restore attempt.
    let mut completed = 0;
    unsafe {
        if read_volatile(selector) != saved {
            return Err(FAILED);
        }
        for entry in 0..count {
            let low = 0x10 + 2 * entry;
            write_volatile(selector, low);
            if read_volatile(selector) != low {
                break;
            }
            let before = read_volatile(data);
            let write = masked_low(before);
            if read_volatile(selector) != low {
                break;
            }
            write_volatile(data, write);
            let after = read_volatile(data);
            if read_volatile(selector) != low || !verified(before, after) {
                break;
            }
            completed += 1;
            serial::write_str("[APIC-LIVE-RTE] index=");
            serial::write_dec_u64(entry as u64);
            serial::write_str(" selector=");
            serial::write_dec_u64(low as u64);
            serial::write_str(" before=");
            serial::write_hex_u64(before as u64);
            serial::write_str(" write=");
            serial::write_hex_u64(write as u64);
            serial::write_str(" after=");
            serial::write_hex_u64(after as u64);
            serial::write_str("\r\n");
        }
        // Never roll a masked input back to an unmasked state on error.
        write_volatile(selector, saved);
        let restored = read_volatile(selector);
        if restored != saved || completed != count {
            return Err(FAILED);
        }
        serial::write_str("[APIC-LIVE-RTE-RESTORED] selector=");
        serial::write_dec_u64(restored as u64);
        serial::write_str("\r\n");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_fields_and_mask_for_every_low_word() {
        for value in 0..=0xffff {
            let expected = (value & !(1 << 12 | 1 << 14)) | (1 << 16);
            for before in [value, value | 0xffff_0000] {
                assert_eq!(masked_low(before), expected);
                assert!(verified(before, expected));
                assert!(verified(before, expected | 0x5000));
                assert!(!verified(before, expected & !MASK));
            }
        }
    }

    #[test]
    fn reject_drift_in_each_writable_field() {
        for bit in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 16] {
            let before = 0x1234;
            assert!(!verified(before, masked_low(before) ^ (1 << bit)));
        }
    }
}
