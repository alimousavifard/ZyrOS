// SPDX-License-Identifier: MIT OR Apache-2.0
//! Pure IA32_APIC_BASE decoding contract cases.

use super::{ApicBaseError, ApicBaseMode, ApicBaseSnapshot};

const BASE: u64 = 0xfee0_0000;
const BSP: u64 = 1 << 8;
const X2APIC: u64 = 1 << 10;
const ENABLE: u64 = 1 << 11;
const PHYSICAL_BITS: u8 = 40;

pub(crate) fn test_contract() -> bool {
    let disabled = match ApicBaseSnapshot::decode(
        BASE | BSP,
        true,
        true,
        PHYSICAL_BITS,
        BASE,
    ) {
        Ok(snapshot) => snapshot,
        Err(_) => return false,
    };
    if disabled.mode() != ApicBaseMode::Disabled
        || disabled.physical_base() != BASE
        || !disabled.is_bootstrap_processor()
    {
        return false;
    }

    let xapic = match ApicBaseSnapshot::decode(
        BASE | BSP | ENABLE,
        true,
        true,
        PHYSICAL_BITS,
        BASE,
    ) {
        Ok(snapshot) => snapshot,
        Err(_) => return false,
    };
    if xapic.mode() != ApicBaseMode::XApic || xapic.raw() != (BASE | BSP | ENABLE) {
        return false;
    }

    let x2apic = match ApicBaseSnapshot::decode(
        BASE | BSP | ENABLE | X2APIC,
        true,
        true,
        PHYSICAL_BITS,
        BASE,
    ) {
        Ok(snapshot) => snapshot,
        Err(_) => return false,
    };
    if x2apic.mode() != ApicBaseMode::X2Apic {
        return false;
    }

    // Bit 35 belongs to the architectural APIC base field [35:12].
    let high_architectural_base = 1u64 << 35;
    let high_base = match ApicBaseSnapshot::decode(
        high_architectural_base | BSP | ENABLE,
        true,
        true,
        36,
        high_architectural_base,
    ) {
        Ok(snapshot) => snapshot,
        Err(_) => return false,
    };
    if high_base.physical_base() != high_architectural_base {
        return false;
    }

    ApicBaseSnapshot::decode(BASE | BSP, false, false, PHYSICAL_BITS, BASE)
        == Err(ApicBaseError::CpuApicUnsupported)
        && ApicBaseSnapshot::decode(
            BASE | BSP | ENABLE | X2APIC,
            true,
            false,
            PHYSICAL_BITS,
            BASE,
        ) == Err(ApicBaseError::CpuX2ApicUnsupported)
        && ApicBaseSnapshot::decode(BASE | BSP | X2APIC, true, true, PHYSICAL_BITS, BASE)
            == Err(ApicBaseError::InvalidModeCombination)
        && ApicBaseSnapshot::decode(BASE | BSP, true, true, 35, BASE)
            == Err(ApicBaseError::InvalidPhysicalAddressWidth)
        && ApicBaseSnapshot::decode(BASE | BSP, true, true, 53, BASE)
            == Err(ApicBaseError::InvalidPhysicalAddressWidth)
        && ApicBaseSnapshot::decode(BASE | BSP | 1, true, true, PHYSICAL_BITS, BASE)
            == Err(ApicBaseError::ReservedBitsSet)
        && ApicBaseSnapshot::decode(BASE | BSP | (1 << 60), true, true, PHYSICAL_BITS, BASE)
            == Err(ApicBaseError::ReservedBitsSet)
        // IA32_APIC_BASE bits 36..=63 are reserved even when MAXPHYADDR is wider.
        && ApicBaseSnapshot::decode(BASE | BSP | (1 << 36), true, true, 40, BASE)
            == Err(ApicBaseError::ReservedBitsSet)
        && ApicBaseSnapshot::decode(BASE | BSP | (1 << 51), true, true, 52, BASE)
            == Err(ApicBaseError::ReservedBitsSet)
        && ApicBaseSnapshot::decode(ENABLE | BSP, true, true, PHYSICAL_BITS, BASE)
            == Err(ApicBaseError::InvalidApicBaseAddress)
        && ApicBaseSnapshot::decode(BASE | BSP, true, true, PHYSICAL_BITS, 0)
            == Err(ApicBaseError::InvalidApicBaseAddress)
        && ApicBaseSnapshot::decode(BASE | BSP, true, true, PHYSICAL_BITS, BASE + 0x1000)
            == Err(ApicBaseError::MadtAddressMismatch)
        && ApicBaseSnapshot::decode(BASE | ENABLE, true, true, PHYSICAL_BITS, BASE)
            == Err(ApicBaseError::CurrentProcessorNotBootstrapProcessor)
}
