// SPDX-License-Identifier: MIT OR Apache-2.0
//! Active APIC mapping preparation and offline-subtree validation.
//!
//! Gate A.2.2.1 and A.2.2.2-02a prove the read-only prerequisites for the
//! active APIC mapping transaction. Gate A.2.2.2-02b builds and audits the
//! missing suffix only in Buddy-owned offline frames; it does not publish the
//! first missing parent entry in the active root:
//! a complete active-table inventory, writable supervisor HHDM aliases for
//! the existing table pages, an empty target/guard window, zero pre-existing
//! APIC physical aliases, a fresh exact-UC PAT token, the exact number of
//! missing intermediate tables, and local INVLPG plans for every target page
//! and both unmapped guard pages. Offline construction uses the same fresh
//! evidence but never writes an active-root PTE, executes no TLB instruction,
//! changes CR3, or dereferences an APIC/IOAPIC virtual address.
//! In the Buddy QEMU profiles a private probe precedes a separately
//! revalidated live mapping and bottom-up unmap. The terminal test image
//! keeps the publication intact for independent inspection via QMP.

// The first device read has a single uninterrupted, reclaiming image.
// Feature unification must never turn a control into a device test.
#[cfg(all(
    feature = "qemu-lapic-version-test",
    any(
        feature = "qemu-apic-publication-test",
        feature = "qemu-exception-test",
        feature = "qemu-ist-test",
        feature = "qemu-cr3-rollback-test",
        feature = "qemu-hhdm-nx-rollback-test",
        feature = "qemu-buddy-capacity-bitmap-test",
        feature = "qemu-buddy-capacity-free-blocks-test",
        feature = "qemu-buddy-capacity-prepared-descriptors-test",
        feature = "qemu-buddy-capacity-committed-descriptors-test",
    )
))]
compile_error!("the LAPIC version test requires an isolated QEMU image");

#[cfg(all(
    feature = "qemu-lapic-isr-test",
    feature = "qemu-ioapic-discovery-test"
))]
compile_error!("the LAPIC ISR test excludes IOAPIC access");

#[cfg(any(
    feature = "qemu-lapic-isr-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
pub(crate) mod isr;
#[cfg(all(
    feature = "qemu-lapic-restore-test",
    feature = "qemu-lapic-countdown-test"
))]
compile_error!("the masked countdown and LVTT restore controls require separate images");
#[cfg(feature = "qemu-lapic-countdown-test")]
mod masked_countdown;
#[cfg(all(
    any(
        feature = "qemu-lapic-calibration-test",
        feature = "qemu-lapic-prediction-test",
        feature = "qemu-lapic-expiry-test",
        feature = "qemu-lapic-delivery-prep-test",
        feature = "qemu-lapic-delivery-test",
        feature = "qemu-lapic-periodic-test",
        feature = "qemu-kernel-sched-test",
        feature = "qemu-kernel-sched-policy-test",
        feature = "qemu-user-preempt-test"
    ),
    any(
        feature = "qemu-lapic-countdown-test",
        feature = "qemu-lapic-restore-test"
    )
))]
compile_error!(
    "calibration, prediction, expiry, delivery prep, delivery, periodic, sched and sched-policy must be isolated from timer controls"
);
#[cfg(any(
    all(
        feature = "qemu-lapic-calibration-test",
        feature = "qemu-lapic-prediction-test"
    ),
    all(
        feature = "qemu-lapic-calibration-test",
        feature = "qemu-lapic-expiry-test"
    ),
    all(
        feature = "qemu-lapic-prediction-test",
        feature = "qemu-lapic-expiry-test"
    ),
    all(
        feature = "qemu-lapic-calibration-test",
        feature = "qemu-lapic-delivery-prep-test"
    ),
    all(
        feature = "qemu-lapic-prediction-test",
        feature = "qemu-lapic-delivery-prep-test"
    ),
    all(
        feature = "qemu-lapic-expiry-test",
        feature = "qemu-lapic-delivery-prep-test"
    ),
    all(
        feature = "qemu-lapic-calibration-test",
        feature = "qemu-lapic-delivery-test"
    ),
    all(
        feature = "qemu-lapic-prediction-test",
        feature = "qemu-lapic-delivery-test"
    ),
    all(
        feature = "qemu-lapic-expiry-test",
        feature = "qemu-lapic-delivery-test"
    ),
    all(
        feature = "qemu-lapic-delivery-prep-test",
        feature = "qemu-lapic-delivery-test"
    ),
    all(
        feature = "qemu-lapic-calibration-test",
        feature = "qemu-lapic-periodic-test"
    ),
    all(
        feature = "qemu-lapic-prediction-test",
        feature = "qemu-lapic-periodic-test"
    ),
    all(
        feature = "qemu-lapic-expiry-test",
        feature = "qemu-lapic-periodic-test"
    ),
    all(
        feature = "qemu-lapic-delivery-prep-test",
        feature = "qemu-lapic-periodic-test"
    ),
    all(
        feature = "qemu-lapic-delivery-test",
        feature = "qemu-lapic-periodic-test"
    ),
    all(
        feature = "qemu-kernel-sched-test",
        any(
            feature = "qemu-lapic-calibration-test",
            feature = "qemu-lapic-prediction-test",
            feature = "qemu-lapic-expiry-test",
            feature = "qemu-lapic-delivery-prep-test",
            feature = "qemu-lapic-delivery-test",
            feature = "qemu-lapic-periodic-test",
            feature = "qemu-kernel-heap-test",
            feature = "qemu-kernel-threads-test",
            feature = "qemu-kernel-sched-policy-test",
            feature = "qemu-user-preempt-test"
        )
    ),
    all(
        feature = "qemu-kernel-sched-policy-test",
        not(feature = "qemu-unified-sched-test"),
        any(
            feature = "qemu-lapic-calibration-test",
            feature = "qemu-lapic-prediction-test",
            feature = "qemu-lapic-expiry-test",
            feature = "qemu-lapic-delivery-prep-test",
            feature = "qemu-lapic-delivery-test",
            feature = "qemu-lapic-periodic-test",
            feature = "qemu-kernel-heap-test",
            feature = "qemu-kernel-threads-test",
            feature = "qemu-user-preempt-test"
        )
    )
))]
compile_error!(
    "calibration, prediction, expiry, delivery prep, delivery, periodic, sched and sched-policy controls require separate images"
);
#[cfg(any(
    feature = "qemu-lapic-calibration-test",
    feature = "qemu-lapic-prediction-test",
    feature = "qemu-lapic-expiry-test",
    feature = "qemu-lapic-delivery-prep-test",
    feature = "qemu-lapic-delivery-test",
    feature = "qemu-lapic-periodic-test",
    feature = "qemu-kernel-sched-test",
    feature = "qemu-kernel-sched-policy-test",
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
pub(crate) mod calibration;
#[cfg(feature = "qemu-lapic-delivery-test")]
pub(super) mod delivery;
#[cfg(any(
    feature = "qemu-lapic-delivery-prep-test",
    feature = "qemu-lapic-delivery-test",
    feature = "qemu-lapic-periodic-test",
    feature = "qemu-kernel-sched-test",
    feature = "qemu-kernel-sched-policy-test",
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
pub(crate) mod delivery_prep;
#[cfg(feature = "qemu-lapic-expiry-test")]
mod expiry;
#[cfg(feature = "qemu-lapic-restore-test")]
mod masked_restore;
#[cfg(feature = "qemu-lapic-periodic-test")]
pub(super) mod periodic;
#[cfg(feature = "qemu-lapic-prediction-test")]
mod prediction;
mod publication;
#[cfg(feature = "qemu-kernel-sched-test")]
pub(super) mod sched;
#[cfg(all(
    feature = "qemu-kernel-sched-policy-test",
    not(feature = "qemu-unified-sched-test")
))]
pub(super) mod schedpol;
#[cfg(any(
    feature = "qemu-lapic-isr-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
pub(crate) mod timer;
#[cfg(feature = "qemu-unified-sched-test")]
pub(super) mod unified;
#[cfg(all(
    feature = "qemu-user-preempt-test",
    not(feature = "qemu-unified-sched-test")
))]
pub(super) mod userpreempt;

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicU64, Ordering};

use crate::arch::x86_64::{
    activation::{self, PagingCpuState},
    direct_map::DirectMapView,
    paging_inspect::{PageTableFrameRecord, PageTableInspector, PageTableLeafRecord},
    tlb::{
        self, TlbCpuState, TlbInvalidationPlan, TlbInvalidationRequest, TlbInvalidationStrategy,
    },
};
use crate::memory::{
    PhysicalFrameBackend, PhysicalFrameBackendAccounting, PhysicalFrameToken, VirtualAddress,
};

use super::super::pat::{PatMemoryType, PatSnapshot};
use super::{
    active_apic_mapping::{
        preflight_window, ApicActiveWindowError, ApicMmioWindow, MAX_APIC_MMIO_PAGES,
    },
    apic_mapping::{ApicMmioCandidate, ApicMmioEvidence, ApicMmioMappingError},
    APIC_ALIAS_RECORD_CAPACITY,
};

const PAGE_BYTES: u64 = 4096;
const APIC_GUARD_PAGE_COUNT: usize = 2;
const MAX_APIC_TLB_PLAN_COUNT: usize = MAX_APIC_MMIO_PAGES + APIC_GUARD_PAGE_COUNT;
type WindowPlans = [Option<TlbInvalidationPlan>; MAX_APIC_TLB_PLAN_COUNT];

/// Pre/post TLB plan pair for the retained-subtree revalidation.
///
/// The pair used to live in `revalidate_retained_subtree`'s stack frame;
/// together with the nested publication cycle it pushed the unified
/// profile's bootstrap-stack headroom below the 32 KiB gate
/// (31,816 bytes observed in CI). The revalidation runs exactly once,
/// on the BSP with interrupts disabled before AP startup, and is never
/// re-entered, so a dedicated static workspace keeps the same exclusive
/// borrow discipline without spending bootstrap stack. Both arrays are
/// reset to empty before every use, preserving the all-`None`
/// precondition `build_window_plans` enforces.
struct RetainedPlanWorkspace {
    pre: WindowPlans,
    post: WindowPlans,
}

struct PlanSyncCell(UnsafeCell<RetainedPlanWorkspace>);

// SAFETY: access is confined to `revalidate_retained_subtree`, which runs
// once on the BSP at CPL0 with IF clear before any AP is online; no
// interrupt handler or second caller can alias the workspace.
unsafe impl Sync for PlanSyncCell {}

static RETAINED_PLAN_WORKSPACE: PlanSyncCell =
    PlanSyncCell(UnsafeCell::new(RetainedPlanWorkspace {
        pre: [const { None }; MAX_APIC_TLB_PLAN_COUNT],
        post: [const { None }; MAX_APIC_TLB_PLAN_COUNT],
    }));

fn retained_plan_workspace() -> &'static mut RetainedPlanWorkspace {
    // SAFETY: see the Sync note above; the single caller resets both
    // arrays before use and never re-enters while holding the borrow.
    unsafe { &mut *RETAINED_PLAN_WORKSPACE.0.get() }
}

const PRESENT: u64 = 1 << 0;
const WRITABLE: u64 = 1 << 1;
const USER_ACCESSIBLE: u64 = 1 << 2;
const HUGE_PAGE: u64 = 1 << 7;
const NX_BIT: u64 = 1 << 63;
const LOW_ENTRY_FLAG_MASK: u64 = 0x0fff;
const GLOBAL: u64 = 1 << 8;
const PAGE_TABLE_ENTRY_COUNT: usize = 512;
const PAGE_TABLE_ENTRY_BYTES: usize = core::mem::size_of::<u64>();
const MAX_PAGE_TABLE_PARENT_LEVELS: usize = 4;

/// One exact parent slot observed while walking an active virtual-address path.
/// The slot is evidence only; this type grants no mutation authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PageTableParentSlot {
    table_physical_address: u64,
    table_level: u8,
    entry_index: u16,
    raw_entry: u64,
}

impl PageTableParentSlot {
    const EMPTY: Self = Self {
        table_physical_address: 0,
        table_level: 0,
        entry_index: 0,
        raw_entry: 0,
    };
}

/// Bounded, read-only description of one active page-table path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PageTablePathPlan {
    parent_slots: [PageTableParentSlot; MAX_PAGE_TABLE_PARENT_LEVELS],
    parent_slot_count: u8,
    first_missing_level: u8,
    missing_table_levels: [u8; MAX_PAGE_TABLE_PARENT_LEVELS],
    missing_table_count: u8,
    leaf_table_physical_address: u64,
    leaf_index: u16,
}

impl PageTablePathPlan {
    const EMPTY: Self = Self {
        parent_slots: [PageTableParentSlot::EMPTY; MAX_PAGE_TABLE_PARENT_LEVELS],
        parent_slot_count: 0,
        first_missing_level: 0,
        missing_table_levels: [0; MAX_PAGE_TABLE_PARENT_LEVELS],
        missing_table_count: 0,
        leaf_table_physical_address: 0,
        leaf_index: 0,
    };

    const fn leaf_table_present(&self) -> bool {
        self.leaf_table_physical_address != 0
    }

    const fn missing_level_mask(&self) -> u8 {
        let mut mask = 0u8;
        let mut index = 0usize;
        while index < self.missing_table_count as usize {
            mask |= 1u8 << self.missing_table_levels[index];
            index += 1;
        }
        mask
    }

    const fn first_missing_parent(&self) -> Option<PageTableParentSlot> {
        if self.first_missing_level == 0
            || self.parent_slot_count == 0
            || self.parent_slot_count as usize > self.parent_slots.len()
        {
            None
        } else {
            let slot = self.parent_slots[self.parent_slot_count as usize - 1];
            if slot.table_level == self.first_missing_level && slot.raw_entry == 0 {
                Some(slot)
            } else {
                None
            }
        }
    }
}

/// Evidence produced by the read-only A.2.2.1/A.2.2.2-02a planner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ActiveApicTransactionPlanReport {
    page_count: u8,
    active_table_frame_count: u16,
    required_table_frames: u8,
    alias_record_count: u16,
    alias_storage_bytes: u16,
    guard_page_count: u8,
    tlb_plan_count: u8,
    pat_uc_index: u8,
    paging_levels: u8,
    target_path_entries: u8,
    target_first_missing_level: u8,
    target_missing_level_mask: u8,
    target_missing_parent_table: u64,
    target_missing_parent_index: u16,
    target_leaf_table_present: bool,
    target_leaf_index_first: u16,
    target_leaf_index_last: u16,
    trailing_guard_leaf_index: u16,
    leading_guard_path_entries: u8,
    leading_guard_first_missing_level: u8,
    leading_guard_missing_level_mask: u8,
    leading_guard_missing_parent_table: u64,
    leading_guard_missing_parent_index: u16,
    leading_guard_leaf_table_present: bool,
    leading_guard_leaf_index: u16,
    paging_state_verified: bool,
    nxe_enabled: bool,
    apic_base_verified: bool,
}

/// Evidence that the missing APIC page-table suffix was constructed and
/// audited while remaining unreachable from the active root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ActiveApicOfflineSubtreeReport {
    frame_count: u8,
    parent_level: u8,
    parent_index: u16,
    intermediate_links: u8,
    leaf_mappings: u8,
    guard_pages: u8,
    guard_slots_zero: bool,
    active_parent_unchanged: bool,
    pat_uc_index: u8,
    paging_state_verified: bool,
    apic_base_verified: bool,
}

/// Owns the exclusive borrow of the Buddy token slots for an audited offline
/// APIC subtree. The borrow prevents the caller from releasing or reusing the
/// frames while the retained transaction owns the guard.
///
/// This is an ownership-lifetime boundary only: it grants no active-root
/// publication authority and performs no PTE mutation or TLB operation.
pub(crate) struct RetainedOfflineApicSubtree<'frames, T: PhysicalFrameToken> {
    report: ActiveApicOfflineSubtreeReport,
    frames: &'frames mut [Option<T>],
    frame_addresses: [u64; MAX_PAGE_TABLE_PARENT_LEVELS],
    baseline: OfflineBaseline,
}

impl<'frames, T: PhysicalFrameToken> RetainedOfflineApicSubtree<'frames, T> {
    pub(crate) const fn report(&self) -> ActiveApicOfflineSubtreeReport {
        self.report
    }

    /// Verify that every live token still names the exact physical frame
    /// audited by the offline builder, in the original order.
    pub(crate) fn frame_tokens_complete(&self) -> bool {
        self.tokens_match(self.frames)
    }

    fn tokens_match(&self, frames: &[Option<T>]) -> bool {
        if frames.is_empty()
            || frames.len() != self.report.frame_count as usize
            || frames.len() > self.frame_addresses.len()
        {
            return false;
        }
        for (index, frame) in frames.iter().enumerate() {
            let Some(token) = frame.as_ref() else {
                return false;
            };
            if token.start_address() != self.frame_addresses[index] {
                return false;
            }
        }
        true
    }
}

impl ActiveApicOfflineSubtreeReport {
    pub(crate) const fn frame_count(self) -> u8 {
        self.frame_count
    }

    pub(crate) const fn parent_level(self) -> u8 {
        self.parent_level
    }

    pub(crate) const fn parent_index(self) -> u16 {
        self.parent_index
    }

    pub(crate) const fn intermediate_links(self) -> u8 {
        self.intermediate_links
    }

    pub(crate) const fn leaf_mappings(self) -> u8 {
        self.leaf_mappings
    }

    pub(crate) const fn guard_pages(self) -> u8 {
        self.guard_pages
    }

    pub(crate) const fn guard_slots_zero(self) -> bool {
        self.guard_slots_zero
    }

    pub(crate) const fn active_parent_unchanged(self) -> bool {
        self.active_parent_unchanged
    }

    pub(crate) const fn pat_uc_index(self) -> u8 {
        self.pat_uc_index
    }

    pub(crate) const fn paging_state_verified(self) -> bool {
        self.paging_state_verified
    }

    pub(crate) const fn apic_base_verified(self) -> bool {
        self.apic_base_verified
    }
}

struct PreparedActiveApicTransaction {
    report: ActiveApicTransactionPlanReport,
    window: ApicMmioWindow,
    target_path: PageTablePathPlan,
    leading_guard_path: PageTablePathPlan,
    evidence: ApicMmioEvidence,
    paging_state: PagingCpuState,
    tlb_state: TlbCpuState,
}

// Retain only comparable state. Alias evidence and local TLB
// plans are refreshed on each pass using the original candidate.
#[derive(PartialEq, Eq)]
struct OfflineBaseline {
    report: ActiveApicTransactionPlanReport,
    window: ApicMmioWindow,
    target_path: PageTablePathPlan,
    leading_guard_path: PageTablePathPlan,
    paging_state: PagingCpuState,
    tlb_state: TlbCpuState,
    pat: PatSnapshot,
}

impl PreparedActiveApicTransaction {
    fn baseline(&self) -> OfflineBaseline {
        OfflineBaseline {
            report: self.report,
            window: self.window,
            target_path: self.target_path,
            leading_guard_path: self.leading_guard_path,
            paging_state: self.paging_state,
            tlb_state: self.tlb_state,
            pat: self.evidence.pat_snapshot(),
        }
    }
}

impl ActiveApicTransactionPlanReport {
    pub(crate) const fn page_count(self) -> u8 {
        self.page_count
    }
    pub(crate) const fn active_table_frame_count(self) -> u16 {
        self.active_table_frame_count
    }
    pub(crate) const fn required_table_frames(self) -> u8 {
        self.required_table_frames
    }
    pub(crate) const fn alias_record_count(self) -> u16 {
        self.alias_record_count
    }
    pub(crate) const fn alias_storage_bytes(self) -> u16 {
        self.alias_storage_bytes
    }
    pub(crate) const fn guard_page_count(self) -> u8 {
        self.guard_page_count
    }
    pub(crate) const fn tlb_plan_count(self) -> u8 {
        self.tlb_plan_count
    }
    pub(crate) const fn pat_uc_index(self) -> u8 {
        self.pat_uc_index
    }
    pub(crate) const fn paging_levels(self) -> u8 {
        self.paging_levels
    }
    pub(crate) const fn target_path_entries(self) -> u8 {
        self.target_path_entries
    }
    pub(crate) const fn target_first_missing_level(self) -> u8 {
        self.target_first_missing_level
    }
    pub(crate) const fn target_missing_level_mask(self) -> u8 {
        self.target_missing_level_mask
    }
    pub(crate) const fn target_missing_parent_table(self) -> u64 {
        self.target_missing_parent_table
    }
    pub(crate) const fn target_missing_parent_index(self) -> u16 {
        self.target_missing_parent_index
    }
    pub(crate) const fn target_leaf_table_present(self) -> bool {
        self.target_leaf_table_present
    }
    pub(crate) const fn target_leaf_index_first(self) -> u16 {
        self.target_leaf_index_first
    }
    pub(crate) const fn target_leaf_index_last(self) -> u16 {
        self.target_leaf_index_last
    }
    pub(crate) const fn trailing_guard_leaf_index(self) -> u16 {
        self.trailing_guard_leaf_index
    }
    pub(crate) const fn leading_guard_path_entries(self) -> u8 {
        self.leading_guard_path_entries
    }
    pub(crate) const fn leading_guard_first_missing_level(self) -> u8 {
        self.leading_guard_first_missing_level
    }
    pub(crate) const fn leading_guard_missing_level_mask(self) -> u8 {
        self.leading_guard_missing_level_mask
    }
    pub(crate) const fn leading_guard_missing_parent_table(self) -> u64 {
        self.leading_guard_missing_parent_table
    }
    pub(crate) const fn leading_guard_missing_parent_index(self) -> u16 {
        self.leading_guard_missing_parent_index
    }
    pub(crate) const fn leading_guard_leaf_table_present(self) -> bool {
        self.leading_guard_leaf_table_present
    }
    pub(crate) const fn leading_guard_leaf_index(self) -> u16 {
        self.leading_guard_leaf_index
    }
    pub(crate) const fn paging_state_verified(self) -> bool {
        self.paging_state_verified
    }
    pub(crate) const fn nxe_enabled(self) -> bool {
        self.nxe_enabled
    }
    pub(crate) const fn apic_base_verified(self) -> bool {
        self.apic_base_verified
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActiveApicTransactionPlanError {
    InterruptsEnabled,
    ActiveRootMismatch,
    CpuStateChanged,
    PagingCpuStateInvalid,
    PagingCpuStateChanged,
    ApicBaseSnapshotChanged,
    PageTableInventoryFailed,
    EmptyPageTableInventory,
    ActiveTableHhdmUnavailable,
    ActiveTableHhdmMismatch,
    ActiveTableHhdmNotWritable,
    ActiveTableHhdmUserAccessible,
    ActiveTableHhdmExecutable {
        executable_count: u16,
        first_physical_address: u64,
        first_virtual_address: u64,
        first_leaf_bytes: u64,
    },
    InvalidPageTablePath,
    LargePageInReservedWindow,
    ParentNotWritable,
    ParentUserAccessible,
    NonzeroNonPresentEntry,
    TargetLeafAlreadyOccupied,
    TlbPlanFailed,
    TlbPairAuditFailed,
    WindowInvalidationFailed,
    RecoveryIncomplete,
    ParentAccessInvalid,
    LiveParentCasFailed,
    PublicationFailed,
    PublishedWindowInvalid,
    AbortConflictAccepted,
    ParentCasProbeFailed,
    ParentStillLinked,
    ParentDetachConflict,
    #[cfg(feature = "qemu-ioapic-mask-test")]
    IoApicMaskFailed,
    #[cfg(feature = "qemu-lapic-expiry-test")]
    MaskedExpiryFailed,
    LiveUnmapFailed,
    RetainedZoneMismatch,
    UnsupportedTlbStrategy,
    PatSnapshotChanged,
    InvalidEvidence,
    ArithmeticOverflow,
    NoMissingTableSuffix,
    OfflineFrameCountMismatch,
    OfflineFrameMissing,
    OfflineFrameInvalid,
    OfflineFrameDuplicate,
    OfflineFrameIsActiveTable,
    OfflineFrameHhdmUnavailable,
    OfflineFrameHhdmMismatch,
    OfflineFrameHhdmNotWritable,
    OfflineFrameHhdmUserAccessible,
    OfflineFrameHhdmExecutable,
    OfflineTableNotZero,
    OfflineTableAccessFailed,
    OfflineTableWriteFailed,
    OfflineTableAuditFailed,
    OfflineActivePathChanged,
    ActiveWindow(ApicActiveWindowError),
    Evidence(ApicMmioMappingError),
}

impl ActiveApicTransactionPlanError {
    pub(crate) const fn active_table_hhdm_executable_details(self) -> Option<(u16, u64, u64, u64)> {
        match self {
            Self::ActiveTableHhdmExecutable {
                executable_count,
                first_physical_address,
                first_virtual_address,
                first_leaf_bytes,
            } => Some((
                executable_count,
                first_physical_address,
                first_virtual_address,
                first_leaf_bytes,
            )),
            _ => None,
        }
    }

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::InterruptsEnabled => "active APIC transaction planning requires IF=0",
            Self::ActiveRootMismatch => "active APIC planner CR3 does not match the inspected root",
            Self::CpuStateChanged => "active APIC planner CPU paging state changed",
            Self::PagingCpuStateInvalid => {
                "active APIC mapping requires valid CR0/CR3/CR4/EFER state with NXE enabled"
            }
            Self::PagingCpuStateChanged => {
                "CR0/CR3/CR4/EFER changed during active APIC mapping-path planning"
            }
            Self::ApicBaseSnapshotChanged => {
                "IA32_APIC_BASE no longer matches the validated BSP MADT candidate"
            }
            Self::PageTableInventoryFailed => {
                "active APIC planner could not inventory the complete active hierarchy"
            }
            Self::EmptyPageTableInventory => {
                "active APIC planner received an empty active-table inventory"
            }
            Self::ActiveTableHhdmUnavailable => "active page-table frame has no HHDM translation",
            Self::ActiveTableHhdmMismatch => {
                "active page-table HHDM translation has the wrong physical frame"
            }
            Self::ActiveTableHhdmNotWritable => "active page-table HHDM alias is not writable",
            Self::ActiveTableHhdmUserAccessible => {
                "active page-table HHDM alias is user-accessible"
            }
            Self::ActiveTableHhdmExecutable { .. } => "active page-table HHDM alias is executable",
            Self::InvalidPageTablePath => "active APIC window page-table path is malformed",
            Self::LargePageInReservedWindow => {
                "active APIC window intersects a large-page parent entry"
            }
            Self::ParentNotWritable => "active APIC window parent table is not writable",
            Self::ParentUserAccessible => "active APIC window parent table is user-accessible",
            Self::NonzeroNonPresentEntry => {
                "active APIC window contains a non-present entry with reserved software state"
            }
            Self::TargetLeafAlreadyOccupied => {
                "active APIC window target or guard leaf is not exactly empty"
            }
            Self::RetainedZoneMismatch => {
                "APIC frame tokens do not reconcile with the issuing zone"
            }
            Self::ParentDetachConflict => "APIC local parent changed during checked detach",
            #[cfg(feature = "qemu-ioapic-mask-test")]
            Self::IoApicMaskFailed => "IOAPIC masking or selector verification failed",
            #[cfg(feature = "qemu-lapic-expiry-test")]
            Self::MaskedExpiryFailed => "masked LAPIC expiry probe rejected evidence",
            Self::LiveUnmapFailed => "APIC live subtree teardown failed",
            Self::ParentStillLinked => "APIC token return blocked by a linked local parent",
            Self::ParentCasProbeFailed => {
                "APIC parent CAS probe failed slot validation or exact-zero comparison"
            }
            Self::AbortConflictAccepted => {
                "APIC abort accepted a conflicting parent in the local rejection probe"
            }
            Self::PublicationFailed => "APIC parent installation failed",
            Self::PublishedWindowInvalid => "APIC published window audit failed",
            Self::LiveParentCasFailed => "APIC live parent zero CAS or readback failed",
            Self::ParentAccessInvalid => "APIC active parent path or HHDM access changed",
            Self::RecoveryIncomplete => "APIC frame recovery proof incomplete",
            Self::WindowInvalidationFailed => "APIC window local INVLPG did not complete",
            Self::TlbPairAuditFailed => {
                "retained APIC pre/post plans failed exact coverage or rejection probes"
            }
            Self::TlbPlanFailed => {
                "active APIC planner could not construct a local TLB invalidation plan"
            }
            Self::UnsupportedTlbStrategy => {
                "active APIC planner requires INVLPG for each current-root page"
            }
            Self::PatSnapshotChanged => "IA32_PAT changed during active APIC transaction planning",
            Self::InvalidEvidence => {
                "active APIC resource evidence does not match the reserved window"
            }
            Self::ArithmeticOverflow => {
                "active APIC transaction planning address arithmetic overflowed"
            }
            Self::NoMissingTableSuffix => {
                "active APIC target path has no missing offline table suffix"
            }
            Self::OfflineFrameCountMismatch => {
                "offline APIC subtree frame count differs from the exact missing suffix"
            }
            Self::OfflineFrameMissing => {
                "offline APIC subtree is missing an allocator-owned frame token"
            }
            Self::OfflineFrameInvalid => {
                "offline APIC subtree frame is misaligned or outside the physical-address width"
            }
            Self::OfflineFrameDuplicate => "offline APIC subtree contains duplicate frame tokens",
            Self::OfflineFrameIsActiveTable => {
                "offline APIC subtree frame aliases an active page-table frame"
            }
            Self::OfflineFrameHhdmUnavailable => {
                "offline APIC subtree frame has no active HHDM translation"
            }
            Self::OfflineFrameHhdmMismatch => {
                "offline APIC subtree frame HHDM translation is not identity"
            }
            Self::OfflineFrameHhdmNotWritable => {
                "offline APIC subtree frame HHDM alias is not writable"
            }
            Self::OfflineFrameHhdmUserAccessible => {
                "offline APIC subtree frame HHDM alias is user-accessible"
            }
            Self::OfflineFrameHhdmExecutable => {
                "offline APIC subtree frame HHDM alias is executable"
            }
            Self::OfflineTableNotZero => {
                "offline APIC subtree frame was not completely zeroed before construction"
            }
            Self::OfflineTableAccessFailed => {
                "offline APIC subtree frame cannot be accessed through the validated HHDM"
            }
            Self::OfflineTableWriteFailed => "offline APIC subtree page-table entry write failed",
            Self::OfflineTableAuditFailed => {
                "offline APIC subtree entries do not match the expected UC mapping hierarchy"
            }
            Self::OfflineActivePathChanged => {
                "active APIC state changed during offline construction or revalidation"
            }
            Self::ActiveWindow(error) => error.as_str(),
            Self::Evidence(error) => error.as_str(),
        }
    }
}

// Use the same end-of-walk checks after reading the retained frames.
fn verify_cpu_state(
    candidate: ApicMmioCandidate,
    pat_before: PatSnapshot,
    paging_before: PagingCpuState,
    cpu_before: TlbCpuState,
) -> Result<(), ActiveApicTransactionPlanError> {
    let pat_after = candidate
        .capture_pat_snapshot()
        .map_err(ActiveApicTransactionPlanError::Evidence)?;
    if pat_after != pat_before {
        return Err(ActiveApicTransactionPlanError::PatSnapshotChanged);
    }
    if activation::interrupts_enabled() || unsafe { TlbCpuState::capture() } != cpu_before {
        return Err(ActiveApicTransactionPlanError::CpuStateChanged);
    }
    // SAFETY: the same BSP remains in CPL0. The complete paging snapshot also
    // proves CR0.WP, paging mode, and EFER.NXE did not drift during the walk.
    if unsafe { PagingCpuState::capture() } != paging_before {
        return Err(ActiveApicTransactionPlanError::PagingCpuStateChanged);
    }
    if !candidate.current_apic_base_matches(paging_before.physical_address_bits()) {
        return Err(ActiveApicTransactionPlanError::ApicBaseSnapshotChanged);
    }
    Ok(())
}

// Execute only in the retained QEMU experiment. Verify the entire batch
// before the first instruction so a gap or wrong strategy has no effect.
#[inline(never)]
fn invalidate_private_window(
    candidate: ApicMmioCandidate,
    base: &OfflineBaseline,
    plans: &WindowPlans,
) -> Result<usize, ActiveApicTransactionPlanError> {
    invalidation::Batch::new(candidate, base, plans).finish()
}

// A single owner carries the exact plan and its completed prefix. No caller
// can supply a starting offset, duplicate a receipt or recover one on error.
mod invalidation {
    use super::*;
    use ActiveApicTransactionPlanError as Error;

    pub(super) struct Batch<'a> {
        candidate: ApicMmioCandidate,
        base: &'a OfflineBaseline,
        plans: &'a WindowPlans,
        completed: usize,
    }

    impl<'a> Batch<'a> {
        pub(super) fn new(
            candidate: ApicMmioCandidate,
            base: &'a OfflineBaseline,
            plans: &'a WindowPlans,
        ) -> Self {
            Self {
                candidate,
                base,
                plans,
                completed: 0,
            }
        }

        pub(super) fn completed(&self) -> usize {
            self.completed
        }

        // Consume the batch even on error. Only a known, successful prefix
        // can cross the cancellation boundary. Recheck the entire plan and
        // CPU state before the first instruction of either leg.
        #[inline(never)]
        pub(super) fn advance(mut self, end: usize) -> Result<Self, Error> {
            let base = self.base;
            let plans = self.plans;
            let count = base.window.page_count() + APIC_GUARD_PAGE_COUNT;
            if !covers_window(plans, base.window, base.tlb_state)
                || count != base.report.tlb_plan_count() as usize
                || self.completed > end
                || end > count
            {
                return Err(Error::TlbPairAuditFailed);
            }
            verify_cpu_state(self.candidate, base.pat, base.paging_state, base.tlb_state)?;
            for slot in &plans[self.completed..end] {
                let plan = slot.as_ref().ok_or(Error::TlbPairAuditFailed)?;
                // SAFETY: same CPL0 BSP before AP startup with IF clear.
                // Only the isolated targets and guards are invalidated.
                // execute_local rechecks state and never accesses MMIO.
                if unsafe { tlb::execute_local(plan) }
                    != Ok(TlbInvalidationStrategy::InvlpgCurrentPage)
                {
                    return Err(Error::WindowInvalidationFailed);
                }
                self.completed += 1;
            }
            if self.completed != end {
                return Err(Error::WindowInvalidationFailed);
            }
            verify_cpu_state(self.candidate, base.pat, base.paging_state, base.tlb_state)?;
            Ok(self)
        }

        pub(super) fn finish(self) -> Result<usize, Error> {
            let count = self.base.report.tlb_plan_count() as usize;
            Ok(self.advance(count)?.completed())
        }
    }
}

// Earlier planning and offline construction discard their plans here.
// Only the retained preflight keeps its own fresh set for the paired audit.
#[inline(never)]
fn prepare_once(
    candidate: ApicMmioCandidate,
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    active_table_storage: &mut [PageTableFrameRecord],
) -> Result<PreparedActiveApicTransaction, ActiveApicTransactionPlanError> {
    let mut plans: [Option<TlbInvalidationPlan>; MAX_APIC_TLB_PLAN_COUNT] =
        core::array::from_fn(|_| None);
    prepare_active_transaction(
        candidate,
        active,
        direct_map,
        active_table_storage,
        &mut plans,
    )
}

/// Prepare a bounded active-root transaction plan without mutating the root.
///
/// The caller must be on the BSP before any AP is online, with interrupts
/// disabled and no concurrent page-table/PAT writer. `active_table_storage`
/// must be large enough for a complete inventory; a truncated inventory is
/// never accepted.
#[inline(never)]
fn prepare_active_transaction(
    candidate: ApicMmioCandidate,
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    active_table_storage: &mut [PageTableFrameRecord],
    plans: &mut WindowPlans,
) -> Result<PreparedActiveApicTransaction, ActiveApicTransactionPlanError> {
    if activation::interrupts_enabled() {
        return Err(ActiveApicTransactionPlanError::InterruptsEnabled);
    }

    // SAFETY: the QEMU-only boot experiment executes at CPL0 on the BSP. This
    // full snapshot includes CR0 and EFER.NXE, which the TLB-only snapshot omits.
    let paging_before = unsafe { PagingCpuState::capture() };
    paging_before
        .validate()
        .map_err(|_| ActiveApicTransactionPlanError::PagingCpuStateInvalid)?;
    if !paging_before.nx_enabled() {
        return Err(ActiveApicTransactionPlanError::PagingCpuStateInvalid);
    }
    if paging_before.paging_levels() != active.levels()
        || paging_before.physical_address_bits() != active.physical_address_bits()
        || paging_before.active_root_physical_address() != active.root_physical_address()
    {
        return Err(ActiveApicTransactionPlanError::ActiveRootMismatch);
    }

    // SAFETY: same BSP/CPL0 and immutable candidate CPU feature snapshot. This
    // re-reads IA32_APIC_BASE without dereferencing the APIC physical page.
    if !candidate.current_apic_base_matches(paging_before.physical_address_bits()) {
        return Err(ActiveApicTransactionPlanError::ApicBaseSnapshotChanged);
    }

    // SAFETY: same BSP/CPL0; this captures only CR3/CR4 and CPUID TLB features.
    let cpu_before = unsafe { TlbCpuState::capture() };
    let physical_mask = ((1u64 << active.physical_address_bits()) - 1) & !(PAGE_BYTES - 1);
    if cpu_before.paging_levels() != active.levels()
        || (cpu_before.raw_cr3() & physical_mask) != active.root_physical_address()
    {
        return Err(ActiveApicTransactionPlanError::ActiveRootMismatch);
    }

    let window = preflight_window(candidate, active)
        .map_err(ActiveApicTransactionPlanError::ActiveWindow)?;
    let active_table_count = active
        .inventory_table_frames(active_table_storage)
        .map_err(|_| ActiveApicTransactionPlanError::PageTableInventoryFailed)?;
    if active_table_count == 0 {
        return Err(ActiveApicTransactionPlanError::EmptyPageTableInventory);
    }
    let active_tables = &active_table_storage[..active_table_count];

    audit_active_table_hhdm(active, direct_map, active_tables)?;

    let mut alias_storage = [PageTableLeafRecord::EMPTY; APIC_ALIAS_RECORD_CAPACITY];
    let (evidence, alias_record_count) = candidate
        .refresh_active_evidence(active, active_tables, &mut alias_storage)
        .map_err(ActiveApicTransactionPlanError::Evidence)?;
    if evidence.page_count() != window.page_count() || evidence.page_count() > MAX_APIC_MMIO_PAGES {
        return Err(ActiveApicTransactionPlanError::InvalidEvidence);
    }
    let pat_uc_index = evidence
        .pat_snapshot()
        .uncacheable_index()
        .ok_or(ActiveApicTransactionPlanError::InvalidEvidence)?
        .value();

    let (target_path, leading_guard_path) =
        inspect_active_apic_paths(active, direct_map, window, active_tables)?;
    let required_table_frames = target_path.missing_table_count as usize;
    if required_table_frames > active.levels() as usize - 1 {
        return Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
    }

    let plan_count = build_window_plans(plans, window, cpu_before)?;
    let pat = evidence.pat_snapshot();
    verify_cpu_state(candidate, pat, paging_before, cpu_before)?;

    let target_missing_parent = target_path.first_missing_parent();
    let leading_missing_parent = leading_guard_path.first_missing_parent();

    let report = ActiveApicTransactionPlanReport {
        page_count: window.page_count() as u8,
        active_table_frame_count: u16::try_from(active_table_count)
            .map_err(|_| ActiveApicTransactionPlanError::InvalidEvidence)?,
        required_table_frames: required_table_frames as u8,
        alias_record_count: u16::try_from(alias_record_count)
            .map_err(|_| ActiveApicTransactionPlanError::InvalidEvidence)?,
        alias_storage_bytes: u16::try_from(core::mem::size_of_val(&alias_storage))
            .map_err(|_| ActiveApicTransactionPlanError::InvalidEvidence)?,
        guard_page_count: APIC_GUARD_PAGE_COUNT as u8,
        tlb_plan_count: u8::try_from(plan_count)
            .map_err(|_| ActiveApicTransactionPlanError::InvalidEvidence)?,
        pat_uc_index,
        paging_levels: paging_before.paging_levels(),
        target_path_entries: target_path.parent_slot_count,
        target_first_missing_level: target_path.first_missing_level,
        target_missing_level_mask: target_path.missing_level_mask(),
        target_missing_parent_table: target_missing_parent
            .map(|slot| slot.table_physical_address)
            .unwrap_or(0),
        target_missing_parent_index: target_missing_parent
            .map(|slot| slot.entry_index)
            .unwrap_or(u16::MAX),
        target_leaf_table_present: target_path.leaf_table_present(),
        target_leaf_index_first: target_path.leaf_index,
        target_leaf_index_last: leaf_index(
            window
                .page_at(window.page_count() - 1)
                .ok_or(ActiveApicTransactionPlanError::ArithmeticOverflow)?,
        ),
        trailing_guard_leaf_index: leaf_index(window.trailing_guard()),
        leading_guard_path_entries: leading_guard_path.parent_slot_count,
        leading_guard_first_missing_level: leading_guard_path.first_missing_level,
        leading_guard_missing_level_mask: leading_guard_path.missing_level_mask(),
        leading_guard_missing_parent_table: leading_missing_parent
            .map(|slot| slot.table_physical_address)
            .unwrap_or(0),
        leading_guard_missing_parent_index: leading_missing_parent
            .map(|slot| slot.entry_index)
            .unwrap_or(u16::MAX),
        leading_guard_leaf_table_present: leading_guard_path.leaf_table_present(),
        leading_guard_leaf_index: leading_guard_path.leaf_index,
        paging_state_verified: true,
        nxe_enabled: paging_before.nx_enabled(),
        apic_base_verified: true,
    };

    Ok(PreparedActiveApicTransaction {
        report,
        window,
        target_path,
        leading_guard_path,
        evidence,
        paging_state: paging_before,
        tlb_state: cpu_before,
    })
}

/// Prepare a bounded active-root transaction plan without mutating the root.
#[inline(never)]
pub(crate) fn prepare_active_transaction_plan(
    candidate: ApicMmioCandidate,
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    active_table_storage: &mut [PageTableFrameRecord],
) -> Result<ActiveApicTransactionPlanReport, ActiveApicTransactionPlanError> {
    let prepared = prepare_once(candidate, active, direct_map, active_table_storage)?;
    Ok(prepared.report)
}

/// Build the missing APIC page-table suffix in allocator-owned frames while
/// keeping the active root's first missing parent entry untouched.
///
/// The caller must retain every frame token for the complete duration of this
/// routine and must have zeroed each frame through its audited RW/Supervisor/NX
/// HHDM alias. This routine writes only those token-backed offline tables. It
/// never writes an active-root PTE, executes INVLPG, changes CPU state, or
/// dereferences an APIC/IOAPIC virtual address.
#[inline(never)]
pub(crate) fn build_offline_apic_subtree<'frames, T: PhysicalFrameToken>(
    candidate: ApicMmioCandidate,
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    active_table_storage: &mut [PageTableFrameRecord],
    expected_plan: ActiveApicTransactionPlanReport,
    frames: &'frames mut [Option<T>],
) -> Result<RetainedOfflineApicSubtree<'frames, T>, ActiveApicTransactionPlanError> {
    let prepared = prepare_once(candidate, active, direct_map, active_table_storage)?;
    if prepared.report != expected_plan {
        return Err(ActiveApicTransactionPlanError::OfflineActivePathChanged);
    }

    let required_frames = prepared.target_path.missing_table_count as usize;
    if required_frames == 0 {
        return Err(ActiveApicTransactionPlanError::NoMissingTableSuffix);
    }
    if required_frames > MAX_PAGE_TABLE_PARENT_LEVELS || frames.len() != required_frames {
        return Err(ActiveApicTransactionPlanError::OfflineFrameCountMismatch);
    }
    if direct_map.frame_size().bytes() != PAGE_BYTES {
        return Err(ActiveApicTransactionPlanError::OfflineFrameInvalid);
    }

    let first_missing_parent = prepared
        .target_path
        .first_missing_parent()
        .ok_or(ActiveApicTransactionPlanError::InvalidPageTablePath)?;
    if first_missing_parent.raw_entry != 0
        || first_missing_parent.table_level != prepared.target_path.first_missing_level
        || prepared.target_path.missing_table_count as usize
            != prepared.target_path.first_missing_level as usize - 1
    {
        return Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
    }

    let active_table_count = active
        .inventory_table_frames(active_table_storage)
        .map_err(|_| ActiveApicTransactionPlanError::PageTableInventoryFailed)?;
    if active_table_count == 0
        || active_table_count != prepared.report.active_table_frame_count as usize
    {
        return Err(ActiveApicTransactionPlanError::PageTableInventoryFailed);
    }

    let physical_mask =
        ((1u64 << prepared.paging_state.physical_address_bits()) - 1) & !(PAGE_BYTES - 1);
    let mut frame_addresses = [0u64; MAX_PAGE_TABLE_PARENT_LEVELS];

    for index in 0..required_frames {
        let frame = frames[index]
            .as_mut()
            .ok_or(ActiveApicTransactionPlanError::OfflineFrameMissing)?;
        let physical_address = frame.start_address();
        if physical_address == 0
            || physical_address % PAGE_BYTES != 0
            || physical_address & !physical_mask != 0
        {
            return Err(ActiveApicTransactionPlanError::OfflineFrameInvalid);
        }
        if frame_addresses[..index].contains(&physical_address) {
            return Err(ActiveApicTransactionPlanError::OfflineFrameDuplicate);
        }
        validate_offline_mapping(
            active,
            direct_map,
            &active_table_storage[..active_table_count],
            physical_address,
        )?;

        // SAFETY: the caller retains this unique Buddy token; the active HHDM
        // translation above proves exact identity and RW/Supervisor/NX access.
        let view = unsafe { direct_map.view_frame(frame) }
            .map_err(|_| ActiveApicTransactionPlanError::OfflineTableAccessFailed)?;
        for entry_index in 0..PAGE_TABLE_ENTRY_COUNT {
            let offset = entry_index * PAGE_TABLE_ENTRY_BYTES;
            if view
                .read_u64(offset)
                .map_err(|_| ActiveApicTransactionPlanError::OfflineTableAccessFailed)?
                != 0
            {
                return Err(ActiveApicTransactionPlanError::OfflineTableNotZero);
            }
        }
        frame_addresses[index] = physical_address;

        let expected_level = prepared.target_path.first_missing_level as usize - index - 1;
        if expected_level == 0
            || prepared.target_path.missing_table_levels[index] as usize != expected_level
        {
            return Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
        }
    }

    // Build the intermediate links only inside the new token-owned frames.
    for index in 0..required_frames.saturating_sub(1) {
        let parent_level = prepared.target_path.missing_table_levels[index];
        let child_level = prepared.target_path.missing_table_levels[index + 1];
        if parent_level != child_level + 1 || child_level == 0 {
            return Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
        }
        let entry_index = page_table_index(prepared.window.base().value(), parent_level);
        let child_address = frame_addresses[index + 1];
        let entry = child_address | PRESENT | WRITABLE | NX_BIT;
        let frame = frames[index]
            .as_mut()
            .ok_or(ActiveApicTransactionPlanError::OfflineFrameMissing)?;
        // SAFETY: the token is uniquely owned and its active HHDM mapping was
        // verified as RW/Supervisor/NX above. This write targets only the
        // offline table page represented by this token.
        let mut view = unsafe { direct_map.view_frame(frame) }
            .map_err(|_| ActiveApicTransactionPlanError::OfflineTableAccessFailed)?;
        view.write_u64(entry_index * PAGE_TABLE_ENTRY_BYTES, entry)
            .map_err(|_| ActiveApicTransactionPlanError::OfflineTableWriteFailed)?;
    }

    // Populate only the APIC resource leaves. The trailing guard and every
    // unused slot remain zero in the previously cleared final-level table.
    let leaf_frame_index = required_frames - 1;
    validate_leaf_layout(prepared.window)?;
    for page_index in 0..prepared.window.page_count() {
        let (page, audit) = prepared
            .evidence
            .page_at(page_index)
            .ok_or(ActiveApicTransactionPlanError::InvalidEvidence)?;
        let physical_address = page.physical_base();
        if physical_address == 0
            || physical_address % PAGE_BYTES != 0
            || physical_address & !physical_mask != 0
            || prepared.evidence.pat_snapshot().entry(audit.pat_index())
                != PatMemoryType::Uncacheable
        {
            return Err(ActiveApicTransactionPlanError::InvalidEvidence);
        }
        let virtual_address = prepared
            .window
            .page_at(page_index)
            .ok_or(ActiveApicTransactionPlanError::ArithmeticOverflow)?;
        let entry_index = leaf_index(virtual_address) as usize;
        // The aligned window starts at slot zero. Check the actual address
        // against its unique ordinal before writing even one target leaf.
        if entry_index != page_index {
            return Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
        }
        let entry =
            physical_address | PRESENT | WRITABLE | NX_BIT | audit.pat_index().leaf_flags_4k();
        if entry & (USER_ACCESSIBLE | GLOBAL) != 0 {
            return Err(ActiveApicTransactionPlanError::InvalidEvidence);
        }

        let frame = frames[leaf_frame_index]
            .as_mut()
            .ok_or(ActiveApicTransactionPlanError::OfflineFrameMissing)?;
        // SAFETY: the final-level table is an exclusively owned token-backed
        // frame with a verified writable, supervisor-only, NX HHDM alias.
        let mut view = unsafe { direct_map.view_frame(frame) }
            .map_err(|_| ActiveApicTransactionPlanError::OfflineTableAccessFailed)?;
        view.write_u64(entry_index * PAGE_TABLE_ENTRY_BYTES, entry)
            .map_err(|_| ActiveApicTransactionPlanError::OfflineTableWriteFailed)?;
    }

    audit_offline_entries(&prepared, frames, &frame_addresses, direct_map)?;

    // The target's missing parent and the independent leading-guard path must
    // still be byte-for-byte identical to the read-only plan. A second complete
    // preparation refreshes active inventory, HHDM permissions, PAT, APIC-base
    // and the physical-alias evidence after offline construction.
    let after = prepare_once(candidate, active, direct_map, active_table_storage)?;
    let baseline = after.baseline();
    if baseline != prepared.baseline()
        || activation::interrupts_enabled()
        || !candidate.current_apic_base_matches(prepared.paging_state.physical_address_bits())
    {
        return Err(ActiveApicTransactionPlanError::OfflineActivePathChanged);
    }

    let report = ActiveApicOfflineSubtreeReport {
        frame_count: required_frames as u8,
        parent_level: first_missing_parent.table_level,
        parent_index: first_missing_parent.entry_index,
        intermediate_links: required_frames.saturating_sub(1) as u8,
        leaf_mappings: prepared.window.page_count() as u8,
        guard_pages: APIC_GUARD_PAGE_COUNT as u8,
        guard_slots_zero: true,
        active_parent_unchanged: first_missing_parent.raw_entry == 0,
        pat_uc_index: prepared.report.pat_uc_index,
        paging_state_verified: true,
        apic_base_verified: true,
    };

    Ok(RetainedOfflineApicSubtree {
        report,
        frames,
        frame_addresses,
        baseline,
    })
}

fn validate_offline_mapping(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    active_tables: &[PageTableFrameRecord],
    physical_address: u64,
) -> Result<(), ActiveApicTransactionPlanError> {
    if active_tables
        .iter()
        .any(|record| record.physical_address() == physical_address)
    {
        return Err(ActiveApicTransactionPlanError::OfflineFrameIsActiveTable);
    }

    let hhdm_virtual = direct_map
        .offset()
        .checked_add(physical_address)
        .ok_or(ActiveApicTransactionPlanError::ArithmeticOverflow)?;
    let translation = active
        .translate(VirtualAddress::new(hhdm_virtual))
        .map_err(|_| ActiveApicTransactionPlanError::OfflineFrameHhdmUnavailable)?
        .ok_or(ActiveApicTransactionPlanError::OfflineFrameHhdmUnavailable)?;
    if translation.physical_address().value() != physical_address {
        return Err(ActiveApicTransactionPlanError::OfflineFrameHhdmMismatch);
    }
    let permissions = translation.permissions();
    if !permissions.is_writable() {
        return Err(ActiveApicTransactionPlanError::OfflineFrameHhdmNotWritable);
    }
    if permissions.is_user_accessible() {
        return Err(ActiveApicTransactionPlanError::OfflineFrameHhdmUserAccessible);
    }
    if permissions.is_executable() {
        return Err(ActiveApicTransactionPlanError::OfflineFrameHhdmExecutable);
    }
    Ok(())
}

// The APIC window starts at a 2 MiB boundary. Targets occupy the
// contiguous prefix of one PT. The trailing guard must fit in that PT.
fn validate_leaf_layout(window: ApicMmioWindow) -> Result<(), ActiveApicTransactionPlanError> {
    if leaf_index(window.base()) != 0
        || window.page_count() == 0
        || window.page_count() >= PAGE_TABLE_ENTRY_COUNT
        || leaf_index(window.trailing_guard()) as usize != window.page_count()
    {
        return Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
    }
    Ok(())
}

struct SubtreeAudit {
    entries: usize,
    leaves: usize,
}

#[inline(never)]
fn audit_offline_entries<T: PhysicalFrameToken>(
    prepared: &PreparedActiveApicTransaction,
    frames: &[Option<T>],
    frame_addresses: &[u64; MAX_PAGE_TABLE_PARENT_LEVELS],
    direct_map: &DirectMapView,
) -> Result<SubtreeAudit, ActiveApicTransactionPlanError> {
    let required_frames = frames.len();
    if required_frames == 0
        || required_frames > frame_addresses.len()
        || required_frames != prepared.target_path.missing_table_count as usize
        || direct_map.frame_size().bytes() != PAGE_BYTES
    {
        return Err(ActiveApicTransactionPlanError::OfflineFrameCountMismatch);
    }
    validate_leaf_layout(prepared.window)?;
    let mut audit = SubtreeAudit {
        entries: 0,
        leaves: 0,
    };
    for frame_index in 0..required_frames {
        let frame = frames[frame_index]
            .as_ref()
            .ok_or(ActiveApicTransactionPlanError::OfflineFrameMissing)?;
        let physical = frame.start_address();
        let level = prepared.target_path.missing_table_levels[frame_index];
        if physical != frame_addresses[frame_index]
            || level as usize != required_frames - frame_index
        {
            return Err(ActiveApicTransactionPlanError::OfflineFrameInvalid);
        }
        // SAFETY: the builder and preflight audited this ordered token's
        // HHDM identity and RW/supervisor/NX permissions. No exclusive
        // frame window survives the builder's writes. Tokens stay held.
        let entries = unsafe { direct_map.mapped_page_entries(physical) }
            .map_err(|_| ActiveApicTransactionPlanError::OfflineTableAccessFailed)?;
        let child_index = page_table_index(prepared.window.base().value(), level);
        for entry_index in 0..PAGE_TABLE_ENTRY_COUNT {
            let mut expected = 0u64;
            if frame_index + 1 < required_frames {
                if entry_index == child_index {
                    expected = frame_addresses[frame_index + 1] | PRESENT | WRITABLE | NX_BIT;
                }
            } else if entry_index < prepared.window.page_count() {
                // One lookup per target. All other slots, including the
                // trailing guard, still undergo the exact same zero check.
                let (page, leaf) = prepared
                    .evidence
                    .page_at(entry_index)
                    .ok_or(ActiveApicTransactionPlanError::InvalidEvidence)?;
                expected = page.physical_base()
                    | PRESENT
                    | WRITABLE
                    | NX_BIT
                    | leaf.pat_index().leaf_flags_4k();
                audit.leaves += 1;
            }
            // SAFETY: the validated page remains owned through this load.
            // A private table cannot acquire hardware A/D bits. Even those
            // differences must fail here, including on present entries.
            let observed = unsafe { load_table_word(entries, entry_index) }?;
            if observed != expected {
                return Err(ActiveApicTransactionPlanError::OfflineTableAuditFailed);
            }
            audit.entries += 1;
        }
    }
    if audit.leaves != prepared.evidence.page_count()
        || audit.entries != required_frames * PAGE_TABLE_ENTRY_COUNT
    {
        return Err(ActiveApicTransactionPlanError::OfflineTableAuditFailed);
    }
    Ok(audit)
}

/// The outer Buddy experiment receives only the reclaimed borrow and
/// diagnostics. Neither plan array crosses the call boundary.
pub(crate) struct CheckedApicAbort<'frames, T: PhysicalFrameToken> {
    pub(crate) slots: &'frames mut [Option<T>],
    #[cfg(feature = "qemu-lapic-version-test")]
    pub(crate) lapic_version: Option<u32>,
    #[cfg(feature = "qemu-lapic-isr-test")]
    pub(crate) lapic_isr: Option<isr::InService>,
    #[cfg(feature = "qemu-lapic-isr-test")]
    pub(crate) lapic_timer: Option<timer::State>,
    #[cfg(feature = "qemu-ioapic-discovery-test")]
    pub(crate) ioapic_sample: Option<(u32, u32)>,
    pub(crate) cas_probe: Result<ParentProbeReport, ActiveApicTransactionPlanError>,
    pub(crate) entries_checked: usize,
    pub(crate) pre_plans: usize,
    pub(crate) pre_invlpg: usize,
    pub(crate) live_zero_cas: bool,
    pub(crate) parent_aliases: u8,
    pub(crate) parent_edges: u8,
    pub(crate) post_plans: usize,
    pub(crate) gap_rejected: bool,
    pub(crate) swap_rejected: bool,
}

// A zero parent is ambiguous after a CAS attempt. Remember the attempt
// even on an error path, independently of the value subsequently read.
// These states concern the private probe only, never a live publication.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Recovery {
    Unattempted,
    InstallArmed,
    Detached,
    Invalidated,
    Verified,
}

impl Recovery {
    fn permits_audit(self, probe_succeeded: bool) -> bool {
        matches!(
            (self, probe_succeeded),
            (Self::Unattempted, false) | (Self::Invalidated, true)
        )
    }
}

// The two plan arrays live in RETAINED_PLAN_WORKSPACE (see its note);
// their exclusive borrows and the token guard share a single, private
// cancellation path.
#[must_use = "abort the unpublished transaction explicitly or stop boot"]
struct UnpublishedApicTransaction<
    'frames,
    'plans,
    T: PhysicalFrameToken,
    B: PhysicalFrameBackend<FrameToken = T>,
> {
    // The same manager that issued these tokens borrows its zone metadata.
    // Keep it exclusively borrowed until a checked handoff or a permanent halt.
    zone: &'plans mut B,
    zone_frames: u64,
    retained: RetainedOfflineApicSubtree<'frames, T>,
    pre: &'plans mut WindowPlans,
    post: &'plans mut WindowPlans,
    held: [Option<T>; MAX_PAGE_TABLE_PARENT_LEVELS],
    local_parent: LocalParentSlot,
    recovery: Recovery,
    #[cfg(feature = "qemu-lapic-version-test")]
    lapic_version: Option<u32>,
    #[cfg(feature = "qemu-lapic-isr-test")]
    lapic_isr: Option<isr::InService>,
    #[cfg(feature = "qemu-lapic-isr-test")]
    lapic_timer: Option<timer::State>,
    #[cfg(feature = "qemu-ioapic-discovery-test")]
    ioapic_sample: Option<(u32, u32)>,
    live_zero_cas: bool,
}

impl<'frames, 'plans, T: PhysicalFrameToken, B: PhysicalFrameBackend<FrameToken = T>>
    UnpublishedApicTransaction<'frames, 'plans, T, B>
{
    // The caller's workspace stays empty while we hold the actual Buddy
    // tokens. Neither ending the borrow nor dropping this guard returns them.
    fn frame_tokens_complete(&self) -> bool {
        let count = self.retained.frames.len();
        count <= self.held.len()
            && self.retained.frames.iter().all(Option::is_none)
            && self.held[count..].iter().all(Option::is_none)
            && self.retained.tokens_match(&self.held[..count])
    }

    fn check_return(&self) -> Result<(), ActiveApicTransactionPlanError> {
        self.check_unlinked()?;
        if self.recovery != Recovery::Verified {
            return Err(ActiveApicTransactionPlanError::RecoveryIncomplete);
        }
        Ok(())
    }

    // Probe the actual return gate while the slot is zero. A different
    // rejection (e.g. missing tokens) does not count as a recovery block.
    fn blocked_recovery_return(&self) -> u8 {
        if self.check_return() != Err(ActiveApicTransactionPlanError::RecoveryIncomplete) {
            self.halt_retained(ActiveApicTransactionPlanError::AbortConflictAccepted);
        }
        1
    }

    fn check_unlinked(&self) -> Result<(), ActiveApicTransactionPlanError> {
        if !self.frame_tokens_complete() {
            return Err(ActiveApicTransactionPlanError::OfflineFrameInvalid);
        }
        if self.local_parent.0.load(Ordering::Acquire) != 0 {
            return Err(ActiveApicTransactionPlanError::ParentStillLinked);
        }
        Ok(())
    }

    fn audit_zone(&self) -> Result<PhysicalFrameBackendAccounting, ActiveApicTransactionPlanError> {
        let state = self
            .zone
            .audit()
            .map_err(|_| ActiveApicTransactionPlanError::RetainedZoneMismatch)?;
        if !state.is_consistent()
            || state.frame_size().bytes() != PAGE_BYTES
            || state.total_frames() != self.zone_frames
            || state.allocated_frames() != self.retained.frames.len() as u64
            || !self.frame_tokens_complete()
        {
            return Err(ActiveApicTransactionPlanError::RetainedZoneMismatch);
        }
        Ok(state)
    }

    // Do not propagate uncertain reachability to a caller that could drop
    // the stack-owned zone. Stop with the transaction and manager in scope.
    #[cold]
    #[inline(never)]
    fn halt_retained(&self, error: ActiveApicTransactionPlanError) -> ! {
        use crate::arch::x86_64::{debugcon, halt_forever, serial};
        serial::write_str("[FAIL] APIC retained transaction stopped: ");
        serial::write_str(error.as_str());
        serial::write_str(" held_tokens=");
        serial::write_dec_u64(self.held.iter().flatten().count() as u64);
        serial::write_str(" return_slots_used=");
        serial::write_dec_u64(self.retained.frames.iter().flatten().count() as u64);
        serial::write_str("\r\n");
        debugcon::write_str("[DEBUG] ZYROS_APIC_RETAINED_TRANSACTION_FAILED\r\n");
        halt_forever()
    }

    // Called only after independent validation of the live parent in abort.
    fn into_frame_slots(mut self) -> &'frames mut [Option<T>] {
        if let Err(error) = self.check_return() {
            self.halt_retained(error);
        }
        let slots = self.retained.frames;
        slots.swap_with_slice(&mut self.held[..slots.len()]);
        slots
    }

    // Borrow the transaction and its inventory until the hardware slot
    // is closed. The single-BSP, IF-clear boot contract excludes other
    // software writers. Neither borrow is a global lock for SMP.
    #[inline(never)]
    fn probe_live_parent(
        &mut self,
        candidate: ApicMmioCandidate,
        active: &PageTableInspector<'_>,
        direct_map: &DirectMapView,
        tables: &mut [PageTableFrameRecord],
    ) -> ParentAccess {
        if self.live_zero_cas || self.recovery != Recovery::Unattempted {
            self.halt_retained(ActiveApicTransactionPlanError::LiveParentCasFailed);
        }
        self.check_unlinked()
            .unwrap_or_else(|error| self.halt_retained(error));
        self.audit_zone()
            .unwrap_or_else(|error| self.halt_retained(error));
        let base = &self.retained.baseline;
        let parent = base.target_path.first_missing_parent().unwrap_or_else(|| {
            self.halt_retained(ActiveApicTransactionPlanError::InvalidPageTablePath)
        });
        let access = AuditedPathReader { direct_map, tables }
            .parent_access(active, base)
            .unwrap_or_else(|error| self.halt_retained(error));
        verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)
            .unwrap_or_else(|error| self.halt_retained(error));

        // SAFETY: parent_access just verified this exact table and index
        // in the current inventory, the unique path and the sole RW/S/NX
        // 4 KiB HHDM alias. All volatile walks have ended. No frame view
        // overlaps this word. The owner holds every token across the CAS.
        if !unsafe { compare_empty_parent(direct_map, parent) } {
            self.halt_retained(ActiveApicTransactionPlanError::LiveParentCasFailed);
        }
        verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)
            .unwrap_or_else(|error| self.halt_retained(error));
        self.live_zero_cas = true;
        access
    }

    // Child pointers are still installed only in the private slot.
    fn probe_parent_cas(
        &mut self,
        direct_map: &DirectMapView,
    ) -> Result<LinkedLocalSubtree<'_, 'frames, 'plans, T, B>, ActiveApicTransactionPlanError> {
        let base = &self.retained.baseline;
        let parent = base
            .target_path
            .first_missing_parent()
            .ok_or(ActiveApicTransactionPlanError::InvalidPageTablePath)?;
        let index = parent.entry_index as usize;
        let offset = index * PAGE_TABLE_ENTRY_BYTES;
        let address = direct_map
            .offset()
            .checked_add(parent.table_physical_address)
            .and_then(|table| table.checked_add(offset as u64))
            .ok_or(ActiveApicTransactionPlanError::ArithmeticOverflow)?;
        if !self.live_zero_cas
            || !self.frame_tokens_complete()
            || parent.raw_entry != 0
            || parent.table_level != self.retained.report.parent_level()
            || parent.entry_index != self.retained.report.parent_index()
            || !(2..=base.paging_state.paging_levels()).contains(&parent.table_level)
            || index >= PAGE_TABLE_ENTRY_COUNT
            || index != page_table_index(base.window.base().value(), parent.table_level)
            || parent.table_physical_address % PAGE_BYTES != 0
            || address % core::mem::align_of::<AtomicU64>() as u64 != 0
        {
            return Err(ActiveApicTransactionPlanError::ParentCasProbeFailed);
        }

        // The first token names the highest private table of the suffix.
        let child = self.retained.frame_addresses[0];
        let mask = ((1u64 << base.paging_state.physical_address_bits()) - 1) & !(PAGE_BYTES - 1);
        if child == 0 || child & !mask != 0 || child == parent.table_physical_address {
            return Err(ActiveApicTransactionPlanError::OfflineFrameInvalid);
        }
        probe_exact_zero_cas(self, child | PRESENT | WRITABLE | NX_BIT)
    }

    // Any live cycle must already have restored the absent path.
    // A rejected check never hands the slots to the clear/release path.
    #[inline(never)]
    fn abort(
        mut self,
        probe: &Result<ParentProbeReport, ActiveApicTransactionPlanError>,
        access: &ParentAccess,
        candidate: ApicMmioCandidate,
        active: &PageTableInspector<'_>,
        direct_map: &DirectMapView,
        storage: &mut [PageTableFrameRecord],
    ) -> &'frames mut [Option<T>] {
        // A pre-install error may still use audited cleanup. Once armed,
        // even an error accompanied by a zero readback must retain ownership.
        if !self.live_zero_cas {
            self.halt_retained(ActiveApicTransactionPlanError::LiveParentCasFailed);
        }
        if !self.recovery.permits_audit(probe.is_ok()) {
            self.halt_retained(ActiveApicTransactionPlanError::RecoveryIncomplete);
        }
        if let Err(error) = self.verify_detached(access, candidate, active, direct_map, storage) {
            self.halt_retained(error);
        }
        self.recovery = Recovery::Verified;
        self.into_frame_slots()
    }

    fn verify_detached(
        &self,
        access: &ParentAccess,
        candidate: ApicMmioCandidate,
        active: &PageTableInspector<'_>,
        direct_map: &DirectMapView,
        storage: &mut [PageTableFrameRecord],
    ) -> Result<(), ActiveApicTransactionPlanError> {
        self.check_unlinked()?;
        self.audit_zone()?;
        let base = &self.retained.baseline;
        if !covers_window(self.pre, base.window, base.tlb_state)
            || !covers_window(self.post, base.window, base.tlb_state)
        {
            return Err(ActiveApicTransactionPlanError::InvalidEvidence);
        }
        verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
        // Walk the software mappings before the fresh inventory and
        // atomic parent check. During a pause the TLB may still contain
        // translations, so never access either target through the window.
        if preflight_window(candidate, active)
            .map_err(ActiveApicTransactionPlanError::ActiveWindow)?
            != base.window
        {
            return Err(ActiveApicTransactionPlanError::OfflineActivePathChanged);
        }
        let tables = audit_reclaim_frames(
            active,
            direct_map,
            storage,
            base.report,
            &self.held[..self.retained.frames.len()],
        )?;
        let paths = inspect_active_apic_paths(active, direct_map, base.window, tables)?;
        let (target, leading) = paths;
        if !base.permits_abort(&target, &leading) {
            return Err(ActiveApicTransactionPlanError::OfflineActivePathChanged);
        }

        // Simulate a nonzero parent in a COPY of the walk. The live slot is
        // never touched. The positive check above guarantees a parent exists.
        let mut conflict = target;
        conflict.parent_slots[target.parent_slot_count as usize - 1].raw_entry |= PRESENT;
        if base.permits_abort(&conflict, &leading) {
            return Err(ActiveApicTransactionPlanError::AbortConflictAccepted);
        }
        verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
        let reader = AuditedPathReader { direct_map, tables };
        if reader.parent_access(active, base)? != *access {
            return Err(ActiveApicTransactionPlanError::ParentAccessInvalid);
        }
        verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
        // Keep ownership until the final independent acquire observes zero.
        let parent = target
            .first_missing_parent()
            .ok_or(ActiveApicTransactionPlanError::InvalidPageTablePath)?;
        reader.confirm_absent_parent(parent)
    }
}

// This type owns its storage. It cannot wrap a borrowed hardware slot.
// For an absent parent there is no valid A/D transition to merge. A single
// strong CAS rejects every nonzero value, even a duplicate installation.
struct LocalParentSlot(AtomicU64);

const ACCESSED: u64 = 1 << 5;
const DIRTY: u64 = 1 << 6;
const SOFTWARE: u64 = 1 << 9;

impl LocalParentSlot {
    #[inline(never)]
    fn try_install(&self, desired: u64) -> Result<u64, u64> {
        let entry = &self.0;
        entry.compare_exchange(0, desired, Ordering::AcqRel, Ordering::Acquire)
    }

    #[inline(never)]
    fn try_unlink(&self, installed: u64) -> Result<u64, u64> {
        self.0
            .compare_exchange(installed, 0, Ordering::AcqRel, Ordering::Acquire)
    }

    // Only for an installed, initially unaccessed non-leaf. A single
    // sticky 0 -> 1 transition is possible in this model. Preserve the
    // removed word for inspection and restore the originally empty slot.
    // A second mismatch (including a cleared A bit) is terminal.
    fn detach_parent(&self, installed: u64) -> Result<(u64, u8), u64> {
        // The caller has checked the child against the CPU address width.
        // Never authorize a detach from an empty or pre-marked baseline.
        let flags = PRESENT | WRITABLE | NX_BIT;
        if installed & (LOW_ENTRY_FLAG_MASK | NX_BIT) != flags || installed == flags {
            return Err(self.0.load(Ordering::Acquire));
        }
        match self.try_unlink(installed) {
            Ok(removed) => Ok((removed, 0)),
            Err(observed) if observed == (installed | ACCESSED) => {
                self.try_unlink(observed).map(|removed| (removed, 1))
            }
            Err(conflict) => Err(conflict),
        }
    }

    fn rejects_unchanged(&self, desired: u64, expected: u64) -> bool {
        self.try_install(desired) == Err(expected) && self.0.load(Ordering::Acquire) == expected
    }
}

// These private copies never own frames. Exercise the uncontended
// detach and reject drift both with and without a simulated Accessed bit.
#[inline(never)]
fn probe_detach_conflicts(desired: u64) -> Result<u8, ActiveApicTransactionPlanError> {
    let clean = LocalParentSlot(AtomicU64::new(desired));
    if clean.detach_parent(desired) != Ok((desired, 0)) || clean.0.load(Ordering::Acquire) != 0 {
        return Err(ActiveApicTransactionPlanError::ParentCasProbeFailed);
    }

    let mut rejected = 0;
    for delta in [DIRTY, SOFTWARE, NX_BIT, PAGE_BYTES] {
        for accessed in [0, ACCESSED] {
            let changed = (desired ^ delta) | accessed;
            let copy = LocalParentSlot(AtomicU64::new(changed));
            if copy.detach_parent(desired) != Err(changed)
                || copy.0.load(Ordering::Acquire) != changed
            {
                return Err(ActiveApicTransactionPlanError::ParentCasProbeFailed);
            }
            rejected += 1;
        }
    }
    Ok(rejected)
}

pub(crate) struct ParentProbeReport {
    pub(crate) conflicts: u8,
    pub(crate) held_tokens: u8,
    pub(crate) blocked_returns: u8,
    pub(crate) recovery_blocks: u8,
    pub(crate) linked_allocated: u64,
    pub(crate) linked_free: u64,
    pub(crate) linked_entries: usize,
    pub(crate) atomic_leaves: usize,
    pub(crate) simulated_accessed_retries: u8,
    pub(crate) detach_conflicts: u8,
    pub(crate) linked_invlpg: usize,
    pub(crate) detached_invlpg: usize,
}

// A successful install may cross a call boundary, but cannot outlive the
// issuing zone, frame tokens or plan buffers. This owns no hardware mapping.
// Dropping it does not unlink anything. Abort independently demands zero.
#[must_use = "verify the private subtree and explicitly detach it"]
struct LinkedLocalSubtree<
    'link,
    'frames,
    'plans,
    T: PhysicalFrameToken,
    B: PhysicalFrameBackend<FrameToken = T>,
> {
    owner: &'link mut UnpublishedApicTransaction<'frames, 'plans, T, B>,
    desired: u64,
    conflicts: u8,
    held_tokens: u8,
    blocked_returns: u8,
    recovery_blocks: u8,
}

#[inline(never)]
fn probe_exact_zero_cas<
    'link,
    'frames,
    'plans,
    T: PhysicalFrameToken,
    B: PhysicalFrameBackend<FrameToken = T>,
>(
    owner: &'link mut UnpublishedApicTransaction<'frames, 'plans, T, B>,
    desired: u64,
) -> Result<LinkedLocalSubtree<'link, 'frames, 'plans, T, B>, ActiveApicTransactionPlanError> {
    let slot = &owner.local_parent;
    owner.check_unlinked()?;
    if owner.recovery != Recovery::Unattempted {
        owner.halt_retained(ActiveApicTransactionPlanError::RecoveryIncomplete);
    }
    owner.recovery = Recovery::InstallArmed;
    let recovery_blocks = owner.blocked_recovery_return();
    if slot.try_install(desired) != Ok(0)
        || slot.0.load(Ordering::Acquire) != desired
        || !slot.rejects_unchanged(desired, desired)
    {
        return Err(ActiveApicTransactionPlanError::ParentCasProbeFailed);
    }

    let mut conflicts = 1u8;
    for observed in [
        ACCESSED,
        DIRTY,
        ACCESSED | DIRTY,
        SOFTWARE,
        desired & !NX_BIT,
        desired | ACCESSED | DIRTY,
    ] {
        let occupied = LocalParentSlot(AtomicU64::new(observed));
        if !occupied.rejects_unchanged(desired, observed) {
            return Err(ActiveApicTransactionPlanError::ParentCasProbeFailed);
        }
        conflicts += 1;
    }
    // Exercise the same gate that actually hands tokens back. A mismatched
    // unlink must leave the child word intact and the workspace empty.
    let linked = Err(ActiveApicTransactionPlanError::ParentStillLinked);
    if owner.check_return() != linked {
        return Err(ActiveApicTransactionPlanError::AbortConflictAccepted);
    }
    let mut blocked_returns = 1;
    let held_tokens = owner.held.iter().flatten().count() as u8;
    if slot.try_unlink(desired & !NX_BIT) != Err(desired)
        || slot.0.load(Ordering::Acquire) != desired
        || owner.check_return() != linked
    {
        return Err(ActiveApicTransactionPlanError::ParentCasProbeFailed);
    }
    blocked_returns += 1;
    Ok(LinkedLocalSubtree {
        owner,
        desired,
        conflicts,
        held_tokens,
        blocked_returns,
        recovery_blocks,
    })
}

impl<T: PhysicalFrameToken, B: PhysicalFrameBackend<FrameToken = T>>
    LinkedLocalSubtree<'_, '_, '_, T, B>
{
    // The linked scan uses the same scoped atomic reads as the active
    // path, but the private contents still require exact equality.
    #[inline(never)]
    fn verify_and_detach(
        self,
        candidate: ApicMmioCandidate,
        fresh: &PreparedActiveApicTransaction,
        direct_map: &DirectMapView,
    ) -> Result<ParentProbeReport, ActiveApicTransactionPlanError> {
        let Self {
            owner,
            desired,
            conflicts,
            held_tokens,
            blocked_returns,
            mut recovery_blocks,
        } = self;
        let slot = &owner.local_parent;
        if slot.0.load(Ordering::Acquire) != desired {
            owner.halt_retained(ActiveApicTransactionPlanError::ParentCasProbeFailed);
        }
        let base = &owner.retained.baseline;
        let linked_invlpg = invalidate_private_window(candidate, base, owner.post)
            .unwrap_or_else(|error| owner.halt_retained(error));
        let linked_zone = owner
            .audit_zone()
            .unwrap_or_else(|error| owner.halt_retained(error));
        let linked_entries = audit_offline_entries(
            fresh,
            &owner.held[..owner.retained.frames.len()],
            &owner.retained.frame_addresses,
            direct_map,
        )
        .unwrap_or_else(|error| owner.halt_retained(error));
        let detach_conflicts =
            probe_detach_conflicts(desired).unwrap_or_else(|error| owner.halt_retained(error));

        // Inject a deterministic A transition on the private parent only.
        // Never overwrite an unexpected word, even for fault simulation.
        let accessed = desired | ACCESSED;
        if slot
            .0
            .compare_exchange(desired, accessed, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
            || owner.check_return() != Err(ActiveApicTransactionPlanError::ParentStillLinked)
        {
            owner.halt_retained(ActiveApicTransactionPlanError::ParentCasProbeFailed);
        }
        let blocked_returns = blocked_returns + 1;
        let (removed, simulated_accessed_retries) =
            slot.detach_parent(desired).unwrap_or_else(|_| {
                owner.halt_retained(ActiveApicTransactionPlanError::ParentDetachConflict)
            });
        if removed != accessed || simulated_accessed_retries != 1 {
            owner.halt_retained(ActiveApicTransactionPlanError::ParentCasProbeFailed);
        }
        if owner.recovery != Recovery::InstallArmed {
            owner.halt_retained(ActiveApicTransactionPlanError::RecoveryIncomplete);
        }
        owner.recovery = Recovery::Detached;
        recovery_blocks += owner.blocked_recovery_return();

        // The pre-link batch has finished. Reuse its storage, rebuilding
        // every operation for the post-detach pass without a third array.
        owner.pre.fill_with(|| None);
        build_window_plans(owner.pre, base.window, base.tlb_state)
            .unwrap_or_else(|error| owner.halt_retained(error));
        let detached_invlpg = invalidate_private_window(candidate, base, owner.pre)
            .unwrap_or_else(|error| owner.halt_retained(error));
        if owner.recovery != Recovery::Detached
            || detached_invlpg != base.report.tlb_plan_count() as usize
        {
            owner.halt_retained(ActiveApicTransactionPlanError::RecoveryIncomplete);
        }
        owner.recovery = Recovery::Invalidated;
        recovery_blocks += owner.blocked_recovery_return();
        Ok(ParentProbeReport {
            conflicts,
            held_tokens,
            blocked_returns,
            recovery_blocks,
            linked_allocated: linked_zone.allocated_frames(),
            linked_free: linked_zone.available_frames(),
            linked_entries: linked_entries.entries,
            atomic_leaves: linked_entries.leaves,
            simulated_accessed_retries,
            detach_conflicts,
            linked_invlpg,
            detached_invlpg,
        })
    }
}

impl OfflineBaseline {
    fn permits_abort(&self, target: &PageTablePathPlan, leading: &PageTablePathPlan) -> bool {
        target.first_missing_parent().is_some()
            && target == &self.target_path
            && leading == &self.leading_guard_path
    }
}

// Recheck every frame before the first clear, including on builder failure.
// No third plan array is needed for this inventory.
pub(crate) fn audit_reclaim_frames<'a, T: PhysicalFrameToken>(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    storage: &'a mut [PageTableFrameRecord],
    expected: ActiveApicTransactionPlanReport,
    frames: &[Option<T>],
) -> Result<&'a [PageTableFrameRecord], ActiveApicTransactionPlanError> {
    // SAFETY: the experiment runs on the BSP at CPL0 before AP startup.
    let paging = unsafe { PagingCpuState::capture() };
    if activation::interrupts_enabled()
        || paging.validate().is_err()
        || !paging.nx_enabled()
        || paging.active_root_physical_address() != active.root_physical_address()
        || paging.paging_levels() != active.levels()
        || paging.physical_address_bits() != active.physical_address_bits()
    {
        return Err(ActiveApicTransactionPlanError::PagingCpuStateChanged);
    }
    if frames.is_empty()
        || frames.len() != expected.required_table_frames() as usize
        || frames.len() > MAX_PAGE_TABLE_PARENT_LEVELS
        || direct_map.frame_size().bytes() != PAGE_BYTES
    {
        return Err(ActiveApicTransactionPlanError::OfflineFrameCountMismatch);
    }
    let count = active
        .inventory_table_frames(storage)
        .map_err(|_| ActiveApicTransactionPlanError::PageTableInventoryFailed)?;
    if count == 0 || count != expected.active_table_frame_count() as usize {
        return Err(ActiveApicTransactionPlanError::PageTableInventoryFailed);
    }
    let tables = &storage[..count];
    audit_active_table_hhdm(active, direct_map, tables)?;
    let mut seen = [0u64; MAX_PAGE_TABLE_PARENT_LEVELS];
    for (index, slot) in frames.iter().enumerate() {
        let token = slot
            .as_ref()
            .ok_or(ActiveApicTransactionPlanError::OfflineFrameMissing)?;
        let address = token.start_address();
        if address == 0 || address % PAGE_BYTES != 0 {
            return Err(ActiveApicTransactionPlanError::OfflineFrameInvalid);
        }
        if seen[..index].contains(&address) {
            return Err(ActiveApicTransactionPlanError::OfflineFrameDuplicate);
        }
        validate_offline_mapping(active, direct_map, tables, address)?;
        seen[index] = address;
    }
    Ok(tables)
}

/// 02c-1a rechecks the private suffix under the original exclusive borrow.
/// 02c-1b independently plans both sides of a future publication.
/// 02c-2a exercises only a stack-local atomic slot before checked abort.
/// The caller audits all zone aliases first. No result authorizes publication.
#[inline(never)]
pub(crate) fn revalidate_retained_subtree<
    'frames,
    T: PhysicalFrameToken,
    B: PhysicalFrameBackend<FrameToken = T>,
>(
    retained: RetainedOfflineApicSubtree<'frames, T>,
    zone: &mut B,
    zone_frames: u64,
    candidate: ApicMmioCandidate,
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    active_table_storage: &mut [PageTableFrameRecord],
    zone_bases: (u64, u64),
    checkpoint: impl FnOnce(),
) -> Result<CheckedApicAbort<'frames, T>, ActiveApicTransactionPlanError> {
    if !retained.frame_tokens_complete() || direct_map.frame_size().bytes() != PAGE_BYTES {
        return Err(ActiveApicTransactionPlanError::OfflineFrameInvalid);
    }
    // Static workspace, not stack locals: see RetainedPlanWorkspace.
    // Reset both arrays so a repeated call keeps the all-`None`
    // precondition the plan builders enforce.
    let workspace = retained_plan_workspace();
    for slot in workspace.pre.iter_mut().chain(workspace.post.iter_mut()) {
        *slot = None;
    }
    let pre = &mut workspace.pre;
    let post = &mut workspace.post;
    let fresh =
        prepare_active_transaction(candidate, active, direct_map, active_table_storage, pre)?;
    if fresh.baseline() != retained.baseline
        || fresh.target_path.first_missing_parent().is_none()
        || fresh.target_path.missing_table_count as usize != retained.frames.len()
    {
        return Err(ActiveApicTransactionPlanError::OfflineActivePathChanged);
    }

    // The exact ordered addresses were unique at construction. Exclude every
    // one from the refreshed inventory before opening even the first view.
    let active_tables = &active_table_storage[..fresh.report.active_table_frame_count as usize];
    for &address in &retained.frame_addresses[..retained.frames.len()] {
        validate_offline_mapping(active, direct_map, active_tables, address)?;
    }
    let checked = audit_offline_entries(
        &fresh,
        retained.frames,
        &retained.frame_addresses,
        direct_map,
    )?;

    // Build the second set independently. Verify the planned operations
    // against contiguous addresses, including both guards, before probing.
    let window = fresh.window;
    let cpu = fresh.tlb_state;
    let pre_plans = fresh.report.tlb_plan_count() as usize;
    let post_plans = build_window_plans(post, window, cpu)?;
    if pre_plans != post_plans
        || !covers_window(pre, window, cpu)
        || !covers_window(post, window, cpu)
    {
        return Err(ActiveApicTransactionPlanError::TlbPairAuditFailed);
    }

    // Corrupt only local plan slots. The window always has at least one
    // target between the guards. The swap preserves the total plan count.
    let target = pre[1].take();
    let gap_rejected = !covers_window(pre, window, cpu);
    pre[1] = target;
    post.swap(0, post_plans - 1);
    let swap_rejected = !covers_window(post, window, cpu);
    post.swap(0, post_plans - 1);
    if !gap_rejected
        || !swap_rejected
        || !covers_window(pre, window, cpu)
        || !covers_window(post, window, cpu)
    {
        return Err(ActiveApicTransactionPlanError::TlbPairAuditFailed);
    }
    verify_cpu_state(
        candidate,
        fresh.evidence.pat_snapshot(),
        fresh.paging_state,
        fresh.tlb_state,
    )?;
    // Transfer only after preflight. Keep the bounded storage out of the
    // offline builder's result and the outer Buddy stack frame.
    let mut held = core::array::from_fn(|_| None);
    held[..retained.frames.len()].swap_with_slice(retained.frames);
    #[cfg_attr(feature = "qemu-apic-publication-test", allow(unused_mut))]
    let mut pending = UnpublishedApicTransaction {
        zone,
        zone_frames,
        retained,
        pre,
        post,
        held,
        local_parent: LocalParentSlot(AtomicU64::new(0)),
        recovery: Recovery::Unattempted,
        #[cfg(feature = "qemu-lapic-version-test")]
        lapic_version: None,
        #[cfg(feature = "qemu-lapic-isr-test")]
        lapic_isr: None,
        #[cfg(feature = "qemu-lapic-isr-test")]
        lapic_timer: None,
        #[cfg(feature = "qemu-ioapic-discovery-test")]
        ioapic_sample: None,
        live_zero_cas: false,
    };
    // Abort may return tokens only after both the live and local checks.
    // A stuck local link deliberately stops boot without returning tokens.
    let pre_invlpg = invalidate_private_window(candidate, &pending.retained.baseline, pending.pre)
        .unwrap_or_else(|error| pending.halt_retained(error));
    // The terminal image consumes the owner and cannot enter cleanup.
    #[cfg(feature = "qemu-apic-publication-test")]
    {
        publication::run(
            pending,
            candidate,
            active,
            direct_map,
            active_table_storage,
            &fresh,
            zone_bases,
            checked.entries,
            pre_invlpg,
            checkpoint,
        )
    }
    #[cfg(not(feature = "qemu-apic-publication-test"))]
    {
        let access = pending.probe_live_parent(
            candidate,
            active,
            direct_map,
            &mut active_table_storage[..fresh.report.active_table_frame_count as usize],
        );
        let live_zero_cas = pending.live_zero_cas;
        let cas_probe = pending
            .probe_parent_cas(direct_map)
            .and_then(|link| link.verify_and_detach(candidate, &fresh, direct_map));
        // A failed private probe never authorizes a live write. On success
        // move the entire owner into the live cycle. Only a verified unmap
        // returns it for the independent final audit and slot handoff.
        let pending = if cas_probe.is_ok() {
            publication::cycle(
                pending,
                candidate,
                active,
                direct_map,
                active_table_storage,
                zone_bases,
                &access,
                checkpoint,
            )
        } else {
            pending
        };
        #[cfg(feature = "qemu-lapic-version-test")]
        let lapic_version = pending.lapic_version;
        #[cfg(feature = "qemu-lapic-isr-test")]
        let lapic_isr = pending.lapic_isr;
        #[cfg(feature = "qemu-lapic-isr-test")]
        let lapic_timer = pending.lapic_timer;
        #[cfg(feature = "qemu-ioapic-discovery-test")]
        let ioapic_sample = pending.ioapic_sample;
        let slots = pending.abort(
            &cas_probe,
            &access,
            candidate,
            active,
            direct_map,
            active_table_storage,
        );
        Ok(CheckedApicAbort {
            #[cfg(feature = "qemu-lapic-version-test")]
            lapic_version,
            #[cfg(feature = "qemu-lapic-isr-test")]
            lapic_isr,
            #[cfg(feature = "qemu-lapic-isr-test")]
            lapic_timer,
            #[cfg(feature = "qemu-ioapic-discovery-test")]
            ioapic_sample,
            slots,
            cas_probe,
            entries_checked: checked.entries,
            pre_plans,
            pre_invlpg,
            live_zero_cas,
            parent_aliases: access.aliases,
            parent_edges: access.edges,
            post_plans,
            gap_rejected,
            swap_rejected,
        })
    }
}

fn page_table_index(address: u64, level: u8) -> usize {
    let shift = 12 + 9 * (level as u32 - 1);
    ((address >> shift) & 0x1ff) as usize
}

/// Exercise write access without making a child reachable. This is a
/// real active-table RMW even though the paging word stays non-present.
///
/// # Safety
/// The caller must just have validated the exact live parent in a unique
/// writable HHDM mapping. Keep its page mapped, IF clear and all other
/// software access excluded for the entire atomic borrow.
#[inline(never)]
unsafe fn compare_empty_parent(direct_map: &DirectMapView, parent: PageTableParentSlot) -> bool {
    let index = parent.entry_index as usize;
    if parent.raw_entry != 0
        || !(2..=5).contains(&parent.table_level)
        || index >= PAGE_TABLE_ENTRY_COUNT
        || direct_map.frame_size().bytes() != PAGE_BYTES
    {
        return false;
    }
    // SAFETY: the caller audited this page. The direct map also checks
    // the physical base, overflow and canonicality of the entire page.
    let Ok(entries) = (unsafe { direct_map.mapped_page_entries(parent.table_physical_address) })
    else {
        return false;
    };
    let slot = entries.as_ptr().wrapping_add(index);
    if !(slot as usize).is_multiple_of(core::mem::align_of::<AtomicU64>()) {
        return false;
    }
    // SAFETY: aligned, in-bounds, live RW word. The reference ends here.
    // No caller-supplied replacement, retry, plain store or fallback.
    let word = unsafe { AtomicU64::from_ptr(slot) };
    word.compare_exchange(0, 0, Ordering::AcqRel, Ordering::Acquire) == Ok(0)
        && word.load(Ordering::Acquire) == 0
}

fn build_window_plans(
    plans: &mut WindowPlans,
    window: ApicMmioWindow,
    cpu: TlbCpuState,
) -> Result<usize, ActiveApicTransactionPlanError> {
    let expected = window
        .page_count()
        .checked_add(APIC_GUARD_PAGE_COUNT)
        .ok_or(ActiveApicTransactionPlanError::ArithmeticOverflow)?;
    if expected > plans.len() || window.page_count() == 0 || plans.iter().any(Option::is_some) {
        return Err(ActiveApicTransactionPlanError::InvalidEvidence);
    }

    let mut count = 0usize;
    append_current_page_invlpg_plan(plans, &mut count, window.leading_guard(), cpu)?;
    for index in 0..window.page_count() {
        let address = window
            .page_at(index)
            .ok_or(ActiveApicTransactionPlanError::ArithmeticOverflow)?;
        append_current_page_invlpg_plan(plans, &mut count, address, cpu)?;
    }
    append_current_page_invlpg_plan(plans, &mut count, window.trailing_guard(), cpu)?;
    if count != expected || plans[..count].iter().any(Option::is_none) {
        return Err(ActiveApicTransactionPlanError::TlbPlanFailed);
    }
    Ok(count)
}

// Walk the reserved interval independently of the builder's page_at loop.
fn covers_window(plans: &WindowPlans, window: ApicMmioWindow, cpu: TlbCpuState) -> bool {
    let count = window.page_count() + APIC_GUARD_PAGE_COUNT;
    if count > plans.len() || plans[count..].iter().any(Option::is_some) {
        return false;
    }
    let mut address = window.leading_guard().value();
    for slot in &plans[..count] {
        let Some(plan) = slot else {
            return false;
        };
        if !plan.matches_current_page(cpu, address) {
            return false;
        }
        let Some(next) = address.checked_add(PAGE_BYTES) else {
            return false;
        };
        address = next;
    }
    address == window.reserved_end_exclusive()
}

fn append_current_page_invlpg_plan(
    plans: &mut WindowPlans,
    plan_count: &mut usize,
    address: VirtualAddress,
    cpu: TlbCpuState,
) -> Result<(), ActiveApicTransactionPlanError> {
    let plan = tlb::plan_invalidation(
        TlbInvalidationRequest::Page {
            linear_address: address.value(),
            pcid: cpu.current_pcid(),
            include_global: true,
        },
        cpu,
    )
    .map_err(|_| ActiveApicTransactionPlanError::TlbPlanFailed)?;

    if plan.strategy() != TlbInvalidationStrategy::InvlpgCurrentPage {
        return Err(ActiveApicTransactionPlanError::UnsupportedTlbStrategy);
    }

    let slot = plans
        .get_mut(*plan_count)
        .ok_or(ActiveApicTransactionPlanError::TlbPlanFailed)?;
    *slot = Some(plan);
    *plan_count = (*plan_count)
        .checked_add(1)
        .ok_or(ActiveApicTransactionPlanError::TlbPlanFailed)?;
    Ok(())
}

fn audit_active_table_hhdm(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    active_tables: &[PageTableFrameRecord],
) -> Result<(), ActiveApicTransactionPlanError> {
    let mut executable_count = 0u16;
    let mut first_executable = None;

    for record in active_tables.iter().copied() {
        let virtual_address = direct_map
            .offset()
            .checked_add(record.physical_address())
            .ok_or(ActiveApicTransactionPlanError::ArithmeticOverflow)?;
        let translation = active
            .translate(VirtualAddress::new(virtual_address))
            .map_err(|_| ActiveApicTransactionPlanError::ActiveTableHhdmUnavailable)?
            .ok_or(ActiveApicTransactionPlanError::ActiveTableHhdmUnavailable)?;
        if translation.physical_address().value() != record.physical_address() {
            return Err(ActiveApicTransactionPlanError::ActiveTableHhdmMismatch);
        }
        let permissions = translation.permissions();
        if !permissions.is_writable() {
            return Err(ActiveApicTransactionPlanError::ActiveTableHhdmNotWritable);
        }
        if permissions.is_user_accessible() {
            return Err(ActiveApicTransactionPlanError::ActiveTableHhdmUserAccessible);
        }
        if permissions.is_executable() {
            executable_count = executable_count
                .checked_add(1)
                .ok_or(ActiveApicTransactionPlanError::InvalidEvidence)?;
            if first_executable.is_none() {
                first_executable = Some((
                    record.physical_address(),
                    virtual_address,
                    translation.page_size_bytes(),
                ));
            }
        }
    }

    if let Some((physical_address, virtual_address, leaf_bytes)) = first_executable {
        return Err(ActiveApicTransactionPlanError::ActiveTableHhdmExecutable {
            executable_count,
            first_physical_address: physical_address,
            first_virtual_address: virtual_address,
            first_leaf_bytes: leaf_bytes,
        });
    }

    Ok(())
}

// Identity of the sole 4 KiB HHDM leaf mapping the parent frame.
// No raw pointer or permission to write survives the observation.
#[derive(PartialEq, Eq)]
struct ParentAccess {
    leaf_table: u64,
    leaf_bits: u64,
    leaf_index: u16,
    pat_index: u8,
    aliases: u8,
    edges: u8,
}

// Only the APIC walker uses this view. The inventory and permission walk
// finish before the first load. No atomic reference escapes a single load.
struct AuditedPathReader<'a> {
    direct_map: &'a DirectMapView,
    tables: &'a [PageTableFrameRecord],
}

impl AuditedPathReader<'_> {
    fn load(
        &self,
        table: u64,
        level: u8,
        index: usize,
    ) -> Result<u64, ActiveApicTransactionPlanError> {
        if index >= PAGE_TABLE_ENTRY_COUNT
            || self.direct_map.frame_size().bytes() != PAGE_BYTES
            || !self
                .tables
                .iter()
                .any(|record| record.physical_address() == table && record.level() == level)
        {
            return Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
        }
        // SAFETY: the current root inventory and HHDM audit cover this exact
        // table page. The BSP keeps the hierarchy live with IF clear, before
        // AP startup. No software writer runs during this read-only walk.
        let entries = unsafe { self.direct_map.mapped_page_entries(table) }
            .map_err(|_| ActiveApicTransactionPlanError::InvalidPageTablePath)?;
        // SAFETY: this table is still in the live audited inventory.
        unsafe { load_table_word(entries, index) }
    }

    // Inventory deduplicates shared tables. Reject a second incoming
    // edge at ANY depth on the target path, including shared ancestors.
    // The root named by CR3 has no incoming table edges.
    #[inline(never)]
    fn unique_parent_edges(
        &self,
        path: &PageTablePathPlan,
        levels: u8,
        mask: u64,
    ) -> Result<u8, ActiveApicTransactionPlanError> {
        let invalid = ActiveApicTransactionPlanError::ParentAccessInvalid;
        let parent = path.first_missing_parent().ok_or(invalid)?;
        let depth = levels.checked_sub(parent.table_level).ok_or(invalid)?;
        if depth as usize >= MAX_PAGE_TABLE_PARENT_LEVELS || path.parent_slot_count != depth + 1 {
            return Err(invalid);
        }
        if depth == 0 {
            return Ok(0);
        }
        let mut seen = 0u8;
        for record in self.tables {
            let level = record.level();
            if level <= parent.table_level {
                continue;
            }
            let step = levels.checked_sub(level).ok_or(invalid)? as usize;
            let source = path.parent_slots[step];
            let child = path.parent_slots[step + 1].table_physical_address;
            let table = record.physical_address();
            // SAFETY: the fresh inventory and HHDM permission audit cover
            // this page. The BSP is the sole software walker with IF clear.
            let entries =
                unsafe { self.direct_map.mapped_page_entries(table) }.map_err(|_| invalid)?;
            for index in 0..PAGE_TABLE_ENTRY_COUNT {
                // SAFETY: no mutable window or writer overlaps the load.
                let word = unsafe { load_table_word(entries, index) }?;
                if word & (PRESENT | HUGE_PAGE) != PRESENT || word & mask != child {
                    continue;
                }
                let bit = 1u8 << step;
                if seen & bit != 0
                    || source.table_level != level
                    || source.table_physical_address != table
                    || source.entry_index as usize != index
                    || source.raw_entry != word
                {
                    return Err(invalid);
                }
                seen |= bit;
            }
        }
        if seen != (1u8 << depth) - 1 {
            return Err(invalid);
        }
        Ok(depth)
    }

    #[inline(never)]
    fn parent_access(
        &self,
        active: &PageTableInspector<'_>,
        base: &OfflineBaseline,
    ) -> Result<ParentAccess, ActiveApicTransactionPlanError> {
        let access = self.parent_alias(active, base)?;
        let parent = base
            .target_path
            .first_missing_parent()
            .ok_or(ActiveApicTransactionPlanError::ParentAccessInvalid)?;
        let table = parent.table_physical_address;
        let level = parent.table_level;
        let index = parent.entry_index as usize;
        if self.load(table, level, index)? != 0 {
            return Err(ActiveApicTransactionPlanError::ParentAccessInvalid);
        }
        Ok(access)
    }

    // A present parent also needs the same identity and exclusive path.
    // The caller checks its current word separately for each transition.
    fn parent_alias(
        &self,
        active: &PageTableInspector<'_>,
        base: &OfflineBaseline,
    ) -> Result<ParentAccess, ActiveApicTransactionPlanError> {
        let invalid = ActiveApicTransactionPlanError::ParentAccessInvalid;
        let path = &base.target_path;
        let parent = path.first_missing_parent().ok_or(invalid)?;
        let table = parent.table_physical_address;
        let level = parent.table_level;
        let index = parent.entry_index as usize;
        if path.parent_slots[0].table_physical_address != active.root_physical_address()
            || !(2..=active.levels()).contains(&level)
            || index != page_table_index(base.window.base().value(), level)
            || table != base.report.target_missing_parent_table()
            || parent.entry_index != base.report.target_missing_parent_index()
        {
            return Err(invalid);
        }

        // One record suffices. A second alias overflows the inventory
        // and rejects the entire observation, never accepting a prefix.
        let mut leaf = [PageTableLeafRecord::EMPTY; 1];
        let aliases = active
            .collect_physical_aliases(table, PAGE_BYTES, &mut leaf)
            .map_err(|_| invalid)?;
        let alias = leaf[0];
        let address = self.direct_map.offset().checked_add(table).ok_or(invalid)?;
        let permissions = alias.permissions();
        if aliases != 1
            || alias.virtual_base() != address
            || alias.physical_base() != table
            || alias.page_size_bytes() != PAGE_BYTES
            || !permissions.is_writable()
            || permissions.is_user_accessible()
            || permissions.is_executable()
            || base.pat.entry_at(alias.pat_index()) != Some(PatMemoryType::WriteBack)
            || alias.entry_index() != leaf_index(VirtualAddress::new(address)) as usize
        {
            return Err(invalid);
        }
        let mask = ((1u64 << active.physical_address_bits()) - 1) & !(PAGE_BYTES - 1);
        let edges = self.unique_parent_edges(path, active.levels(), mask)?;
        // Only after the volatile alias walk has ended. Recheck the HHDM
        // leaf using a scoped Acquire load.
        if self.load(alias.table_physical_address(), 1, alias.entry_index())? != alias.raw_entry() {
            return Err(invalid);
        }
        Ok(ParentAccess {
            leaf_table: alias.table_physical_address(),
            // Only hardware A/D updates may differ between observations.
            leaf_bits: alias.raw_entry() & !(ACCESSED | DIRTY),
            leaf_index: alias.entry_index() as u16,
            pat_index: alias.pat_index(),
            aliases: aliases as u8,
            edges,
        })
    }

    fn verify_empty_leaf_slot(
        &self,
        table: u64,
        address: VirtualAddress,
    ) -> Result<(), ActiveApicTransactionPlanError> {
        if self.load(table, 1, leaf_index(address) as usize)? != 0 {
            return Err(ActiveApicTransactionPlanError::TargetLeafAlreadyOccupied);
        }
        Ok(())
    }

    fn confirm_absent_parent(
        &self,
        parent: PageTableParentSlot,
    ) -> Result<(), ActiveApicTransactionPlanError> {
        let table = parent.table_physical_address;
        let level = parent.table_level;
        let index = parent.entry_index as usize;
        // The parent is above the leaf level. Neither malformed coordinate
        // may reach a memory access. Exercise the same gate as the live walk.
        let invalid = Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
        if level < 2
            || self.load(table, 1, index) != invalid
            || self.load(table, level, PAGE_TABLE_ENTRY_COUNT) != invalid
        {
            return Err(ActiveApicTransactionPlanError::InvalidEvidence);
        }
        if parent.raw_entry != 0 || self.load(table, level, index)? != 0 {
            return Err(ActiveApicTransactionPlanError::OfflineActivePathChanged);
        }
        Ok(())
    }
}

/// # Safety
/// The pointer must cover one live, audited 4 KiB HHDM page of table
/// storage. Keep that page mapped and writable for the entire load. No
/// simultaneous non-atomic write or exclusive frame window is permitted.
#[inline]
unsafe fn load_table_word(
    entries: core::ptr::NonNull<u64>,
    index: usize,
) -> Result<u64, ActiveApicTransactionPlanError> {
    if index >= PAGE_TABLE_ENTRY_COUNT {
        return Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
    }
    let slot = entries.as_ptr().wrapping_add(index);
    if !(slot as usize).is_multiple_of(core::mem::align_of::<AtomicU64>()) {
        return Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
    }
    // SAFETY: the caller proves the page lifetime and access contract.
    // The aligned in-page reference lasts for this one Acquire load.
    Ok(unsafe { AtomicU64::from_ptr(slot) }.load(Ordering::Acquire))
}

fn inspect_active_apic_paths(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    window: ApicMmioWindow,
    active_tables: &[PageTableFrameRecord],
) -> Result<(PageTablePathPlan, PageTablePathPlan), ActiveApicTransactionPlanError> {
    let reader = AuditedPathReader {
        direct_map,
        tables: active_tables,
    };
    let target = inspect_page_table_path(active, &reader, window.base())?;

    // The 2 MiB-aligned base and bounded maximum window keep every target page
    // and the trailing guard in the same final-level table.
    if target.leaf_table_present() {
        for index in 0..window.page_count() {
            let address = window
                .page_at(index)
                .ok_or(ActiveApicTransactionPlanError::ArithmeticOverflow)?;
            reader.verify_empty_leaf_slot(target.leaf_table_physical_address, address)?;
        }
        reader
            .verify_empty_leaf_slot(target.leaf_table_physical_address, window.trailing_guard())?;
    }

    // The leading guard lies in the preceding 2 MiB span. It is never used to
    // allocate a table, but its existing path (if any) must be structurally
    // valid and its leaf slot must be exactly zero.
    let leading = inspect_page_table_path(active, &reader, window.leading_guard())?;

    Ok((target, leading))
}

fn inspect_page_table_path(
    active: &PageTableInspector<'_>,
    reader: &AuditedPathReader<'_>,
    address: VirtualAddress,
) -> Result<PageTablePathPlan, ActiveApicTransactionPlanError> {
    let physical_mask = ((1u64 << active.physical_address_bits()) - 1) & !(PAGE_BYTES - 1);
    let mut plan = PageTablePathPlan::EMPTY;
    plan.leaf_index = leaf_index(address);
    let mut table_physical = active.root_physical_address();

    for level in (2..=active.levels()).rev() {
        let shift = 12 + 9 * (level as u32 - 1);
        let index = ((address.value() >> shift) & 0x1ff) as usize;
        let entry = reader.load(table_physical, level, index)?;

        let slot_index = plan.parent_slot_count as usize;
        let slot = plan
            .parent_slots
            .get_mut(slot_index)
            .ok_or(ActiveApicTransactionPlanError::InvalidPageTablePath)?;
        *slot = PageTableParentSlot {
            table_physical_address: table_physical,
            table_level: level,
            entry_index: index as u16,
            raw_entry: entry,
        };
        plan.parent_slot_count = plan
            .parent_slot_count
            .checked_add(1)
            .ok_or(ActiveApicTransactionPlanError::InvalidPageTablePath)?;

        if entry & PRESENT == 0 {
            if entry != 0 {
                return Err(ActiveApicTransactionPlanError::NonzeroNonPresentEntry);
            }
            plan.first_missing_level = level;
            let mut child_level = level - 1;
            while child_level >= 1 {
                let slot = plan
                    .missing_table_levels
                    .get_mut(plan.missing_table_count as usize)
                    .ok_or(ActiveApicTransactionPlanError::InvalidPageTablePath)?;
                *slot = child_level;
                plan.missing_table_count = plan
                    .missing_table_count
                    .checked_add(1)
                    .ok_or(ActiveApicTransactionPlanError::InvalidPageTablePath)?;
                if child_level == 1 {
                    break;
                }
                child_level -= 1;
            }
            return Ok(plan);
        }

        if entry & !(physical_mask | LOW_ENTRY_FLAG_MASK | NX_BIT) != 0 {
            return Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
        }
        if entry & HUGE_PAGE != 0 {
            return Err(ActiveApicTransactionPlanError::LargePageInReservedWindow);
        }
        if entry & WRITABLE == 0 {
            return Err(ActiveApicTransactionPlanError::ParentNotWritable);
        }
        if entry & USER_ACCESSIBLE != 0 {
            return Err(ActiveApicTransactionPlanError::ParentUserAccessible);
        }

        let child = entry & physical_mask;
        if child == 0 || !child.is_multiple_of(PAGE_BYTES) {
            return Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
        }
        // The next parent or leaf load verifies membership at its own level.
        table_physical = child;
    }

    plan.leaf_table_physical_address = table_physical;
    reader.verify_empty_leaf_slot(table_physical, address)?;
    Ok(plan)
}

const fn leaf_index(address: VirtualAddress) -> u16 {
    ((address.value() >> 12) & 0x1ff) as u16
}
