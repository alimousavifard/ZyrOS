// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only IA32_APIC_BASE discovery and MADT reconciliation.
//!
//! This module never writes an MSR, accesses APIC registers, maps MMIO,
//! changes page tables, changes CR3, or enables interrupts.

use core::arch::asm;

use super::super::cpu::CpuFeatures;

const IA32_APIC_BASE_MSR: u32 = 0x001b;
const PAGE_BYTES: u64 = 4096;
// IA32_APIC_BASE[35:12] is the architectural base field; [63:36] are reserved.
const APIC_BASE_ADDRESS_MASK: u64 = 0x0000_000f_ffff_f000;
const BSP_FLAG: u64 = 1 << 8;
const X2APIC_ENABLE: u64 = 1 << 10;
const APIC_GLOBAL_ENABLE: u64 = 1 << 11;

/// Current Local APIC operating mode reported by IA32_APIC_BASE.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApicBaseMode {
    Disabled,
    XApic,
    X2Apic,
}

impl ApicBaseMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::XApic => "xapic",
            Self::X2Apic => "x2apic",
        }
    }
}

/// Immutable read-only snapshot of IA32_APIC_BASE on the bootstrap processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApicBaseSnapshot {
    raw: u64,
    physical_base: u64,
    mode: ApicBaseMode,
    is_bootstrap_processor: bool,
}

impl ApicBaseSnapshot {
    /// Read IA32_APIC_BASE after checking the current CPU's APIC capability.
    ///
    /// # Safety
    /// The caller must execute at CPL 0 in 64-bit mode. `features` and
    /// `physical_address_bits` must belong to this same logical processor.
    /// The caller must be running on the bootstrap processor.
    pub unsafe fn capture(
        features: CpuFeatures,
        physical_address_bits: u8,
        madt_local_apic_address: u64,
    ) -> Result<Self, ApicBaseError> {
        if !features.apic() {
            return Err(ApicBaseError::CpuApicUnsupported);
        }

        // SAFETY: the caller guarantees CPL 0 and CPUID.APIC was checked above.
        let raw = unsafe { read_ia32_apic_base() };
        Self::decode(
            raw,
            features.apic(),
            features.x2apic(),
            physical_address_bits,
            madt_local_apic_address,
        )
    }

    /// Decode a captured MSR value without executing privileged instructions.
    pub(crate) fn decode(
        raw: u64,
        apic_supported: bool,
        x2apic_supported: bool,
        physical_address_bits: u8,
        madt_local_apic_address: u64,
    ) -> Result<Self, ApicBaseError> {
        if !apic_supported {
            return Err(ApicBaseError::CpuApicUnsupported);
        }
        if !(36..=52).contains(&physical_address_bits) {
            return Err(ApicBaseError::InvalidPhysicalAddressWidth);
        }

        let physical_limit = 1u64 << physical_address_bits;
        let allowed_bits = APIC_BASE_ADDRESS_MASK | BSP_FLAG | X2APIC_ENABLE | APIC_GLOBAL_ENABLE;
        if raw & !allowed_bits != 0 {
            return Err(ApicBaseError::ReservedBitsSet);
        }

        let is_bootstrap_processor = raw & BSP_FLAG != 0;
        if !is_bootstrap_processor {
            return Err(ApicBaseError::CurrentProcessorNotBootstrapProcessor);
        }

        let apic_enabled = raw & APIC_GLOBAL_ENABLE != 0;
        let x2apic_enabled = raw & X2APIC_ENABLE != 0;
        if x2apic_enabled && !apic_enabled {
            return Err(ApicBaseError::InvalidModeCombination);
        }
        if x2apic_enabled && !x2apic_supported {
            return Err(ApicBaseError::CpuX2ApicUnsupported);
        }

        let mode = match (apic_enabled, x2apic_enabled) {
            (false, false) => ApicBaseMode::Disabled,
            (true, false) => ApicBaseMode::XApic,
            (true, true) => ApicBaseMode::X2Apic,
            (false, true) => return Err(ApicBaseError::InvalidModeCombination),
        };

        let physical_base = raw & APIC_BASE_ADDRESS_MASK;
        validate_apic_base(physical_base, physical_limit)?;
        validate_apic_base(madt_local_apic_address, physical_limit)?;
        if physical_base != madt_local_apic_address {
            return Err(ApicBaseError::MadtAddressMismatch);
        }

        Ok(Self {
            raw,
            physical_base,
            mode,
            is_bootstrap_processor,
        })
    }

    pub const fn raw(self) -> u64 {
        self.raw
    }

    pub const fn physical_base(self) -> u64 {
        self.physical_base
    }

    pub const fn mode(self) -> ApicBaseMode {
        self.mode
    }

    pub const fn is_bootstrap_processor(self) -> bool {
        self.is_bootstrap_processor
    }
}

fn validate_apic_base(base: u64, physical_limit: u64) -> Result<(), ApicBaseError> {
    if base == 0
        || !base.is_multiple_of(PAGE_BYTES)
        || base
            .checked_add(PAGE_BYTES)
            .is_none_or(|end| end > physical_limit)
    {
        return Err(ApicBaseError::InvalidApicBaseAddress);
    }
    Ok(())
}

unsafe fn read_ia32_apic_base() -> u64 {
    let low: u32;
    let high: u32;
    // SAFETY: the caller has checked CPUID.APIC and is executing at CPL 0.
    unsafe {
        asm!(
            "rdmsr",
            in("ecx") IA32_APIC_BASE_MSR,
            out("eax") low,
            out("edx") high,
            options(nomem, nostack, preserves_flags)
        );
    }
    ((high as u64) << 32) | low as u64
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApicBaseError {
    CpuApicUnsupported,
    CpuX2ApicUnsupported,
    InvalidPhysicalAddressWidth,
    ReservedBitsSet,
    InvalidModeCombination,
    CurrentProcessorNotBootstrapProcessor,
    InvalidApicBaseAddress,
    MadtAddressMismatch,
}

impl ApicBaseError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CpuApicUnsupported => "processor does not report the APIC feature",
            Self::CpuX2ApicUnsupported => "IA32_APIC_BASE reports x2APIC without CPUID support",
            Self::InvalidPhysicalAddressWidth => "CPU physical-address width is outside 36..=52",
            Self::ReservedBitsSet => "IA32_APIC_BASE contains nonzero reserved bits",
            Self::InvalidModeCombination => "IA32_APIC_BASE has an invalid EN/EXTD combination",
            Self::CurrentProcessorNotBootstrapProcessor => {
                "IA32_APIC_BASE BSP flag is clear on the bootstrap processor"
            }
            Self::InvalidApicBaseAddress => {
                "APIC base is zero, unaligned or outside physical width"
            }
            Self::MadtAddressMismatch => "IA32_APIC_BASE address does not match the MADT address",
        }
    }
}

mod contract;

/// Allocation-free contract tests for IA32_APIC_BASE decoding.
pub(crate) fn test_contract() -> bool {
    contract::test_contract()
}
