//! Read-only preflight checks for a future x86-64 address-space activation.
//!
//! This module captures the active paging control state and verifies a small,
//! explicit set of critical mappings against a detached candidate root.
//! It intentionally does not write CR3, change CR0/CR4/EFER, or invalidate TLBs.
//!
//! Passing this preflight is necessary but not sufficient for activation:
//! callers must also prove that every kernel, boot, allocator, device, and
//! per-CPU mapping required after the switch is present in the candidate.

use core::arch::{asm, x86_64::__cpuid};

use crate::memory::VirtualAddress;

use super::paging_build::{
    DetachedPageTable, DetachedPageTranslation, PageTableBuildError,
};
use super::paging_inspect::{
    HardwarePagePermissions, PageTableInspectError, PageTableInspector,
};

const PAGE_BYTES: u64 = 4096;
const EFER_MSR: u32 = 0xc000_0080;

const CR0_PROTECTED_MODE: u64 = 1 << 0;
const CR0_WRITE_PROTECT: u64 = 1 << 16;
const CR0_PAGING: u64 = 1 << 31;

const CR4_PAE: u64 = 1 << 5;
const CR4_GLOBAL_PAGES: u64 = 1 << 7;
const CR4_LA57: u64 = 1 << 12;
const CR4_PCIDE: u64 = 1 << 17;
const CR4_SMEP: u64 = 1 << 20;
const CR4_SMAP: u64 = 1 << 21;

const EFER_LONG_MODE_ACTIVE: u64 = 1 << 10;
const EFER_NO_EXECUTE_ENABLE: u64 = 1 << 11;

/// Roles of virtual mappings that must survive a future address-space switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CriticalMappingRole {
    KernelCode,
    KernelStack,
    InterruptDescriptorTable,
    GlobalDescriptorTable,
    BootDirectMap,
}

impl CriticalMappingRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::KernelCode => "kernel code",
            Self::KernelStack => "current kernel stack",
            Self::InterruptDescriptorTable => "interrupt descriptor table",
            Self::GlobalDescriptorTable => "global descriptor table",
            Self::BootDirectMap => "boot direct-map page-table access",
        }
    }
}

/// One critical virtual address to compare between the active and candidate roots.
///
/// Multiple entries may use the same role, for example the first and last byte
/// of a descriptor table or separate kernel code entry points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CriticalMapping {
    role: CriticalMappingRole,
    virtual_address: VirtualAddress,
}

impl CriticalMapping {
    pub const fn new(
        role: CriticalMappingRole,
        virtual_address: VirtualAddress,
    ) -> Self {
        Self {
            role,
            virtual_address,
        }
    }

    pub const fn role(self) -> CriticalMappingRole {
        self.role
    }

    pub const fn virtual_address(self) -> VirtualAddress {
        self.virtual_address
    }
}

/// A snapshot of the active processor paging state.
///
/// This is observational data only. Capturing it never changes a control
/// register or the active address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagingCpuState {
    cr0: u64,
    cr3: u64,
    cr4: u64,
    efer: u64,
    active_root_physical_address: u64,
    paging_levels: u8,
    physical_address_bits: u8,
}

impl PagingCpuState {
    /// Read CR0, CR3, CR4, and EFER on the current processor.
    ///
    /// # Safety
    /// The caller must execute at a privilege level that permits reading
    /// control registers and EFER. In the current kernel this means CPL 0.
    pub unsafe fn capture() -> Self {
        let cr0: u64;
        let cr3: u64;
        let cr4: u64;

        unsafe {
            asm!(
                "mov {value}, cr0",
                value = out(reg) cr0,
                options(nomem, nostack, preserves_flags)
            );
            asm!(
                "mov {value}, cr3",
                value = out(reg) cr3,
                options(nomem, nostack, preserves_flags)
            );
            asm!(
                "mov {value}, cr4",
                value = out(reg) cr4,
                options(nomem, nostack, preserves_flags)
            );
        }

        let efer_low: u32;
        let efer_high: u32;
        unsafe {
            asm!(
                "rdmsr",
                in("ecx") EFER_MSR,
                out("eax") efer_low,
                out("edx") efer_high,
                options(nomem, nostack, preserves_flags)
            );
        }
        let efer = ((efer_high as u64) << 32) | efer_low as u64;

        let maximum_extended_leaf = __cpuid(0x8000_0000).eax;
        let physical_address_bits = if maximum_extended_leaf >= 0x8000_0008 {
            (__cpuid(0x8000_0008).eax & 0xff) as u8
        } else {
            // The x86-64 architectural baseline.
            36
        };

        let physical_address_mask = if (32..=52).contains(&physical_address_bits) {
            ((1u64 << physical_address_bits) - 1) & !(PAGE_BYTES - 1)
        } else {
            0
        };
        let active_root_physical_address = cr3 & physical_address_mask;
        let paging_levels = if cr4 & CR4_LA57 != 0 { 5 } else { 4 };

        Self {
            cr0,
            cr3,
            cr4,
            efer,
            active_root_physical_address,
            paging_levels,
            physical_address_bits,
        }
    }

    /// Check that the captured processor state is suitable for a future
    /// controlled paging-root transition.
    pub fn validate(&self) -> Result<(), ActivationError> {
        if self.cr0 & CR0_PROTECTED_MODE == 0 {
            return Err(ActivationError::ProtectedModeDisabled);
        }
        if self.cr0 & CR0_PAGING == 0 {
            return Err(ActivationError::PagingDisabled);
        }
        if self.cr0 & CR0_WRITE_PROTECT == 0 {
            return Err(ActivationError::WriteProtectDisabled);
        }
        if self.cr4 & CR4_PAE == 0 {
            return Err(ActivationError::PaeDisabled);
        }
        if self.efer & EFER_LONG_MODE_ACTIVE == 0 {
            return Err(ActivationError::LongModeInactive);
        }
        if self.efer & EFER_NO_EXECUTE_ENABLE == 0 {
            return Err(ActivationError::NoExecuteDisabled);
        }
        if !(32..=52).contains(&self.physical_address_bits) {
            return Err(ActivationError::UnsupportedPhysicalAddressWidth);
        }
        if self.active_root_physical_address == 0
            || self.active_root_physical_address % PAGE_BYTES != 0
        {
            return Err(ActivationError::InvalidActiveRoot);
        }

        Ok(())
    }

    pub const fn raw_cr0(self) -> u64 {
        self.cr0
    }

    pub const fn raw_cr3(self) -> u64 {
        self.cr3
    }

    pub const fn raw_cr4(self) -> u64 {
        self.cr4
    }

    pub const fn raw_efer(self) -> u64 {
        self.efer
    }

    pub const fn active_root_physical_address(self) -> u64 {
        self.active_root_physical_address
    }

    pub const fn paging_levels(self) -> u8 {
        self.paging_levels
    }

    pub const fn physical_address_bits(self) -> u8 {
        self.physical_address_bits
    }

    pub const fn write_protect_enabled(self) -> bool {
        self.cr0 & CR0_WRITE_PROTECT != 0
    }

    pub const fn nx_enabled(self) -> bool {
        self.efer & EFER_NO_EXECUTE_ENABLE != 0
    }

    pub const fn pcid_enabled(self) -> bool {
        self.cr4 & CR4_PCIDE != 0
    }

    pub const fn global_pages_enabled(self) -> bool {
        self.cr4 & CR4_GLOBAL_PAGES != 0
    }

    pub const fn smep_enabled(self) -> bool {
        self.cr4 & CR4_SMEP != 0
    }

    pub const fn smap_enabled(self) -> bool {
        self.cr4 & CR4_SMAP != 0
    }
}

/// Current descriptor-table register values captured with SIDT or SGDT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DescriptorTableRegister {
    base: u64,
    limit: u16,
}

impl DescriptorTableRegister {
    pub const fn base(self) -> u64 {
        self.base
    }

    pub const fn limit(self) -> u16 {
        self.limit
    }

    pub fn end_inclusive(self) -> Option<u64> {
        self.base.checked_add(self.limit as u64)
    }
}

#[repr(C, packed)]
struct DescriptorTablePointer {
    limit: u16,
    base: u64,
}

/// Read the current IDTR without modifying it.
///
/// # Safety
/// The caller must execute in the kernel environment where descriptor-table
/// state is stable for the duration of the read.
pub unsafe fn read_current_idtr() -> DescriptorTableRegister {
    let mut pointer = DescriptorTablePointer { limit: 0, base: 0 };
    unsafe {
        asm!(
            "sidt [{address}]",
            address = in(reg) &mut pointer,
            options(nostack, preserves_flags)
        );
    }

    let limit = unsafe { core::ptr::addr_of!(pointer.limit).read_unaligned() };
    let base = unsafe { core::ptr::addr_of!(pointer.base).read_unaligned() };
    DescriptorTableRegister { base, limit }
}

/// Read the current GDTR without modifying it.
///
/// # Safety
/// The caller must execute in the kernel environment where descriptor-table
/// state is stable for the duration of the read.
pub unsafe fn read_current_gdtr() -> DescriptorTableRegister {
    let mut pointer = DescriptorTablePointer { limit: 0, base: 0 };
    unsafe {
        asm!(
            "sgdt [{address}]",
            address = in(reg) &mut pointer,
            options(nostack, preserves_flags)
        );
    }

    let limit = unsafe { core::ptr::addr_of!(pointer.limit).read_unaligned() };
    let base = unsafe { core::ptr::addr_of!(pointer.base).read_unaligned() };
    DescriptorTableRegister { base, limit }
}

/// Errors returned by the read-only activation preflight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActivationError {
    ProtectedModeDisabled,
    PagingDisabled,
    WriteProtectDisabled,
    PaeDisabled,
    LongModeInactive,
    NoExecuteDisabled,
    UnsupportedPhysicalAddressWidth,
    InvalidActiveRoot,
    ActiveInspectorMismatch,
    CandidateRootInvalid,
    CandidateRootIsActive,
    PagingLevelMismatch,
    PhysicalAddressWidthMismatch,
    NoCriticalMappings,
    ActiveMappingMissing(CriticalMappingRole),
    CandidateMappingMissing(CriticalMappingRole),
    PhysicalTargetMismatch(CriticalMappingRole),
    UnsafeActivePermissions(CriticalMappingRole),
    UnsafeCandidatePermissions(CriticalMappingRole),
    ActivePageTable(PageTableInspectError),
    CandidatePageTable(PageTableBuildError),
}

impl ActivationError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ProtectedModeDisabled => "processor protected mode is disabled",
            Self::PagingDisabled => "processor paging is disabled",
            Self::WriteProtectDisabled => "supervisor write-protect is disabled",
            Self::PaeDisabled => "physical-address extension is disabled",
            Self::LongModeInactive => "64-bit long mode is not active",
            Self::NoExecuteDisabled => "execute-disable support is not enabled in EFER",
            Self::UnsupportedPhysicalAddressWidth => "CPU physical-address width is unsupported",
            Self::InvalidActiveRoot => "active CR3 does not contain a valid page-table root",
            Self::ActiveInspectorMismatch => "captured CPU paging state differs from the active page-table inspector",
            Self::CandidateRootInvalid => "candidate page-table root is zero, misaligned, or out of range",
            Self::CandidateRootIsActive => "candidate page-table root is already the active CR3 root",
            Self::PagingLevelMismatch => "candidate paging depth differs from the active CPU mode",
            Self::PhysicalAddressWidthMismatch => "candidate physical-address width differs from the CPU",
            Self::NoCriticalMappings => "activation preflight requires at least one critical mapping",
            Self::ActiveMappingMissing(role) => match role {
                CriticalMappingRole::KernelCode => "active kernel code mapping is missing",
                CriticalMappingRole::KernelStack => "active kernel stack mapping is missing",
                CriticalMappingRole::InterruptDescriptorTable => "active IDT mapping is missing",
                CriticalMappingRole::GlobalDescriptorTable => "active GDT mapping is missing",
                CriticalMappingRole::BootDirectMap => "active HHDM mapping is missing",
            },
            Self::CandidateMappingMissing(role) => match role {
                CriticalMappingRole::KernelCode => "candidate kernel code mapping is missing",
                CriticalMappingRole::KernelStack => "candidate kernel stack mapping is missing",
                CriticalMappingRole::InterruptDescriptorTable => "candidate IDT mapping is missing",
                CriticalMappingRole::GlobalDescriptorTable => "candidate GDT mapping is missing",
                CriticalMappingRole::BootDirectMap => "candidate HHDM mapping is missing",
            },
            Self::PhysicalTargetMismatch(_) => "candidate maps a critical virtual address to a different physical address",
            Self::UnsafeActivePermissions(_) => "active critical mapping does not provide the access required by its role",
            Self::UnsafeCandidatePermissions(_) => "candidate critical mapping is not supervisor-only and W^X-safe for its role",
            Self::ActivePageTable(error) => error.as_str(),
            Self::CandidatePageTable(error) => error.as_str(),
        }
    }

}

/// Successful report for a candidate that passed all supplied mapping checks.
///
/// This report is not an activation token and does not make the candidate safe
/// to load into CR3. The caller remains responsible for auditing every mapping
/// and all processor-specific transition requirements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActivationPreflightReport {
    active_root_physical_address: u64,
    candidate_root_physical_address: u64,
    paging_levels: u8,
    physical_address_bits: u8,
    critical_mappings_verified: usize,
    pcid_enabled: bool,
    global_pages_enabled: bool,
    smep_enabled: bool,
    smap_enabled: bool,
}

impl ActivationPreflightReport {
    pub const fn active_root_physical_address(self) -> u64 {
        self.active_root_physical_address
    }

    pub const fn candidate_root_physical_address(self) -> u64 {
        self.candidate_root_physical_address
    }

    pub const fn paging_levels(self) -> u8 {
        self.paging_levels
    }

    pub const fn physical_address_bits(self) -> u8 {
        self.physical_address_bits
    }

    pub const fn critical_mappings_verified(self) -> usize {
        self.critical_mappings_verified
    }

    pub const fn pcid_enabled(self) -> bool {
        self.pcid_enabled
    }

    pub const fn global_pages_enabled(self) -> bool {
        self.global_pages_enabled
    }

    pub const fn smep_enabled(self) -> bool {
        self.smep_enabled
    }

    pub const fn smap_enabled(self) -> bool {
        self.smap_enabled
    }
}

/// Compare one detached candidate against the active address space.
///
/// The function checks CPU paging invariants, confirms that the active
/// inspector describes the captured CR3, validates candidate root geometry,
/// and compares every requested critical mapping. It never activates the
/// candidate and never changes processor state.
///
/// The required list should include at least kernel code, the current stack,
/// the IDT, the GDT, and the direct-map regions needed immediately after a
/// transition. A short sentinel list is only a preflight, not a proof that all
/// required mappings have been cloned.
pub fn preflight(
    cpu: &PagingCpuState,
    active: &PageTableInspector<'_>,
    candidate: &mut DetachedPageTable<'_, '_, '_>,
    required: &[CriticalMapping],
) -> Result<ActivationPreflightReport, ActivationError> {
    cpu.validate()?;

    if active.root_physical_address() != cpu.active_root_physical_address()
        || active.levels() != cpu.paging_levels()
        || active.physical_address_bits() != cpu.physical_address_bits()
    {
        return Err(ActivationError::ActiveInspectorMismatch);
    }

    if required.is_empty() {
        return Err(ActivationError::NoCriticalMappings);
    }

    let candidate_root = candidate.root_physical_address();
    let maximum_physical_address = 1u64 << cpu.physical_address_bits();

    if candidate_root == 0
        || candidate_root % PAGE_BYTES != 0
        || candidate_root >= maximum_physical_address
    {
        return Err(ActivationError::CandidateRootInvalid);
    }

    if candidate_root == cpu.active_root_physical_address() {
        return Err(ActivationError::CandidateRootIsActive);
    }

    if candidate.levels() != cpu.paging_levels() {
        return Err(ActivationError::PagingLevelMismatch);
    }

    if candidate.physical_address_bits() != cpu.physical_address_bits() {
        return Err(ActivationError::PhysicalAddressWidthMismatch);
    }

    // First validate that every sentinel is currently mapped and that its
    // active permissions meet the role-specific minimum. This prevents a
    // missing active mapping from being mistaken for a candidate defect.
    for critical in required {
        let active_translation = active
            .translate(critical.virtual_address())
            .map_err(ActivationError::ActivePageTable)?
            .ok_or(ActivationError::ActiveMappingMissing(critical.role()))?;

        validate_active_role_permissions(critical.role(), active_translation.permissions())?;
    }

    // Then compare the candidate with the active mapping at each sentinel.
    for critical in required {
        let active_translation = active
            .translate(critical.virtual_address())
            .map_err(ActivationError::ActivePageTable)?
            .ok_or(ActivationError::ActiveMappingMissing(critical.role()))?;

        let candidate_translation = candidate
            .translate(critical.virtual_address())
            .map_err(ActivationError::CandidatePageTable)?
            .ok_or(ActivationError::CandidateMappingMissing(critical.role()))?;

        if active_translation.physical_address() != candidate_translation.physical_address() {
            return Err(ActivationError::PhysicalTargetMismatch(critical.role()));
        }

        validate_candidate_role_permissions(
            critical.role(),
            candidate_translation,
        )?;
    }

    Ok(ActivationPreflightReport {
        active_root_physical_address: cpu.active_root_physical_address(),
        candidate_root_physical_address: candidate_root,
        paging_levels: cpu.paging_levels(),
        physical_address_bits: cpu.physical_address_bits(),
        critical_mappings_verified: required.len(),
        pcid_enabled: cpu.pcid_enabled(),
        global_pages_enabled: cpu.global_pages_enabled(),
        smep_enabled: cpu.smep_enabled(),
        smap_enabled: cpu.smap_enabled(),
    })
}

fn validate_active_role_permissions(
    role: CriticalMappingRole,
    permissions: HardwarePagePermissions,
) -> Result<(), ActivationError> {
    // Limine's initial HHDM and identity mappings may be RWX. The active
    // mapping is checked for the access the kernel currently relies on; the
    // candidate is separately required to tighten data mappings to NX.
    let valid = match role {
        CriticalMappingRole::KernelCode => {
            permissions.is_executable() && !permissions.is_user_accessible()
        }
        CriticalMappingRole::KernelStack | CriticalMappingRole::BootDirectMap => {
            permissions.is_writable() && !permissions.is_user_accessible()
        }
        CriticalMappingRole::InterruptDescriptorTable
        | CriticalMappingRole::GlobalDescriptorTable => {
            !permissions.is_user_accessible()
        }
    };

    if valid {
        Ok(())
    } else {
        Err(ActivationError::UnsafeActivePermissions(role))
    }
}

fn validate_candidate_role_permissions(
    role: CriticalMappingRole,
    permissions: DetachedPageTranslation,
) -> Result<(), ActivationError> {
    // Candidate mappings must be supervisor-only and never writable+executable.
    // Code is RX, the current stack and HHDM are RW/NX, and descriptor tables
    // are RO/NX after their contents have been initialized.
    let valid = match role {
        CriticalMappingRole::KernelCode => {
            permissions.is_executable()
                && !permissions.is_writable()
                && !permissions.is_user_accessible()
        }
        CriticalMappingRole::KernelStack | CriticalMappingRole::BootDirectMap => {
            permissions.is_writable()
                && !permissions.is_executable()
                && !permissions.is_user_accessible()
        }
        CriticalMappingRole::InterruptDescriptorTable
        | CriticalMappingRole::GlobalDescriptorTable => {
            !permissions.is_writable()
                && !permissions.is_executable()
                && !permissions.is_user_accessible()
        }
    };

    if valid {
        Ok(())
    } else {
        Err(ActivationError::UnsafeCandidatePermissions(role))
    }
}
