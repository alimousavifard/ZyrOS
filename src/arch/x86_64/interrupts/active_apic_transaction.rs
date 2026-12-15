// SPDX-License-Identifier: MIT OR Apache-2.0
//! Read-only preparation for the active-root APIC mapping transaction.
//!
//! Gate A.2.2.1 proves every prerequisite for a later PTE publication commit:
//! a complete active-table inventory, writable supervisor HHDM aliases for
//! the existing table pages, an empty target/guard window, zero pre-existing
//! APIC physical aliases, a fresh exact-UC PAT token, the exact number of
//! missing intermediate tables, and local INVLPG plans for every target page
//! and both unmapped guard pages.
//! It deliberately performs no PTE writes and executes no TLB instruction.

use crate::arch::x86_64::{
    activation,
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

/// Evidence produced by the read-only A.2.2.1 planner.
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActiveApicTransactionPlanError {
    InterruptsEnabled,
    ActiveRootMismatch,
    CpuStateChanged,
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

    // SAFETY: the QEMU-only boot experiment executes at CPL0 on the BSP.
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

    let required_table_frames =
        required_target_table_frames(active, direct_map, window, active_tables)?;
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

    if plan_count != expected_plan_count
        || plans[..plan_count].iter().any(Option::is_none)
    {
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

fn required_target_table_frames(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    window: ApicMmioWindow,
    active_tables: &[PageTableFrameRecord],
) -> Result<usize, ActiveApicTransactionPlanError> {
    let physical_mask = ((1u64 << active.physical_address_bits()) - 1) & !(PAGE_BYTES - 1);
    let mut table_physical = active.root_physical_address();

    for level in (2..=active.levels()).rev() {
        let shift = 12 + 9 * (level as u32 - 1);
        let index = ((window.base().value() >> shift) & 0x1ff) as usize;
        // SAFETY: the active-table inventory and HHDM audit above prove this
        // page-table frame is mapped, writable, supervisor-only and NX.
        let entries = unsafe { direct_map.mapped_page_entries(table_physical) }
            .map_err(|_| ActiveApicTransactionPlanError::InvalidPageTablePath)?;
        let entry = unsafe { entries.as_ptr().add(index).read_volatile() };

        if entry & PRESENT == 0 {
            if entry != 0 {
                return Err(ActiveApicTransactionPlanError::NonzeroNonPresentEntry);
            }
            return Ok(level as usize - 1);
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

    // The target path already reaches a leaf PT. Every APIC target page and
    // the trailing guard must have an exactly-zero leaf slot. The leading
    // guard may be in the preceding 2 MiB span, so inspect its existing path
    // separately without allocating a table for the guard.
    for index in 0..window.page_count() {
        let address = window
            .page_at(index)
            .ok_or(ActiveApicTransactionPlanError::ArithmeticOverflow)?;
        let leaf_index = ((address.value() >> 12) & 0x1ff) as usize;
        let entries = unsafe { direct_map.mapped_page_entries(table_physical) }
            .map_err(|_| ActiveApicTransactionPlanError::InvalidPageTablePath)?;
        let entry = unsafe { entries.as_ptr().add(leaf_index).read_volatile() };
        if entry != 0 {
            return Err(ActiveApicTransactionPlanError::TargetLeafAlreadyOccupied);
        }
    }
    let trailing_index = ((window.trailing_guard().value() >> 12) & 0x1ff) as usize;
    let entries = unsafe { direct_map.mapped_page_entries(table_physical) }
        .map_err(|_| ActiveApicTransactionPlanError::InvalidPageTablePath)?;
    if unsafe { entries.as_ptr().add(trailing_index).read_volatile() } != 0 {
        return Err(ActiveApicTransactionPlanError::TargetLeafAlreadyOccupied);
    }

    // If the leading-guard path already exists, its leaf slot must be zero.
    // If any parent is absent, the guard is unmapped and needs no table frame.
    let leading = window.leading_guard().value();
    let mut guard_table = active.root_physical_address();
    for level in (2..=active.levels()).rev() {
        let shift = 12 + 9 * (level as u32 - 1);
        let index = ((leading >> shift) & 0x1ff) as usize;
        let entries = unsafe { direct_map.mapped_page_entries(guard_table) }
            .map_err(|_| ActiveApicTransactionPlanError::InvalidPageTablePath)?;
        let entry = unsafe { entries.as_ptr().add(index).read_volatile() };
        if entry & PRESENT == 0 {
            if entry != 0 {
                return Err(ActiveApicTransactionPlanError::NonzeroNonPresentEntry);
            }
            // The target path was already proven present above, so it needs
            // no new intermediate table; the absent guard branch stays absent.
            return Ok(0);
        }
        if entry & !(physical_mask | LOW_ENTRY_FLAG_MASK | NX_BIT) != 0 {
            return Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
        }
        if entry & HUGE_PAGE != 0 {
            // A large mapping of the guard would have been caught by the
            // read-only preflight; retain a defensive structural rejection.
            return Err(ActiveApicTransactionPlanError::LargePageInReservedWindow);
        }
        if entry & WRITABLE == 0 {
            return Err(ActiveApicTransactionPlanError::ParentNotWritable);
        }
        if entry & USER_ACCESSIBLE != 0 {
            return Err(ActiveApicTransactionPlanError::ParentUserAccessible);
        }
        let child = entry & physical_mask;
        if child == 0
            || !active_tables
                .iter()
                .any(|record| record.physical_address() == child && record.level() == level - 1)
        {
            return Err(ActiveApicTransactionPlanError::InvalidPageTablePath);
        }
        guard_table = child;
    }
    let leading_index = ((leading >> 12) & 0x1ff) as usize;
    let entries = unsafe { direct_map.mapped_page_entries(guard_table) }
        .map_err(|_| ActiveApicTransactionPlanError::InvalidPageTablePath)?;
    if unsafe { entries.as_ptr().add(leading_index).read_volatile() } != 0 {
        return Err(ActiveApicTransactionPlanError::TargetLeafAlreadyOccupied);
    }

    Ok(0)
}
