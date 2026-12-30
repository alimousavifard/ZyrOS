// SPDX-License-Identifier: MIT OR Apache-2.0
//! QEMU-only proof of detached, PAT-bound xAPIC MMIO mappings.
//!
//! This module constructs and removes candidate-root mappings only. It never
//! activates the detached root, dereferences a device page, accesses APIC
//! registers, writes an MSR, changes CR3, or performs a TLB invalidation.

use crate::memory::{
    PageMapping, PagePermissions, PageSize, PhysicalAddress, PhysicalFrameToken, VirtualAddress,
};

use super::super::{
    cpu::CpuFeatures,
    paging_build::{DetachedPageTable, PageTableBuildError},
    paging_inspect::{PageTableFrameRecord, PageTableInspector, PageTableLeafRecord},
    pat::{MmioAliasAudit, PatSnapshot},
};
use super::{
    apic_base::{ApicBaseMode, ApicBaseSnapshot},
    ApicAliasAuditSet, ApicResourceRegistry, MmioPage, APIC_ALIAS_RECORD_CAPACITY,
};

const PAGE_BYTES: u64 = 4096;

/// Stable APIC inputs used to refresh the active-root alias audit immediately
/// before the detached mapping transaction.
#[derive(Clone, Copy)]
pub(crate) struct ApicMmioCandidate {
    #[cfg(any(
        feature = "qemu-lapic-calibration-test",
        feature = "qemu-lapic-prediction-test",
        feature = "qemu-lapic-expiry-test",
        feature = "qemu-lapic-delivery-prep-test",
        feature = "qemu-lapic-delivery-test",
        feature = "qemu-lapic-periodic-test",
        feature = "qemu-kernel-sched-test",
        feature = "qemu-kernel-sched-policy-test",
        feature = "qemu-user-preempt-test"
    ))]
    pub(super) clock: super::super::pm_clock::Clock,
    apic_base: ApicBaseSnapshot,
    registry: ApicResourceRegistry,
    cpu_features: CpuFeatures,
}

impl ApicMmioCandidate {
    #[cfg(feature = "qemu-ioapic-discovery-test")]
    pub(crate) fn registry(&self) -> &ApicResourceRegistry {
        &self.registry
    }

    pub(crate) const fn page_count(self) -> usize {
        1 + self.registry.io_apic_count()
    }

    pub(crate) fn capture_pat_snapshot(self) -> Result<PatSnapshot, ApicMmioMappingError> {
        // SAFETY: the candidate retains the CPUID snapshot for this BSP; the
        // PAT reader checks CPUID.PAT before its read-only IA32_PAT RDMSR.
        unsafe { PatSnapshot::capture(self.cpu_features) }
            .map_err(|_| ApicMmioMappingError::PatSnapshotUnavailable)
    }

    /// Re-read IA32_APIC_BASE and prove it still matches the immutable MADT
    /// candidate. This is an MSR read only; it never accesses an APIC MMIO page.
    pub(crate) fn current_apic_base_matches(self, physical_address_bits: u8) -> bool {
        // SAFETY: the candidate retains this BSP's CPUID APIC feature snapshot,
        // and the caller supplies the physical-address width from the same CPU.
        match unsafe {
            ApicBaseSnapshot::capture(
                self.cpu_features,
                physical_address_bits,
                self.registry.local_apic_page().physical_base(),
            )
        } {
            Ok(current) => current == self.apic_base,
            Err(_) => false,
        }
    }

    pub(crate) fn refresh_active_evidence(
        self,
        active: &PageTableInspector<'_>,
        active_page_table_frames: &[PageTableFrameRecord],
        alias_storage: &mut [PageTableLeafRecord],
    ) -> Result<(ApicMmioEvidence, usize), ApicMmioMappingError> {
        let pat_snapshot = self.capture_pat_snapshot()?;
        // SAFETY: the caller supplies a complete fresh active-table inventory
        // and keeps the BSP, page tables and PAT stable throughout this audit.
        let audits = unsafe {
            self.registry.audit_active_aliases(
                active,
                active_page_table_frames,
                pat_snapshot,
                alias_storage,
            )
        }
        .map_err(|_| ApicMmioMappingError::ActiveAliasInventoryUnavailable)?;

        let alias_count = audits
            .local_apic_alias_count()
            .checked_add(
                (0..audits.io_apic_count())
                    .filter_map(|index| audits.io_apic_alias_count(index))
                    .sum::<usize>(),
            )
            .ok_or(ApicMmioMappingError::EvidenceRefreshMismatch)?;
        if alias_count != 0 {
            return Err(ApicMmioMappingError::PreexistingActiveAlias);
        }

        let evidence = ApicMmioEvidence::new(self.apic_base, self.registry, audits)
            .map_err(|_| ApicMmioMappingError::EvidenceRefreshMismatch)?;
        Ok((evidence, alias_count))
    }

    pub(crate) fn new(
        apic_base: ApicBaseSnapshot,
        registry: ApicResourceRegistry,
        cpu_features: CpuFeatures,
        #[cfg(any(
            feature = "qemu-lapic-calibration-test",
            feature = "qemu-lapic-prediction-test",
            feature = "qemu-lapic-expiry-test",
            feature = "qemu-lapic-delivery-prep-test",
            feature = "qemu-lapic-delivery-test",
            feature = "qemu-lapic-periodic-test",
            feature = "qemu-kernel-sched-test",
            feature = "qemu-kernel-sched-policy-test",
            feature = "qemu-user-preempt-test"
        ))]
        clock: super::super::pm_clock::Clock,
    ) -> Option<Self> {
        if apic_base.mode() != ApicBaseMode::XApic
            || !apic_base.is_bootstrap_processor()
            || apic_base.physical_base() != registry.local_apic_page().physical_base()
            || !cpu_features.apic()
        {
            return None;
        }

        Some(Self {
            #[cfg(any(
                feature = "qemu-lapic-calibration-test",
                feature = "qemu-lapic-prediction-test",
                feature = "qemu-lapic-expiry-test",
                feature = "qemu-lapic-delivery-prep-test",
                feature = "qemu-lapic-delivery-test",
                feature = "qemu-lapic-periodic-test",
                feature = "qemu-kernel-sched-test",
                feature = "qemu-kernel-sched-policy-test",
                feature = "qemu-user-preempt-test"
            ))]
            clock,
            apic_base,
            registry,
            cpu_features,
        })
    }
}

/// Complete evidence required to map every registered APIC page in a detached
/// root. Construction is restricted to enabled xAPIC mode and matching
/// page-bound audit tokens from one PAT snapshot.
#[derive(Clone, Copy)]
pub(crate) struct ApicMmioEvidence {
    registry: ApicResourceRegistry,
    audits: ApicAliasAuditSet,
}

impl ApicMmioEvidence {
    pub(crate) fn new(
        apic_base: ApicBaseSnapshot,
        registry: ApicResourceRegistry,
        audits: ApicAliasAuditSet,
    ) -> Result<Self, ApicMmioEvidenceError> {
        if apic_base.mode() != ApicBaseMode::XApic {
            return Err(ApicMmioEvidenceError::ModeNotXApic);
        }
        if !apic_base.is_bootstrap_processor() {
            return Err(ApicMmioEvidenceError::NotBootstrapProcessor);
        }
        if apic_base.physical_base() != registry.local_apic_page().physical_base() {
            return Err(ApicMmioEvidenceError::LocalApicAddressMismatch);
        }
        if audits.io_apic_count() != registry.io_apic_count() {
            return Err(ApicMmioEvidenceError::IoApicCountMismatch);
        }

        let pat_snapshot = audits.pat_snapshot();
        let uc_index = pat_snapshot
            .uncacheable_index()
            .ok_or(ApicMmioEvidenceError::NoExactUncacheablePatEntry)?;

        let local_audit = audits.local_apic_audit();
        if !audit_matches(
            local_audit,
            registry.local_apic_page(),
            pat_snapshot,
            uc_index,
        ) {
            return Err(ApicMmioEvidenceError::LocalApicAuditMismatch);
        }

        for index in 0..registry.io_apic_count() {
            let resource = registry
                .io_apic(index)
                .ok_or(ApicMmioEvidenceError::MissingIoApicResource)?;
            let audit = audits
                .io_apic_audit(index)
                .ok_or(ApicMmioEvidenceError::MissingIoApicAudit)?;
            if !audit_matches(audit, resource.page(), pat_snapshot, uc_index) {
                return Err(ApicMmioEvidenceError::IoApicAuditMismatch);
            }
        }

        Ok(Self { registry, audits })
    }

    pub(crate) fn page_count(self) -> usize {
        1 + self.registry.io_apic_count()
    }

    pub(crate) fn page_at(self, index: usize) -> Option<(MmioPage, MmioAliasAudit)> {
        if index == 0 {
            return Some((
                self.registry.local_apic_page(),
                self.audits.local_apic_audit(),
            ));
        }

        let io_index = index - 1;
        let resource = self.registry.io_apic(io_index)?;
        let audit = self.audits.io_apic_audit(io_index)?;
        Some((resource.page(), audit))
    }

    pub(crate) fn pat_snapshot(self) -> PatSnapshot {
        self.audits.pat_snapshot()
    }
}

fn audit_matches(
    audit: MmioAliasAudit,
    page: MmioPage,
    pat_snapshot: PatSnapshot,
    uc_index: crate::arch::x86_64::pat::PatIndex,
) -> bool {
    audit.matches(page.physical_base())
        && audit.matches_pat_snapshot(pat_snapshot.raw())
        && audit.pat_index() == uc_index
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ApicMmioEvidenceError {
    ModeNotXApic,
    NotBootstrapProcessor,
    LocalApicAddressMismatch,
    IoApicCountMismatch,
    NoExactUncacheablePatEntry,
    LocalApicAuditMismatch,
    MissingIoApicResource,
    MissingIoApicAudit,
    IoApicAuditMismatch,
}

impl ApicMmioEvidenceError {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::ModeNotXApic => "detached MMIO mapping requires enabled xAPIC mode",
            Self::NotBootstrapProcessor => "APIC MMIO evidence is not from the bootstrap processor",
            Self::LocalApicAddressMismatch => {
                "APIC-base snapshot does not match the Local APIC resource"
            }
            Self::IoApicCountMismatch => "IOAPIC registry and alias-audit counts differ",
            Self::NoExactUncacheablePatEntry => "PAT snapshot has no exact UC selector",
            Self::LocalApicAuditMismatch => {
                "Local APIC alias token does not match its resource and PAT snapshot"
            }
            Self::MissingIoApicResource => "APIC registry is missing an IOAPIC resource",
            Self::MissingIoApicAudit => "APIC alias audit is missing an IOAPIC token",
            Self::IoApicAuditMismatch => {
                "IOAPIC alias token does not match its resource and PAT snapshot"
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ApicMmioMappingReport {
    pages_mapped_and_unmapped: u8,
    duplicate_rejection_rollback_verified: bool,
    detached_root_verified: bool,
    tlb_invalidations: u8,
    active_table_frame_count: u16,
    alias_record_count: u16,
    alias_storage_bytes: u16,
    pat_uc_index: u8,
    fresh_alias_audit_verified: bool,
}

impl ApicMmioMappingReport {
    pub(crate) const fn pages_mapped_and_unmapped(self) -> u8 {
        self.pages_mapped_and_unmapped
    }

    pub(crate) const fn duplicate_rejection_rollback_verified(self) -> bool {
        self.duplicate_rejection_rollback_verified
    }

    pub(crate) const fn detached_root_verified(self) -> bool {
        self.detached_root_verified
    }

    pub(crate) const fn tlb_invalidations(self) -> u8 {
        self.tlb_invalidations
    }

    pub(crate) const fn active_table_frame_count(self) -> u16 {
        self.active_table_frame_count
    }

    pub(crate) const fn alias_record_count(self) -> u16 {
        self.alias_record_count
    }

    pub(crate) const fn alias_storage_bytes(self) -> u16 {
        self.alias_storage_bytes
    }

    pub(crate) const fn pat_uc_index(self) -> u8 {
        self.pat_uc_index
    }

    pub(crate) const fn fresh_alias_audit_verified(self) -> bool {
        self.fresh_alias_audit_verified
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ApicMmioMappingError {
    EmptyEvidence,
    PatSnapshotUnavailable,
    ActiveAliasInventoryUnavailable,
    PreexistingActiveAlias,
    EvidenceRefreshMismatch,
    InvalidVirtualRange,
    DetachedRootNotDistinct,
    WorkspaceNotEmpty,
    InvalidMappingDescriptor,
    ExistingMapping,
    DuplicateMappingWasAccepted,
    DuplicateMappingErrorUnexpected,
    TranslationMismatch,
    UnmapMismatch,
    RollbackFailed,
    PageTable(PageTableBuildError),
}

impl ApicMmioMappingError {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::EmptyEvidence => "APIC MMIO evidence contains no pages",
            Self::PatSnapshotUnavailable => "fresh APIC PAT snapshot is unavailable",
            Self::ActiveAliasInventoryUnavailable => {
                "fresh active-root APIC alias inventory failed"
            }
            Self::PreexistingActiveAlias => {
                "active-root APIC physical pages already have one or more aliases"
            }
            Self::EvidenceRefreshMismatch => {
                "fresh APIC resource and PAT audit evidence did not reconcile"
            }
            Self::InvalidVirtualRange => "APIC MMIO candidate virtual range is invalid",
            Self::DetachedRootNotDistinct => {
                "APIC candidate root is not distinct from the active root"
            }
            Self::WorkspaceNotEmpty => {
                "APIC candidate page-table workspace was not initially empty"
            }
            Self::InvalidMappingDescriptor => "APIC MMIO page mapping descriptor is invalid",
            Self::ExistingMapping => "APIC MMIO candidate virtual page is already mapped",
            Self::DuplicateMappingWasAccepted => {
                "detached page-table builder accepted a duplicate APIC mapping"
            }
            Self::DuplicateMappingErrorUnexpected => {
                "detached page-table builder returned an unexpected duplicate-mapping error"
            }
            Self::TranslationMismatch => {
                "APIC MMIO detached translation or effective permissions are incorrect"
            }
            Self::UnmapMismatch => {
                "APIC MMIO unmap did not return the expected page and PAT selector"
            }
            Self::RollbackFailed => {
                "APIC MMIO mapping rollback did not restore an empty detached workspace"
            }
            Self::PageTable(error) => error.as_str(),
        }
    }
}

/// Re-capture PAT and re-audit every APIC page against the current active root,
/// then run the detached map/translate/unmap transaction. The caller must supply
/// a freshly completed `inventory_table_frames` slice from the same inspector.
#[inline(never)]
pub(crate) fn refresh_and_exercise_detached_mapping<T: PhysicalFrameToken>(
    page_table: &mut DetachedPageTable<'_, '_, '_, T>,
    candidate: ApicMmioCandidate,
    active: &PageTableInspector<'_>,
    active_page_table_frames: &[PageTableFrameRecord],
    virtual_base: VirtualAddress,
) -> Result<ApicMmioMappingReport, ApicMmioMappingError> {
    // SAFETY: the capture function checks the cached CPUID.PAT capability
    // before RDMSR and this code runs on the same BSP at CPL 0.
    let pat_snapshot = unsafe { PatSnapshot::capture(candidate.cpu_features) }
        .map_err(|_| ApicMmioMappingError::PatSnapshotUnavailable)?;

    let mut alias_storage = [PageTableLeafRecord::EMPTY; APIC_ALIAS_RECORD_CAPACITY];
    // SAFETY: the caller freshly inventoried the active root immediately
    // before this call. This is a single-BSP, interrupt-disabled boot phase;
    // no page-table or PAT mutation occurs between inventory, audit and map.
    let audits = unsafe {
        candidate.registry.audit_active_aliases(
            active,
            active_page_table_frames,
            pat_snapshot,
            &mut alias_storage,
        )
    }
    .map_err(|_| ApicMmioMappingError::ActiveAliasInventoryUnavailable)?;

    let alias_record_count = audits.local_apic_alias_count()
        + (0..audits.io_apic_count())
            .filter_map(|index| audits.io_apic_alias_count(index))
            .sum::<usize>();
    let alias_storage_bytes = core::mem::size_of_val(&alias_storage);
    let pat_uc_index = pat_snapshot
        .uncacheable_index()
        .ok_or(ApicMmioMappingError::PatSnapshotUnavailable)?
        .value();
    let evidence = ApicMmioEvidence::new(candidate.apic_base, candidate.registry, audits)
        .map_err(|_| ApicMmioMappingError::EvidenceRefreshMismatch)?;

    let mut report = exercise_detached_mapping(
        page_table,
        evidence,
        active.root_physical_address(),
        virtual_base,
    )?;
    report.active_table_frame_count = u16::try_from(active_page_table_frames.len())
        .map_err(|_| ApicMmioMappingError::EvidenceRefreshMismatch)?;
    report.alias_record_count = u16::try_from(alias_record_count)
        .map_err(|_| ApicMmioMappingError::EvidenceRefreshMismatch)?;
    report.alias_storage_bytes = u16::try_from(alias_storage_bytes)
        .map_err(|_| ApicMmioMappingError::EvidenceRefreshMismatch)?;
    report.pat_uc_index = pat_uc_index;
    report.fresh_alias_audit_verified = true;
    Ok(report)
}

/// Exercise the live APIC resource evidence against a detached candidate root.
///
/// The routine first proves that a duplicate leaf is rejected and that the
/// already-installed prefix can be rolled back. It then maps every APIC page
/// with its real page-bound audit token, verifies physical translation, UC PAT
/// selector and RW/Supervisor/NX permissions, and removes every mapping.
///
/// No TLB invalidation is issued: the detached root is never loaded into CR3,
/// so none of its translations can be cached by the active processor.
pub(crate) fn exercise_detached_mapping<T: PhysicalFrameToken>(
    page_table: &mut DetachedPageTable<'_, '_, '_, T>,
    evidence: ApicMmioEvidence,
    active_root_physical_address: u64,
    virtual_base: VirtualAddress,
) -> Result<ApicMmioMappingReport, ApicMmioMappingError> {
    let page_count = evidence.page_count();
    if page_count == 0 {
        return Err(ApicMmioMappingError::EmptyEvidence);
    }
    if !virtual_base.value().is_multiple_of(PAGE_BYTES) {
        return Err(ApicMmioMappingError::InvalidVirtualRange);
    }

    let detached_root = page_table.root_physical_address();
    if detached_root == 0 || detached_root == active_root_physical_address {
        return Err(ApicMmioMappingError::DetachedRootNotDistinct);
    }
    page_table
        .validate_empty_workspace()
        .map_err(ApicMmioMappingError::PageTable)?;

    let pat_snapshot = evidence.pat_snapshot();
    let page_size =
        PageSize::new(PAGE_BYTES).map_err(|_| ApicMmioMappingError::InvalidMappingDescriptor)?;
    let permissions = PagePermissions::new(true, true, false)
        .map_err(|_| ApicMmioMappingError::InvalidMappingDescriptor)?;

    // Fault-inject a duplicate leaf after one real APIC page has been mapped.
    // The builder must reject it without damaging the existing translation;
    // the prefix is then unmapped and the detached workspace must return empty.
    let (first_page, first_audit) = evidence
        .page_at(0)
        .ok_or(ApicMmioMappingError::EmptyEvidence)?;
    let first_virtual = virtual_at(virtual_base, 0)?;
    let first_mapping = make_mapping(first_page, first_virtual, page_size, permissions)?;
    // SAFETY: the evidence constructor binds this exact resource page to a
    // complete active-root alias audit and the same immutable PAT snapshot.
    unsafe { page_table.map_mmio_4k(first_mapping, &pat_snapshot, &first_audit) }
        .map_err(ApicMmioMappingError::PageTable)?;

    let duplicate_result =
        unsafe { page_table.map_mmio_4k(first_mapping, &pat_snapshot, &first_audit) };
    match duplicate_result {
        Err(PageTableBuildError::EntryAlreadyOccupied) => {}
        Err(_) => {
            rollback_mapped_prefix(page_table, evidence, virtual_base, 1)
                .map_err(|_| ApicMmioMappingError::RollbackFailed)?;
            return Err(ApicMmioMappingError::DuplicateMappingErrorUnexpected);
        }
        Ok(()) => return Err(ApicMmioMappingError::DuplicateMappingWasAccepted),
    }

    let first_translation_matches =
        match translation_matches(page_table, first_virtual, first_page, first_audit) {
            Ok(matches) => matches,
            Err(error) => {
                rollback_mapped_prefix(page_table, evidence, virtual_base, 1)
                    .map_err(|_| ApicMmioMappingError::RollbackFailed)?;
                return Err(error);
            }
        };
    if !first_translation_matches {
        rollback_mapped_prefix(page_table, evidence, virtual_base, 1)
            .map_err(|_| ApicMmioMappingError::RollbackFailed)?;
        return Err(ApicMmioMappingError::TranslationMismatch);
    }
    rollback_mapped_prefix(page_table, evidence, virtual_base, 1)
        .map_err(|_| ApicMmioMappingError::RollbackFailed)?;

    // Map the complete Local APIC + IOAPIC resource set. Any partial prefix is
    // rolled back before returning an error to the QEMU-only caller.
    // Validate the complete virtual interval before the first PTE is written.
    for index in 0..page_count {
        virtual_at(virtual_base, index)?;
        if evidence.page_at(index).is_none() {
            return Err(ApicMmioMappingError::EmptyEvidence);
        }
    }

    let mut mapped = 0usize;
    for index in 0..page_count {
        let (page, audit) = evidence
            .page_at(index)
            .ok_or(ApicMmioMappingError::EmptyEvidence)?;
        let virtual_address = virtual_at(virtual_base, index)?;
        let existing = match page_table.translate(virtual_address) {
            Ok(value) => value,
            Err(error) => {
                rollback_mapped_prefix(page_table, evidence, virtual_base, mapped)
                    .map_err(|_| ApicMmioMappingError::RollbackFailed)?;
                return Err(ApicMmioMappingError::PageTable(error));
            }
        };
        if existing.is_some() {
            rollback_mapped_prefix(page_table, evidence, virtual_base, mapped)
                .map_err(|_| ApicMmioMappingError::RollbackFailed)?;
            return Err(ApicMmioMappingError::ExistingMapping);
        }

        let mapping = match make_mapping(page, virtual_address, page_size, permissions) {
            Ok(mapping) => mapping,
            Err(error) => {
                rollback_mapped_prefix(page_table, evidence, virtual_base, mapped)
                    .map_err(|_| ApicMmioMappingError::RollbackFailed)?;
                return Err(error);
            }
        };
        // SAFETY: each audit token is tied to this exact resource page and the
        // same PAT snapshot. The virtual range was empty in the detached root.
        if let Err(error) = unsafe { page_table.map_mmio_4k(mapping, &pat_snapshot, &audit) } {
            rollback_mapped_prefix(page_table, evidence, virtual_base, mapped)
                .map_err(|_| ApicMmioMappingError::RollbackFailed)?;
            return Err(ApicMmioMappingError::PageTable(error));
        }
        mapped += 1;
    }

    for index in 0..page_count {
        let (page, audit) = evidence
            .page_at(index)
            .ok_or(ApicMmioMappingError::EmptyEvidence)?;
        let virtual_address = virtual_at(virtual_base, index)?;
        let matches = match translation_matches(page_table, virtual_address, page, audit) {
            Ok(matches) => matches,
            Err(error) => {
                rollback_mapped_prefix(page_table, evidence, virtual_base, mapped)
                    .map_err(|_| ApicMmioMappingError::RollbackFailed)?;
                return Err(error);
            }
        };
        if !matches {
            rollback_mapped_prefix(page_table, evidence, virtual_base, mapped)
                .map_err(|_| ApicMmioMappingError::RollbackFailed)?;
            return Err(ApicMmioMappingError::TranslationMismatch);
        }
    }

    let unmapped = rollback_mapped_prefix(page_table, evidence, virtual_base, mapped)
        .map_err(|_| ApicMmioMappingError::RollbackFailed)?;
    if unmapped != mapped {
        return Err(ApicMmioMappingError::UnmapMismatch);
    }

    Ok(ApicMmioMappingReport {
        pages_mapped_and_unmapped: mapped as u8,
        duplicate_rejection_rollback_verified: true,
        detached_root_verified: page_table.root_physical_address() == detached_root,
        tlb_invalidations: 0,
        active_table_frame_count: 0,
        alias_record_count: 0,
        alias_storage_bytes: 0,
        pat_uc_index: 0,
        fresh_alias_audit_verified: false,
    })
}

fn virtual_at(base: VirtualAddress, index: usize) -> Result<VirtualAddress, ApicMmioMappingError> {
    let offset = (index as u64)
        .checked_mul(PAGE_BYTES)
        .ok_or(ApicMmioMappingError::InvalidVirtualRange)?;
    let address = base
        .value()
        .checked_add(offset)
        .ok_or(ApicMmioMappingError::InvalidVirtualRange)?;
    Ok(VirtualAddress::new(address))
}

fn make_mapping(
    page: MmioPage,
    virtual_address: VirtualAddress,
    page_size: PageSize,
    permissions: PagePermissions,
) -> Result<PageMapping, ApicMmioMappingError> {
    PageMapping::new(
        virtual_address,
        PhysicalAddress::new(page.physical_base()),
        page_size,
        permissions,
    )
    .map_err(|_| ApicMmioMappingError::InvalidMappingDescriptor)
}

fn translation_matches<T: PhysicalFrameToken>(
    page_table: &mut DetachedPageTable<'_, '_, '_, T>,
    virtual_address: VirtualAddress,
    page: MmioPage,
    audit: MmioAliasAudit,
) -> Result<bool, ApicMmioMappingError> {
    let translation = page_table
        .translate(virtual_address)
        .map_err(ApicMmioMappingError::PageTable)?;
    let Some(translation) = translation else {
        return Ok(false);
    };
    Ok(
        translation.physical_address().value() == page.physical_base()
            && translation.page_size_bytes() == PAGE_BYTES
            && translation.pat_index() == audit.pat_index().value()
            && translation.is_writable()
            && !translation.is_executable()
            && !translation.is_user_accessible(),
    )
}

fn rollback_mapped_prefix<T: PhysicalFrameToken>(
    page_table: &mut DetachedPageTable<'_, '_, '_, T>,
    evidence: ApicMmioEvidence,
    virtual_base: VirtualAddress,
    mapped: usize,
) -> Result<usize, ApicMmioMappingError> {
    let mut unmapped = 0usize;
    for index in (0..mapped).rev() {
        let (page, audit) = evidence
            .page_at(index)
            .ok_or(ApicMmioMappingError::UnmapMismatch)?;
        let virtual_address = virtual_at(virtual_base, index)?;
        let removed = page_table
            .unmap_4k(virtual_address)
            .map_err(ApicMmioMappingError::PageTable)?
            .ok_or(ApicMmioMappingError::UnmapMismatch)?;
        if removed.physical_address().value() != page.physical_base()
            || removed.page_size_bytes() != PAGE_BYTES
            || removed.pat_index() != audit.pat_index().value()
            || !removed.is_writable()
            || removed.is_executable()
            || removed.is_user_accessible()
            || page_table
                .translate(virtual_address)
                .map_err(ApicMmioMappingError::PageTable)?
                .is_some()
        {
            return Err(ApicMmioMappingError::UnmapMismatch);
        }
        unmapped += 1;
    }

    page_table
        .validate_empty_workspace()
        .map_err(|_| ApicMmioMappingError::WorkspaceNotEmpty)?;
    Ok(unmapped)
}
