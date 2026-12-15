// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only preparation for the active-root APIC mapping transaction.
//!
//! Gate A.2.2.1 and A.2.2.2-02a prove the read-only prerequisites for a later
//! PTE publication commit:
//! a complete active-table inventory, writable supervisor HHDM aliases for
//! the existing table pages, an empty target/guard window, zero pre-existing
//! APIC physical aliases, a fresh exact-UC PAT token, the exact number of
//! missing intermediate tables, and local INVLPG plans for every target page
//! and both unmapped guard pages.
//! It deliberately performs no PTE writes and executes no TLB instruction.

use crate::arch::x86_64::{
    activation::{self, PagingCpuState},
    direct_map::DirectMapView,
    paging_inspect::{PageTableFrameRecord, PageTableInspector, PageTableLeafRecord},
    tlb::{
        self, TlbCpuState, TlbInvalidationPlan, TlbInvalidationRequest, TlbInvalidationStrategy,
    },
};
use crate::memory::VirtualAddress;

use super::{
    active_apic_mapping::{
        preflight_window, ApicActiveWindowError, ApicMmioWindow, MAX_APIC_MMIO_PAGES,
    },
    apic_mapping::{ApicMmioCandidate, ApicMmioMappingError},
    APIC_ALIAS_RECORD_CAPACITY,
};

const PAGE_BYTES: u64 = 4096;
const APIC_GUARD_PAGE_COUNT: usize = 2;
const MAX_APIC_TLB_PLAN_COUNT: usize = MAX_APIC_MMIO_PAGES + APIC_GUARD_PAGE_COUNT;
const PRESENT: u64 = 1 << 0;
const WRITABLE: u64 = 1 << 1;
const USER_ACCESSIBLE: u64 = 1 << 2;
const HUGE_PAGE: u64 = 1 << 7;
const NX_BIT: u64 = 1 << 63;
const LOW_ENTRY_FLAG_MASK: u64 = 0x0fff;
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

    const fn leaf_table_present(self) -> bool {
        self.leaf_table_physical_address != 0
    }

    const fn missing_level_mask(self) -> u8 {
        let mut mask = 0u8;
        let mut index = 0usize;
        while index < self.missing_table_count as usize {
            mask |= 1u8 << self.missing_table_levels[index];
            index += 1;
        }
        mask
    }

    const fn first_missing_parent(self) -> Option<PageTableParentSlot> {
        if self.first_missing_level == 0 || self.parent_slot_count == 0 {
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
    UnsupportedTlbStrategy,
    PatSnapshotChanged,
    InvalidEvidence,
    ArithmeticOverflow,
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
            Self::ActiveWindow(error) => error.as_str(),
            Self::Evidence(error) => error.as_str(),
        }
    }
}

/// Prepare a bounded active-root transaction plan without mutating the root.
///
/// The caller must be on the BSP before any AP is online, with interrupts
/// disabled and no concurrent page-table/PAT writer. `active_table_storage`
/// must be large enough for a complete inventory; a truncated inventory is
/// never accepted.
#[inline(never)]
pub(crate) fn prepare_active_transaction_plan(
    candidate: ApicMmioCandidate,
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    active_table_storage: &mut [PageTableFrameRecord],
) -> Result<ActiveApicTransactionPlanReport, ActiveApicTransactionPlanError> {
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

    // Prepare every invalidation plan before a future implementation is
    // allowed to publish a PTE. Include both guard pages as well as every
    // target page, and retain the plans only long enough to prove the strategy.
    // This gate remains read-only: it does not execute any plan.
    let expected_plan_count = window
        .page_count()
        .checked_add(APIC_GUARD_PAGE_COUNT)
        .ok_or(ActiveApicTransactionPlanError::ArithmeticOverflow)?;
    if expected_plan_count > MAX_APIC_TLB_PLAN_COUNT {
        return Err(ActiveApicTransactionPlanError::InvalidEvidence);
    }

    let mut plans: [Option<TlbInvalidationPlan>; MAX_APIC_TLB_PLAN_COUNT] =
        core::array::from_fn(|_| None);
    let mut plan_count = 0usize;

    append_current_page_invlpg_plan(
        &mut plans,
        &mut plan_count,
        window.leading_guard(),
        cpu_before,
    )?;
    for index in 0..window.page_count() {
        let address = window
            .page_at(index)
            .ok_or(ActiveApicTransactionPlanError::ArithmeticOverflow)?;
        append_current_page_invlpg_plan(&mut plans, &mut plan_count, address, cpu_before)?;
    }
    append_current_page_invlpg_plan(
        &mut plans,
        &mut plan_count,
        window.trailing_guard(),
        cpu_before,
    )?;

    if plan_count != expected_plan_count || plans[..plan_count].iter().any(Option::is_none) {
        return Err(ActiveApicTransactionPlanError::TlbPlanFailed);
    }

    let pat_after = candidate
        .capture_pat_snapshot()
        .map_err(ActiveApicTransactionPlanError::Evidence)?;
    if pat_after != evidence.pat_snapshot() {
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

    let target_missing_parent = target_path.first_missing_parent();
    let leading_missing_parent = leading_guard_path.first_missing_parent();

    Ok(ActiveApicTransactionPlanReport {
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
    })
}

fn append_current_page_invlpg_plan(
    plans: &mut [Option<TlbInvalidationPlan>; MAX_APIC_TLB_PLAN_COUNT],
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

fn inspect_active_apic_paths(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    window: ApicMmioWindow,
    active_tables: &[PageTableFrameRecord],
) -> Result<(PageTablePathPlan, PageTablePathPlan), ActiveApicTransactionPlanError> {
    let target = inspect_page_table_path(active, direct_map, window.base(), active_tables)?;

    // The 2 MiB-aligned base and bounded maximum window keep every target page
    // and the trailing guard in the same final-level table.
    if target.leaf_table_present() {
        for index in 0..window.page_count() {
            let address = window
                .page_at(index)
                .ok_or(ActiveApicTransactionPlanError::ArithmeticOverflow)?;
            verify_empty_leaf_slot(direct_map, target.leaf_table_physical_address, address)?;
        }
        verify_empty_leaf_slot(
            direct_map,
            target.leaf_table_physical_address,
            window.trailing_guard(),
        )?;
    }

    // The leading guard lies in the preceding 2 MiB span. It is never used to
    // allocate a table, but its existing path (if any) must be structurally
    // valid and its leaf slot must be exactly zero.
    let leading = inspect_page_table_path(
        active,
        direct_map,
        window.leading_guard(),
        active_tables,
    )?;

    Ok((target, leading))
}

fn inspect_page_table_path(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    address: VirtualAddress,
    active_tables: &[PageTableFrameRecord],
) -> Result<PageTablePathPlan, ActiveApicTransactionPlanError> {
    let physical_mask = ((1u64 << active.physical_address_bits()) - 1) & !(PAGE_BYTES - 1);
    let mut plan = PageTablePathPlan::EMPTY;
    plan.leaf_index = leaf_index(address);
    let mut table_physical = active.root_physical_address();

    for level in (2..=active.levels()).rev() {
        let shift = 12 + 9 * (level as u32 - 1);
        let index = ((address.value() >> shift) & 0x1ff) as usize;
        let entries = unsafe { direct_map.mapped_page_entries(table_physical) }
            .map_err(|_| ActiveApicTransactionPlanError::InvalidPageTablePath)?;
        let entry = unsafe { entries.as_ptr().add(index).read_volatile() };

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
        if child == 0 || child % PAGE_BYTES != 0 {
            return Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
        }
        if !active_tables
            .iter()
            .any(|record| record.physical_address() == child && record.level() == level - 1)
        {
            return Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
        }
        table_physical = child;
    }

    plan.leaf_table_physical_address = table_physical;
    verify_empty_leaf_slot(direct_map, table_physical, address)?;
    Ok(plan)
}

fn verify_empty_leaf_slot(
    direct_map: &DirectMapView,
    table_physical: u64,
    address: VirtualAddress,
) -> Result<(), ActiveApicTransactionPlanError> {
    let entries = unsafe { direct_map.mapped_page_entries(table_physical) }
        .map_err(|_| ActiveApicTransactionPlanError::InvalidPageTablePath)?;
    let index = leaf_index(address) as usize;
    let entry = unsafe { entries.as_ptr().add(index).read_volatile() };
    if entry != 0 {
        return Err(ActiveApicTransactionPlanError::TargetLeafAlreadyOccupied);
    }
    Ok(())
}

const fn leaf_index(address: VirtualAddress) -> u16 {
    ((address.value() >> 12) & 0x1ff) as u16
}
