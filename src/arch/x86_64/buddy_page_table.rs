//! QEMU integration experiment: build a detached page table with real Buddy
//! frame tokens backed by a dedicated kernel-reserved physical-memory pool.
//!
//! This is deliberately not the production allocator path. The pool is a
//! subrange of the kernel image reservation, excluded from the normal PMM, and
//! exclusively assigned to this one-shot experiment. It proves that claimed
//! Buddy tokens can be accessed through the validated HHDM and consumed by the
//! generic detached page-table builder without activating the resulting root.

use core::sync::atomic::AtomicUsize;

use crate::memory::{
    BuddyFreeBlockSlot, BuddyZoneClass, ClaimedBuddyZoneManager, FrameSize,
    MemoryRegion, MemoryRegionKind, MemoryRegionSource, MemoryReservationKind,
    MemoryReservationOwner, MemoryReservationSource, MemoryZoneClassPolicy,
    MemoryZonePlan, PhysicalAddress, PhysicalFrameAllocator, PhysicalMemoryDomain,
    PhysicalMemoryDomainOwner, PageMapping, PagePermissions, PageSize, VirtualAddress,
};

use super::direct_map::DirectMapView;
use super::frame_provider::KernelFrameProvider;
use super::activation;
use super::paging_build::{self, DetachedPageTable};
use super::paging_inspect::{PageTableInspector, PageTableLeafRecord};
use super::tlb::{
    self, TlbCpuState, TlbInvalidationRequest, TlbInvalidationStrategy,
};

const PAGE_BYTES: u64 = 4096;
const ZONE_FRAME_COUNT: u64 = 16;
const ZONE_BYTES: u64 = PAGE_BYTES * ZONE_FRAME_COUNT;
const TEST_BUFFER_BYTES: usize = 128 * 1024;
const MAX_TABLE_FRAMES: usize = 5;
const MAX_PHYSICAL_ALIAS_RECORDS: usize = 128;
const BUDDY_FREE_BLOCK_SLOTS: usize = 16;
const TEST_MAPPING_VIRTUAL_ADDRESS: u64 = 0x0000_4000_0000_0000;
const NO_EXECUTE: u64 = 1 << 63;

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
    PhysicalAliasInventoryStorage(
        [PageTableLeafRecord::EMPTY; MAX_PHYSICAL_ALIAS_RECORDS],
    );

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

/// Validate every precondition needed by a later, separately reviewed NX
/// transition. This function is intentionally read-only: it does not write
/// active page-table entries and does not execute TLB invalidation.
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
    let mut writable_table_frames = [0u64; MAX_PHYSICAL_ALIAS_RECORDS];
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
        for (other_index, other) in storage[..alias_count].iter().copied().enumerate() {
            if other_index != record_index
                && other.table_physical_address() == alias.table_physical_address()
                && other.entry_index() == alias.entry_index()
            {
                return Err("one executable leaf-table slot is reachable through multiple aliases");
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

        if !writable_table_frames[..writable_table_frame_count]
            .contains(&alias.table_physical_address())
        {
            if writable_table_frame_count >= writable_table_frames.len() {
                return Err("writable page-table frame audit workspace is too small");
            }
            writable_table_frames[writable_table_frame_count] = alias.table_physical_address();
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
    if summary.hhdm_pages != ZONE_FRAME_COUNT
        || summary.kernel_image_pages != ZONE_FRAME_COUNT
    {
        return Err("physical-alias inventory did not prove both kernel-image and HHDM coverage");
    }

    summary.writable_table_pages = writable_table_frame_count as u64;
    Ok(summary)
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
    let end = base.checked_add(length).ok_or("Buddy test-zone end overflowed")?;
    let mut page = base;

    while page < end {
        let mut covered_by_kernel_image = false;
        let page_end = page.checked_add(PAGE_BYTES).ok_or("Buddy test page end overflowed")?;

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
                && reservation.end_exclusive().map_or(false, |reserved_end| reserved_end >= page_end)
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
        offset = offset.checked_add(PAGE_BYTES).ok_or("Buddy test page offset overflowed")?;
    }

    let zone_base = align_up(physical_base, ZONE_BYTES)
        .ok_or("Buddy test-zone alignment overflowed")?;
    let zone_offset = zone_base
        .checked_sub(physical_base)
        .ok_or("Buddy test-zone base precedes its backing storage")?;
    let zone_end_offset = zone_offset
        .checked_add(ZONE_BYTES)
        .ok_or("Buddy test-zone backing range overflowed")?;
    if zone_end_offset > TEST_BUFFER_BYTES as u64 {
        return Err("aligned Buddy test zone does not fit in dedicated kernel storage");
    }

    // Limine's active HHDM may be RWX. This experiment accesses frames through
    // that still-active bootloader root, so require writable supervisor access
    // but report executable aliases rather than incorrectly requiring NX here.
    // The detached candidate has a separate RW/NX policy and audit.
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
        active_hhdm_audit.minimum_leaf_bytes =
            active_hhdm_audit.minimum_leaf_bytes.min(leaf_bytes);
        active_hhdm_audit.maximum_leaf_bytes =
            active_hhdm_audit.maximum_leaf_bytes.max(leaf_bytes);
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

/// Run a real Buddy-backed detached page-table lifecycle experiment.
///
/// The backing zone is a dedicated, kernel-reserved physical subrange. It is
/// excluded from the normal PMM by the existing KernelImage reservation and
/// is claimed by a separate one-shot owner. The active HHDM is retained as the
/// sole access path used by this experiment; the original kernel-image alias
/// is not dereferenced while Buddy tokens own the pages.
pub fn run(
    active: &PageTableInspector<'_>,
    direct_map: &DirectMapView,
    reservations: &dyn MemoryReservationSource,
    levels: u8,
    physical_address_bits: u8,
) -> Result<BuddyPageTableExperimentReport, &'static str> {
    if levels != 4 && levels != 5 {
        return Err("Buddy page-table experiment requires four- or five-level paging");
    }
    if direct_map.frame_size().bytes() != PAGE_BYTES {
        return Err("Buddy page-table experiment requires 4 KiB frames");
    }

    // SAFETY: Only the raw address is obtained here; no reference to the
    // mutable static is created.
    let virtual_base = unsafe {
        core::ptr::addr_of!(BUDDY_PAGE_TABLE_TEST_MEMORY.0) as u64
    };
    let (physical_base, zone_base, active_hhdm_audit) =
        verify_backing_and_hhdm_mappings(active, direct_map, virtual_base)?;
    verify_kernel_image_reservation(reservations, zone_base, ZONE_BYTES)?;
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
            core::ptr::addr_of_mut!(BUDDY_PHYSICAL_ALIAS_STORAGE.0)
                .cast::<PageTableLeafRecord>(),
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
    let nx_preflight = preflight_hhdm_nx_transition(active, active_hhdm_audit)?;

    let frame_size = FrameSize::new(PAGE_BYTES).map_err(|_| "invalid Buddy experiment frame size")?;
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

    let mut pmm_reuse = [0u64; 1];
    let pmm = PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse)
        .map_err(|_| "could not initialize the dedicated Buddy experiment PMM")?;
    // SAFETY: the PMM is quiescent and manages only the reserved test pool.
    // No competing allocator or CPU/device client accesses this subdomain.
    // The validated active HHDM is retained as the controlled access path for
    // the receiving Buddy backend; the kernel-image alias is not dereferenced.
    let handoff = unsafe { pmm.into_handoff_domain() }
        .map_err(|failure| failure.reason().as_str())?;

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

    let table_frame_count = levels as usize;
    let mut table_frames: [Option<_>; MAX_TABLE_FRAMES] =
        core::array::from_fn(|_| None);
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

    {
        let provider = KernelFrameProvider::new(&mut manager);
        for slot in table_frames[..table_frame_count].iter_mut() {
            let frame = slot.as_mut().ok_or("Buddy page-table token disappeared before zeroing")?;
            // SAFETY: the token belongs to this exact manager, and the complete
            // frame's active HHDM mapping was verified writable and supervisor-only.
            // Limine may leave this active alias executable. The candidate's
            // RW/NX HHDM policy for allocatable regions is audited separately;
            // this reserved test pool is accessed through the active HHDM.
            unsafe { provider.zero_frame(direct_map, frame) }
                .map_err(|_| "could not zero a Buddy page-table frame through HHDM")?;
        }
        // SAFETY: the backing token belongs to this exact manager and its active
        // HHDM mapping was verified writable and supervisor-only. The candidate's
        // allocatable HHDM is audited separately for RW/NX; this reserved test
        // pool is accessed through Limine's still-active HHDM.
        unsafe { provider.zero_frame(direct_map, &mut backing_frame) }
            .map_err(|_| "could not zero the Buddy mapping backing frame through HHDM")?;
    }

    let mut table_frame_activity = [false; MAX_TABLE_FRAMES];
    // SAFETY: all workspace tokens were issued by the same live manager, each
    // is one 4 KiB frame, and the active HHDM mapping for every page was audited
    // for writable supervisor access. The detached candidate's allocatable
    // HHDM is separately audited for RW/NX; this reserved test pool is not part
    // of that allocatable inventory.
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

    let virtual_address = VirtualAddress::new(TEST_MAPPING_VIRTUAL_ADDRESS);
    let page_size = PageSize::new(PAGE_BYTES).map_err(|_| "invalid Buddy test mapping page size")?;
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

    let final_accounting = manager
        .audit()
        .map_err(|_| "final Buddy experiment metadata audit failed")?;
    if released_table_frames != table_frame_count
        || final_accounting.total_frames() != ZONE_FRAME_COUNT
        || final_accounting.free_frames() != ZONE_FRAME_COUNT
        || final_accounting.allocated_frames() != 0
        || !final_accounting.is_quiescent()
        || final_accounting.largest_free_order() != Some(4)
    {
        return Err("Buddy experiment did not restore the complete 16-frame zone");
    }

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
        physical_alias_writable_executable_entries:
            physical_alias_audit.writable_executable_entries,
        physical_alias_writable_table_pages: physical_alias_audit.writable_table_pages,
    })
}
