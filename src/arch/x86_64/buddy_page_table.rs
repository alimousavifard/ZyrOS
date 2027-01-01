// SPDX-License-Identifier: MIT OR Apache-2.0
//! QEMU integration experiment: build a detached page table with real Buddy
//! frame tokens backed by a dedicated kernel-reserved physical-memory pool.
//!
//! This is deliberately not the production allocator path. The pool is a
//! subrange of the kernel image reservation, excluded from the normal PMM, and
//! exclusively assigned to this one-shot experiment. It proves that claimed
//! Buddy tokens can be accessed through the validated HHDM and consumed by the
//! generic detached page-table builder without activating the resulting root.

use core::sync::atomic::{compiler_fence, fence, AtomicU64, AtomicUsize, Ordering};

use crate::memory::{
    BuddyFreeBlockSlot, BuddyZoneClass, ClaimedBuddyZoneManager, FrameSize, MemoryRegion,
    MemoryRegionKind, MemoryRegionSource, MemoryReservationKind, MemoryReservationOwner,
    MemoryReservationSource, MemoryZoneClassPolicy, MemoryZonePlan, PageMapping, PagePermissions,
    PageSize, PhysicalAddress, PhysicalFrameAllocator, PhysicalFrameReleaseFailure,
    PhysicalMemoryDomain, PhysicalMemoryDomainOwner, VirtualAddress,
};

use super::activation;
use super::direct_map::DirectMapView;
use super::frame_provider::KernelFrameProvider;
use super::interrupts::active_apic_transaction::{
    self, ActiveApicOfflineSubtreeReport, ActiveApicTransactionPlanReport,
};
use super::interrupts::apic_mapping::{self, ApicMmioCandidate};
use super::paging_build::{self, DetachedPageTable};
use super::paging_inspect::{PageTableFrameRecord, PageTableInspector, PageTableLeafRecord};
use super::tlb::{
    self, TlbCpuState, TlbInvalidationPlan, TlbInvalidationRequest, TlbInvalidationStrategy,
};

const PAGE_BYTES: u64 = 4096;
const ZONE_FRAME_COUNT: u64 = 16;
const ZONE_BYTES: u64 = PAGE_BYTES * ZONE_FRAME_COUNT;
const TEST_BUFFER_BYTES: usize = 128 * 1024;
const MAX_TABLE_FRAMES: usize = 5;
const MAX_ACTIVE_TRANSACTION_TABLE_FRAMES: usize = 4;
const MAX_PHYSICAL_ALIAS_RECORDS: usize = 128;
// Active page-table NX mutation is deliberately bounded to a small, stack-local
// transaction. CI #313 observed eleven active table frames; MEM-01 (ADR-123)
// grew the kernel image BSS by about 15 MiB, which raised the active table
// count to eighteen. The bound stays at 24: 32 pushed bootstrap-stack
// headroom below the 32 KiB gate in the unified-sched profile. Larger roots
// fail closed instead of consuming unbounded bootstrap-stack space.
const MAX_ACTIVE_TABLE_NX_FRAMES: usize = 24;
const BUDDY_FREE_BLOCK_SLOTS: usize = 16;
const TEST_MAPPING_VIRTUAL_ADDRESS: u64 = 0x0000_4000_0000_0000;
const PRESENT: u64 = 1 << 0;
const WRITABLE: u64 = 1 << 1;
const ACCESSED: u64 = 1 << 5;
const DIRTY: u64 = 1 << 6;
const HARDWARE_UPDATED_PTE_BITS: u64 = ACCESSED | DIRTY;
// Strong compare-exchange does not fail spuriously. A/D bits are sticky and
// can transition at most once each; this bounded retry budget tolerates the
// hardware update race while keeping early-boot execution deterministic.
const MAX_ACTIVE_TABLE_PTE_CAS_ATTEMPTS: usize = 8;
const NO_EXECUTE: u64 = 1 << 63;

const HHDM_NX_ROLLBACK_TEST_RECOVERED: &str =
    "HHDM NX fault injection completed; original PTEs and alias audit restored";
const HHDM_NX_ROLLBACK_TEST_FAILED: &str =
    "HHDM NX fault injection failed to restore original PTEs and alias audit";
const HHDM_NX_ROLLBACK_TEST_FAULT_AFTER_INVALIDATIONS: u64 = 5;
#[cfg(feature = "qemu-hhdm-nx-rollback-test")]
const ACTIVE_TABLE_NX_ROLLBACK_TEST_FAULT_AFTER_INVALIDATIONS: usize = 5;
const ACTIVE_TABLE_NX_ROLLBACK_TEST_RECOVERED: &str =
    "active-table HHDM NX fault injection restored every PTE and alias";
const ACTIVE_TABLE_NX_ROLLBACK_TEST_FAILED: &str =
    "active-table HHDM NX fault injection could not prove rollback";

#[repr(C, align(65536))]
struct BuddyPageTableTestMemory([u8; TEST_BUFFER_BYTES]);

#[repr(C, align(4096))]
struct PhysicalAliasInventoryStorage([PageTableLeafRecord; MAX_PHYSICAL_ALIAS_RECORDS]);

// This storage is part of the linker-defined writable kernel image and is
// therefore reserved from the normal PMM before the allocator is created.
// The experiment suballocates one aligned 64 KiB subrange from this dedicated
// 128 KiB pool. It is never used as ordinary kernel data.
#[used]
#[link_section = ".bss.zyros_buddy_page_table_test"]
static mut BUDDY_PAGE_TABLE_TEST_MEMORY: BuddyPageTableTestMemory =
    BuddyPageTableTestMemory([0; TEST_BUFFER_BYTES]);

// Keep the full alias inventory in KernelImage BSS rather than consuming
// several KiB of the 64 KiB bootstrap stack. This storage is reserved from the
// PMM by the existing KernelImage reservation and is used only by this
// single-CPU, one-shot boot audit.
#[used]
#[link_section = ".bss.zyros_buddy_physical_aliases"]
static mut BUDDY_PHYSICAL_ALIAS_STORAGE: PhysicalAliasInventoryStorage =
    PhysicalAliasInventoryStorage([PageTableLeafRecord::EMPTY; MAX_PHYSICAL_ALIAS_RECORDS]);

// This owner is separate from the normal PMM owner because the test pool is a
// disjoint subdomain carved out of the kernel-owned image reservation.
static BUDDY_PAGE_TABLE_TEST_DOMAIN_OWNER: PhysicalMemoryDomainOwner =
    PhysicalMemoryDomainOwner::new();

#[derive(Clone, Copy)]
struct DedicatedBuddyRegion {
    region: MemoryRegion,
}

impl MemoryRegionSource for DedicatedBuddyRegion {
    fn region_count(&self) -> usize {
        1
    }

    fn region_at(&self, index: usize) -> Option<MemoryRegion> {
        if index == 0 {
            Some(self.region)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuddyPageTableExperimentReport {
    zone_base: u64,
    zone_frames: u64,
    table_frames: u64,
    backing_frame: u64,
    mapping_virtual_address: u64,
    released_table_frames: u64,
    final_free_frames: u64,
    active_hhdm_pages_checked: u64,
    active_hhdm_writable_pages: u64,
    active_hhdm_user_accessible_pages: u64,
    active_hhdm_executable_pages: u64,
    active_hhdm_writable_executable_pages: u64,
    active_hhdm_virtual_base: u64,
    active_hhdm_physical_base: u64,
    active_hhdm_leaf_entries: u64,
    active_hhdm_minimum_leaf_bytes: u64,
    active_hhdm_maximum_leaf_bytes: u64,
    nx_preflight_pages: u64,
    nx_preflight_tlb_plans: u64,
    nx_preflight_nxe_enabled: bool,
    nx_preflight_interrupts_disabled: bool,
    physical_alias_entries: u64,
    physical_alias_hhdm_pages: u64,
    physical_alias_kernel_image_pages: u64,
    physical_alias_executable_entries: u64,
    physical_alias_writable_executable_entries: u64,
    physical_alias_writable_table_pages: u64,
    nx_transition_pages_updated: u64,
    nx_transition_tlb_invalidations: u64,
    nx_rollback_test_verified: bool,
    nx_rollback_test_published_ptes: u64,
    nx_rollback_test_fault_after_invalidations: u64,
    nx_rollback_test_restored_ptes: u64,
    nx_rollback_test_tlb_invalidations: u64,
    post_alias_entries: u64,
    post_alias_hhdm_pages: u64,
    post_alias_kernel_image_pages: u64,
    post_alias_executable_entries: u64,
    post_alias_writable_executable_entries: u64,
    post_alias_writable_table_pages: u64,
    apic_mmio_pages_mapped_and_unmapped: u8,
    apic_mmio_rollback_verified: bool,
    apic_mmio_detached_root_verified: bool,
    apic_mmio_tlb_invalidations: u8,
    apic_mmio_active_table_frame_count: u16,
    apic_mmio_alias_record_count: u16,
    apic_mmio_alias_storage_bytes: u16,
    apic_mmio_pat_uc_index: u8,
    apic_mmio_fresh_alias_audit_verified: bool,
    apic_active_transaction_plan: ActiveApicTransactionPlanReport,
    apic_offline_subtree_report: ActiveApicOfflineSubtreeReport,
    apic_active_plan_frames_zeroed: u8,
    apic_active_plan_frames_cleared: u8,
    apic_active_plan_frames_released: u8,
    apic_retained_frame_tokens_verified: bool,
    apic_retained_buddy_allocated_frames: u64,
    apic_retained_buddy_free_frames: u64,
    apic_abort_probes: u8,
    apic_abort_releases: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActiveHhdmPermissionSummary {
    pages_checked: u64,
    writable_pages: u64,
    user_accessible_pages: u64,
    executable_pages: u64,
    writable_executable_pages: u64,
    hhdm_virtual_base: u64,
    physical_base: u64,
    leaf_entries: u64,
    minimum_leaf_bytes: u64,
    maximum_leaf_bytes: u64,
}

impl ActiveHhdmPermissionSummary {
    const fn empty() -> Self {
        Self {
            pages_checked: 0,
            writable_pages: 0,
            user_accessible_pages: 0,
            executable_pages: 0,
            writable_executable_pages: 0,
            hhdm_virtual_base: 0,
            physical_base: 0,
            leaf_entries: 0,
            minimum_leaf_bytes: u64::MAX,
            maximum_leaf_bytes: 0,
        }
    }
}

impl BuddyPageTableExperimentReport {
    pub const fn zone_base(self) -> u64 {
        self.zone_base
    }

    pub const fn zone_frames(self) -> u64 {
        self.zone_frames
    }

    pub const fn table_frames(self) -> u64 {
        self.table_frames
    }

    pub const fn backing_frame(self) -> u64 {
        self.backing_frame
    }

    pub const fn mapping_virtual_address(self) -> u64 {
        self.mapping_virtual_address
    }

    pub const fn released_table_frames(self) -> u64 {
        self.released_table_frames
    }

    pub const fn final_free_frames(self) -> u64 {
        self.final_free_frames
    }

    pub const fn active_hhdm_pages_checked(self) -> u64 {
        self.active_hhdm_pages_checked
    }

    pub const fn active_hhdm_writable_pages(self) -> u64 {
        self.active_hhdm_writable_pages
    }

    pub const fn active_hhdm_user_accessible_pages(self) -> u64 {
        self.active_hhdm_user_accessible_pages
    }

    pub const fn active_hhdm_executable_pages(self) -> u64 {
        self.active_hhdm_executable_pages
    }

    pub const fn active_hhdm_writable_executable_pages(self) -> u64 {
        self.active_hhdm_writable_executable_pages
    }

    pub const fn active_hhdm_virtual_base(self) -> u64 {
        self.active_hhdm_virtual_base
    }

    pub const fn active_hhdm_physical_base(self) -> u64 {
        self.active_hhdm_physical_base
    }

    pub const fn active_hhdm_leaf_entries(self) -> u64 {
        self.active_hhdm_leaf_entries
    }

    pub const fn active_hhdm_minimum_leaf_bytes(self) -> u64 {
        self.active_hhdm_minimum_leaf_bytes
    }

    pub const fn active_hhdm_maximum_leaf_bytes(self) -> u64 {
        self.active_hhdm_maximum_leaf_bytes
    }

    pub const fn nx_preflight_pages(self) -> u64 {
        self.nx_preflight_pages
    }

    pub const fn nx_preflight_tlb_plans(self) -> u64 {
        self.nx_preflight_tlb_plans
    }

    pub const fn nx_preflight_nxe_enabled(self) -> bool {
        self.nx_preflight_nxe_enabled
    }

    pub const fn nx_preflight_interrupts_disabled(self) -> bool {
        self.nx_preflight_interrupts_disabled
    }

    pub const fn physical_alias_entries(self) -> u64 {
        self.physical_alias_entries
    }

    pub const fn physical_alias_hhdm_pages(self) -> u64 {
        self.physical_alias_hhdm_pages
    }

    pub const fn physical_alias_kernel_image_pages(self) -> u64 {
        self.physical_alias_kernel_image_pages
    }

    pub const fn physical_alias_executable_entries(self) -> u64 {
        self.physical_alias_executable_entries
    }

    pub const fn physical_alias_writable_executable_entries(self) -> u64 {
        self.physical_alias_writable_executable_entries
    }

    pub const fn physical_alias_writable_table_pages(self) -> u64 {
        self.physical_alias_writable_table_pages
    }

    pub const fn nx_transition_pages_updated(self) -> u64 {
        self.nx_transition_pages_updated
    }

    pub const fn nx_transition_tlb_invalidations(self) -> u64 {
        self.nx_transition_tlb_invalidations
    }

    pub const fn nx_rollback_test_verified(self) -> bool {
        self.nx_rollback_test_verified
    }

    pub const fn nx_rollback_test_published_ptes(self) -> u64 {
        self.nx_rollback_test_published_ptes
    }

    pub const fn nx_rollback_test_fault_after_invalidations(self) -> u64 {
        self.nx_rollback_test_fault_after_invalidations
    }

    pub const fn nx_rollback_test_restored_ptes(self) -> u64 {
        self.nx_rollback_test_restored_ptes
    }

    pub const fn nx_rollback_test_tlb_invalidations(self) -> u64 {
        self.nx_rollback_test_tlb_invalidations
    }

    pub const fn post_alias_entries(self) -> u64 {
        self.post_alias_entries
    }

    pub const fn post_alias_hhdm_pages(self) -> u64 {
        self.post_alias_hhdm_pages
    }

    pub const fn post_alias_kernel_image_pages(self) -> u64 {
        self.post_alias_kernel_image_pages
    }

    pub const fn post_alias_executable_entries(self) -> u64 {
        self.post_alias_executable_entries
    }

    pub const fn post_alias_writable_executable_entries(self) -> u64 {
        self.post_alias_writable_executable_entries
    }

    pub const fn post_alias_writable_table_pages(self) -> u64 {
        self.post_alias_writable_table_pages
    }

    pub const fn apic_mmio_pages_mapped_and_unmapped(self) -> u8 {
        self.apic_mmio_pages_mapped_and_unmapped
    }

    pub const fn apic_mmio_rollback_verified(self) -> bool {
        self.apic_mmio_rollback_verified
    }

    pub const fn apic_mmio_detached_root_verified(self) -> bool {
        self.apic_mmio_detached_root_verified
    }

    pub const fn apic_mmio_tlb_invalidations(self) -> u8 {
        self.apic_mmio_tlb_invalidations
    }

    pub const fn apic_mmio_active_table_frame_count(self) -> u16 {
        self.apic_mmio_active_table_frame_count
    }

    pub const fn apic_mmio_alias_record_count(self) -> u16 {
        self.apic_mmio_alias_record_count
    }

    pub const fn apic_mmio_alias_storage_bytes(self) -> u16 {
        self.apic_mmio_alias_storage_bytes
    }

    pub const fn apic_mmio_pat_uc_index(self) -> u8 {
        self.apic_mmio_pat_uc_index
    }

    pub const fn apic_mmio_fresh_alias_audit_verified(self) -> bool {
        self.apic_mmio_fresh_alias_audit_verified
    }

    pub(crate) const fn apic_active_transaction_plan(self) -> ActiveApicTransactionPlanReport {
        self.apic_active_transaction_plan
    }

    pub(crate) const fn apic_offline_subtree_report(self) -> ActiveApicOfflineSubtreeReport {
        self.apic_offline_subtree_report
    }

    pub(crate) const fn apic_active_plan_frames_zeroed(self) -> u8 {
        self.apic_active_plan_frames_zeroed
    }

    pub(crate) const fn apic_active_plan_frames_cleared(self) -> u8 {
        self.apic_active_plan_frames_cleared
    }

    pub(crate) const fn apic_active_plan_frames_released(self) -> u8 {
        self.apic_active_plan_frames_released
    }

    pub(crate) const fn apic_retained_frame_tokens_verified(self) -> bool {
        self.apic_retained_frame_tokens_verified
    }

    pub(crate) const fn apic_retained_buddy_allocated_frames(self) -> u64 {
        self.apic_retained_buddy_allocated_frames
    }

    pub(crate) const fn apic_retained_buddy_free_frames(self) -> u64 {
        self.apic_retained_buddy_free_frames
    }

    pub(crate) const fn apic_abort_probes(self) -> u8 {
        self.apic_abort_probes
    }

    pub(crate) const fn apic_abort_releases(self) -> u8 {
        self.apic_abort_releases
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HhdmNxPreflightSummary {
    pages: u64,
    tlb_plans: u64,
    nxe_enabled: bool,
    interrupts_disabled: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PhysicalAliasAuditSummary {
    entries: u64,
    hhdm_pages: u64,
    kernel_image_pages: u64,
    executable_entries: u64,
    writable_executable_entries: u64,
    writable_table_pages: u64,
}

#[derive(Clone, Copy)]
struct NxPteSnapshot {
    virtual_address: u64,
    physical_address: u64,
    entry_virtual_address: u64,
    entry_physical_address: u64,
    original_entry: u64,
}

impl NxPteSnapshot {
    const EMPTY: Self = Self {
        virtual_address: 0,
        physical_address: 0,
        entry_virtual_address: 0,
        entry_physical_address: 0,
        original_entry: 0,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HhdmNxTransitionSummary {
    pages_updated: u64,
    tlb_invalidations: u64,
    post_alias_audit: PhysicalAliasAuditSummary,
}

#[derive(Clone, Copy)]
enum HhdmNxCheckpointNamespace {
    RollbackProbe,
    Commit,
}

#[derive(Clone, Copy)]
enum HhdmNxCheckpointStage {
    Entry,
    SnapshotsCollected,
    PlansBuilt,
    PrewriteRevalidated,
    PtesPublished,
    FaultInjected,
    TlbInvalidationsComplete,
    PtesVerified,
    AliasAuditComplete,
    RollbackPtesValidated,
    RollbackPtesRestored,
    RollbackTlbInvalidated,
    RollbackTranslationsVerified,
    RollbackAliasAuditVerified,
    Complete,
}

impl HhdmNxCheckpointNamespace {
    const fn phase(self, stage: HhdmNxCheckpointStage) -> &'static str {
        use HhdmNxCheckpointNamespace::{Commit, RollbackProbe};
        use HhdmNxCheckpointStage as Stage;

        match (self, stage) {
            (RollbackProbe, Stage::Entry) => "buddy_nx_probe_entry",
            (RollbackProbe, Stage::SnapshotsCollected) => "buddy_nx_probe_snapshots_collected",
            (RollbackProbe, Stage::PlansBuilt) => "buddy_nx_probe_plans_built",
            (RollbackProbe, Stage::PrewriteRevalidated) => "buddy_nx_probe_prewrite_revalidated",
            (RollbackProbe, Stage::PtesPublished) => "buddy_nx_probe_ptes_published",
            (RollbackProbe, Stage::FaultInjected) => "buddy_nx_probe_fault_injected",
            (RollbackProbe, Stage::RollbackPtesValidated) => {
                "buddy_nx_probe_rollback_ptes_validated"
            }
            (RollbackProbe, Stage::RollbackPtesRestored) => "buddy_nx_probe_rollback_ptes_restored",
            (RollbackProbe, Stage::RollbackTlbInvalidated) => {
                "buddy_nx_probe_rollback_tlb_invalidated"
            }
            (RollbackProbe, Stage::RollbackTranslationsVerified) => {
                "buddy_nx_probe_rollback_translations_verified"
            }
            (RollbackProbe, Stage::RollbackAliasAuditVerified) => {
                "buddy_nx_probe_rollback_alias_audit_verified"
            }
            (RollbackProbe, Stage::TlbInvalidationsComplete) => {
                "buddy_nx_probe_tlb_invalidations_complete"
            }
            (RollbackProbe, Stage::PtesVerified) => "buddy_nx_probe_ptes_verified",
            (RollbackProbe, Stage::AliasAuditComplete) => "buddy_nx_probe_alias_audit_complete",
            (RollbackProbe, Stage::Complete) => "buddy_nx_probe_complete",
            (Commit, Stage::Entry) => "buddy_nx_commit_entry",
            (Commit, Stage::SnapshotsCollected) => "buddy_nx_commit_snapshots_collected",
            (Commit, Stage::PlansBuilt) => "buddy_nx_commit_plans_built",
            (Commit, Stage::PrewriteRevalidated) => "buddy_nx_commit_prewrite_revalidated",
            (Commit, Stage::PtesPublished) => "buddy_nx_commit_ptes_published",
            (Commit, Stage::FaultInjected) => "buddy_nx_commit_fault_injected",
            (Commit, Stage::TlbInvalidationsComplete) => {
                "buddy_nx_commit_tlb_invalidations_complete"
            }
            (Commit, Stage::PtesVerified) => "buddy_nx_commit_ptes_verified",
            (Commit, Stage::AliasAuditComplete) => "buddy_nx_commit_alias_audit_complete",
            (Commit, Stage::Complete) => "buddy_nx_commit_complete",
            (Commit, Stage::RollbackPtesValidated) => "buddy_nx_commit_rollback_ptes_validated",
            (Commit, Stage::RollbackPtesRestored) => "buddy_nx_commit_rollback_ptes_restored",
            (Commit, Stage::RollbackTlbInvalidated) => "buddy_nx_commit_rollback_tlb_invalidated",
            (Commit, Stage::RollbackTranslationsVerified) => {
                "buddy_nx_commit_rollback_translations_verified"
            }
            (Commit, Stage::RollbackAliasAuditVerified) => {
                "buddy_nx_commit_rollback_alias_audit_verified"
            }
        }
    }
}

fn pte_matches_except_hardware_updated_bits(left: u64, right: u64) -> bool {
    (left & !HARDWARE_UPDATED_PTE_BITS) == (right & !HARDWARE_UPDATED_PTE_BITS)
}

/// Atomically load an active PTE after its storage address has been proven
/// naturally aligned and mapped through a writable supervisor HHDM alias.
fn load_active_table_pte_atomic(entry_virtual_address: u64) -> Result<u64, &'static str> {
    if entry_virtual_address % core::mem::align_of::<AtomicU64>() as u64 != 0 {
        return Err("active-table PTE atomic load address is not naturally aligned");
    }

    // SAFETY: the caller has validated the active level-one table slot, its
    // identity physical translation, writable supervisor mapping and lifetime.
    // No concurrent software path accesses this slot non-atomically; the only
    // concurrent modifier considered here is the processor page walker.
    let entry = unsafe { AtomicU64::from_ptr(entry_virtual_address as *mut u64) };
    Ok(entry.load(Ordering::Acquire))
}

/// Update only software-controlled PTE bits while preserving the current
/// hardware-managed Accessed/Dirty bits. The strong CAS retries if a hardware
/// page walk changes A/D after the initial load. `expected_software_entries`
/// lists the only accepted software states, with A/D ignored.
fn update_active_table_pte_atomic_preserving_ad(
    entry: &AtomicU64,
    expected_software_entries: &[u64],
    desired_software_entry: u64,
    inject_ad_updates: bool,
) -> Result<usize, &'static str> {
    if expected_software_entries.is_empty() {
        return Err("active-table PTE atomic update has no accepted source state");
    }

    let mut observed = entry.load(Ordering::Acquire);
    let mut retries = 0usize;
    let mut injected_ad_bits = 0u64;

    for _ in 0..MAX_ACTIVE_TABLE_PTE_CAS_ATTEMPTS {
        let observed_software = observed & !HARDWARE_UPDATED_PTE_BITS;
        if !expected_software_entries
            .iter()
            .any(|expected| observed_software == (*expected & !HARDWARE_UPDATED_PTE_BITS))
        {
            return Err("active-table PTE atomic update found an unexpected software state");
        }

        // Deterministically model hardware A/D updates between the load and
        // CAS. This is used only by the QEMU contract probe; real updates pass
        // `false` and rely on the processor's atomic page-walk updates.
        if inject_ad_updates {
            let remaining_bits = HARDWARE_UPDATED_PTE_BITS & !observed & !injected_ad_bits;
            if remaining_bits != 0 {
                // Inject one sticky hardware bit per failed CAS so the probe
                // exercises independent A and D transitions, not only a
                // combined update.
                let injected_bit = 1u64 << remaining_bits.trailing_zeros();
                entry.fetch_or(injected_bit, Ordering::AcqRel);
                injected_ad_bits |= injected_bit;
            }
        }

        let desired = (desired_software_entry & !HARDWARE_UPDATED_PTE_BITS)
            | (observed & HARDWARE_UPDATED_PTE_BITS);
        match entry.compare_exchange(observed, desired, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return Ok(retries),
            Err(actual) => {
                retries += 1;
                observed = actual;
            }
        }
    }

    Err("active-table PTE atomic update exhausted its bounded CAS retry budget")
}

/// Exercise both NX publication and rollback against deterministic, separate
/// A and D updates inserted between atomic load and compare-exchange. The
/// stack-local entries keep this proof out of the production image and BSS.
fn verify_active_table_pte_atomic_update_contract() -> Result<(usize, usize), &'static str> {
    let original = 0x0000_0000_1234_5000 | PRESENT | WRITABLE;
    let published = original | NO_EXECUTE;

    let publish_entry = AtomicU64::new(original);
    let publish_retries =
        update_active_table_pte_atomic_preserving_ad(&publish_entry, &[original], published, true)?;
    if publish_retries != 2
        || publish_entry.load(Ordering::Acquire) != (published | HARDWARE_UPDATED_PTE_BITS)
    {
        return Err("active-table PTE atomic publication did not preserve injected A/D bits");
    }

    let restore_entry = AtomicU64::new(published);
    let restore_retries = update_active_table_pte_atomic_preserving_ad(
        &restore_entry,
        &[original, published],
        original,
        true,
    )?;
    if restore_retries != 2
        || restore_entry.load(Ordering::Acquire) != (original | HARDWARE_UPDATED_PTE_BITS)
    {
        return Err("active-table PTE atomic rollback did not preserve injected A/D bits");
    }

    let unexpected_entry = AtomicU64::new(original | (1 << 9));
    if update_active_table_pte_atomic_preserving_ad(
        &unexpected_entry,
        &[original],
        published,
        false,
    )
    .is_ok()
    {
        return Err("active-table PTE atomic update accepted an unexpected software bit");
    }

    crate::arch::x86_64::serial::write_str("[ACTIVE-PTE-ATOMIC-TEST] publish_retries=");
    crate::arch::x86_64::serial::write_dec_u64(publish_retries as u64);
    crate::arch::x86_64::serial::write_str(" restore_retries=");
    crate::arch::x86_64::serial::write_dec_u64(restore_retries as u64);
    crate::arch::x86_64::serial::write_str(
        " preserved_ad=1 unexpected_state_rejected=1 status=verified\r\n",
    );
    crate::arch::x86_64::debugcon::write_str(
        "[DEBUG] ZYROS_ACTIVE_TABLE_PTE_ATOMIC_UPDATE_PASSED\r\n",
    );

    Ok((publish_retries, restore_retries))
}

/// Apply an atomic PTE update at a previously audited active table slot.
fn update_active_table_pte_atomic_at(
    entry_virtual_address: u64,
    expected_software_entries: &[u64],
    desired_software_entry: u64,
) -> Result<usize, &'static str> {
    if entry_virtual_address % core::mem::align_of::<AtomicU64>() as u64 != 0 {
        return Err("active-table PTE atomic update address is not naturally aligned");
    }

    // SAFETY: the active-table collector proved this exact slot is aligned,
    // present, writable, supervisor-only and backed by an active L1 table.
    // All concurrent software accesses in this transaction use atomic views;
    // the processor page walker may update only the architected A/D bits.
    let entry = unsafe { AtomicU64::from_ptr(entry_virtual_address as *mut u64) };
    update_active_table_pte_atomic_preserving_ad(
        entry,
        expected_software_entries,
        desired_software_entry,
        false,
    )
}

fn hhdm_nx_invalidation_plan(
    virtual_address: u64,
    cpu: TlbCpuState,
) -> Result<tlb::TlbInvalidationPlan, &'static str> {
    let plan = tlb::plan_invalidation(
        TlbInvalidationRequest::Page {
            linear_address: virtual_address,
            pcid: cpu.current_pcid(),
            include_global: true,
        },
        cpu,
    )
    .map_err(|_| "HHDM NX transaction could not construct a local TLB invalidation plan")?;

    if plan.strategy() != TlbInvalidationStrategy::InvlpgCurrentPage {
        return Err("HHDM NX transaction requires current-page global-safe invalidation");
    }
    Ok(plan)
}

fn execute_hhdm_nx_invalidation(
    virtual_address: u64,
    cpu: TlbCpuState,
) -> Result<(), &'static str> {
    let plan = hhdm_nx_invalidation_plan(virtual_address, cpu)?;
    unsafe { tlb::execute_local(&plan) }
        .map_err(|_| "HHDM NX transaction could not execute a local TLB invalidation")?;
    Ok(())
}

fn collect_hhdm_nx_snapshots(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    physical_base: u64,
    hhdm_virtual_base: u64,
    aliases: &[PageTableLeafRecord],
    snapshots: &mut [NxPteSnapshot; ZONE_FRAME_COUNT as usize],
) -> Result<(), &'static str> {
    let hhdm_virtual_end = hhdm_virtual_base
        .checked_add(ZONE_BYTES)
        .ok_or("HHDM NX transaction virtual range overflowed")?;
    let mut seen = [false; ZONE_FRAME_COUNT as usize];
    let mut found = 0usize;

    for alias in aliases.iter().copied() {
        let is_hhdm_alias =
            alias.virtual_base() >= hhdm_virtual_base && alias.virtual_base() < hhdm_virtual_end;

        if alias.permissions().is_executable() && !is_hhdm_alias {
            return Err("an executable physical alias exists outside the expected HHDM range");
        }
        if !is_hhdm_alias {
            continue;
        }

        if alias.page_size_bytes() != PAGE_BYTES || alias.entry_index() >= 512 {
            return Err("HHDM NX transaction requires exact 4 KiB leaf entries");
        }

        let physical_offset = alias
            .physical_base()
            .checked_sub(physical_base)
            .ok_or("HHDM alias physical base precedes the reserved zone")?;
        if physical_offset % PAGE_BYTES != 0 {
            return Err("HHDM alias physical offset is not 4 KiB aligned");
        }
        let page_index = (physical_offset / PAGE_BYTES) as usize;
        if page_index >= ZONE_FRAME_COUNT as usize || seen[page_index] {
            return Err("HHDM NX transaction found a duplicate or out-of-range page alias");
        }

        let expected_virtual_address = hhdm_virtual_base
            .checked_add(physical_offset)
            .ok_or("HHDM NX transaction virtual address overflowed")?;
        let expected_physical_address = physical_base
            .checked_add(physical_offset)
            .ok_or("HHDM NX transaction physical address overflowed")?;
        let permissions = alias.permissions();
        if alias.virtual_base() != expected_virtual_address
            || alias.physical_base() != expected_physical_address
            || !permissions.is_writable()
            || permissions.is_user_accessible()
            || !permissions.is_executable()
            || alias.raw_entry() & PRESENT == 0
            || alias.raw_entry() & WRITABLE == 0
            || alias.raw_entry() & NO_EXECUTE != 0
        {
            return Err("HHDM NX transaction found unexpected active leaf permissions or identity");
        }

        let target_translation = active
            .translate(VirtualAddress::new(expected_virtual_address))
            .map_err(|_| "HHDM NX transaction could not revalidate the target translation")?
            .ok_or("HHDM NX transaction target translation disappeared")?;
        if target_translation.page_size_bytes() != PAGE_BYTES
            || target_translation.physical_address().value() != expected_physical_address
            || !target_translation.permissions().is_writable()
            || target_translation.permissions().is_user_accessible()
            || !target_translation.permissions().is_executable()
        {
            return Err("HHDM NX transaction target translation changed before mutation");
        }

        let table_physical_address = alias.table_physical_address();
        if table_physical_address == 0 || table_physical_address % PAGE_BYTES != 0 {
            return Err("HHDM NX transaction found an invalid leaf-table frame");
        }
        let table_virtual_address = direct_map
            .offset()
            .checked_add(table_physical_address)
            .ok_or("HHDM NX transaction leaf-table virtual address overflowed")?;
        let entry_offset = (alias.entry_index() as u64)
            .checked_mul(core::mem::size_of::<u64>() as u64)
            .ok_or("HHDM NX transaction leaf-entry offset overflowed")?;
        let entry_virtual_address = table_virtual_address
            .checked_add(entry_offset)
            .ok_or("HHDM NX transaction leaf-entry virtual address overflowed")?;
        if entry_virtual_address % core::mem::align_of::<u64>() as u64 != 0 {
            return Err("HHDM NX transaction leaf-entry pointer is not aligned");
        }

        let entry_translation = active
            .translate(VirtualAddress::new(entry_virtual_address))
            .map_err(|_| "HHDM NX transaction could not validate leaf-entry storage")?
            .ok_or("HHDM NX transaction leaf-entry storage is not mapped")?;
        let expected_entry_physical = table_physical_address
            .checked_add(entry_offset)
            .ok_or("HHDM NX transaction leaf-entry physical address overflowed")?;
        if entry_translation.physical_address().value() != expected_entry_physical
            || !entry_translation.permissions().is_writable()
            || entry_translation.permissions().is_user_accessible()
        {
            return Err("HHDM NX transaction leaf-entry storage is not writable supervisor memory");
        }

        let observed_entry = load_active_table_pte_atomic(entry_virtual_address)?;
        if !pte_matches_except_hardware_updated_bits(observed_entry, alias.raw_entry())
            || observed_entry & PRESENT == 0
            || observed_entry & WRITABLE == 0
            || observed_entry & NO_EXECUTE != 0
        {
            return Err("HHDM NX transaction leaf entry differs from the read-only inventory");
        }

        snapshots[page_index] = NxPteSnapshot {
            virtual_address: expected_virtual_address,
            physical_address: expected_physical_address,
            entry_virtual_address,
            entry_physical_address: expected_entry_physical,
            original_entry: observed_entry,
        };
        seen[page_index] = true;
        found += 1;
    }

    if found != ZONE_FRAME_COUNT as usize || seen.iter().any(|present| !present) {
        return Err("HHDM NX transaction did not identify exactly one editable alias per frame");
    }
    Ok(())
}

fn rollback_hhdm_nx_transaction(
    active: &PageTableInspector<'_>,
    snapshots: &[NxPteSnapshot; ZONE_FRAME_COUNT as usize],
    cpu: TlbCpuState,
    stack_start: u64,
    stack_end: u64,
    checkpoint_namespace: HhdmNxCheckpointNamespace,
    stack_checkpoint: &mut impl FnMut(&'static str, u64, u64),
) -> Result<(), &'static str> {
    if activation::interrupts_enabled() {
        return Err("HHDM NX rollback requires maskable interrupts to remain disabled");
    }
    let current_cpu = unsafe { TlbCpuState::capture() };
    if current_cpu != cpu {
        return Err("HHDM NX rollback CPU paging state changed");
    }

    // Validate the complete set before restoring any entry. Each entry must
    // still be either its exact pre-transaction value or that value with NX set.
    for snapshot in snapshots.iter().copied() {
        let current = load_active_table_pte_atomic(snapshot.entry_virtual_address)?;
        let original = snapshot.original_entry & !HARDWARE_UPDATED_PTE_BITS;
        let nx_updated = (snapshot.original_entry | NO_EXECUTE) & !HARDWARE_UPDATED_PTE_BITS;
        let current_without_ad = current & !HARDWARE_UPDATED_PTE_BITS;
        if current_without_ad != original && current_without_ad != nx_updated {
            return Err("HHDM NX rollback found an unexpected PTE value");
        }
    }
    stack_checkpoint(
        checkpoint_namespace.phase(HhdmNxCheckpointStage::RollbackPtesValidated),
        stack_start,
        stack_end,
    );

    for snapshot in snapshots.iter().copied() {
        unsafe {
            (snapshot.entry_virtual_address as *mut u64).write_volatile(snapshot.original_entry);
        }
    }
    compiler_fence(Ordering::SeqCst);
    fence(Ordering::SeqCst);
    stack_checkpoint(
        checkpoint_namespace.phase(HhdmNxCheckpointStage::RollbackPtesRestored),
        stack_start,
        stack_end,
    );

    for snapshot in snapshots.iter().copied() {
        execute_hhdm_nx_invalidation(snapshot.virtual_address, cpu)?;
    }
    stack_checkpoint(
        checkpoint_namespace.phase(HhdmNxCheckpointStage::RollbackTlbInvalidated),
        stack_start,
        stack_end,
    );

    for snapshot in snapshots.iter().copied() {
        let current = load_active_table_pte_atomic(snapshot.entry_virtual_address)?;
        if !pte_matches_except_hardware_updated_bits(current, snapshot.original_entry)
            || current & NO_EXECUTE != 0
        {
            return Err("HHDM NX rollback could not verify the original raw PTE");
        }

        let translation = active
            .translate(VirtualAddress::new(snapshot.virtual_address))
            .map_err(|_| "HHDM NX rollback could not walk a restored HHDM mapping")?
            .ok_or("HHDM NX rollback restored mapping is absent")?;
        if translation.page_size_bytes() != PAGE_BYTES
            || !translation.permissions().is_writable()
            || translation.permissions().is_user_accessible()
            || !translation.permissions().is_executable()
        {
            return Err("HHDM NX rollback could not verify original effective permissions");
        }
    }
    stack_checkpoint(
        checkpoint_namespace.phase(HhdmNxCheckpointStage::RollbackTranslationsVerified),
        stack_start,
        stack_end,
    );
    Ok(())
}

fn rollback_and_verify_hhdm_nx_transaction(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    physical_base: u64,
    kernel_virtual_base: u64,
    hhdm_virtual_base: u64,
    aliases: &mut [PageTableLeafRecord],
    original_audit: PhysicalAliasAuditSummary,
    snapshots: &[NxPteSnapshot; ZONE_FRAME_COUNT as usize],
    cpu: TlbCpuState,
    stack_start: u64,
    stack_end: u64,
    checkpoint_namespace: HhdmNxCheckpointNamespace,
    stack_checkpoint: &mut impl FnMut(&'static str, u64, u64),
) -> Result<(), &'static str> {
    rollback_hhdm_nx_transaction(
        active,
        snapshots,
        cpu,
        stack_start,
        stack_end,
        checkpoint_namespace,
        stack_checkpoint,
    )?;
    let restored_audit = audit_physical_aliases(
        active,
        direct_map,
        physical_base,
        kernel_virtual_base,
        hhdm_virtual_base,
        aliases,
    )?;
    if restored_audit != original_audit {
        return Err("HHDM NX rollback restored PTEs but the complete alias audit differs");
    }
    stack_checkpoint(
        checkpoint_namespace.phase(HhdmNxCheckpointStage::RollbackAliasAuditVerified),
        stack_start,
        stack_end,
    );
    Ok(())
}

fn commit_hhdm_nx_transition(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    physical_base: u64,
    kernel_virtual_base: u64,
    hhdm_virtual_base: u64,
    aliases: &mut [PageTableLeafRecord],
    original_audit: PhysicalAliasAuditSummary,
    fault_after_tlb_invalidations: Option<u64>,
    stack_start: u64,
    stack_end: u64,
    mut stack_checkpoint: impl FnMut(&'static str, u64, u64),
) -> Result<HhdmNxTransitionSummary, &'static str> {
    let checkpoint_namespace = if fault_after_tlb_invalidations.is_some() {
        HhdmNxCheckpointNamespace::RollbackProbe
    } else {
        HhdmNxCheckpointNamespace::Commit
    };
    stack_checkpoint(
        checkpoint_namespace.phase(HhdmNxCheckpointStage::Entry),
        stack_start,
        stack_end,
    );

    let alias_count = usize::try_from(original_audit.entries)
        .map_err(|_| "HHDM NX transaction alias count does not fit usize")?;
    if alias_count > aliases.len() {
        return Err("HHDM NX transaction alias inventory exceeds its fixed storage");
    }

    let mut snapshots = [NxPteSnapshot::EMPTY; ZONE_FRAME_COUNT as usize];
    collect_hhdm_nx_snapshots(
        active,
        direct_map,
        physical_base,
        hhdm_virtual_base,
        &aliases[..alias_count],
        &mut snapshots,
    )?;
    stack_checkpoint(
        checkpoint_namespace.phase(HhdmNxCheckpointStage::SnapshotsCollected),
        stack_start,
        stack_end,
    );

    if !paging_build::nx_is_enabled() {
        return Err("HHDM NX transaction requires CPU NX and EFER.NXE");
    }
    if activation::interrupts_enabled() {
        return Err("HHDM NX transaction requires maskable interrupts disabled");
    }

    let cpu = unsafe { TlbCpuState::capture() };
    if cpu.paging_levels() != active.levels() {
        return Err("HHDM NX transaction paging level changed during preparation");
    }

    macro_rules! rollback_and_verify {
        () => {
            rollback_and_verify_hhdm_nx_transaction(
                active,
                direct_map,
                physical_base,
                kernel_virtual_base,
                hhdm_virtual_base,
                aliases,
                original_audit,
                &snapshots,
                cpu,
                stack_start,
                stack_end,
                checkpoint_namespace,
                &mut stack_checkpoint,
            )
        };
    }

    // Retain every local, global-safe invalidation plan before the first PTE
    // write. execute_local independently rejects any CR3/CR4/feature-state drift.
    let mut plans: [Option<tlb::TlbInvalidationPlan>; ZONE_FRAME_COUNT as usize] =
        core::array::from_fn(|_| None);
    for (index, snapshot) in snapshots.iter().copied().enumerate() {
        plans[index] = Some(hhdm_nx_invalidation_plan(snapshot.virtual_address, cpu)?);
    }
    stack_checkpoint(
        checkpoint_namespace.phase(HhdmNxCheckpointStage::PlansBuilt),
        stack_start,
        stack_end,
    );

    // Revalidate CPU state, interrupt state and every exact PTE immediately
    // before beginning the write phase.
    if activation::interrupts_enabled()
        || !paging_build::nx_is_enabled()
        || unsafe { TlbCpuState::capture() } != cpu
    {
        return Err("HHDM NX transaction CPU or NXE state changed before its first PTE write");
    }
    for snapshot in snapshots.iter().copied() {
        let current = unsafe { (snapshot.entry_virtual_address as *const u64).read_volatile() };
        if !pte_matches_except_hardware_updated_bits(current, snapshot.original_entry)
            || current & NO_EXECUTE != 0
        {
            return Err("HHDM NX transaction exact PTE revalidation failed before mutation");
        }
    }
    stack_checkpoint(
        checkpoint_namespace.phase(HhdmNxCheckpointStage::PrewriteRevalidated),
        stack_start,
        stack_end,
    );

    let mut pages_updated = 0u64;
    for snapshot in snapshots.iter().copied() {
        let current = unsafe { (snapshot.entry_virtual_address as *const u64).read_volatile() };
        if !pte_matches_except_hardware_updated_bits(current, snapshot.original_entry)
            || current & NO_EXECUTE != 0
        {
            let rollback = rollback_and_verify!();
            return Err(if rollback.is_ok() {
                "HHDM NX transaction changed during publication; original PTEs restored and verified"
            } else {
                "HHDM NX transaction publication failed and rollback could not be proven; fail-stop"
            });
        }
        unsafe {
            (snapshot.entry_virtual_address as *mut u64).write_volatile(current | NO_EXECUTE);
        }
        pages_updated += 1;
    }
    compiler_fence(Ordering::SeqCst);
    fence(Ordering::SeqCst);
    stack_checkpoint(
        checkpoint_namespace.phase(HhdmNxCheckpointStage::PtesPublished),
        stack_start,
        stack_end,
    );

    let mut tlb_invalidations = 0u64;
    for index in 0..snapshots.len() {
        let Some(plan) = plans[index].as_ref() else {
            let rollback = rollback_and_verify!();
            return Err(if rollback.is_ok() {
                "HHDM NX invalidation plan disappeared; original PTEs restored and verified"
            } else {
                "HHDM NX invalidation plan disappeared and rollback could not be proven; fail-stop"
            });
        };
        if unsafe { tlb::execute_local(plan) }.is_err() {
            let rollback = rollback_and_verify!();
            return Err(if rollback.is_ok() {
                "HHDM NX TLB invalidation failed; original PTEs restored and rollback verified"
            } else {
                "HHDM NX TLB invalidation failed and rollback could not be proven; fail-stop"
            });
        }
        tlb_invalidations += 1;

        // The dedicated QEMU rollback profile injects a recoverable failure
        // only after every PTE has been published and a prefix of the retained
        // invalidation plans has executed. This exercises the real rollback
        // path from a partially invalidated active mapping set.
        if fault_after_tlb_invalidations == Some(tlb_invalidations) {
            stack_checkpoint(
                checkpoint_namespace.phase(HhdmNxCheckpointStage::FaultInjected),
                stack_start,
                stack_end,
            );
            let rollback = rollback_and_verify!();
            return Err(if rollback.is_ok() {
                HHDM_NX_ROLLBACK_TEST_RECOVERED
            } else {
                HHDM_NX_ROLLBACK_TEST_FAILED
            });
        }
    }
    stack_checkpoint(
        checkpoint_namespace.phase(HhdmNxCheckpointStage::TlbInvalidationsComplete),
        stack_start,
        stack_end,
    );

    for snapshot in snapshots.iter().copied() {
        let current = unsafe { (snapshot.entry_virtual_address as *const u64).read_volatile() };
        let expected = snapshot.original_entry | NO_EXECUTE;
        if !pte_matches_except_hardware_updated_bits(current, expected) || current & NO_EXECUTE == 0
        {
            let rollback = rollback_and_verify!();
            return Err(if rollback.is_ok() {
                "HHDM NX post-write PTE verification failed; original PTEs restored"
            } else {
                "HHDM NX post-write verification failed and rollback could not be proven; fail-stop"
            });
        }

        let translation = active.translate(VirtualAddress::new(snapshot.virtual_address));
        let expected_physical =
            physical_base.checked_add(snapshot.virtual_address - hhdm_virtual_base);
        let valid = matches!(translation, Ok(Some(translation))
            if Some(translation.physical_address().value()) == expected_physical
                && translation.page_size_bytes() == PAGE_BYTES
                && translation.permissions().is_writable()
                && !translation.permissions().is_user_accessible()
                && !translation.permissions().is_executable());
        if !valid {
            let rollback = rollback_and_verify!();
            return Err(if rollback.is_ok() {
                "HHDM NX effective-permission verification failed; original PTEs restored"
            } else {
                "HHDM NX effective-permission verification failed and rollback could not be proven; fail-stop"
            });
        }
    }
    stack_checkpoint(
        checkpoint_namespace.phase(HhdmNxCheckpointStage::PtesVerified),
        stack_start,
        stack_end,
    );

    let post_alias_audit = match audit_physical_aliases(
        active,
        direct_map,
        physical_base,
        kernel_virtual_base,
        hhdm_virtual_base,
        aliases,
    ) {
        Ok(audit)
            if audit.entries == original_audit.entries
                && audit.hhdm_pages == ZONE_FRAME_COUNT
                && audit.kernel_image_pages == ZONE_FRAME_COUNT
                && audit.executable_entries == 0
                && audit.writable_executable_entries == 0 =>
        {
            audit
        }
        _ => {
            let rollback = rollback_and_verify!();
            return Err(if rollback.is_ok() {
                "HHDM NX complete post-alias audit failed; original PTEs restored and verified"
            } else {
                "HHDM NX complete post-alias audit failed and rollback could not be proven; fail-stop"
            });
        }
    };
    stack_checkpoint(
        checkpoint_namespace.phase(HhdmNxCheckpointStage::AliasAuditComplete),
        stack_start,
        stack_end,
    );

    if pages_updated != ZONE_FRAME_COUNT || tlb_invalidations != ZONE_FRAME_COUNT {
        let rollback = rollback_and_verify!();
        return Err(if rollback.is_ok() {
            "HHDM NX transaction counters did not match the complete zone; original PTEs restored"
        } else {
            "HHDM NX transaction counter verification and rollback failed; fail-stop"
        });
    }

    stack_checkpoint(
        checkpoint_namespace.phase(HhdmNxCheckpointStage::Complete),
        stack_start,
        stack_end,
    );

    Ok(HhdmNxTransitionSummary {
        pages_updated,
        tlb_invalidations,
        post_alias_audit,
    })
}

/// Validate every precondition needed by the active NX transaction. This
/// function is intentionally read-only: it does not write active page-table
/// entries and does not execute TLB invalidation.
fn preflight_hhdm_nx_transition(
    active: &PageTableInspector<'_>,
    audit: ActiveHhdmPermissionSummary,
) -> Result<HhdmNxPreflightSummary, &'static str> {
    let nxe_enabled = paging_build::nx_is_enabled();
    if !nxe_enabled {
        return Err("CPU NX is unavailable or EFER.NXE is not enabled");
    }

    let interrupts_disabled = !activation::interrupts_enabled();
    if !interrupts_disabled {
        return Err("HHDM NX transition preflight requires interrupts disabled");
    }

    // SAFETY: this runs in the bootstrap kernel at CPL 0. The snapshot is used
    // only to plan local invalidations; no privileged TLB operation is run.
    let cpu = unsafe { TlbCpuState::capture() };
    if cpu.paging_levels() != active.levels() {
        return Err("active page-table level count changed during HHDM NX preflight");
    }

    let mut pages = 0u64;
    let mut tlb_plans = 0u64;
    let mut offset = 0u64;
    while offset < ZONE_BYTES {
        let virtual_address = audit
            .hhdm_virtual_base
            .checked_add(offset)
            .ok_or("HHDM NX preflight virtual address overflowed")?;
        let expected_physical = audit
            .physical_base
            .checked_add(offset)
            .ok_or("HHDM NX preflight physical address overflowed")?;

        let translation = active
            .translate(VirtualAddress::new(virtual_address))
            .map_err(|_| "HHDM NX preflight could not walk an active mapping")?
            .ok_or("HHDM NX preflight encountered a non-present HHDM page")?;

        if translation.page_size_bytes() != PAGE_BYTES
            || translation.physical_address().value() != expected_physical
            || !translation.permissions().is_writable()
            || translation.permissions().is_user_accessible()
            || !translation.permissions().is_executable()
        {
            return Err("HHDM NX preflight mapping identity or permissions changed");
        }

        let plan = tlb::plan_invalidation(
            TlbInvalidationRequest::Page {
                linear_address: virtual_address,
                pcid: cpu.current_pcid(),
                include_global: true,
            },
            cpu,
        )
        .map_err(|_| "HHDM NX preflight could not plan a safe local TLB invalidation")?;

        if plan.strategy() != TlbInvalidationStrategy::InvlpgCurrentPage {
            return Err("HHDM NX preflight did not select current-page global-safe invalidation");
        }

        pages = pages
            .checked_add(1)
            .ok_or("HHDM NX preflight page counter overflowed")?;
        tlb_plans = tlb_plans
            .checked_add(1)
            .ok_or("HHDM NX preflight TLB-plan counter overflowed")?;
        offset = offset
            .checked_add(PAGE_BYTES)
            .ok_or("HHDM NX preflight offset overflowed")?;
    }

    if pages != ZONE_FRAME_COUNT || tlb_plans != ZONE_FRAME_COUNT {
        return Err("HHDM NX preflight did not cover the complete reserved test zone");
    }

    Ok(HhdmNxPreflightSummary {
        pages,
        tlb_plans,
        nxe_enabled,
        interrupts_disabled,
    })
}

/// Audit every active virtual alias of the dedicated physical test zone.
///
/// This remains read-only. In addition to proving that the expected kernel
/// image and HHDM aliases cover all 16 physical pages, it identifies every
/// executable leaf and verifies that the page-table page containing that leaf
/// is writable through a validated HHDM mapping. Executable large leaves and
/// shared leaf-table slots are rejected because they need a separate splitting
/// or alias-coordination design before a permission transaction can be safe.
fn audit_physical_aliases(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    physical_base: u64,
    kernel_virtual_base: u64,
    hhdm_virtual_base: u64,
    storage: &mut [PageTableLeafRecord],
) -> Result<PhysicalAliasAuditSummary, &'static str> {
    let physical_end = physical_base
        .checked_add(ZONE_BYTES)
        .ok_or("physical-alias audit range overflowed")?;
    let alias_count = active
        .collect_physical_aliases(physical_base, ZONE_BYTES, storage)
        .map_err(|_| "active page-table physical-alias inventory failed or exceeded capacity")?;
    if alias_count == 0 {
        return Err("active page tables contain no aliases for the reserved physical zone");
    }

    let mut page_coverage = [0u8; ZONE_FRAME_COUNT as usize];
    let mut hhdm_coverage = [false; ZONE_FRAME_COUNT as usize];
    let mut kernel_coverage = [false; ZONE_FRAME_COUNT as usize];
    let mut writable_table_frame_count = 0usize;
    let mut summary = PhysicalAliasAuditSummary {
        entries: alias_count as u64,
        hhdm_pages: 0,
        kernel_image_pages: 0,
        executable_entries: 0,
        writable_executable_entries: 0,
        writable_table_pages: 0,
    };

    for (record_index, alias) in storage[..alias_count].iter().copied().enumerate() {
        let leaf_bytes = alias.page_size_bytes();
        if leaf_bytes < PAGE_BYTES || !leaf_bytes.is_power_of_two() {
            return Err("physical-alias inventory reported an invalid leaf size");
        }
        if alias.entry_index() >= 512 {
            return Err("physical-alias inventory reported an invalid leaf-entry index");
        }

        let alias_physical_end = alias
            .physical_base()
            .checked_add(leaf_bytes)
            .ok_or("physical-alias leaf end overflowed")?;
        let overlap_start = alias.physical_base().max(physical_base);
        let overlap_end = alias_physical_end.min(physical_end);
        if overlap_start >= overlap_end {
            return Err("physical-alias inventory returned a non-overlapping record");
        }

        let permissions = alias.permissions();
        if permissions.is_user_accessible() {
            return Err("reserved physical zone has a user-accessible active alias");
        }

        let mut page = overlap_start;
        while page < overlap_end {
            if (page - physical_base) % PAGE_BYTES != 0 {
                return Err("physical-alias overlap is not aligned to the 4 KiB frame size");
            }
            let page_index = ((page - physical_base) / PAGE_BYTES) as usize;
            if page_index >= ZONE_FRAME_COUNT as usize {
                return Err("physical-alias inventory produced an out-of-range page index");
            }
            page_coverage[page_index] = page_coverage[page_index]
                .checked_add(1)
                .ok_or("physical-alias coverage counter overflowed")?;

            let virtual_page = alias
                .virtual_base()
                .checked_add(page - alias.physical_base())
                .ok_or("physical-alias virtual page overflowed")?;
            let expected_offset = (page_index as u64)
                .checked_mul(PAGE_BYTES)
                .ok_or("physical-alias expected offset overflowed")?;
            let expected_hhdm_page = hhdm_virtual_base
                .checked_add(expected_offset)
                .ok_or("expected HHDM page address overflowed")?;
            let expected_kernel_page = kernel_virtual_base
                .checked_add(expected_offset)
                .ok_or("expected kernel-image page address overflowed")?;
            if virtual_page == expected_hhdm_page {
                hhdm_coverage[page_index] = true;
            }
            if virtual_page == expected_kernel_page {
                kernel_coverage[page_index] = true;
            }

            page = page
                .checked_add(PAGE_BYTES)
                .ok_or("physical-alias page cursor overflowed")?;
        }

        if !permissions.is_executable() {
            continue;
        }

        summary.executable_entries = summary
            .executable_entries
            .checked_add(1)
            .ok_or("physical-alias executable-entry counter overflowed")?;
        if permissions.is_writable() {
            summary.writable_executable_entries = summary
                .writable_executable_entries
                .checked_add(1)
                .ok_or("physical-alias W+X counter overflowed")?;
        }

        if leaf_bytes != PAGE_BYTES || alias.raw_entry() & NO_EXECUTE != 0 {
            return Err("executable physical alias is not an editable 4 KiB leaf");
        }
        if alias.table_physical_address() >= physical_base
            && alias.table_physical_address() < physical_end
        {
            return Err("active page-table storage overlaps the physical zone being audited");
        }

        // The same hardware slot reached through multiple virtual paths would
        // require deduplicated PTE writes and multiple TLB invalidations. Check
        // the complete alias set, including records that appear later and may
        // inherit NX from a different parent entry. Keep this stage fail-closed
        // until shared-slot mutation has an explicit transaction model.
        // Reuse the complete alias inventory to count distinct executable
        // page-table frames. Scanning prior validated records avoids a second
        // fixed-capacity scratch array on the bootstrap stack.
        let mut writable_table_frame_seen = false;
        for (other_index, other) in storage[..alias_count].iter().copied().enumerate() {
            if other_index == record_index {
                continue;
            }
            if other.table_physical_address() == alias.table_physical_address()
                && other.entry_index() == alias.entry_index()
            {
                return Err("one executable leaf-table slot is reachable through multiple aliases");
            }
            if other_index < record_index
                && other.permissions().is_executable()
                && other.table_physical_address() == alias.table_physical_address()
            {
                writable_table_frame_seen = true;
            }
        }

        let table_virtual_address = direct_map
            .offset()
            .checked_add(alias.table_physical_address())
            .ok_or("page-table HHDM address overflowed")?;
        let table_translation = active
            .translate(VirtualAddress::new(table_virtual_address))
            .map_err(|_| "could not inspect the HHDM mapping of an executable leaf-table page")?
            .ok_or("executable leaf-table page is not mapped through the HHDM")?;
        if table_translation.physical_address().value() != alias.table_physical_address()
            || !table_translation.permissions().is_writable()
            || table_translation.permissions().is_user_accessible()
        {
            return Err("executable leaf-table page lacks writable supervisor HHDM access");
        }

        if !writable_table_frame_seen {
            if writable_table_frame_count >= storage.len() {
                return Err("writable page-table frame audit workspace is too small");
            }
            writable_table_frame_count += 1;
        }
    }

    for page_index in 0..ZONE_FRAME_COUNT as usize {
        if page_coverage[page_index] == 0 {
            return Err("physical-alias inventory did not cover every reserved frame");
        }
        if hhdm_coverage[page_index] {
            summary.hhdm_pages += 1;
        }
        if kernel_coverage[page_index] {
            summary.kernel_image_pages += 1;
        }
    }
    if summary.hhdm_pages != ZONE_FRAME_COUNT || summary.kernel_image_pages != ZONE_FRAME_COUNT {
        return Err("physical-alias inventory did not prove both kernel-image and HHDM coverage");
    }

    summary.writable_table_pages = writable_table_frame_count as u64;
    Ok(summary)
}

/// Report every active virtual alias of every active page-table frame.
///
/// This is a read-only diagnostic gate. It inventories aliases one physical
/// frame at a time using caller-owned storage; no active PTE or TLB state is
/// changed. Executable, HHDM, large-leaf, user-accessible and shared-slot
/// records are printed individually so the next NX transaction can be
/// designed from complete evidence rather than from the first failing alias.
fn report_active_table_alias_topology(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    active_tables: &[PageTableFrameRecord],
    storage: &mut [PageTableLeafRecord],
) -> Result<(), &'static str> {
    if active_tables.is_empty() || storage.is_empty() {
        return Err("active page-table alias topology requires non-empty bounded storage");
    }

    let mut total_alias_records = 0u64;
    let mut total_hhdm_aliases = 0u64;
    let mut total_executable_aliases = 0u64;
    let mut total_non_hhdm_executable_aliases = 0u64;
    let mut total_large_executable_aliases = 0u64;
    let mut total_user_aliases = 0u64;
    let mut total_duplicate_pte_slots = 0u64;

    for (frame_index, frame) in active_tables.iter().copied().enumerate() {
        let frame_physical = frame.physical_address();
        let hhdm_virtual = direct_map
            .offset()
            .checked_add(frame_physical)
            .ok_or("active page-table HHDM address overflowed during alias reporting")?;
        let alias_count = active
            .collect_physical_aliases(frame_physical, PAGE_BYTES, storage)
            .map_err(|_| {
                "complete active page-table physical-alias inventory failed or exceeded storage"
            })?;
        if alias_count == 0 {
            return Err("active page-table frame has no physical aliases in the active root");
        }

        let mut frame_hhdm_aliases = 0u64;
        let mut frame_executable_aliases = 0u64;
        let mut frame_non_hhdm_executable_aliases = 0u64;
        let mut frame_large_executable_aliases = 0u64;
        let mut frame_user_aliases = 0u64;
        let mut frame_duplicate_pte_slots = 0u64;

        for (alias_index, alias) in storage[..alias_count].iter().copied().enumerate() {
            let leaf_bytes = alias.page_size_bytes();
            if leaf_bytes < PAGE_BYTES || !leaf_bytes.is_power_of_two() {
                return Err("active page-table alias inventory reported an invalid leaf size");
            }

            let physical_offset = frame_physical
                .checked_sub(alias.physical_base())
                .ok_or("active page-table alias base exceeds its target frame")?;
            if physical_offset >= leaf_bytes {
                return Err("active page-table alias does not cover its target frame");
            }
            let alias_virtual_for_frame = alias
                .virtual_base()
                .checked_add(physical_offset)
                .ok_or("active page-table alias virtual address overflowed")?;
            let is_hhdm_alias = alias_virtual_for_frame == hhdm_virtual;
            let permissions = alias.permissions();
            let is_executable = permissions.is_executable();
            let is_user = permissions.is_user_accessible();
            let is_large = leaf_bytes != PAGE_BYTES;

            if is_hhdm_alias {
                frame_hhdm_aliases = frame_hhdm_aliases
                    .checked_add(1)
                    .ok_or("active page-table HHDM alias counter overflowed")?;
            }
            if is_executable {
                frame_executable_aliases = frame_executable_aliases
                    .checked_add(1)
                    .ok_or("active page-table executable alias counter overflowed")?;
                if !is_hhdm_alias {
                    frame_non_hhdm_executable_aliases = frame_non_hhdm_executable_aliases
                        .checked_add(1)
                        .ok_or("non-HHDM executable alias counter overflowed")?;
                }
                if is_large {
                    frame_large_executable_aliases = frame_large_executable_aliases
                        .checked_add(1)
                        .ok_or("large executable alias counter overflowed")?;
                }
            }
            if is_user {
                frame_user_aliases = frame_user_aliases
                    .checked_add(1)
                    .ok_or("active page-table user-alias counter overflowed")?;
            }

            let mut duplicate_pte_slot = false;
            for previous in storage[..alias_index].iter().copied() {
                if previous.table_physical_address() == alias.table_physical_address()
                    && previous.entry_index() == alias.entry_index()
                {
                    duplicate_pte_slot = true;
                    break;
                }
            }
            if duplicate_pte_slot {
                frame_duplicate_pte_slots = frame_duplicate_pte_slots
                    .checked_add(1)
                    .ok_or("active page-table duplicate PTE-slot counter overflowed")?;
            }

            // Emit every alias record. The inventory is bounded by the
            // existing 128-record workspace, so diagnostics remain finite.
            let writable = if permissions.is_writable() { 1 } else { 0 };
            let user = if is_user { 1 } else { 0 };
            let executable = if is_executable { 1 } else { 0 };
            let hhdm = if is_hhdm_alias { 1 } else { 0 };
            let duplicate = if duplicate_pte_slot { 1 } else { 0 };

            crate::arch::x86_64::serial::write_str("[APIC-TABLE-ALIAS] frame_index=");
            crate::arch::x86_64::serial::write_dec_u64(frame_index as u64);
            crate::arch::x86_64::serial::write_str(" frame_physical=");
            crate::arch::x86_64::serial::write_hex_u64(frame_physical);
            crate::arch::x86_64::serial::write_str(" level=");
            crate::arch::x86_64::serial::write_dec_u64(frame.level() as u64);
            crate::arch::x86_64::serial::write_str(" alias_index=");
            crate::arch::x86_64::serial::write_dec_u64(alias_index as u64);
            crate::arch::x86_64::serial::write_str(" alias_virtual_for_frame=");
            crate::arch::x86_64::serial::write_hex_u64(alias_virtual_for_frame);
            crate::arch::x86_64::serial::write_str(" alias_virtual_base=");
            crate::arch::x86_64::serial::write_hex_u64(alias.virtual_base());
            crate::arch::x86_64::serial::write_str(" alias_physical_base=");
            crate::arch::x86_64::serial::write_hex_u64(alias.physical_base());
            crate::arch::x86_64::serial::write_str(" leaf_bytes=");
            crate::arch::x86_64::serial::write_dec_u64(leaf_bytes);
            crate::arch::x86_64::serial::write_str(" pte_table_physical=");
            crate::arch::x86_64::serial::write_hex_u64(alias.table_physical_address());
            crate::arch::x86_64::serial::write_str(" pte_index=");
            crate::arch::x86_64::serial::write_dec_u64(alias.entry_index() as u64);
            crate::arch::x86_64::serial::write_str(" raw_entry=");
            crate::arch::x86_64::serial::write_hex_u64(alias.raw_entry());
            crate::arch::x86_64::serial::write_str(" writable=");
            crate::arch::x86_64::serial::write_dec_u64(writable);
            crate::arch::x86_64::serial::write_str(" user=");
            crate::arch::x86_64::serial::write_dec_u64(user);
            crate::arch::x86_64::serial::write_str(" executable=");
            crate::arch::x86_64::serial::write_dec_u64(executable);
            crate::arch::x86_64::serial::write_str(" hhdm=");
            crate::arch::x86_64::serial::write_dec_u64(hhdm);
            crate::arch::x86_64::serial::write_str(" duplicate_pte_slot_within_frame=");
            crate::arch::x86_64::serial::write_dec_u64(duplicate);
            crate::arch::x86_64::serial::write_str("\r\n");
        }

        if frame_hhdm_aliases != 1 {
            return Err("active page-table frame does not have exactly one HHDM alias");
        }

        total_alias_records = total_alias_records
            .checked_add(alias_count as u64)
            .ok_or("active page-table alias-record counter overflowed")?;
        total_hhdm_aliases = total_hhdm_aliases
            .checked_add(frame_hhdm_aliases)
            .ok_or("active page-table HHDM alias counter overflowed")?;
        total_executable_aliases = total_executable_aliases
            .checked_add(frame_executable_aliases)
            .ok_or("active page-table executable alias counter overflowed")?;
        total_non_hhdm_executable_aliases = total_non_hhdm_executable_aliases
            .checked_add(frame_non_hhdm_executable_aliases)
            .ok_or("active page-table non-HHDM executable alias counter overflowed")?;
        total_large_executable_aliases = total_large_executable_aliases
            .checked_add(frame_large_executable_aliases)
            .ok_or("active page-table large executable alias counter overflowed")?;
        total_user_aliases = total_user_aliases
            .checked_add(frame_user_aliases)
            .ok_or("active page-table user-alias counter overflowed")?;
        total_duplicate_pte_slots = total_duplicate_pte_slots
            .checked_add(frame_duplicate_pte_slots)
            .ok_or("active page-table duplicate PTE-slot counter overflowed")?;

        crate::arch::x86_64::serial::write_str("[APIC-TABLE-ALIAS-FRAME] physical=");
        crate::arch::x86_64::serial::write_hex_u64(frame_physical);
        crate::arch::x86_64::serial::write_str(" level=");
        crate::arch::x86_64::serial::write_dec_u64(frame.level() as u64);
        crate::arch::x86_64::serial::write_str(" aliases=");
        crate::arch::x86_64::serial::write_dec_u64(alias_count as u64);
        crate::arch::x86_64::serial::write_str(" hhdm=");
        crate::arch::x86_64::serial::write_dec_u64(frame_hhdm_aliases);
        crate::arch::x86_64::serial::write_str(" executable=");
        crate::arch::x86_64::serial::write_dec_u64(frame_executable_aliases);
        crate::arch::x86_64::serial::write_str(" non_hhdm_executable=");
        crate::arch::x86_64::serial::write_dec_u64(frame_non_hhdm_executable_aliases);
        crate::arch::x86_64::serial::write_str(" large_executable=");
        crate::arch::x86_64::serial::write_dec_u64(frame_large_executable_aliases);
        crate::arch::x86_64::serial::write_str(" user=");
        crate::arch::x86_64::serial::write_dec_u64(frame_user_aliases);
        crate::arch::x86_64::serial::write_str(" duplicate_pte_slots_within_frame=");
        crate::arch::x86_64::serial::write_dec_u64(frame_duplicate_pte_slots);
        crate::arch::x86_64::serial::write_str("\r\n");
    }

    crate::arch::x86_64::serial::write_str("[APIC-TABLE-ALIAS-SUMMARY] frames=");
    crate::arch::x86_64::serial::write_dec_u64(active_tables.len() as u64);
    crate::arch::x86_64::serial::write_str(" aliases=");
    crate::arch::x86_64::serial::write_dec_u64(total_alias_records);
    crate::arch::x86_64::serial::write_str(" hhdm=");
    crate::arch::x86_64::serial::write_dec_u64(total_hhdm_aliases);
    crate::arch::x86_64::serial::write_str(" executable=");
    crate::arch::x86_64::serial::write_dec_u64(total_executable_aliases);
    crate::arch::x86_64::serial::write_str(" non_hhdm_executable=");
    crate::arch::x86_64::serial::write_dec_u64(total_non_hhdm_executable_aliases);
    crate::arch::x86_64::serial::write_str(" large_executable=");
    crate::arch::x86_64::serial::write_dec_u64(total_large_executable_aliases);
    crate::arch::x86_64::serial::write_str(" user=");
    crate::arch::x86_64::serial::write_dec_u64(total_user_aliases);
    crate::arch::x86_64::serial::write_str(" duplicate_pte_slots_within_frame=");
    crate::arch::x86_64::serial::write_dec_u64(total_duplicate_pte_slots);
    crate::arch::x86_64::serial::write_str(" mutation=0 tlb_invalidations=0 status=complete\r\n");
    crate::arch::x86_64::debugcon::write_str(
        "[DEBUG] ZYROS_ACTIVE_TABLE_ALIAS_TOPOLOGY_COMPLETE\r\n",
    );
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActiveTableNxTransitionSummary {
    frames: usize,
    ptes_updated: usize,
    tlb_invalidations: usize,
    pte_cas_retries: usize,
}

#[derive(Clone, Copy)]
enum ActiveTableNxCheckpointNamespace {
    RollbackProbe,
    Commit,
}

#[derive(Clone, Copy)]
enum ActiveTableNxCheckpointStage {
    Entry,
    SnapshotsCollected,
    PlansBuilt,
    PrewriteRevalidated,
    PtesPublished,
    FaultInjected,
    TlbInvalidationsComplete,
    PtesVerified,
    AliasAuditComplete,
    RollbackPtesValidated,
    RollbackPtesRestored,
    RollbackTlbInvalidated,
    RollbackTranslationsVerified,
    RollbackAliasAuditVerified,
    Complete,
}

impl ActiveTableNxCheckpointNamespace {
    const fn phase(self, stage: ActiveTableNxCheckpointStage) -> &'static str {
        use ActiveTableNxCheckpointNamespace::{Commit, RollbackProbe};
        use ActiveTableNxCheckpointStage as Stage;

        match (self, stage) {
            (RollbackProbe, Stage::Entry) => "buddy_active_table_nx_probe_entry",
            (RollbackProbe, Stage::SnapshotsCollected) => {
                "buddy_active_table_nx_probe_snapshots_collected"
            }
            (RollbackProbe, Stage::PlansBuilt) => "buddy_active_table_nx_probe_plans_built",
            (RollbackProbe, Stage::PrewriteRevalidated) => {
                "buddy_active_table_nx_probe_prewrite_revalidated"
            }
            (RollbackProbe, Stage::PtesPublished) => "buddy_active_table_nx_probe_ptes_published",
            (RollbackProbe, Stage::FaultInjected) => "buddy_active_table_nx_probe_fault_injected",
            (RollbackProbe, Stage::RollbackPtesValidated) => {
                "buddy_active_table_nx_probe_rollback_ptes_validated"
            }
            (RollbackProbe, Stage::RollbackPtesRestored) => {
                "buddy_active_table_nx_probe_rollback_ptes_restored"
            }
            (RollbackProbe, Stage::RollbackTlbInvalidated) => {
                "buddy_active_table_nx_probe_rollback_tlb_invalidated"
            }
            (RollbackProbe, Stage::RollbackTranslationsVerified) => {
                "buddy_active_table_nx_probe_rollback_translations_verified"
            }
            (RollbackProbe, Stage::RollbackAliasAuditVerified) => {
                "buddy_active_table_nx_probe_rollback_alias_audit_verified"
            }
            (RollbackProbe, Stage::TlbInvalidationsComplete) => {
                "buddy_active_table_nx_probe_tlb_invalidations_complete"
            }
            (RollbackProbe, Stage::PtesVerified) => "buddy_active_table_nx_probe_ptes_verified",
            (RollbackProbe, Stage::AliasAuditComplete) => {
                "buddy_active_table_nx_probe_alias_audit_complete"
            }
            (RollbackProbe, Stage::Complete) => "buddy_active_table_nx_probe_complete",
            (Commit, Stage::Entry) => "buddy_active_table_nx_commit_entry",
            (Commit, Stage::SnapshotsCollected) => {
                "buddy_active_table_nx_commit_snapshots_collected"
            }
            (Commit, Stage::PlansBuilt) => "buddy_active_table_nx_commit_plans_built",
            (Commit, Stage::PrewriteRevalidated) => {
                "buddy_active_table_nx_commit_prewrite_revalidated"
            }
            (Commit, Stage::PtesPublished) => "buddy_active_table_nx_commit_ptes_published",
            (Commit, Stage::FaultInjected) => "buddy_active_table_nx_commit_fault_injected",
            (Commit, Stage::TlbInvalidationsComplete) => {
                "buddy_active_table_nx_commit_tlb_invalidations_complete"
            }
            (Commit, Stage::PtesVerified) => "buddy_active_table_nx_commit_ptes_verified",
            (Commit, Stage::AliasAuditComplete) => {
                "buddy_active_table_nx_commit_alias_audit_complete"
            }
            (Commit, Stage::Complete) => "buddy_active_table_nx_commit_complete",
            (Commit, Stage::RollbackPtesValidated) => {
                "buddy_active_table_nx_commit_rollback_ptes_validated"
            }
            (Commit, Stage::RollbackPtesRestored) => {
                "buddy_active_table_nx_commit_rollback_ptes_restored"
            }
            (Commit, Stage::RollbackTlbInvalidated) => {
                "buddy_active_table_nx_commit_rollback_tlb_invalidated"
            }
            (Commit, Stage::RollbackTranslationsVerified) => {
                "buddy_active_table_nx_commit_rollback_translations_verified"
            }
            (Commit, Stage::RollbackAliasAuditVerified) => {
                "buddy_active_table_nx_commit_rollback_alias_audit_verified"
            }
        }
    }
}

fn active_table_nx_cpu_matches_root(active: &PageTableInspector<'_>, cpu: TlbCpuState) -> bool {
    let physical_mask = ((1u64 << active.physical_address_bits()) - 1) & !(PAGE_BYTES - 1);
    cpu.paging_levels() == active.levels()
        && (cpu.raw_cr3() & physical_mask) == active.root_physical_address()
}

/// Collect one exact, writable, supervisor HHDM leaf for every active table
/// frame. Multiple aliases, large leaves, duplicate PTE slots, or incomplete
/// inventories are rejected before any active PTE is changed.
fn collect_active_table_nx_snapshots(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    active_tables: &[PageTableFrameRecord],
    alias_storage: &mut [PageTableLeafRecord],
    snapshots: &mut [NxPteSnapshot; MAX_ACTIVE_TABLE_NX_FRAMES],
) -> Result<usize, &'static str> {
    if active_tables.is_empty()
        || active_tables.len() > MAX_ACTIVE_TABLE_NX_FRAMES
        || alias_storage.is_empty()
    {
        return Err("active-table NX transaction exceeds its bounded frame or alias workspace");
    }

    for (frame_index, frame) in active_tables.iter().copied().enumerate() {
        let physical_address = frame.physical_address();
        if physical_address == 0
            || physical_address % PAGE_BYTES != 0
            || frame.level() == 0
            || frame.level() > active.levels()
        {
            return Err("active-table NX inventory contains an invalid table frame");
        }
        if active_tables[..frame_index]
            .iter()
            .any(|previous| previous.physical_address() == physical_address)
        {
            return Err("active-table NX inventory contains a duplicate physical frame");
        }

        let hhdm_virtual = direct_map
            .offset()
            .checked_add(physical_address)
            .ok_or("active-table NX HHDM virtual address overflowed")?;
        let alias_count = active
            .collect_physical_aliases(physical_address, PAGE_BYTES, alias_storage)
            .map_err(|_| "active-table NX could not collect a complete physical-alias inventory")?;
        if alias_count != 1 {
            return Err("active-table NX requires exactly one physical alias per table frame");
        }

        let alias = alias_storage[0];
        let permissions = alias.permissions();
        if alias.page_size_bytes() != PAGE_BYTES
            || alias.virtual_base() != hhdm_virtual
            || alias.physical_base() != physical_address
            || !permissions.is_writable()
            || permissions.is_user_accessible()
            || !permissions.is_executable()
            || alias.raw_entry() & PRESENT == 0
            || alias.raw_entry() & WRITABLE == 0
            || alias.raw_entry() & NO_EXECUTE != 0
        {
            return Err(
                "active-table NX found a non-identity, non-RW, user, NX, or large HHDM alias",
            );
        }

        let leaf_table_physical = alias.table_physical_address();
        if leaf_table_physical == 0
            || leaf_table_physical % PAGE_BYTES != 0
            || alias.entry_index() >= 512
            || !active_tables.iter().any(|candidate| {
                candidate.physical_address() == leaf_table_physical && candidate.level() == 1
            })
        {
            return Err("active-table NX PTE storage is not a known active level-one table frame");
        }

        let leaf_table_virtual = direct_map
            .offset()
            .checked_add(leaf_table_physical)
            .ok_or("active-table NX PTE table HHDM address overflowed")?;
        let entry_offset = (alias.entry_index() as u64)
            .checked_mul(core::mem::size_of::<u64>() as u64)
            .ok_or("active-table NX PTE entry offset overflowed")?;
        let entry_virtual_address = leaf_table_virtual
            .checked_add(entry_offset)
            .ok_or("active-table NX PTE virtual address overflowed")?;
        let entry_physical_address = leaf_table_physical
            .checked_add(entry_offset)
            .ok_or("active-table NX PTE physical address overflowed")?;
        if entry_virtual_address % core::mem::align_of::<u64>() as u64 != 0 {
            return Err("active-table NX PTE storage is not naturally aligned");
        }

        // A page-table page is data, not executable code. Its self-HHDM
        // mapping may itself become NX while remaining writable for this loop.
        let entry_translation = active
            .translate(VirtualAddress::new(entry_virtual_address))
            .map_err(|_| "active-table NX could not translate PTE storage")?
            .ok_or("active-table NX PTE storage is not mapped")?;
        if entry_translation.physical_address().value() != entry_physical_address
            || entry_translation.page_size_bytes() != PAGE_BYTES
            || !entry_translation.permissions().is_writable()
            || entry_translation.permissions().is_user_accessible()
        {
            return Err("active-table NX PTE storage is not exact RW/Supervisor 4 KiB memory");
        }

        let observed_entry = load_active_table_pte_atomic(entry_virtual_address)?;
        if !pte_matches_except_hardware_updated_bits(observed_entry, alias.raw_entry())
            || observed_entry & PRESENT == 0
            || observed_entry & WRITABLE == 0
            || observed_entry & NO_EXECUTE != 0
        {
            return Err("active-table NX PTE differs from the complete read-only alias inventory");
        }

        if snapshots[..frame_index].iter().any(|previous| {
            previous.entry_physical_address == entry_physical_address
                || previous.entry_virtual_address == entry_virtual_address
        }) {
            return Err("active-table NX found duplicate PTE storage slots across table frames");
        }

        snapshots[frame_index] = NxPteSnapshot {
            virtual_address: hhdm_virtual,
            physical_address,
            entry_virtual_address,
            entry_physical_address,
            original_entry: observed_entry,
        };
    }

    Ok(active_tables.len())
}

/// Verify every active table frame still has exactly one identity HHDM alias
/// with the requested executable state and the same unique PTE storage slot.
fn audit_active_table_nx_aliases(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    active_tables: &[PageTableFrameRecord],
    snapshots: &[NxPteSnapshot],
    alias_storage: &mut [PageTableLeafRecord],
    expect_executable: bool,
) -> Result<usize, &'static str> {
    if active_tables.len() != snapshots.len() || active_tables.is_empty() {
        return Err("active-table NX post-audit frame and snapshot counts differ");
    }

    for (frame_index, frame) in active_tables.iter().copied().enumerate() {
        let snapshot = snapshots[frame_index];
        if frame.physical_address() != snapshot.physical_address {
            return Err("active-table NX post-audit physical frame order changed");
        }
        let alias_count = active
            .collect_physical_aliases(frame.physical_address(), PAGE_BYTES, alias_storage)
            .map_err(|_| {
                "active-table NX post-audit could not collect complete physical aliases"
            })?;
        if alias_count != 1 {
            return Err("active-table NX post-audit found an unexpected physical alias count");
        }
        let alias = alias_storage[0];
        let permissions = alias.permissions();
        let expected_hhdm = direct_map
            .offset()
            .checked_add(frame.physical_address())
            .ok_or("active-table NX post-audit HHDM address overflowed")?;
        let entry_offset = (alias.entry_index() as u64)
            .checked_mul(core::mem::size_of::<u64>() as u64)
            .ok_or("active-table NX post-audit PTE offset overflowed")?;
        let entry_virtual = direct_map
            .offset()
            .checked_add(alias.table_physical_address())
            .and_then(|base| base.checked_add(entry_offset))
            .ok_or("active-table NX post-audit PTE virtual address overflowed")?;
        let entry_physical = alias
            .table_physical_address()
            .checked_add(entry_offset)
            .ok_or("active-table NX post-audit PTE physical address overflowed")?;
        let expected_entry = if expect_executable {
            snapshot.original_entry & !NO_EXECUTE
        } else {
            snapshot.original_entry | NO_EXECUTE
        };
        if alias.page_size_bytes() != PAGE_BYTES
            || alias.virtual_base() != expected_hhdm
            || alias.physical_base() != frame.physical_address()
            || alias.table_physical_address() == 0
            || alias.entry_index() >= 512
            || entry_virtual != snapshot.entry_virtual_address
            || entry_physical != snapshot.entry_physical_address
            || !permissions.is_writable()
            || permissions.is_user_accessible()
            || permissions.is_executable() != expect_executable
            || !pte_matches_except_hardware_updated_bits(alias.raw_entry(), expected_entry)
        {
            return Err(
                "active-table NX post-audit found an unexpected alias, PTE slot, or permission",
            );
        }
        if snapshots[..frame_index].iter().any(|previous| {
            previous.entry_physical_address == entry_physical
                || previous.entry_virtual_address == entry_virtual
        }) {
            return Err("active-table NX post-audit found duplicate PTE storage slots");
        }

        let translation = active
            .translate(VirtualAddress::new(snapshot.virtual_address))
            .map_err(|_| "active-table NX post-audit could not walk the HHDM alias")?
            .ok_or("active-table NX post-audit HHDM alias disappeared")?;
        if translation.physical_address().value() != snapshot.physical_address
            || translation.page_size_bytes() != PAGE_BYTES
            || !translation.permissions().is_writable()
            || translation.permissions().is_user_accessible()
            || translation.permissions().is_executable() != expect_executable
        {
            return Err("active-table NX post-audit effective translation is incorrect");
        }

        let entry_translation = active
            .translate(VirtualAddress::new(snapshot.entry_virtual_address))
            .map_err(|_| "active-table NX post-audit could not walk PTE storage")?
            .ok_or("active-table NX post-audit PTE storage disappeared")?;
        if entry_translation.physical_address().value() != snapshot.entry_physical_address
            || entry_translation.page_size_bytes() != PAGE_BYTES
            || !entry_translation.permissions().is_writable()
            || entry_translation.permissions().is_user_accessible()
            || !active_tables.iter().any(|candidate| {
                candidate.physical_address() == alias.table_physical_address()
                    && candidate.level() == 1
            })
        {
            return Err("active-table NX post-audit PTE storage is not exact RW/Supervisor level-one memory");
        }
        let current_entry = load_active_table_pte_atomic(snapshot.entry_virtual_address)?;
        if !pte_matches_except_hardware_updated_bits(current_entry, expected_entry)
            || (current_entry & NO_EXECUTE != 0) == expect_executable
        {
            return Err("active-table NX post-audit raw PTE does not match the expected state");
        }
    }

    Ok(active_tables.len())
}

fn rollback_active_table_nx_transaction(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    active_tables: &[PageTableFrameRecord],
    alias_storage: &mut [PageTableLeafRecord],
    snapshots: &[NxPteSnapshot],
    plans: &[Option<TlbInvalidationPlan>],
    cpu: TlbCpuState,
    checkpoint_namespace: ActiveTableNxCheckpointNamespace,
    stack_start: u64,
    stack_end: u64,
    stack_checkpoint: &mut impl FnMut(&'static str, u64, u64),
) -> Result<(), &'static str> {
    if activation::interrupts_enabled()
        || !paging_build::nx_is_enabled()
        || unsafe { TlbCpuState::capture() } != cpu
        || !active_table_nx_cpu_matches_root(active, cpu)
    {
        return Err("active-table NX rollback CPU, IF, NXE, or active-root state changed");
    }
    if snapshots.is_empty() || snapshots.len() != plans.len() {
        return Err("active-table NX rollback snapshot and TLB-plan counts differ");
    }

    for snapshot in snapshots.iter().copied() {
        let current = load_active_table_pte_atomic(snapshot.entry_virtual_address)?;
        let original = snapshot.original_entry & !HARDWARE_UPDATED_PTE_BITS;
        let nx_updated = (snapshot.original_entry | NO_EXECUTE) & !HARDWARE_UPDATED_PTE_BITS;
        let current_without_ad = current & !HARDWARE_UPDATED_PTE_BITS;
        if current_without_ad != original && current_without_ad != nx_updated {
            return Err(
                "active-table NX rollback found a PTE outside original or NX-published state",
            );
        }
    }
    stack_checkpoint(
        checkpoint_namespace.phase(ActiveTableNxCheckpointStage::RollbackPtesValidated),
        stack_start,
        stack_end,
    );

    // Restore the original software-controlled bits with CAS. If the page
    // walker sets A/D between the atomic load and publication, CAS fails and
    // retries using the newly observed hardware bits instead of losing them.
    for snapshot in snapshots.iter().copied() {
        let original = snapshot.original_entry & !HARDWARE_UPDATED_PTE_BITS;
        let nx_updated = original | NO_EXECUTE;
        update_active_table_pte_atomic_at(
            snapshot.entry_virtual_address,
            &[original, nx_updated],
            original,
        )?;
    }
    compiler_fence(Ordering::SeqCst);
    fence(Ordering::SeqCst);
    stack_checkpoint(
        checkpoint_namespace.phase(ActiveTableNxCheckpointStage::RollbackPtesRestored),
        stack_start,
        stack_end,
    );

    for plan in plans {
        let plan = plan
            .as_ref()
            .ok_or("active-table NX rollback lost a retained TLB invalidation plan")?;
        unsafe { tlb::execute_local(plan) }
            .map_err(|_| "active-table NX rollback could not invalidate a restored HHDM page")?;
    }
    stack_checkpoint(
        checkpoint_namespace.phase(ActiveTableNxCheckpointStage::RollbackTlbInvalidated),
        stack_start,
        stack_end,
    );

    for snapshot in snapshots.iter().copied() {
        let current = load_active_table_pte_atomic(snapshot.entry_virtual_address)?;
        if !pte_matches_except_hardware_updated_bits(current, snapshot.original_entry)
            || current & NO_EXECUTE != 0
        {
            return Err("active-table NX rollback could not verify the original raw PTE");
        }
        let translation = active
            .translate(VirtualAddress::new(snapshot.virtual_address))
            .map_err(|_| "active-table NX rollback could not walk a restored HHDM mapping")?
            .ok_or("active-table NX rollback restored HHDM mapping is absent")?;
        if translation.physical_address().value() != snapshot.physical_address
            || translation.page_size_bytes() != PAGE_BYTES
            || !translation.permissions().is_writable()
            || translation.permissions().is_user_accessible()
            || !translation.permissions().is_executable()
        {
            return Err("active-table NX rollback could not verify original effective permissions");
        }
    }
    stack_checkpoint(
        checkpoint_namespace.phase(ActiveTableNxCheckpointStage::RollbackTranslationsVerified),
        stack_start,
        stack_end,
    );

    if activation::interrupts_enabled()
        || !paging_build::nx_is_enabled()
        || unsafe { TlbCpuState::capture() } != cpu
        || !active_table_nx_cpu_matches_root(active, cpu)
    {
        return Err("active-table NX rollback final CPU, IF, NXE, or root verification failed");
    }
    audit_active_table_nx_aliases(
        active,
        direct_map,
        active_tables,
        snapshots,
        alias_storage,
        true,
    )?;
    stack_checkpoint(
        checkpoint_namespace.phase(ActiveTableNxCheckpointStage::RollbackAliasAuditVerified),
        stack_start,
        stack_end,
    );
    Ok(())
}

/// Change the bounded set of exact HHDM PTEs for active page-table frames to
/// RW/Supervisor/NX. All plans are retained before the first write. The only
/// allowed mutation is setting bit 63 in each verified 4 KiB leaf entry.
fn commit_active_table_hhdm_nx_transition(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    active_tables: &[PageTableFrameRecord],
    alias_storage: &mut [PageTableLeafRecord],
    fault_after_tlb_invalidations: Option<usize>,
    stack_start: u64,
    stack_end: u64,
    mut stack_checkpoint: impl FnMut(&'static str, u64, u64),
) -> Result<ActiveTableNxTransitionSummary, &'static str> {
    let checkpoint_namespace = if fault_after_tlb_invalidations.is_some() {
        ActiveTableNxCheckpointNamespace::RollbackProbe
    } else {
        ActiveTableNxCheckpointNamespace::Commit
    };
    stack_checkpoint(
        checkpoint_namespace.phase(ActiveTableNxCheckpointStage::Entry),
        stack_start,
        stack_end,
    );

    if active_tables.is_empty() || active_tables.len() > MAX_ACTIVE_TABLE_NX_FRAMES {
        return Err("active-table NX transaction frame count exceeds the fixed 24-frame bound");
    }
    if activation::interrupts_enabled() || !paging_build::nx_is_enabled() {
        return Err("active-table NX transaction requires IF=0 and EFER.NXE enabled");
    }
    let cpu = unsafe { TlbCpuState::capture() };
    if !active_table_nx_cpu_matches_root(active, cpu) {
        return Err("active-table NX transaction CPU snapshot does not match the active root");
    }

    // Prove the exact CAS retry behavior before touching any active PTE.
    // This probe is stack-local and validation-only; it adds no PMM/BSS state.
    let _atomic_update_contract = verify_active_table_pte_atomic_update_contract()?;

    let mut frame_snapshot = [PageTableFrameRecord::EMPTY; MAX_ACTIVE_TABLE_NX_FRAMES];
    frame_snapshot[..active_tables.len()].copy_from_slice(active_tables);
    let mut snapshots = [NxPteSnapshot::EMPTY; MAX_ACTIVE_TABLE_NX_FRAMES];
    let snapshot_count = collect_active_table_nx_snapshots(
        active,
        direct_map,
        &frame_snapshot[..active_tables.len()],
        alias_storage,
        &mut snapshots,
    )?;
    if snapshot_count != active_tables.len() {
        return Err("active-table NX did not snapshot every active page-table frame");
    }
    stack_checkpoint(
        checkpoint_namespace.phase(ActiveTableNxCheckpointStage::SnapshotsCollected),
        stack_start,
        stack_end,
    );

    let mut plans: [Option<TlbInvalidationPlan>; MAX_ACTIVE_TABLE_NX_FRAMES] =
        core::array::from_fn(|_| None);
    for (index, snapshot) in snapshots[..snapshot_count].iter().copied().enumerate() {
        let plan = hhdm_nx_invalidation_plan(snapshot.virtual_address, cpu)?;
        if plan.strategy() != TlbInvalidationStrategy::InvlpgCurrentPage {
            return Err("active-table NX requires one local INVLPG plan per HHDM page");
        }
        plans[index] = Some(plan);
    }
    if plans[..snapshot_count].iter().any(Option::is_none) {
        return Err("active-table NX could not retain every local TLB invalidation plan");
    }
    stack_checkpoint(
        checkpoint_namespace.phase(ActiveTableNxCheckpointStage::PlansBuilt),
        stack_start,
        stack_end,
    );

    // Revalidate CPU state, NXE, active root and every snapshotted PTE before the
    // first mutation. Interrupts stay disabled and no AP is online in this gate.
    if activation::interrupts_enabled()
        || !paging_build::nx_is_enabled()
        || unsafe { TlbCpuState::capture() } != cpu
        || !active_table_nx_cpu_matches_root(active, cpu)
    {
        return Err("active-table NX CPU, IF, NXE, or root changed before publication");
    }
    for snapshot in snapshots[..snapshot_count].iter().copied() {
        let current = load_active_table_pte_atomic(snapshot.entry_virtual_address)?;
        if !pte_matches_except_hardware_updated_bits(current, snapshot.original_entry)
            || current & NO_EXECUTE != 0
        {
            return Err("active-table NX exact PTE prewrite revalidation failed");
        }
        let translation = active
            .translate(VirtualAddress::new(snapshot.virtual_address))
            .map_err(|_| "active-table NX prewrite HHDM translation failed")?
            .ok_or("active-table NX prewrite HHDM translation disappeared")?;
        if translation.physical_address().value() != snapshot.physical_address
            || translation.page_size_bytes() != PAGE_BYTES
            || !translation.permissions().is_writable()
            || translation.permissions().is_user_accessible()
            || !translation.permissions().is_executable()
        {
            return Err("active-table NX prewrite effective mapping changed");
        }
        let entry_translation = active
            .translate(VirtualAddress::new(snapshot.entry_virtual_address))
            .map_err(|_| "active-table NX prewrite PTE storage walk failed")?
            .ok_or("active-table NX prewrite PTE storage disappeared")?;
        if entry_translation.physical_address().value() != snapshot.entry_physical_address
            || !entry_translation.permissions().is_writable()
            || entry_translation.permissions().is_user_accessible()
        {
            return Err("active-table NX prewrite PTE storage mapping changed");
        }
    }
    stack_checkpoint(
        checkpoint_namespace.phase(ActiveTableNxCheckpointStage::PrewriteRevalidated),
        stack_start,
        stack_end,
    );

    macro_rules! rollback_and_verify {
        () => {
            rollback_active_table_nx_transaction(
                active,
                direct_map,
                &frame_snapshot[..snapshot_count],
                alias_storage,
                &snapshots[..snapshot_count],
                &plans[..snapshot_count],
                cpu,
                checkpoint_namespace,
                stack_start,
                stack_end,
                &mut stack_checkpoint,
            )
        };
    }

    let mut ptes_updated = 0usize;
    let mut pte_cas_retries = 0usize;
    for snapshot in snapshots[..snapshot_count].iter().copied() {
        let original = snapshot.original_entry & !HARDWARE_UPDATED_PTE_BITS;
        let nx_updated = original | NO_EXECUTE;
        match update_active_table_pte_atomic_at(
            snapshot.entry_virtual_address,
            &[original],
            nx_updated,
        ) {
            Ok(retries) => {
                pte_cas_retries += retries;
                ptes_updated += 1;
            }
            Err(_) => {
                let rollback = rollback_and_verify!();
                return Err(if rollback.is_ok() {
                    "active-table NX atomic PTE publication failed; original state restored"
                } else {
                    ACTIVE_TABLE_NX_ROLLBACK_TEST_FAILED
                });
            }
        }
    }
    compiler_fence(Ordering::SeqCst);
    fence(Ordering::SeqCst);
    stack_checkpoint(
        checkpoint_namespace.phase(ActiveTableNxCheckpointStage::PtesPublished),
        stack_start,
        stack_end,
    );

    let mut tlb_invalidations = 0usize;
    for plan in plans[..snapshot_count].iter() {
        let Some(plan) = plan.as_ref() else {
            let rollback = rollback_and_verify!();
            return Err(if rollback.is_ok() {
                "active-table NX lost a retained invalidation plan; original state restored"
            } else {
                ACTIVE_TABLE_NX_ROLLBACK_TEST_FAILED
            });
        };
        if unsafe { tlb::execute_local(plan) }.is_err() {
            let rollback = rollback_and_verify!();
            return Err(if rollback.is_ok() {
                "active-table NX invalidation failed; original state restored and verified"
            } else {
                ACTIVE_TABLE_NX_ROLLBACK_TEST_FAILED
            });
        }
        tlb_invalidations += 1;
        if fault_after_tlb_invalidations == Some(tlb_invalidations) {
            stack_checkpoint(
                checkpoint_namespace.phase(ActiveTableNxCheckpointStage::FaultInjected),
                stack_start,
                stack_end,
            );
            let rollback = rollback_and_verify!();
            return Err(if rollback.is_ok() {
                ACTIVE_TABLE_NX_ROLLBACK_TEST_RECOVERED
            } else {
                ACTIVE_TABLE_NX_ROLLBACK_TEST_FAILED
            });
        }
    }
    stack_checkpoint(
        checkpoint_namespace.phase(ActiveTableNxCheckpointStage::TlbInvalidationsComplete),
        stack_start,
        stack_end,
    );

    for snapshot in snapshots[..snapshot_count].iter().copied() {
        let current = load_active_table_pte_atomic(snapshot.entry_virtual_address)?;
        let expected = snapshot.original_entry | NO_EXECUTE;
        if !pte_matches_except_hardware_updated_bits(current, expected) || current & NO_EXECUTE == 0
        {
            let rollback = rollback_and_verify!();
            return Err(if rollback.is_ok() {
                "active-table NX post-write PTE verification failed; original state restored"
            } else {
                ACTIVE_TABLE_NX_ROLLBACK_TEST_FAILED
            });
        }
        let translation = match active.translate(VirtualAddress::new(snapshot.virtual_address)) {
            Ok(Some(translation)) => translation,
            _ => {
                let rollback = rollback_and_verify!();
                return Err(if rollback.is_ok() {
                    "active-table NX effective translation disappeared; original state restored"
                } else {
                    ACTIVE_TABLE_NX_ROLLBACK_TEST_FAILED
                });
            }
        };
        if translation.physical_address().value() != snapshot.physical_address
            || translation.page_size_bytes() != PAGE_BYTES
            || !translation.permissions().is_writable()
            || translation.permissions().is_user_accessible()
            || translation.permissions().is_executable()
        {
            let rollback = rollback_and_verify!();
            return Err(if rollback.is_ok() {
                "active-table NX effective-permission verification failed; original state restored"
            } else {
                ACTIVE_TABLE_NX_ROLLBACK_TEST_FAILED
            });
        }
    }
    stack_checkpoint(
        checkpoint_namespace.phase(ActiveTableNxCheckpointStage::PtesVerified),
        stack_start,
        stack_end,
    );

    let mut post_frames = [PageTableFrameRecord::EMPTY; MAX_ACTIVE_TABLE_NX_FRAMES];
    let post_frame_count = match active.inventory_table_frames(&mut post_frames[..snapshot_count]) {
        Ok(count) if count == snapshot_count => count,
        _ => {
            let rollback = rollback_and_verify!();
            return Err(if rollback.is_ok() {
                "active-table NX post-inventory changed; original state restored"
            } else {
                ACTIVE_TABLE_NX_ROLLBACK_TEST_FAILED
            });
        }
    };
    if frame_snapshot[..snapshot_count]
        .iter()
        .any(|original| !post_frames[..post_frame_count].contains(original))
    {
        let rollback = rollback_and_verify!();
        return Err(if rollback.is_ok() {
            "active-table NX post-inventory frame set changed; original state restored"
        } else {
            ACTIVE_TABLE_NX_ROLLBACK_TEST_FAILED
        });
    }

    if audit_active_table_nx_aliases(
        active,
        direct_map,
        &frame_snapshot[..snapshot_count],
        &snapshots[..snapshot_count],
        alias_storage,
        false,
    )
    .is_err()
    {
        let rollback = rollback_and_verify!();
        return Err(if rollback.is_ok() {
            "active-table NX complete alias audit failed; original state restored"
        } else {
            ACTIVE_TABLE_NX_ROLLBACK_TEST_FAILED
        });
    }
    stack_checkpoint(
        checkpoint_namespace.phase(ActiveTableNxCheckpointStage::AliasAuditComplete),
        stack_start,
        stack_end,
    );

    if activation::interrupts_enabled()
        || !paging_build::nx_is_enabled()
        || unsafe { TlbCpuState::capture() } != cpu
        || ptes_updated != snapshot_count
        || tlb_invalidations != snapshot_count
    {
        let rollback = rollback_and_verify!();
        return Err(if rollback.is_ok() {
            "active-table NX final CPU or transaction accounting failed; original state restored"
        } else {
            ACTIVE_TABLE_NX_ROLLBACK_TEST_FAILED
        });
    }

    stack_checkpoint(
        checkpoint_namespace.phase(ActiveTableNxCheckpointStage::Complete),
        stack_start,
        stack_end,
    );
    Ok(ActiveTableNxTransitionSummary {
        frames: snapshot_count,
        ptes_updated,
        tlb_invalidations,
        pte_cas_retries,
    })
}

fn align_up(value: u64, alignment: u64) -> Option<u64> {
    value
        .checked_add(alignment.checked_sub(1)?)
        .map(|rounded| rounded & !(alignment - 1))
}

fn verify_kernel_image_reservation(
    reservations: &dyn MemoryReservationSource,
    base: u64,
    length: u64,
) -> Result<(), &'static str> {
    let end = base
        .checked_add(length)
        .ok_or("Buddy test-zone end overflowed")?;
    let mut page = base;

    while page < end {
        let mut covered_by_kernel_image = false;
        let page_end = page
            .checked_add(PAGE_BYTES)
            .ok_or("Buddy test page end overflowed")?;

        for index in 0..reservations.reservation_count() {
            let reservation = reservations
                .reservation_at(index)
                .ok_or("kernel reservation registry contains a missing entry")?;
            if !reservation.overlaps(page, PAGE_BYTES) {
                continue;
            }
            if reservation.owner() != MemoryReservationOwner::Kernel {
                return Err("Buddy test zone overlaps a non-kernel reservation owner");
            }
            if reservation.kind() == MemoryReservationKind::KernelImage
                && reservation.base() <= page
                && reservation
                    .end_exclusive()
                    .map_or(false, |reserved_end| reserved_end >= page_end)
            {
                covered_by_kernel_image = true;
            } else {
                return Err("Buddy test zone overlaps a specialized kernel reservation");
            }
        }

        if !covered_by_kernel_image {
            return Err("Buddy test zone is not fully covered by KernelImage reservations");
        }
        page = page_end;
    }

    Ok(())
}

fn verify_backing_and_hhdm_mappings(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    virtual_base: u64,
) -> Result<(u64, u64, ActiveHhdmPermissionSummary), &'static str> {
    let first = active
        .translate(VirtualAddress::new(virtual_base))
        .map_err(|_| "cannot inspect the Buddy test buffer's kernel mapping")?
        .ok_or("Buddy test buffer is absent from the active kernel page tables")?;
    let physical_base = first.physical_address().value();
    if physical_base == 0 || physical_base % PAGE_BYTES != 0 {
        return Err("Buddy test buffer does not begin at a physical page boundary");
    }

    let mut offset = 0u64;
    while offset < TEST_BUFFER_BYTES as u64 {
        let kernel_virtual = virtual_base
            .checked_add(offset)
            .ok_or("Buddy test kernel virtual range overflowed")?;
        let expected_physical = physical_base
            .checked_add(offset)
            .ok_or("Buddy test physical range overflowed")?;
        let kernel_translation = active
            .translate(VirtualAddress::new(kernel_virtual))
            .map_err(|_| "cannot inspect a Buddy test kernel page")?
            .ok_or("a Buddy test kernel page is not mapped")?;
        let kernel_permissions = kernel_translation.permissions();
        if kernel_translation.physical_address().value() != expected_physical {
            return Err("Buddy test kernel pages are not physically contiguous");
        }
        if !kernel_permissions.is_writable() {
            return Err("Buddy test kernel mapping is not writable");
        }
        if kernel_permissions.is_user_accessible() {
            return Err("Buddy test kernel mapping is user-accessible");
        }
        if kernel_permissions.is_executable() {
            return Err("Buddy test kernel mapping is executable");
        }
        offset = offset
            .checked_add(PAGE_BYTES)
            .ok_or("Buddy test page offset overflowed")?;
    }

    let zone_base =
        align_up(physical_base, ZONE_BYTES).ok_or("Buddy test-zone alignment overflowed")?;
    let zone_offset = zone_base
        .checked_sub(physical_base)
        .ok_or("Buddy test-zone base precedes its backing storage")?;
    let zone_end_offset = zone_offset
        .checked_add(ZONE_BYTES)
        .ok_or("Buddy test-zone backing range overflowed")?;
    if zone_end_offset > TEST_BUFFER_BYTES as u64 {
        return Err("aligned Buddy test zone does not fit in dedicated kernel storage");
    }

    // Record Limine's inherited HHDM permissions before the C1.3.3 NX
    // transaction. The initial mapping may be RWX; the transaction below must
    // convert the exact reserved test-zone HHDM leaves to writable supervisor
    // NX mappings before the Buddy backend accesses the frames. The detached
    // candidate has a separate RW/NX policy and audit.
    let mut active_hhdm_audit = ActiveHhdmPermissionSummary::empty();
    active_hhdm_audit.physical_base = zone_base;
    active_hhdm_audit.hhdm_virtual_base = direct_map
        .offset()
        .checked_add(zone_base)
        .ok_or("Buddy test-zone HHDM base overflowed")?;
    let mut previous_leaf_base = None;
    let mut zone_offset = 0u64;
    while zone_offset < ZONE_BYTES {
        let physical = zone_base
            .checked_add(zone_offset)
            .ok_or("Buddy test-zone physical address overflowed")?;
        let hhdm_virtual = direct_map
            .offset()
            .checked_add(physical)
            .ok_or("Buddy test-zone HHDM address overflowed")?;
        let translation = active
            .translate(VirtualAddress::new(hhdm_virtual))
            .map_err(|_| "cannot inspect a Buddy test-zone HHDM mapping")?
            .ok_or("Buddy test-zone page is not mapped through the active HHDM")?;
        let permissions = translation.permissions();
        let leaf_bytes = translation.page_size_bytes();
        if leaf_bytes < PAGE_BYTES || !leaf_bytes.is_power_of_two() {
            return Err("Buddy test-zone HHDM translation reported an invalid leaf size");
        }
        let leaf_base = hhdm_virtual & !(leaf_bytes - 1);
        if previous_leaf_base != Some(leaf_base) {
            active_hhdm_audit.leaf_entries = active_hhdm_audit
                .leaf_entries
                .checked_add(1)
                .ok_or("Buddy test-zone HHDM leaf counter overflowed")?;
            previous_leaf_base = Some(leaf_base);
        }
        active_hhdm_audit.minimum_leaf_bytes = active_hhdm_audit.minimum_leaf_bytes.min(leaf_bytes);
        active_hhdm_audit.maximum_leaf_bytes = active_hhdm_audit.maximum_leaf_bytes.max(leaf_bytes);
        if translation.physical_address().value() != physical {
            return Err("Buddy test-zone HHDM translation does not preserve physical identity");
        }

        active_hhdm_audit.pages_checked = active_hhdm_audit
            .pages_checked
            .checked_add(1)
            .ok_or("Buddy test-zone HHDM page counter overflowed")?;
        if permissions.is_writable() {
            active_hhdm_audit.writable_pages = active_hhdm_audit
                .writable_pages
                .checked_add(1)
                .ok_or("Buddy test-zone HHDM writable-page counter overflowed")?;
        }
        if permissions.is_user_accessible() {
            active_hhdm_audit.user_accessible_pages = active_hhdm_audit
                .user_accessible_pages
                .checked_add(1)
                .ok_or("Buddy test-zone HHDM user-page counter overflowed")?;
        }
        if permissions.is_executable() {
            active_hhdm_audit.executable_pages = active_hhdm_audit
                .executable_pages
                .checked_add(1)
                .ok_or("Buddy test-zone HHDM executable-page counter overflowed")?;
        }
        if permissions.is_writable() && permissions.is_executable() {
            active_hhdm_audit.writable_executable_pages = active_hhdm_audit
                .writable_executable_pages
                .checked_add(1)
                .ok_or("Buddy test-zone HHDM W+X-page counter overflowed")?;
        }

        if !permissions.is_writable() {
            return Err("Buddy test-zone active HHDM mapping is not writable");
        }
        if permissions.is_user_accessible() {
            return Err("Buddy test-zone active HHDM mapping is user-accessible");
        }

        zone_offset = zone_offset
            .checked_add(PAGE_BYTES)
            .ok_or("Buddy test-zone HHDM audit offset overflowed")?;
    }

    Ok((physical_base, zone_base, active_hhdm_audit))
}

/// Only for untouched prefixes or scrubbed tables proven unreachable.
/// Do not start a batch if the backend lacks release metadata. A rejection
/// returns the token to its original slot before the caller stops boot.
fn release_apic_frames<B: crate::memory::PhysicalFrameBackend>(
    backend: &mut B,
    frames: &mut [Option<B::FrameToken>],
) -> Result<usize, &'static str> {
    let mut provider = KernelFrameProvider::new(backend);
    if !provider.has_release_capacity(frames) {
        return Err("insufficient release capacity for the offline APIC workspace");
    }
    match provider.free_frame_workspace(frames) {
        Ok(released) if released == frames.len() && frames.iter().all(Option::is_none) => {
            Ok(released)
        }
        Ok(_) => Err("offline APIC frame release count or empty-slot audit failed"),
        Err(failure) => {
            let (index, rejected) = failure.into_parts();
            // free_frame_workspace obtains this index by enumerating this slice.
            frames[index] = Some(rejected.into_frame());
            Err("Buddy rejected an offline APIC frame during release")
        }
    }
}

/// Run a real Buddy-backed detached page-table lifecycle experiment.
///
/// The backing zone is a dedicated, kernel-reserved physical subrange. It is
/// excluded from the normal PMM by the existing KernelImage reservation and
/// is claimed by a separate one-shot owner. The active HHDM is retained as the
/// sole access path used by this experiment; the original kernel-image alias
/// is not dereferenced while Buddy tokens own the pages.
// inline(never): inlining this experiment into the orchestrator merged
// both frames and pushed the unified profile below the 32 KiB
// bootstrap-stack headroom gate; separate frames reuse less stack.
#[inline(never)]
pub fn run(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    reservations: &dyn MemoryReservationSource,
    levels: u8,
    physical_address_bits: u8,
    apic_mmio_candidate: Option<&ApicMmioCandidate>,
    active_page_table_frame_storage: &mut [PageTableFrameRecord],
    stack_start: u64,
    stack_end: u64,
    mut stack_checkpoint: impl FnMut(&'static str, u64, u64),
) -> Result<BuddyPageTableExperimentReport, &'static str> {
    if levels != 4 && levels != 5 {
        return Err("Buddy page-table experiment requires four- or five-level paging");
    }
    if direct_map.frame_size().bytes() != PAGE_BYTES {
        return Err("Buddy page-table experiment requires 4 KiB frames");
    }
    // Compare these checkpoints against buddy_run_entry and one another. The
    // same audit/report frame is present at every checkpoint, so phase deltas
    // localize additional stack writes without treating reporter overhead as
    // application stack reduction.
    stack_checkpoint("buddy_run_entry", stack_start, stack_end);

    // SAFETY: Only the raw address is obtained here; no reference to the
    // mutable static is created.
    let virtual_base = unsafe { core::ptr::addr_of!(BUDDY_PAGE_TABLE_TEST_MEMORY.0) as u64 };
    let (physical_base, zone_base, active_hhdm_audit) =
        verify_backing_and_hhdm_mappings(active, direct_map, virtual_base)?;
    stack_checkpoint("buddy_backing_hhdm_verified", stack_start, stack_end);
    verify_kernel_image_reservation(reservations, zone_base, ZONE_BYTES)?;
    stack_checkpoint("buddy_reservation_verified", stack_start, stack_end);
    let zone_offset = zone_base
        .checked_sub(physical_base)
        .ok_or("Buddy test-zone physical base precedes its backing buffer")?;
    let kernel_zone_virtual_base = virtual_base
        .checked_add(zone_offset)
        .ok_or("Buddy test-zone kernel virtual address overflowed")?;
    let hhdm_virtual_base = direct_map
        .offset()
        .checked_add(zone_base)
        .ok_or("Buddy test-zone HHDM virtual address overflowed")?;
    // SAFETY: this one-shot boot audit is executed by the bootstrap CPU before
    // secondary CPUs or concurrent page-table mutators exist. The static
    // workspace is exclusively borrowed for the duration of this call.
    let physical_alias_records = unsafe {
        core::slice::from_raw_parts_mut(
            core::ptr::addr_of_mut!(BUDDY_PHYSICAL_ALIAS_STORAGE.0).cast::<PageTableLeafRecord>(),
            MAX_PHYSICAL_ALIAS_RECORDS,
        )
    };
    let physical_alias_audit = audit_physical_aliases(
        active,
        direct_map,
        zone_base,
        kernel_zone_virtual_base,
        hhdm_virtual_base,
        physical_alias_records,
    )?;
    stack_checkpoint("buddy_alias_audit_complete", stack_start, stack_end);
    let nx_preflight = preflight_hhdm_nx_transition(active, active_hhdm_audit)?;

    stack_checkpoint("buddy_nx_preflight_complete", stack_start, stack_end);
    #[cfg(feature = "qemu-hhdm-nx-rollback-test")]
    let nx_rollback_test_verified = match commit_hhdm_nx_transition(
        active,
        direct_map,
        zone_base,
        kernel_zone_virtual_base,
        hhdm_virtual_base,
        physical_alias_records,
        physical_alias_audit,
        Some(HHDM_NX_ROLLBACK_TEST_FAULT_AFTER_INVALIDATIONS),
        stack_start,
        stack_end,
        &mut stack_checkpoint,
    ) {
        Err(error) if error == HHDM_NX_ROLLBACK_TEST_RECOVERED => true,
        Err(error) => return Err(error),
        Ok(_) => return Err("HHDM NX rollback fault injection did not trigger"),
    };

    #[cfg(not(feature = "qemu-hhdm-nx-rollback-test"))]
    let nx_rollback_test_verified = false;

    if nx_rollback_test_verified {
        stack_checkpoint("buddy_nx_rollback_verified", stack_start, stack_end);
    }

    // After the forced rollback has been verified, execute the ordinary
    // successful transaction again. The test profile therefore ends with the
    // same protected RW/NX state as every normal boot profile.
    let nx_transition = commit_hhdm_nx_transition(
        active,
        direct_map,
        zone_base,
        kernel_zone_virtual_base,
        hhdm_virtual_base,
        physical_alias_records,
        physical_alias_audit,
        None,
        stack_start,
        stack_end,
        &mut stack_checkpoint,
    )?;
    stack_checkpoint("buddy_nx_transition_complete", stack_start, stack_end);

    let frame_size =
        FrameSize::new(PAGE_BYTES).map_err(|_| "invalid Buddy experiment frame size")?;
    let source = DedicatedBuddyRegion {
        region: MemoryRegion {
            base: zone_base,
            length: ZONE_BYTES,
            kind: MemoryRegionKind::Usable,
        },
    };

    // SAFETY: this source describes only the aligned 16-frame subrange proven
    // above to be covered by KernelImage reservations. The normal PMM was
    // initialized with that reservation ledger and cannot issue these frames.
    // The dedicated owner is one-shot and no other allocator owns this range.
    let domain = unsafe {
        PhysicalMemoryDomain::claim_exclusive(&BUDDY_PAGE_TABLE_TEST_DOMAIN_OWNER, source)
    }
    .map_err(|_| "could not claim the dedicated Buddy experiment domain")?;
    stack_checkpoint("buddy_domain_claimed", stack_start, stack_end);

    let mut pmm_reuse = [0u64; 1];
    let pmm = PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse)
        .map_err(|_| "could not initialize the dedicated Buddy experiment PMM")?;
    // SAFETY: the PMM is quiescent and manages only the reserved test pool.
    // No competing allocator or CPU/device client accesses this subdomain.
    // The validated active HHDM is retained as the controlled access path for
    // the receiving Buddy backend; the kernel-image alias is not dereferenced.
    let handoff =
        unsafe { pmm.into_handoff_domain() }.map_err(|failure| failure.reason().as_str())?;
    stack_checkpoint("buddy_pmm_handoff_complete", stack_start, stack_end);

    let classes = MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2));
    let mut plans = [MemoryZonePlan::EMPTY; 1];
    let plan_count = handoff
        .plan_zones(4, classes, &mut plans)
        .map_err(|_| "could not plan the dedicated Buddy experiment zone")?;
    if plan_count != 1
        || plans[0].base_address() != zone_base
        || plans[0].frame_count() != ZONE_FRAME_COUNT
        || plans[0].order() != 4
    {
        return Err("dedicated Buddy experiment did not produce the expected single 16-frame zone");
    }

    let mut claim_words = [AtomicUsize::new(0)];
    let claims = handoff
        .claim_zone_plans(4, classes, &plans[..plan_count], &mut claim_words)
        .map_err(|_| "could not acquire the exclusive Buddy experiment zone claim")?;
    let claim = claims
        .claim(0)
        .map_err(|_| "could not claim the dedicated Buddy experiment zone")?;
    let mut free_blocks = [BuddyFreeBlockSlot::EMPTY; BUDDY_FREE_BLOCK_SLOTS];
    let mut allocation_bitmap = [0u64; 1];
    let zone = claim
        .into_buddy_allocator(&mut free_blocks, &mut allocation_bitmap)
        .map_err(|_| "could not construct the claimed Buddy experiment allocator")?;
    let mut zones = [zone];
    let mut manager = ClaimedBuddyZoneManager::new(&mut zones)
        .map_err(|_| "could not construct the claimed Buddy experiment manager")?;

    let initial = manager
        .audit()
        .map_err(|_| "initial Buddy experiment metadata audit failed")?;
    if initial.total_frames() != ZONE_FRAME_COUNT
        || initial.free_frames() != ZONE_FRAME_COUNT
        || initial.allocated_frames() != 0
        || !initial.is_quiescent()
    {
        return Err("initial Buddy experiment accounting is not quiescent");
    }
    stack_checkpoint("buddy_allocator_initialized", stack_start, stack_end);

    let table_frame_count = levels as usize;
    let mut table_frames: [Option<_>; MAX_TABLE_FRAMES] = core::array::from_fn(|_| None);
    for slot in table_frames[..table_frame_count].iter_mut() {
        *slot = manager
            .allocate_frame(None)
            .map_err(|_| "Buddy failed to allocate a page-table frame")?;
        if slot.is_none() {
            return Err("Buddy experiment zone exhausted while allocating page-table frames");
        }
    }
    let mut backing_frame = manager
        .allocate_frame(None)
        .map_err(|_| "Buddy failed to allocate the mapped backing frame")?
        .ok_or("Buddy experiment zone exhausted while allocating the backing frame")?;
    stack_checkpoint("buddy_table_frames_allocated", stack_start, stack_end);

    {
        let provider = KernelFrameProvider::new(&mut manager);
        for slot in table_frames[..table_frame_count].iter_mut() {
            let frame = slot
                .as_mut()
                .ok_or("Buddy page-table token disappeared before zeroing")?;
            // SAFETY: the token belongs to this exact manager, and the complete
            // frame's active HHDM mapping was verified writable, supervisor-only
            // and non-executable by the C1.3.3 transaction. The candidate's
            // RW/NX HHDM policy for allocatable regions is audited separately.
            unsafe { provider.zero_frame(direct_map, frame) }
                .map_err(|_| "could not zero a Buddy page-table frame through HHDM")?;
        }
        // SAFETY: the backing token belongs to this exact manager and its active
        // HHDM mapping was verified writable, supervisor-only and non-executable
        // by the C1.3.3 transaction. The candidate's allocatable HHDM is audited
        // separately for RW/NX.
        unsafe { provider.zero_frame(direct_map, &mut backing_frame) }
            .map_err(|_| "could not zero the Buddy mapping backing frame through HHDM")?;
    }
    stack_checkpoint("buddy_table_frames_zeroed", stack_start, stack_end);

    let mut table_frame_activity = [false; MAX_TABLE_FRAMES];
    // SAFETY: all workspace tokens were issued by the same live manager, each
    // is one 4 KiB frame, and the active HHDM mapping for every page was audited
    // for writable, supervisor-only, non-executable access. The detached
    // candidate's allocatable HHDM is separately audited for RW/NX; this
    // reserved test pool is not part of that allocatable inventory.
    let mut page_table = unsafe {
        DetachedPageTable::new(
            direct_map,
            &mut table_frames[..table_frame_count],
            &mut table_frame_activity[..table_frame_count],
            levels,
            physical_address_bits,
        )
    }
    .map_err(|_| "Buddy-backed detached page-table construction failed")?;
    stack_checkpoint("buddy_detached_table_constructed", stack_start, stack_end);

    let virtual_address = VirtualAddress::new(TEST_MAPPING_VIRTUAL_ADDRESS);
    let page_size =
        PageSize::new(PAGE_BYTES).map_err(|_| "invalid Buddy test mapping page size")?;
    let permissions = PagePermissions::new(true, true, false)
        .map_err(|_| "invalid Buddy test mapping permissions")?;
    let mapping = PageMapping::new(
        virtual_address,
        PhysicalAddress::new(backing_frame.start_address()),
        page_size,
        permissions,
    )
    .map_err(|_| "Buddy test mapping descriptor is invalid")?;

    page_table
        .map_4k(mapping, &backing_frame)
        .map_err(|_| "Buddy-backed detached page-table mapping failed")?;
    let translation = page_table
        .translate(virtual_address)
        .map_err(|_| "Buddy-backed detached page-table walk failed")?
        .ok_or("Buddy-backed detached mapping was not found by the page-table walker")?;
    if translation.physical_address().value() != backing_frame.start_address()
        || !translation.is_writable()
        || translation.is_executable()
        || translation.is_user_accessible()
    {
        return Err("Buddy-backed detached mapping identity or permissions are incorrect");
    }
    stack_checkpoint("buddy_mapping_verified", stack_start, stack_end);

    let removed = page_table
        .unmap_4k(virtual_address)
        .map_err(|_| "Buddy-backed detached page-table unmap failed")?
        .ok_or("Buddy-backed detached mapping disappeared before unmap")?;
    if removed.physical_address().value() != backing_frame.start_address()
        || page_table
            .translate(virtual_address)
            .map_err(|_| "post-unmap Buddy page-table walk failed")?
            .is_some()
    {
        return Err("Buddy-backed detached unmap did not remove the mapping cleanly");
    }
    page_table
        .validate_empty_workspace()
        .map_err(|_| "Buddy-backed detached page-table workspace is not empty after unmap")?;
    stack_checkpoint("buddy_mapping_unmapped", stack_start, stack_end);
    // Refresh the active table-frame inventory after the HHDM NX transition,
    // then re-capture PAT and every APIC-page alias immediately before mapping.
    let apic_mmio_candidate = apic_mmio_candidate
        .copied()
        .ok_or("QEMU APIC MMIO test requires an enabled xAPIC candidate")?;
    let active_table_frame_count = active
        .inventory_table_frames(active_page_table_frame_storage)
        .map_err(|_| "fresh active page-table frame inventory failed before APIC mapping")?;
    if active_table_frame_count == 0 {
        return Err("fresh active page-table frame inventory was empty before APIC mapping");
    }
    let refreshed_active_page_table_frames =
        &active_page_table_frame_storage[..active_table_frame_count];
    let apic_mmio_report = apic_mapping::refresh_and_exercise_detached_mapping(
        &mut page_table,
        apic_mmio_candidate,
        active,
        refreshed_active_page_table_frames,
        VirtualAddress::new(TEST_MAPPING_VIRTUAL_ADDRESS),
    )
    .map_err(|error| error.as_str())?;
    if !apic_mmio_report.duplicate_rejection_rollback_verified()
        || !apic_mmio_report.detached_root_verified()
        || apic_mmio_report.tlb_invalidations() != 0
        || !apic_mmio_report.fresh_alias_audit_verified()
        || apic_mmio_report.pages_mapped_and_unmapped() == 0
    {
        return Err("APIC detached MMIO mapping report failed its safety contract");
    }
    super::debugcon::write_str("[DEBUG] ZYROS_APIC_MMIO_DETACHED_MAPPING_PASSED\r\n");
    stack_checkpoint("buddy_mmio_mapping_unmapped", stack_start, stack_end);

    // SAFETY: the detached root was never loaded into CR3, all mappings and
    // intermediate branches were removed, and no external code retains its
    // table-frame addresses. Tokens are returned only to their issuing manager.
    let table_workspace = unsafe { page_table.into_empty_frame_workspace() }
        .map_err(|_| "could not transfer the empty Buddy page-table workspace")?;

    let released_table_frames = {
        let mut provider = KernelFrameProvider::new(&mut manager);
        let released = provider
            .free_frame_workspace(table_workspace)
            .map_err(|_| "Buddy rejected a detached page-table workspace token")?;
        provider
            .free_frame(backing_frame)
            .map_err(|_| "Buddy rejected the mapped backing-frame token")?;
        released
    };
    stack_checkpoint("buddy_workspace_released", stack_start, stack_end);

    // CI #307 identified ten executable HHDM aliases, with the first active
    // root alias using a 4 KiB leaf. Inventory every physical alias of every
    // active table frame before designing the NX transaction. This report is
    // strictly read-only and does not authorize active PTE publication.
    report_active_table_alias_topology(
        active,
        direct_map,
        refreshed_active_page_table_frames,
        physical_alias_records,
    )?;
    stack_checkpoint(
        "buddy_active_table_alias_topology_complete",
        stack_start,
        stack_end,
    );

    // The complete inventory proved one exact 4 KiB HHDM alias per active
    // table frame. Harden only those leaf PTEs to RW/Supervisor/NX before the
    // active APIC planner is allowed to inspect or allocate its transaction.
    #[cfg(feature = "qemu-hhdm-nx-rollback-test")]
    let active_table_nx_rollback_test_verified = match commit_active_table_hhdm_nx_transition(
        active,
        direct_map,
        refreshed_active_page_table_frames,
        physical_alias_records,
        Some(ACTIVE_TABLE_NX_ROLLBACK_TEST_FAULT_AFTER_INVALIDATIONS),
        stack_start,
        stack_end,
        &mut stack_checkpoint,
    ) {
        Err(error) if error == ACTIVE_TABLE_NX_ROLLBACK_TEST_RECOVERED => true,
        Err(_) => return Err(ACTIVE_TABLE_NX_ROLLBACK_TEST_FAILED),
        Ok(_) => return Err("active-table NX rollback fault injection did not trigger"),
    };

    #[cfg(feature = "qemu-hhdm-nx-rollback-test")]
    if active_table_nx_rollback_test_verified {
        crate::arch::x86_64::serial::write_str("[APIC-ACTIVE-TABLE-NX-ROLLBACK-TEST] frames=");
        crate::arch::x86_64::serial::write_dec_u64(refreshed_active_page_table_frames.len() as u64);
        crate::arch::x86_64::serial::write_str(" published_ptes=");
        crate::arch::x86_64::serial::write_dec_u64(refreshed_active_page_table_frames.len() as u64);
        crate::arch::x86_64::serial::write_str(" injected_after_tlb_invalidations=");
        crate::arch::x86_64::serial::write_dec_u64(
            ACTIVE_TABLE_NX_ROLLBACK_TEST_FAULT_AFTER_INVALIDATIONS as u64,
        );
        crate::arch::x86_64::serial::write_str(" restored_ptes=");
        crate::arch::x86_64::serial::write_dec_u64(refreshed_active_page_table_frames.len() as u64);
        crate::arch::x86_64::serial::write_str(" rollback_tlb_invalidations=");
        crate::arch::x86_64::serial::write_dec_u64(refreshed_active_page_table_frames.len() as u64);
        crate::arch::x86_64::serial::write_str(
            " alias_audit_restored=1 cross_frame_duplicate_pte_slots=0 status=verified\r\n",
        );
        crate::arch::x86_64::debugcon::write_str(
            "[DEBUG] ZYROS_ACTIVE_TABLE_HHDM_NX_ROLLBACK_TEST_PASSED\r\n",
        );
        stack_checkpoint(
            "buddy_active_table_nx_rollback_verified",
            stack_start,
            stack_end,
        );
    }

    let active_table_nx_transition = commit_active_table_hhdm_nx_transition(
        active,
        direct_map,
        refreshed_active_page_table_frames,
        physical_alias_records,
        None,
        stack_start,
        stack_end,
        &mut stack_checkpoint,
    )?;
    crate::arch::x86_64::serial::write_str("[APIC-ACTIVE-TABLE-HHDM-NX] frames=");
    crate::arch::x86_64::serial::write_dec_u64(active_table_nx_transition.frames as u64);
    crate::arch::x86_64::serial::write_str(" ptes_updated=");
    crate::arch::x86_64::serial::write_dec_u64(active_table_nx_transition.ptes_updated as u64);
    crate::arch::x86_64::serial::write_str(" tlb_invalidations=");
    crate::arch::x86_64::serial::write_dec_u64(active_table_nx_transition.tlb_invalidations as u64);
    crate::arch::x86_64::serial::write_str(" pte_cas_retries=");
    crate::arch::x86_64::serial::write_dec_u64(active_table_nx_transition.pte_cas_retries as u64);
    crate::arch::x86_64::serial::write_str(" executable_aliases_before=");
    crate::arch::x86_64::serial::write_dec_u64(active_table_nx_transition.frames as u64);
    crate::arch::x86_64::serial::write_str(
        " executable_aliases_after=0 cross_frame_duplicate_pte_slots=0 mutation=NX-only status=committed\r\n",
    );
    crate::arch::x86_64::debugcon::write_str(
        "[DEBUG] ZYROS_ACTIVE_TABLE_HHDM_NX_COMMIT_PASSED\r\n",
    );
    stack_checkpoint(
        "buddy_active_table_nx_transition_complete",
        stack_start,
        stack_end,
    );

    // Gate A.2.2.1 / A.2.2.2-02a: prepare the active APIC transaction without
    // publishing any active-root PTE. The HHDM-only NX prerequisite above is
    // complete; this plan proves the live path, PAT/alias policy, exact
    // missing-table count and local INVLPG strategy before offline A.2.2.2-02b.
    let active_transaction_plan = match active_apic_transaction::prepare_active_transaction_plan(
        apic_mmio_candidate,
        active,
        direct_map,
        active_page_table_frame_storage,
    ) {
        Ok(plan) => plan,
        Err(error) => {
            if let Some((count, physical, virtual_address, leaf_bytes)) =
                error.active_table_hhdm_executable_details()
            {
                crate::arch::x86_64::serial::write_str(
                    "[APIC-ACTIVE-TXN-BLOCKER] reason=active_table_hhdm_executable count=",
                );
                crate::arch::x86_64::serial::write_dec_u64(count as u64);
                crate::arch::x86_64::serial::write_str(" first_physical=");
                crate::arch::x86_64::serial::write_hex_u64(physical);
                crate::arch::x86_64::serial::write_str(" first_hhdm_virtual=");
                crate::arch::x86_64::serial::write_hex_u64(virtual_address);
                crate::arch::x86_64::serial::write_str(" first_leaf_bytes=");
                crate::arch::x86_64::serial::write_dec_u64(leaf_bytes);
                crate::arch::x86_64::serial::write_str(
                    " policy=fail_closed apic_pte_writes=0 apic_tlb_invalidations=0\r\n",
                );
            }
            return Err(error.as_str());
        }
    };
    stack_checkpoint("buddy_apic_active_plan_prepared", stack_start, stack_end);

    let required_active_table_frames = active_transaction_plan.required_table_frames() as usize;
    if required_active_table_frames > MAX_ACTIVE_TRANSACTION_TABLE_FRAMES {
        return Err("active APIC transaction plan exceeds the bounded table-frame workspace");
    }
    // The previous detached experiment must have returned every token before
    // the retained APIC transaction claims its exact, bounded frame budget.
    let apic_baseline = manager
        .audit()
        .map_err(|_| "pre-allocation APIC Buddy accounting audit failed")?;
    if apic_baseline.zone_count() != 1
        || apic_baseline.total_frames() != ZONE_FRAME_COUNT
        || apic_baseline.free_frames() != ZONE_FRAME_COUNT
        || !apic_baseline.is_quiescent()
        || apic_baseline.largest_free_order() != Some(4)
        || required_active_table_frames == 0
        || required_active_table_frames as u64 >= apic_baseline.free_frames()
    {
        return Err("APIC retained-frame budget requires a quiescent Buddy zone with headroom");
    }
    let mut active_transaction_frames: [Option<_>; MAX_ACTIVE_TRANSACTION_TABLE_FRAMES] =
        core::array::from_fn(|_| None);
    // 02c-0d: simulate exhaustion at each possible prefix, then perform
    // one unrestricted allocation. All real requests use the same manager
    // and the same slots. No table bytes have been touched at this point.
    let mut abort_probes = 0u8;
    let mut abort_releases = 0u8;
    let slots = &mut active_transaction_frames[..required_active_table_frames];
    for limit in 0..=slots.len() {
        let mut backend_error = false;
        let mut acquired = 0usize;
        for (index, slot) in slots.iter_mut().enumerate() {
            let request = if index == limit {
                Ok(None)
            } else {
                manager.allocate_frame(None)
            };
            match request {
                Ok(Some(frame)) => {
                    *slot = Some(frame);
                    acquired += 1;
                }
                Ok(None) => break,
                Err(_) => {
                    backend_error = true;
                    break;
                }
            }
        }
        if acquired == slots.len() {
            break;
        }

        let partial = manager
            .audit()
            .map_err(|_| "APIC partial allocation failed the Buddy metadata audit")?;
        if partial.allocated_frames() != acquired as u64
            || partial.allocated_blocks() != acquired as u64
            || partial.free_frames() != apic_baseline.free_frames() - acquired as u64
            || slots[..acquired].iter().any(Option::is_none)
            || slots[acquired..].iter().any(Option::is_some)
        {
            return Err("APIC allocation prefix does not match live Buddy ownership");
        }
        let released = release_apic_frames(&mut manager, &mut slots[..acquired])?;
        let restored = manager
            .audit()
            .map_err(|_| "APIC prefix rollback failed the Buddy metadata audit")?;
        if restored != apic_baseline || slots.iter().any(Option::is_some) {
            return Err("APIC prefix rollback did not restore the original Buddy zone");
        }
        // A genuine error or premature exhaustion is fatal even after a
        // successful rollback. Only the planned cutoff counts as a probe.
        if backend_error {
            return Err("Buddy allocation failed during APIC table preparation");
        }
        if acquired != limit {
            return Err("Buddy exhausted before the planned APIC allocation cutoff");
        }
        abort_probes += 1;
        abort_releases += released as u8;
    }
    if abort_probes as usize != slots.len() || slots.iter().any(Option::is_none) {
        return Err("APIC allocation did not complete every abort probe and final request");
    }
    stack_checkpoint(
        "buddy_apic_active_plan_frames_allocated",
        stack_start,
        stack_end,
    );

    {
        let provider = KernelFrameProvider::new(&mut manager);
        for slot in active_transaction_frames[..required_active_table_frames].iter_mut() {
            let frame = slot
                .as_mut()
                .ok_or("active APIC transaction table-frame token disappeared")?;
            let hhdm_virtual = direct_map
                .offset()
                .checked_add(frame.start_address())
                .ok_or("active APIC table-frame HHDM address overflowed")?;
            let translation = active
                .translate(VirtualAddress::new(hhdm_virtual))
                .map_err(|_| "active APIC table-frame HHDM translation failed")?
                .ok_or("active APIC table-frame HHDM translation is absent")?;
            let permissions = translation.permissions();
            if translation.physical_address().value() != frame.start_address()
                || !permissions.is_writable()
                || permissions.is_user_accessible()
                || permissions.is_executable()
            {
                return Err("active APIC table-frame HHDM alias is not exact RW/Supervisor/NX");
            }
            // SAFETY: the token is owned by this exact manager; the active
            // HHDM translation was checked for identity, RW, Supervisor and NX.
            unsafe { provider.zero_frame(direct_map, frame) }
                .map_err(|_| "could not zero an active APIC table frame through HHDM")?;
        }
    }
    stack_checkpoint(
        "buddy_apic_active_plan_frames_zeroed",
        stack_start,
        stack_end,
    );

    // Gate A.2.2.2-02b: rebuild the read-only plan after allocation, then
    // construct and audit only the missing suffix in these still-owned frames.
    // The active root's first missing parent remains zero throughout.
    let offline_subtree_result = active_apic_transaction::build_offline_apic_subtree(
        apic_mmio_candidate,
        active,
        direct_map,
        active_page_table_frame_storage,
        active_transaction_plan,
        &mut active_transaction_frames[..required_active_table_frames],
    );
    stack_checkpoint(
        "buddy_apic_offline_subtree_build_attempted",
        stack_start,
        stack_end,
    );

    // Hand the guard to a one-shot transaction. Only a checked abort
    // can return its slots. Failed construction needs its own reachability
    // check before attempting to clear partially written private tables.
    #[cfg(feature = "qemu-lapic-version-test")]
    let mut lapic_version = None;
    #[cfg(feature = "qemu-lapic-isr-test")]
    let mut lapic_isr = None;
    #[cfg(feature = "qemu-lapic-isr-test")]
    let mut lapic_timer = None;
    #[cfg(feature = "qemu-ioapic-discovery-test")]
    let mut ioapic_sample = None;
    let (
        offline_outcome,
        frames_for_cleanup,
        retained_frame_tokens_verified,
        retained_buddy_allocated_frames,
        retained_buddy_free_frames,
    ) = match offline_subtree_result {
        Ok(retained) => {
            use crate::arch::x86_64::serial;

            let report = retained.report();
            let tokens_verified = retained.frame_tokens_complete();
            // Independently audit the issuing allocator while the guard still
            // holds the live tokens. A mismatch stops boot before reclamation.
            let live = manager
                .audit()
                .map_err(|_| "live APIC retained Buddy accounting audit failed")?;
            let expected_free = apic_baseline.free_frames() - required_active_table_frames as u64;
            if !tokens_verified
                || live.zone_count() != apic_baseline.zone_count()
                || live.total_frames() != apic_baseline.total_frames()
                || live.allocated_frames() != required_active_table_frames as u64
                || live.allocated_blocks() != required_active_table_frames as u64
                || live.free_frames() != expected_free
                || live.is_quiescent()
            {
                return Err("live APIC retained tokens do not reconcile with Buddy accounting");
            }

            // 02c-1a reuses the zone inventory while Buddy still owns every
            // frame. If reachability or permissions are uncertain, stop here
            // before clearing or recycling potentially live page tables.
            let aliases = audit_physical_aliases(
                active,
                direct_map,
                zone_base,
                kernel_zone_virtual_base,
                hhdm_virtual_base,
                physical_alias_records,
            )?;
            if aliases != nx_transition.post_alias_audit || aliases.executable_entries != 0 {
                return Err("retained APIC table zone alias audit changed");
            }
            let proof = active_apic_transaction::revalidate_retained_subtree(
                retained,
                &mut manager,
                ZONE_FRAME_COUNT,
                apic_mmio_candidate,
                active,
                direct_map,
                active_page_table_frame_storage,
                (zone_base, kernel_zone_virtual_base),
                || stack_checkpoint("buddy_apic_published", stack_start, stack_end),
            )
            .map_err(|error| error.as_str())?;
            #[cfg(feature = "qemu-lapic-version-test")]
            {
                lapic_version = proof.lapic_version;
            }
            #[cfg(feature = "qemu-lapic-isr-test")]
            {
                lapic_isr = proof.lapic_isr;
                lapic_timer = proof.lapic_timer;
            }
            #[cfg(feature = "qemu-ioapic-discovery-test")]
            {
                ioapic_sample = proof.ioapic_sample;
            }
            // Report the checked phases only after cancellation returns the slots.
            serial::write_str("[APIC-RETAINED-PREFLIGHT] frames=");
            serial::write_dec_u64(live.allocated_frames());
            serial::write_str(" entries_checked=");
            serial::write_dec_u64(proof.entries_checked as u64);
            serial::write_str(" tlb_plans=");
            serial::write_dec_u64(proof.pre_plans as u64);
            serial::write_str(" post_tlb_plans=");
            serial::write_dec_u64(proof.post_plans as u64);
            serial::write_str(" gap_rejected=");
            serial::write_dec_u64(proof.gap_rejected as u64);
            serial::write_str(" swap_rejected=");
            serial::write_dec_u64(proof.swap_rejected as u64);
            serial::write_str(" active_root_pte_writes=0 tlb_invalidations=0 status=passed\r\n");

            let outcome = match proof.cas_probe {
                Ok(probe) => {
                    serial::write_str("[APIC-PARENT-CAS-PROBE] parent_level=");
                    serial::write_dec_u64(report.parent_level() as u64);
                    serial::write_str(" parent_index=");
                    serial::write_dec_u64(report.parent_index() as u64);
                    serial::write_str(" parent_aliases=");
                    serial::write_dec_u64(proof.parent_aliases as u64);
                    serial::write_str(" parent_edges=");
                    serial::write_dec_u64(proof.parent_edges as u64);
                    serial::write_str(" conflicts_rejected=");
                    serial::write_dec_u64(probe.conflicts as u64);
                    serial::write_str(" held_tokens=");
                    serial::write_dec_u64(probe.held_tokens as u64);
                    serial::write_str(" blocked_returns=");
                    serial::write_dec_u64(probe.blocked_returns as u64);
                    serial::write_str(" recovery_blocks=");
                    serial::write_dec_u64(probe.recovery_blocks as u64);
                    serial::write_str(" linked_allocated=");
                    serial::write_dec_u64(probe.linked_allocated);
                    serial::write_str(" linked_free=");
                    serial::write_dec_u64(probe.linked_free);
                    serial::write_str(" linked_entries=");
                    serial::write_dec_u64(probe.linked_entries as u64);
                    serial::write_str(" atomic_leaves=");
                    serial::write_dec_u64(probe.atomic_leaves as u64);
                    serial::write_str(" simulated_accessed_retries=");
                    serial::write_dec_u64(probe.simulated_accessed_retries as u64);
                    serial::write_str(" detach_conflicts=");
                    serial::write_dec_u64(probe.detach_conflicts as u64);
                    serial::write_str(" local_unlinks=1");
                    serial::write_str(" local_installs=1 live_zero_cas=");
                    serial::write_dec_u64(proof.live_zero_cas as u64);
                    // A successful zero-to-zero RMW counts as one write.
                    serial::write_str(" active_root_pte_writes=");
                    serial::write_dec_u64(proof.live_zero_cas as u64);
                    serial::write_str(" active_publications=0");
                    // Counts span the retained experiment. The planner,
                    // ownership audit and cleanup have separate records.
                    serial::write_str(" pre_invlpg=");
                    serial::write_dec_u64(proof.pre_invlpg as u64);
                    serial::write_str(" linked_invlpg=");
                    serial::write_dec_u64(probe.linked_invlpg as u64);
                    serial::write_str(" detached_invlpg=");
                    serial::write_dec_u64(probe.detached_invlpg as u64);
                    serial::write_str(" window_unmapped=1 tlb_invalidations=");
                    serial::write_dec_u64(
                        (proof.pre_invlpg + probe.linked_invlpg + probe.detached_invlpg) as u64,
                    );
                    serial::write_str(" status=passed\r\n");
                    Ok(report)
                }
                Err(error) => Err(error.as_str()),
            };
            (
                outcome,
                proof.slots,
                tokens_verified,
                live.allocated_frames(),
                live.free_frames(),
            )
        }
        Err(error) => {
            let slots = &mut active_transaction_frames[..required_active_table_frames];
            active_apic_transaction::audit_reclaim_frames(
                active,
                direct_map,
                active_page_table_frame_storage,
                active_transaction_plan,
                slots,
            )
            .map_err(|failure| failure.as_str())?;
            (Err(error.as_str()), slots, false, 0, 0)
        }
    };

    // Check capacity before scrubbing. Verify every word while the tokens
    // remain exclusive, then release the batch through the 02b path.
    let mut zero_entries = 0usize;
    let active_plan_frames_cleared = {
        let provider = KernelFrameProvider::new(&mut manager);
        if !provider.has_release_capacity(frames_for_cleanup) {
            return Err("insufficient Buddy release capacity before APIC cleanup");
        }
        let mut cleared = 0usize;
        for slot in frames_for_cleanup.iter_mut() {
            let frame = slot
                .as_mut()
                .ok_or("active APIC offline table-frame token disappeared before cleanup")?;
            // SAFETY: the fresh inventory excluded all tokens from the active
            // hierarchy and confirmed their exact RW/Supervisor/NX mappings.
            unsafe { provider.zero_frame(direct_map, frame) }
                .map_err(|_| "could not clear an offline APIC table frame before release")?;
            // SAFETY: zero_frame closed its window. The same exclusive token
            // remains owned until the entire batch passes volatile readback.
            let view = unsafe { direct_map.view_frame(frame) }
                .map_err(|_| "could not inspect a cleared APIC table frame")?;
            for offset in (0..PAGE_BYTES as usize).step_by(core::mem::size_of::<u64>()) {
                let value = view
                    .read_u64(offset)
                    .map_err(|_| "could not read a cleared APIC table entry")?;
                if value != 0 {
                    return Err("APIC table frame was not zero before release");
                }
                zero_entries += 1;
            }
            cleared += 1;
        }
        cleared
    };
    stack_checkpoint(
        "buddy_apic_offline_subtree_frames_cleared",
        stack_start,
        stack_end,
    );

    let active_plan_frames_released = release_apic_frames(&mut manager, frames_for_cleanup)?;
    if active_plan_frames_released != required_active_table_frames
        || active_plan_frames_cleared != required_active_table_frames
    {
        return Err("offline APIC subtree cleanup did not clear and return every Buddy frame");
    }
    stack_checkpoint(
        "buddy_apic_active_plan_frames_released",
        stack_start,
        stack_end,
    );

    let final_accounting = manager
        .audit()
        .map_err(|_| "final Buddy experiment metadata audit failed")?;
    if released_table_frames != table_frame_count
        || final_accounting != apic_baseline
        || final_accounting.total_frames() != ZONE_FRAME_COUNT
        || final_accounting.free_frames() != ZONE_FRAME_COUNT
        || final_accounting.allocated_frames() != 0
        || !final_accounting.is_quiescent()
        || final_accounting.largest_free_order() != Some(4)
    {
        return Err("Buddy experiment did not restore the complete 16-frame zone");
    }
    let offline_subtree_report = offline_outcome?;
    if !retained_frame_tokens_verified {
        return Err("retained APIC subtree lost one or more Buddy frame tokens before cleanup");
    }
    {
        use crate::arch::x86_64::serial;

        serial::write_str("[APIC-RETAINED-ABORT] frames_cleared=");
        serial::write_dec_u64(active_plan_frames_cleared as u64);
        serial::write_str(" zero_entries=");
        serial::write_dec_u64(zero_entries as u64);
        serial::write_str(" frames_released=");
        serial::write_dec_u64(active_plan_frames_released as u64);
        serial::write_str(" free_frames=");
        serial::write_dec_u64(final_accounting.free_frames());
        serial::write_str(" conflict_rejected=1 atomic_parent_zero=1 bad_slots_rejected=2");
        serial::write_str(" active_root_pte_writes=0 tlb_invalidations=0");
        serial::write_str(" status=passed\r\n");
    }
    #[cfg(feature = "qemu-lapic-version-test")]
    {
        use super::{interrupts::apic_discovery::LocalApicVersion, serial};

        // Decode only after the unmap and Buddy audits. Even an invalid
        // device response must pass through the complete cleanup path.
        let raw = lapic_version.ok_or("missing Local APIC Version read")?;
        let version = LocalApicVersion::decode(raw).map_err(|_| "invalid Local APIC Version")?;
        serial::write_str("[APIC-LIVE-VERSION-RESULT] version=");
        serial::write_dec_u64(version.version() as u64);
        serial::write_str(" max_lvt=");
        serial::write_dec_u64(version.max_lvt_entry() as u64);
        serial::write_str(" eoi_suppression=");
        serial::write_dec_u64(version.eoi_broadcast_suppression_supported() as u64);
        serial::write_str(" status=passed\r\n");
    }
    #[cfg(feature = "qemu-lapic-isr-test")]
    {
        use super::{interrupts::active_apic_transaction::isr::InService, serial};

        // A nonempty ISR must never bypass the preceding frame release.
        match lapic_isr.ok_or("missing Local APIC ISR sample")? {
            InService::Idle => serial::write_str(
                "[APIC-LIVE-ISR-RESULT] banks=8 active=0 hardware_eoi=0 status=passed\r\n",
            ),
            InService::Single(vector) => {
                serial::write_str("[APIC-LIVE-ISR-REJECT] vector=");
                serial::write_dec_u64(vector as u64);
                serial::write_str("\r\n");
                return Err("unexpected Local APIC in-service vector");
            }
            InService::Multiple => return Err("multiple Local APIC in-service vectors"),
        }

        use super::interrupts::active_apic_transaction::timer::State;
        let divisor = match lapic_timer.ok_or("missing LAPIC timer sample")? {
            State::Idle(divisor) => divisor,
            State::UnexpectedLvt => return Err("unexpected LAPIC timer LVT"),
            State::Running => return Err("nonzero LAPIC timer count"),
            State::InvalidDivider => return Err("invalid LAPIC timer divider"),
            State::Pending => return Err("pending LAPIC request"),
        };
        serial::write_str("[APIC-LIVE-TIMER-RESULT] masked=1 initial=0 current=0 divisor=");
        serial::write_dec_u64(divisor as u64);
        serial::write_str(" pending=0 hardware_eoi=0 status=passed\r\n");
    }
    #[cfg(feature = "qemu-ioapic-discovery-test")]
    {
        use super::{
            interrupts::apic_discovery::{derive_io_apic_gsi_ranges, IoApicRegisterSnapshot},
            serial,
        };

        // No live mappings remain. Reuse the Gate A.1 version-specific
        // decoder and checked MADT reconciliation instead of trusting a
        // model-specific ID or treating the maximum as a count.
        let (id, version) = ioapic_sample.ok_or("IOAPIC selector verification failed")?;
        let snapshot = IoApicRegisterSnapshot::decode(id, version)
            .map_err(|_| "invalid IOAPIC ID or Version")?;
        let ranges = derive_io_apic_gsi_ranges(apic_mmio_candidate.registry(), &[snapshot])
            .map_err(|_| "IOAPIC identity or GSI mismatch")?;
        let range = ranges.get(0).ok_or("missing IOAPIC range")?;
        serial::write_str("[APIC-LIVE-IOAPIC-RESULT] id=");
        serial::write_dec_u64(snapshot.id() as u64);
        serial::write_str(" version=");
        serial::write_dec_u64(snapshot.version().version() as u64);
        serial::write_str(" entries=");
        serial::write_dec_u64(snapshot.version().redirection_entry_count() as u64);
        serial::write_str(" gsi_first=");
        serial::write_dec_u64(range.first() as u64);
        serial::write_str(" gsi_last=");
        serial::write_dec_u64(range.last_inclusive() as u64);
        serial::write_str(" status=passed\r\n");
        // A partial pass stops in the live owner and cannot reach release.
        #[cfg(feature = "qemu-ioapic-mask-test")]
        {
            serial::write_str("[APIC-LIVE-MASK-RESULT] verified=");
            serial::write_dec_u64(snapshot.version().redirection_entry_count() as u64);
            serial::write_str(" status=passed\r\n");
        }
    }
    stack_checkpoint("buddy_final_audit_complete", stack_start, stack_end);
    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    crate::boot::diagnostics::report_pmm_runtime_telemetry(
        &BUDDY_PAGE_TABLE_TEST_DOMAIN_OWNER,
        "buddy_page_table_validation",
    );
    #[cfg(feature = "qemu-runtime-memory-telemetry")]
    crate::boot::diagnostics::report_buddy_runtime_telemetry(&manager, "page_table_validation");

    Ok(BuddyPageTableExperimentReport {
        zone_base,
        zone_frames: ZONE_FRAME_COUNT,
        table_frames: table_frame_count as u64,
        backing_frame: mapping.physical_start().value(),
        mapping_virtual_address: virtual_address.value(),
        released_table_frames: released_table_frames as u64,
        final_free_frames: final_accounting.free_frames(),
        active_hhdm_pages_checked: active_hhdm_audit.pages_checked,
        active_hhdm_writable_pages: active_hhdm_audit.writable_pages,
        active_hhdm_user_accessible_pages: active_hhdm_audit.user_accessible_pages,
        active_hhdm_executable_pages: active_hhdm_audit.executable_pages,
        active_hhdm_writable_executable_pages: active_hhdm_audit.writable_executable_pages,
        active_hhdm_virtual_base: active_hhdm_audit.hhdm_virtual_base,
        active_hhdm_physical_base: active_hhdm_audit.physical_base,
        active_hhdm_leaf_entries: active_hhdm_audit.leaf_entries,
        active_hhdm_minimum_leaf_bytes: active_hhdm_audit.minimum_leaf_bytes,
        active_hhdm_maximum_leaf_bytes: active_hhdm_audit.maximum_leaf_bytes,
        nx_preflight_pages: nx_preflight.pages,
        nx_preflight_tlb_plans: nx_preflight.tlb_plans,
        nx_preflight_nxe_enabled: nx_preflight.nxe_enabled,
        nx_preflight_interrupts_disabled: nx_preflight.interrupts_disabled,
        physical_alias_entries: physical_alias_audit.entries,
        physical_alias_hhdm_pages: physical_alias_audit.hhdm_pages,
        physical_alias_kernel_image_pages: physical_alias_audit.kernel_image_pages,
        physical_alias_executable_entries: physical_alias_audit.executable_entries,
        physical_alias_writable_executable_entries: physical_alias_audit
            .writable_executable_entries,
        physical_alias_writable_table_pages: physical_alias_audit.writable_table_pages,
        nx_transition_pages_updated: nx_transition.pages_updated,
        nx_transition_tlb_invalidations: nx_transition.tlb_invalidations,
        nx_rollback_test_verified,
        nx_rollback_test_published_ptes: if nx_rollback_test_verified {
            ZONE_FRAME_COUNT
        } else {
            0
        },
        nx_rollback_test_fault_after_invalidations: if nx_rollback_test_verified {
            HHDM_NX_ROLLBACK_TEST_FAULT_AFTER_INVALIDATIONS
        } else {
            0
        },
        nx_rollback_test_restored_ptes: if nx_rollback_test_verified {
            ZONE_FRAME_COUNT
        } else {
            0
        },
        nx_rollback_test_tlb_invalidations: if nx_rollback_test_verified {
            ZONE_FRAME_COUNT
        } else {
            0
        },
        post_alias_entries: nx_transition.post_alias_audit.entries,
        post_alias_hhdm_pages: nx_transition.post_alias_audit.hhdm_pages,
        post_alias_kernel_image_pages: nx_transition.post_alias_audit.kernel_image_pages,
        post_alias_executable_entries: nx_transition.post_alias_audit.executable_entries,
        post_alias_writable_executable_entries: nx_transition
            .post_alias_audit
            .writable_executable_entries,
        post_alias_writable_table_pages: nx_transition.post_alias_audit.writable_table_pages,
        apic_mmio_pages_mapped_and_unmapped: apic_mmio_report.pages_mapped_and_unmapped(),
        apic_mmio_rollback_verified: apic_mmio_report.duplicate_rejection_rollback_verified(),
        apic_mmio_detached_root_verified: apic_mmio_report.detached_root_verified(),
        apic_mmio_tlb_invalidations: apic_mmio_report.tlb_invalidations(),
        apic_mmio_active_table_frame_count: apic_mmio_report.active_table_frame_count(),
        apic_mmio_alias_record_count: apic_mmio_report.alias_record_count(),
        apic_mmio_alias_storage_bytes: apic_mmio_report.alias_storage_bytes(),
        apic_mmio_pat_uc_index: apic_mmio_report.pat_uc_index(),
        apic_mmio_fresh_alias_audit_verified: apic_mmio_report.fresh_alias_audit_verified(),
        apic_active_transaction_plan: active_transaction_plan,
        apic_offline_subtree_report: offline_subtree_report,
        apic_active_plan_frames_zeroed: required_active_table_frames as u8,
        apic_active_plan_frames_cleared: active_plan_frames_cleared as u8,
        apic_active_plan_frames_released: active_plan_frames_released as u8,
        apic_retained_frame_tokens_verified: retained_frame_tokens_verified,
        apic_retained_buddy_allocated_frames: retained_buddy_allocated_frames,
        apic_retained_buddy_free_frames: retained_buddy_free_frames,
        apic_abort_probes: abort_probes,
        apic_abort_releases: abort_releases,
    })
}
