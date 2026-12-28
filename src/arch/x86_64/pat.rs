// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only x86 Page Attribute Table discovery and MMIO cache policy.
//!
//! This module never writes IA32_PAT, maps memory, changes CR3, touches device
//! registers, or enables interrupts. It decodes the active PAT layout and
//! creates an auditable UC mapping token only after the caller supplies a
//! complete read-only alias inventory for one physical page.

use core::arch::asm;

use super::cpu::CpuFeatures;
use super::paging_inspect::PageTableLeafRecord;

const IA32_PAT_MSR: u32 = 0x0277;
const PAGE_BYTES: u64 = 4096;

/// Architectural PAT memory-type encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatMemoryType {
    Uncacheable,
    WriteCombining,
    WriteThrough,
    WriteProtected,
    WriteBack,
    UncacheableMinus,
    Reserved(u8),
}

impl PatMemoryType {
    const fn decode(value: u8) -> Self {
        match value {
            0 => Self::Uncacheable,
            1 => Self::WriteCombining,
            4 => Self::WriteThrough,
            5 => Self::WriteProtected,
            6 => Self::WriteBack,
            7 => Self::UncacheableMinus,
            other => Self::Reserved(other),
        }
    }

    pub const fn encoding(self) -> u8 {
        match self {
            Self::Uncacheable => 0,
            Self::WriteCombining => 1,
            Self::WriteThrough => 4,
            Self::WriteProtected => 5,
            Self::WriteBack => 6,
            Self::UncacheableMinus => 7,
            Self::Reserved(value) => value,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Uncacheable => "UC",
            Self::WriteCombining => "WC",
            Self::WriteThrough => "WT",
            Self::WriteProtected => "WP",
            Self::WriteBack => "WB",
            Self::UncacheableMinus => "UC-",
            Self::Reserved(_) => "reserved",
        }
    }
}

/// A validated three-bit index into the processor's active PAT MSR.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatIndex(u8);

impl PatIndex {
    pub const fn new(index: u8) -> Option<Self> {
        if index < 8 {
            Some(Self(index))
        } else {
            None
        }
    }

    pub const fn value(self) -> u8 {
        self.0
    }

    /// PWT/PCD/PAT bits for a 4 KiB leaf (PAT is bit 7).
    pub const fn leaf_flags_4k(self) -> u64 {
        (((self.0 as u64) & 0b001) << 3)
            | ((((self.0 as u64) >> 1) & 0b001) << 4)
            | ((((self.0 as u64) >> 2) & 0b001) << 7)
    }

    /// PWT/PCD/PAT bits for a 2 MiB or 1 GiB leaf (PAT is bit 12).
    pub const fn leaf_flags_large(self) -> u64 {
        (((self.0 as u64) & 0b001) << 3)
            | ((((self.0 as u64) >> 1) & 0b001) << 4)
            | ((((self.0 as u64) >> 2) & 0b001) << 12)
    }
}

/// Immutable copy of the active IA32_PAT value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatSnapshot {
    raw: u64,
    entries: [PatMemoryType; 8],
}

impl PatSnapshot {
    /// Decode a synthetic PAT value for deterministic policy tests.
    pub(crate) const fn from_raw(raw: u64) -> Self {
        Self {
            raw,
            entries: [
                PatMemoryType::decode(raw as u8),
                PatMemoryType::decode((raw >> 8) as u8),
                PatMemoryType::decode((raw >> 16) as u8),
                PatMemoryType::decode((raw >> 24) as u8),
                PatMemoryType::decode((raw >> 32) as u8),
                PatMemoryType::decode((raw >> 40) as u8),
                PatMemoryType::decode((raw >> 48) as u8),
                PatMemoryType::decode((raw >> 56) as u8),
            ],
        }
    }

    /// Read IA32_PAT on the current privileged logical processor.
    ///
    /// # Safety
    /// The caller must execute at CPL 0 in 64-bit mode. `features` must be the
    /// CPUID feature snapshot for this same logical processor. This method
    /// checks the PAT feature before executing RDMSR and never writes the MSR.
    pub unsafe fn capture(features: CpuFeatures) -> Result<Self, PatError> {
        if !features.pat() {
            return Err(PatError::UnsupportedByCpu);
        }

        let low: u32;
        let high: u32;
        // SAFETY: the caller guarantees CPL 0 and CPUID.PAT was checked above.
        unsafe {
            asm!(
                "rdmsr",
                in("ecx") IA32_PAT_MSR,
                out("eax") low,
                out("edx") high,
                options(nomem, nostack, preserves_flags)
            );
        }
        Ok(Self::from_raw(((high as u64) << 32) | low as u64))
    }

    pub const fn raw(self) -> u64 {
        self.raw
    }

    pub const fn entry(self, index: PatIndex) -> PatMemoryType {
        self.entries[index.0 as usize]
    }

    pub const fn entry_at(self, index: u8) -> Option<PatMemoryType> {
        if index < 8 {
            Some(self.entries[index as usize])
        } else {
            None
        }
    }

    pub const fn find(self, memory_type: PatMemoryType) -> Option<PatIndex> {
        let mut index = 0usize;
        while index < self.entries.len() {
            if as_discriminant_eq(self.entries[index], memory_type) {
                return PatIndex::new(index as u8);
            }
            index += 1;
        }
        None
    }

    pub const fn uncacheable_index(self) -> Option<PatIndex> {
        self.find(PatMemoryType::Uncacheable)
    }

    /// Prove that existing aliases of one MMIO page already use UC.
    ///
    /// # Safety
    /// `aliases` must be the complete result of `PageTableInspector::
    /// collect_physical_aliases(physical_start, 4096, ...)` for the currently
    /// active root. A truncated prefix is not sufficient. The caller must also
    /// ensure no other CPU or component mutates the inspected page tables, and
    /// that IA32_PAT is not changed between this snapshot and mapping creation.
    pub unsafe fn audit_mmio_page_aliases(
        &self,
        physical_start: u64,
        aliases: &[PageTableLeafRecord],
    ) -> Result<MmioAliasAudit, PatError> {
        if physical_start == 0 || !physical_start.is_multiple_of(PAGE_BYTES) {
            return Err(PatError::InvalidMmioPhysicalAddress);
        }
        let physical_end = physical_start
            .checked_add(PAGE_BYTES)
            .ok_or(PatError::PhysicalRangeOverflow)?;
        let pat_index = self
            .uncacheable_index()
            .ok_or(PatError::NoUncacheablePatEntry)?;

        for alias in aliases.iter().copied() {
            let alias_size = alias.page_size_bytes();
            if alias_size < PAGE_BYTES
                || !alias_size.is_power_of_two()
                || alias.physical_base() % alias_size != 0
            {
                return Err(PatError::InvalidAliasRecord);
            }
            let alias_end = alias
                .physical_base()
                .checked_add(alias_size)
                .ok_or(PatError::PhysicalRangeOverflow)?;
            if alias.physical_base() >= physical_end || physical_start >= alias_end {
                continue;
            }

            let alias_type = self
                .entry_at(alias.pat_index())
                .ok_or(PatError::InvalidAliasRecord)?;
            if !alias_policy_compatible(
                alias_type,
                alias.permissions().is_executable(),
                alias.permissions().is_user_accessible(),
            ) {
                return Err(if alias_type != PatMemoryType::Uncacheable {
                    PatError::ConflictingAliasMemoryType
                } else {
                    PatError::ConflictingAliasPermissions
                });
            }
        }

        Ok(MmioAliasAudit {
            physical_start,
            pat_index,
            raw_pat: self.raw,
        })
    }
}

/// Proof that a complete active-page-table alias inventory found no conflicting
/// cache type for one MMIO physical page. The constructor is intentionally
/// private; callers obtain this token through `PatSnapshot::audit_mmio_page_aliases`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MmioAliasAudit {
    physical_start: u64,
    pat_index: PatIndex,
    raw_pat: u64,
}

impl MmioAliasAudit {
    /// QEMU-only fixture for validating detached PTE encoding. The returned
    /// token is not an alias audit and must never authorize an active mapping.
    #[cfg(feature = "qemu-buddy-page-table-test")]
    pub(crate) fn qemu_test_fixture(
        physical_start: u64,
        snapshot: &PatSnapshot,
    ) -> Result<Self, PatError> {
        let pat_index = snapshot
            .uncacheable_index()
            .ok_or(PatError::NoUncacheablePatEntry)?;
        Ok(Self {
            physical_start,
            pat_index,
            raw_pat: snapshot.raw,
        })
    }

    pub const fn physical_start(self) -> u64 {
        self.physical_start
    }

    pub const fn pat_index(self) -> PatIndex {
        self.pat_index
    }

    pub(crate) const fn matches(self, physical_start: u64) -> bool {
        self.physical_start == physical_start
    }

    pub(crate) const fn matches_pat_snapshot(self, raw_pat: u64) -> bool {
        self.raw_pat == raw_pat
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatError {
    UnsupportedByCpu,
    NoUncacheablePatEntry,
    InvalidMmioPhysicalAddress,
    PhysicalRangeOverflow,
    InvalidAliasRecord,
    ConflictingAliasMemoryType,
    ConflictingAliasPermissions,
}

impl PatError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnsupportedByCpu => "processor does not report the PAT feature",
            Self::NoUncacheablePatEntry => "active PAT layout has no exact UC entry",
            Self::InvalidMmioPhysicalAddress => "MMIO physical page is zero or not 4 KiB aligned",
            Self::PhysicalRangeOverflow => "MMIO physical page range overflows",
            Self::InvalidAliasRecord => "active page-table alias record is malformed",
            Self::ConflictingAliasMemoryType => "an existing alias uses a non-UC PAT memory type",
            Self::ConflictingAliasPermissions => {
                "an existing MMIO alias is executable or user-accessible"
            }
        }
    }
}

const fn alias_policy_compatible(
    memory_type: PatMemoryType,
    executable: bool,
    user_accessible: bool,
) -> bool {
    matches!(memory_type, PatMemoryType::Uncacheable) && !executable && !user_accessible
}

const fn as_discriminant_eq(left: PatMemoryType, right: PatMemoryType) -> bool {
    match (left, right) {
        (PatMemoryType::Uncacheable, PatMemoryType::Uncacheable)
        | (PatMemoryType::WriteCombining, PatMemoryType::WriteCombining)
        | (PatMemoryType::WriteThrough, PatMemoryType::WriteThrough)
        | (PatMemoryType::WriteProtected, PatMemoryType::WriteProtected)
        | (PatMemoryType::WriteBack, PatMemoryType::WriteBack)
        | (PatMemoryType::UncacheableMinus, PatMemoryType::UncacheableMinus) => true,
        (PatMemoryType::Reserved(a), PatMemoryType::Reserved(b)) => a == b,
        _ => false,
    }
}

/// Decode PWT/PCD/PAT selectors from one leaf entry.
pub const fn decode_leaf_pat_index(entry: u64, large_page: bool) -> u8 {
    let pat_bit = if large_page { 12 } else { 7 };
    (((entry >> 3) & 1) as u8)
        | ((((entry >> 4) & 1) as u8) << 1)
        | ((((entry >> pat_bit) & 1) as u8) << 2)
}

/// Pure contract tests for PAT decoding, cache selectors and alias policy.
pub fn test_contract() -> bool {
    // Architectural reset layout: WB, WT, UC-, UC, WB, WT, UC-, UC.
    let default = PatSnapshot::from_raw(0x0007_0406_0007_0406);
    if default.entry_at(0) != Some(PatMemoryType::WriteBack)
        || default.entry_at(1) != Some(PatMemoryType::WriteThrough)
        || default.entry_at(2) != Some(PatMemoryType::UncacheableMinus)
        || default.entry_at(3) != Some(PatMemoryType::Uncacheable)
        || default.uncacheable_index().map(PatIndex::value) != Some(3)
    {
        return false;
    }

    // A non-default layout must be decoded rather than assuming index 3.
    let alternate = PatSnapshot::from_raw(0x0007_0406_0700_0106);
    if alternate.uncacheable_index().map(PatIndex::value) != Some(2) {
        return false;
    }

    // Reserved entries are decoded but never selected as a safe cache policy.
    let reserved = PatSnapshot::from_raw(0x0607_0406_0703_0206);
    if reserved.entry_at(1) != Some(PatMemoryType::Reserved(2))
        || reserved.entry_at(2) != Some(PatMemoryType::Reserved(3))
        || reserved.uncacheable_index().is_some()
    {
        return false;
    }

    let mut index = 0u8;
    while index < 8 {
        let pat_index = match PatIndex::new(index) {
            Some(value) => value,
            None => return false,
        };
        if decode_leaf_pat_index(pat_index.leaf_flags_4k(), false) != index
            || decode_leaf_pat_index(pat_index.leaf_flags_large(), true) != index
        {
            return false;
        }
        index += 1;
    }

    // A complete synthetic alias inventory with exact UC and supervisor NX
    // permissions may produce an audit token for the exact physical page.
    let uc_alias = [PageTableLeafRecord::contract_fixture(
        0xfee0_0000,
        PAGE_BYTES,
        3,
        true,
        false,
        false,
    )];
    // SAFETY: the one-element fixture is the complete synthetic alias
    // inventory for this isolated policy contract; no hardware tables exist.
    let accepted_audit = match unsafe { default.audit_mmio_page_aliases(0xfee0_0000, &uc_alias) } {
        Ok(audit) => audit,
        Err(_) => return false,
    };
    if !accepted_audit.matches(0xfee0_0000)
        || !accepted_audit.matches_pat_snapshot(default.raw())
        || accepted_audit.matches_pat_snapshot(default.raw() ^ 1)
        || accepted_audit.pat_index().value() != 3
    {
        return false;
    }

    let wb_alias = [PageTableLeafRecord::contract_fixture(
        0xfee0_0000,
        PAGE_BYTES,
        0,
        true,
        false,
        false,
    )];
    // SAFETY: the synthetic alias list is complete for the same isolated page.
    if !matches!(
        unsafe { default.audit_mmio_page_aliases(0xfee0_0000, &wb_alias) },
        Err(PatError::ConflictingAliasMemoryType)
    ) {
        return false;
    }

    // A PAT layout without an exact UC entry cannot authorize an MMIO token.
    // SAFETY: an empty slice is the complete synthetic alias inventory here.
    if !matches!(
        unsafe { reserved.audit_mmio_page_aliases(0xfee0_0000, &[]) },
        Err(PatError::NoUncacheablePatEntry)
    ) {
        return false;
    }

    let malformed_alias = [PageTableLeafRecord::EMPTY];
    // SAFETY: the synthetic malformed record is the complete fixture inventory.
    if !matches!(
        unsafe { default.audit_mmio_page_aliases(0xfee0_0000, &malformed_alias) },
        Err(PatError::InvalidAliasRecord)
    ) {
        return false;
    }

    let executable_alias = [PageTableLeafRecord::contract_fixture(
        0xfee0_0000,
        PAGE_BYTES,
        3,
        true,
        true,
        false,
    )];
    // SAFETY: the synthetic alias list is complete for the same isolated page.
    if !matches!(
        unsafe { default.audit_mmio_page_aliases(0xfee0_0000, &executable_alias) },
        Err(PatError::ConflictingAliasPermissions)
    ) {
        return false;
    }

    PatIndex::new(8).is_none()
        && default.raw() == 0x0007_0406_0007_0406
        && default.find(PatMemoryType::WriteCombining).is_none()
        && !alias_policy_compatible(PatMemoryType::WriteBack, false, false)
        && !alias_policy_compatible(PatMemoryType::Uncacheable, true, false)
        && !alias_policy_compatible(PatMemoryType::Uncacheable, false, true)
}
