// SPDX-License-Identifier: MIT OR Apache-2.0
//! QEMU-executed kernel contract tests.
//!
//! These tests intentionally run during the current single-CPU boot smoke test.
//! Keeping their fixtures and assertions out of `main.rs` makes the boot sequence
//! easier to audit without changing test order, diagnostics, or runtime behavior.

use crate::arch;
use crate::memory::{
    self, MemoryRegionSource, MemoryReservationSource, PageMapping, PhysicalFrameBackend,
    PhysicalFrameReleaseFailure, PhysicalFrameToken,
};
use crate::arch::x86_64::direct_map::DirectMapView;
use crate::arch::x86_64::address_space::{
    BackendAddressSpaceReleaseError, RegisteredAddressSpace,
};
use crate::arch::x86_64::frame_provider::KernelFrameProvider;
use crate::arch::x86_64::paging_build::{DetachedPageTable, PageTableBuildError};
use core::sync::atomic::AtomicUsize;

/// Exercise the same frame-granular backend contract against PMM and Buddy.
/// Synthetic addresses are inspected as integers only; they are never mapped
/// or dereferenced by this helper.
fn exercise_frame_backend_contract<B: PhysicalFrameBackend>(backend: &mut B) -> bool {
    let before = match backend.audit() {
        Ok(value) => value,
        Err(_) => return false,
    };
    if !before.is_consistent()
        || before.frame_size() != backend.frame_size()
        || before.available_frames() == 0
    {
        return false;
    }

    let frame = match backend.allocate_frame() {
        Ok(Some(value)) => value,
        _ => return false,
    };
    let address = frame.start_address();
    let geometry_valid = address != 0 && address % backend.frame_size().bytes() == 0;
    let active = backend.audit();
    let active_valid = matches!(active, Ok(value)
        if value.is_consistent()
            && value.total_frames() == before.total_frames()
            && value.allocated_frames() == before.allocated_frames() + 1
            && value.available_frames() + 1 == before.available_frames());

    if let Err(failure) = backend.free_frame(frame) {
        // Preserve and retry the original token to exercise the common error
        // contract. The test still fails because the first release was rejected.
        let recovered = failure.into_frame();
        let _ = backend.free_frame(recovered);
        return false;
    }

    let restored = match backend.audit() {
        Ok(value) => value,
        Err(_) => return false,
    };
    geometry_valid
        && active_valid
        && restored.is_consistent()
        && restored.total_frames() == before.total_frames()
        && restored.allocated_frames() == before.allocated_frames()
        && restored.available_frames() == before.available_frames()
}


/// Exercise the kernel frame-provider adapter against the active PMM and HHDM.
/// Unlike the synthetic Buddy contract, this test touches only a real PMM frame
/// already covered by the active Limine direct map.
pub(crate) fn test_kernel_frame_provider_contract<'allocator, S: MemoryRegionSource>(
    direct_map: &DirectMapView,
    allocator: &mut memory::PhysicalFrameAllocator<'allocator, S>,
) -> bool {
    let mut provider = KernelFrameProvider::new(allocator);
    let before = match provider.audit() {
        Ok(value) => value,
        Err(_) => return false,
    };
    if before.available_frames() == 0
        || before.frame_size() != direct_map.frame_size()
        || !provider.has_release_capacity(&[None::<memory::PhysicalFrame<'allocator>>])
    {
        return false;
    }

    let mut frame = match provider.allocate_frame() {
        Ok(Some(frame)) => frame,
        Ok(None) => return false,
        Err(error) => {
            if let Some(frame) = error.into_frame() {
                let _ = provider.free_frame(frame);
            }
            return false;
        }
    };
    let address = frame.start_address();
    let geometry_valid = address != 0 && address % provider.frame_size().bytes() == 0;

    let seeded = match unsafe { direct_map.view_frame(&mut frame) } {
        Ok(mut window) if !window.is_empty() => {
            let last = window.len() - 1;
            window.write_byte(0, 0xA5).is_ok()
                && window.write_byte(last, 0x5A).is_ok()
        }
        _ => false,
    };
    let zeroed = seeded && unsafe { provider.zero_frame(direct_map, &mut frame) }.is_ok();
    let contents_zero = if zeroed {
        match unsafe { direct_map.view_frame(&mut frame) } {
            Ok(window) => {
                !window.is_empty()
                    && window.read_byte(0) == Ok(0)
                    && window.read_byte(window.len() - 1) == Ok(0)
            }
            Err(_) => false,
        }
    } else {
        false
    };

    let mut release_workspace = [Some(frame)];
    let release_ok = match provider.free_frame_workspace(&mut release_workspace) {
        Ok(released) => released == 1 && release_workspace[0].is_none(),
        Err(failure) => {
            let (index, rejected) = failure.into_parts();
            if let Some(slot) = release_workspace.get_mut(index) {
                *slot = Some(rejected.into_frame());
                if let Some(recovered) = slot.take() {
                    let _ = provider.free_frame(recovered);
                }
            }
            false
        }
    };
    let after = match provider.audit() {
        Ok(value) => value,
        Err(_) => return false,
    };

    geometry_valid
        && zeroed
        && contents_zero
        && release_ok
        && after.is_consistent()
        && after.total_frames() == before.total_frames()
        && after.allocated_frames() == before.allocated_frames()
        && after.available_frames() == before.available_frames()
}

/// Compile-time API probe proving that the detached page-table builder can
/// consume the associated token type of any `PhysicalFrameBackend`.
///
/// This helper is intentionally not called by normal boot: Buddy-backed frames
/// are not yet admitted to the active HHDM. Its generic body is compiled by the
/// kernel build and checks construction, mapping, verification, unmapping, and
/// backend-neutral empty-workspace validation without dereferencing synthetic
/// Buddy addresses.
///
/// # Safety
/// The caller must satisfy every safety precondition of
/// `DetachedPageTable::new`, including exact backend provenance, 4 KiB frame
/// geometry, complete active-HHDM coverage, and exclusive ownership.
#[allow(dead_code)]
unsafe fn generic_page_table_backend_compile_probe<'view, 'slots, B>(
    direct_map: &'view DirectMapView,
    table_frames: &'slots mut [Option<B::FrameToken>],
    table_frame_active: &'slots mut [bool],
    levels: u8,
    physical_address_bits: u8,
    mapping: PageMapping,
    backing_frame: &B::FrameToken,
) -> Result<(), PageTableBuildError>
where
    B: PhysicalFrameBackend,
{
    let mut page_table = unsafe {
        DetachedPageTable::<'view, 'slots, 'view, B::FrameToken>::new(
            direct_map,
            table_frames,
            table_frame_active,
            levels,
            physical_address_bits,
        )?
    };

    page_table.map_4k(mapping, backing_frame)?;
    page_table.verify_mapping(mapping, backing_frame)?;
    if page_table.unmap_4k(mapping.virtual_start())?.is_none() {
        return Err(PageTableBuildError::InvalidConstructedEntry);
    }
    page_table.validate_empty_workspace()?;
    let _workspace = unsafe { page_table.into_empty_frame_workspace() }
        .map_err(|(error, _page_table)| error)?;
    Ok(())
}

/// Compile-time API probe proving that a registry-backed address space can
/// use any frame-token backend for its detached page-table workspace and
/// return that workspace through the same backend during destruction.
///
/// This helper is intentionally not invoked during normal boot: a generic
/// backend may describe synthetic physical ranges that are not HHDM-mapped.
/// The body is compiled for every backend implementation and checks the full
/// registry -> mapping -> unmapping -> retirement -> release API surface.
#[allow(dead_code)]
unsafe fn generic_registered_address_space_backend_compile_probe<
    'record,
    'view,
    'table_slots,
    'allocator,
    'backend,
    B,
>(
    record: memory::AddressSpaceRecordHandle<'record>,
    page_table: DetachedPageTable<'view, 'table_slots, 'allocator, B::FrameToken>,
    backend: &'backend mut B,
    mapping: PageMapping,
    backing_frame: &B::FrameToken,
) -> Result<(), ()>
where
    B: PhysicalFrameBackend,
{
    let mut space: RegisteredAddressSpace<
        'record,
        'view,
        'table_slots,
        'allocator,
        B::FrameToken,
    > = RegisteredAddressSpace::attach_record(record, page_table).map_err(|_| ())?;
    space.map_4k(mapping, backing_frame).map_err(|_| ())?;
    space.unmap_4k(mapping.virtual_start()).map_err(|_| ())?;
    space.mark_ready().map_err(|_| ())?;

    let mut destruction = unsafe { space.begin_backend_destruction(backend) }.map_err(|_| ())?;
    destruction.release_all().map_err(|error: BackendAddressSpaceReleaseError| {
        let _ = error.as_str();
    })?;
    Ok(())
}

/// Validate the five linker-defined kernel image ranges, including the
/// dedicated bootstrap stack, without touching hardware.
pub(crate) fn test_kernel_image_layout_contract() -> bool {
    use arch::x86_64::kernel_image::{
        KernelImageAuditError, KernelImageLayout, KernelImageSegment,
        KernelImageSegmentKind,
    };

    let valid = [
        KernelImageSegment::new(
            KernelImageSegmentKind::Text,
            0xffff_ffff_8000_0000,
            0xffff_ffff_8000_1801,
        ),
        KernelImageSegment::new(
            KernelImageSegmentKind::BootRequests,
            0xffff_ffff_8000_2000,
            0xffff_ffff_8000_3000,
        ),
        KernelImageSegment::new(
            KernelImageSegmentKind::ReadOnlyData,
            0xffff_ffff_8000_3000,
            0xffff_ffff_8000_4001,
        ),
        KernelImageSegment::new(
            KernelImageSegmentKind::WritableData,
            0xffff_ffff_8000_5000,
            0xffff_ffff_8000_7000,
        ),
        KernelImageSegment::new(
            KernelImageSegmentKind::BootstrapStack,
            0xffff_ffff_8000_7000,
            0xffff_ffff_8000_9000,
        ),
    ];

    let layout = match KernelImageLayout::from_segments(valid) {
        Ok(layout) => layout,
        Err(_) => return false,
    };

    let stack = layout.bootstrap_stack();
    if stack.kind() != KernelImageSegmentKind::BootstrapStack
        || stack.start() != 0xffff_ffff_8000_7000
        || stack.end() != 0xffff_ffff_8000_9000
    {
        return false;
    }

    let expected_pages = [
        (KernelImageSegmentKind::Text, 0xffff_ffff_8000_0000),
        (KernelImageSegmentKind::Text, 0xffff_ffff_8000_1000),
        (KernelImageSegmentKind::BootRequests, 0xffff_ffff_8000_2000),
        (KernelImageSegmentKind::ReadOnlyData, 0xffff_ffff_8000_3000),
        (KernelImageSegmentKind::ReadOnlyData, 0xffff_ffff_8000_4000),
        (KernelImageSegmentKind::WritableData, 0xffff_ffff_8000_5000),
        (KernelImageSegmentKind::WritableData, 0xffff_ffff_8000_6000),
        (KernelImageSegmentKind::BootstrapStack, 0xffff_ffff_8000_7000),
        (KernelImageSegmentKind::BootstrapStack, 0xffff_ffff_8000_8000),
    ];

    let mut pages = layout.pages();
    for (expected_kind, expected_address) in expected_pages {
        let page = match pages.next() {
            Some(page) => page,
            None => return false,
        };
        if page.kind() != expected_kind
            || page.virtual_address().value() != expected_address
        {
            return false;
        }
    }
    if pages.next().is_some() {
        return false;
    }

    let overlapping = [
        KernelImageSegment::new(
            KernelImageSegmentKind::Text,
            0xffff_ffff_8000_0000,
            0xffff_ffff_8000_2001,
        ),
        valid[1],
        valid[2],
        valid[3],
        valid[4],
    ];
    if !matches!(
        KernelImageLayout::from_segments(overlapping),
        Err(KernelImageAuditError::SegmentOverlap(
            KernelImageSegmentKind::Text,
            KernelImageSegmentKind::BootRequests,
        ))
    ) {
        return false;
    }

    let misaligned = [
        valid[0],
        KernelImageSegment::new(
            KernelImageSegmentKind::BootRequests,
            0xffff_ffff_8000_2001,
            0xffff_ffff_8000_3000,
        ),
        valid[2],
        valid[3],
        valid[4],
    ];
    if !matches!(
        KernelImageLayout::from_segments(misaligned),
        Err(KernelImageAuditError::UnalignedSegmentStart(
            KernelImageSegmentKind::BootRequests,
        ))
    ) {
        return false;
    }

    let reversed_order = [
        valid[1],
        valid[0],
        valid[2],
        valid[3],
        valid[4],
    ];
    if !matches!(
        KernelImageLayout::from_segments(reversed_order),
        Err(KernelImageAuditError::InvalidSegmentOrder)
    ) {
        return false;
    }

    let empty = [
        KernelImageSegment::new(
            KernelImageSegmentKind::Text,
            0xffff_ffff_8000_0000,
            0xffff_ffff_8000_0000,
        ),
        valid[1],
        valid[2],
        valid[3],
        valid[4],
    ];
    matches!(
        KernelImageLayout::from_segments(empty),
        Err(KernelImageAuditError::InvalidSegmentBounds(
            KernelImageSegmentKind::Text,
        ))
    )
}

pub(crate) fn test_virtual_memory_contract() -> bool {
    use memory::{
        PageMapping, PagePermissions, PageSize, PhysicalAddress, VirtualAddress,
        VirtualMemoryError,
    };

    let page_size = match PageSize::new(4096) {
        Ok(size) => size,
        Err(_) => return false,
    };
    let permissions = match PagePermissions::new(true, true, false) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let mapping = match PageMapping::new(
        VirtualAddress::new(0x4000),
        PhysicalAddress::new(0x8000),
        page_size,
        permissions,
    ) {
        Ok(value) => value,
        Err(_) => return false,
    };

    if mapping.virtual_start() != VirtualAddress::new(0x4000)
        || mapping.physical_start() != PhysicalAddress::new(0x8000)
        || mapping.virtual_end_exclusive() != VirtualAddress::new(0x5000)
        || !mapping.permissions().is_readable()
        || !mapping.permissions().is_writable()
        || mapping.permissions().is_executable()
        || mapping.physical_address_at(VirtualAddress::new(0x4000))
            != Some(PhysicalAddress::new(0x8000))
        || mapping.physical_address_at(VirtualAddress::new(0x4fff))
            != Some(PhysicalAddress::new(0x8fff))
        || mapping.physical_address_at(VirtualAddress::new(0x5000)).is_some()
    {
        return false;
    }

    let larger_page_size = match PageSize::new(0x1_0000) {
        Ok(size) => size,
        Err(_) => return false,
    };
    let larger_mapping = match PageMapping::new(
        VirtualAddress::new(0x1_0000),
        PhysicalAddress::new(0x2_0000),
        larger_page_size,
        permissions,
    ) {
        Ok(value) => value,
        Err(_) => return false,
    };

    if larger_mapping.page_size().bytes() != 0x1_0000
        || larger_mapping.physical_address_at(VirtualAddress::new(0x1_ffff))
            != Some(PhysicalAddress::new(0x2_ffff))
        || PageSize::new(0).err() != Some(VirtualMemoryError::InvalidPageSize)
        || PageSize::new(3).err() != Some(VirtualMemoryError::InvalidPageSize)
        || PagePermissions::new(false, false, false).err()
            != Some(VirtualMemoryError::NoPermissions)
        || PagePermissions::new(true, true, true).err()
            != Some(VirtualMemoryError::WritableExecutable)
        || PageMapping::new(
            VirtualAddress::new(0x4001),
            PhysicalAddress::new(0x8000),
            page_size,
            permissions,
        )
        .err()
            != Some(VirtualMemoryError::MisalignedVirtualAddress)
        || PageMapping::new(
            VirtualAddress::new(0x4000),
            PhysicalAddress::new(0x8001),
            page_size,
            permissions,
        )
        .err()
            != Some(VirtualMemoryError::MisalignedPhysicalAddress)
        || PageMapping::new(
            VirtualAddress::new(u64::MAX - 0x0fff),
            PhysicalAddress::new(0x8000),
            page_size,
            permissions,
        )
        .err()
            != Some(VirtualMemoryError::VirtualAddressOverflow)
        || PageMapping::new(
            VirtualAddress::new(0x4000),
            PhysicalAddress::new(u64::MAX - 0x0fff),
            page_size,
            permissions,
        )
        .err()
            != Some(VirtualMemoryError::PhysicalAddressOverflow)
    {
        return false;
    }

    true
}



/// This validates page alignment, non-overlap, guard metadata, bounded storage,
/// address-range overflow, lookup boundaries, monotonic IDs, and slot reuse.
/// It does not install page tables or alter active CPU permissions.
/// Exercise the platform-neutral address-space lifecycle registry.
///
/// The test covers bounded creation, monotonic identifiers, mapping and guard
/// accounting, state transitions, retirement guards, and slot reuse. It does not touch
/// hardware page tables or switch the active address space.
pub(crate) fn test_address_space_lifecycle() -> bool {
    use memory::{
        AddressSpaceError, AddressSpaceRegistry, AddressSpaceSlot, AddressSpaceState,
    };

    let mut slots = [AddressSpaceSlot::EMPTY; 2];
    let mut registry = AddressSpaceRegistry::new(&mut slots);

    if registry.capacity() != 2 || registry.used() != 0 || registry.available() != 2 {
        return false;
    }

    let first = match registry.create() {
        Ok(id) => id,
        Err(_) => return false,
    };
    let second = match registry.create() {
        Ok(id) => id,
        Err(_) => return false,
    };

    if first.value() == 0
        || second.value() <= first.value()
        || registry.create().err() != Some(AddressSpaceError::WorkspaceFull)
        || registry.used() != 2
        || registry.available() != 0
    {
        return false;
    }

    if registry.info(first).map(|info| info.state()) != Ok(AddressSpaceState::Building)
        || registry.destroy(first).err() != Some(AddressSpaceError::InvalidStateTransition)
        || registry.record_mapping_removed(first).err()
            != Some(AddressSpaceError::MappingCountUnderflow)
        || registry.record_guard_removed(first).err()
            != Some(AddressSpaceError::GuardCountUnderflow)
    {
        return false;
    }

    if registry.mark_ready(first).is_err()
        || registry.mark_ready(first).err() != Some(AddressSpaceError::InvalidStateTransition)
        || registry.record_mapping_added(first).is_err()
        || registry.record_mapping_added(first).is_err()
        || registry.info(first).map(|info| info.mapping_count()) != Ok(2)
        || registry.retire(first).err() != Some(AddressSpaceError::MappingsRemain)
    {
        return false;
    }

    if registry.record_mapping_removed(first).is_err()
        || registry.retire(first).err() != Some(AddressSpaceError::MappingsRemain)
        || registry.record_mapping_removed(first).is_err()
        || registry.info(first).map(|info| info.mapping_count()) != Ok(0)
        || registry.record_guard_added(first).is_err()
        || registry.record_guard_added(first).is_err()
        || registry.info(first).map(|info| info.guard_count()) != Ok(2)
        || registry.info(second).map(|info| info.guard_count()) != Ok(0)
        || registry.retire(first).err() != Some(AddressSpaceError::GuardPagesRemain)
        || registry.destroy(first).err() != Some(AddressSpaceError::InvalidStateTransition)
        || registry.record_guard_removed(first).is_err()
        || registry.retire(first).err() != Some(AddressSpaceError::GuardPagesRemain)
        || registry.record_guard_removed(first).is_err()
        || registry.info(first).map(|info| info.guard_count()) != Ok(0)
        || registry.record_page_table_branches_removed(first, 1).err()
            != Some(AddressSpaceError::PageTableBranchCountUnderflow)
        || registry.record_page_table_branches_added(first, 2).is_err()
        || registry.info(first).map(|info| info.page_table_branch_count()) != Ok(2)
        || registry.retire(first).err() != Some(AddressSpaceError::PageTableBranchesRemain)
        || registry.record_page_table_branches_removed(first, 1).is_err()
        || registry.retire(first).err() != Some(AddressSpaceError::PageTableBranchesRemain)
        || registry.record_page_table_branches_removed(first, 1).is_err()
        || registry.info(first).map(|info| info.page_table_branch_count()) != Ok(0)
        || registry.retire(first).is_err()
        || registry.info(first).map(|info| info.state()) != Ok(AddressSpaceState::Retired)
        || registry.record_mapping_added(first).err()
            != Some(AddressSpaceError::InvalidStateTransition)
        || registry.record_guard_added(first).err()
            != Some(AddressSpaceError::InvalidStateTransition)
        || registry.record_guard_removed(first).err()
            != Some(AddressSpaceError::InvalidStateTransition)
        || registry.record_page_table_branches_added(first, 1).err()
            != Some(AddressSpaceError::InvalidStateTransition)
        || registry.record_page_table_branches_removed(first, 1).err()
            != Some(AddressSpaceError::InvalidStateTransition)
        || registry.lease_mut(first).and_then(|mut record| record.destroy_retired()).is_err()
        || registry.info(first).err() != Some(AddressSpaceError::UnknownAddressSpace)
    {
        return false;
    }

    // The registry slot is reusable, but the old identifier is never reused.
    let third = match registry.create() {
        Ok(id) => id,
        Err(_) => return false,
    };
    if third.value() <= second.value()
        || registry.used() != 2
        || registry.available() != 0
    {
        return false;
    }

    if registry.record_page_table_branches_added(second, usize::MAX).is_err()
        || registry.record_page_table_branches_added(second, 1).err()
            != Some(AddressSpaceError::PageTableBranchCountOverflow)
        || registry.info(second).map(|info| info.page_table_branch_count()) != Ok(usize::MAX)
        || registry.record_page_table_branches_removed(second, usize::MAX).is_err()
        || registry.info(second).map(|info| info.page_table_branch_count()) != Ok(0)
        || registry.mark_ready(second).is_err()
        || registry.retire(second).is_err()
        || registry.destroy(second).is_err()
        || registry.retire(third).is_err()
        || registry.destroy(third).is_err()
        || registry.used() != 0
        || registry.available() != 2
    {
        return false;
    }

    true
}

/// A tiny synthetic source used to test the caller-provided reuse workspace.
/// It describes metadata only; no physical address is dereferenced.
struct SyntheticMemoryMap;

struct SyntheticBuddyMemoryMap;

struct SyntheticMemoryMapAt(u64);

impl MemoryRegionSource for SyntheticBuddyMemoryMap {
    fn region_count(&self) -> usize {
        1
    }

    fn region_at(&self, index: usize) -> Option<memory::MemoryRegion> {
        (index == 0).then_some(memory::MemoryRegion {
            base: 0x8000,
            length: 0x1_0000,
            kind: memory::MemoryRegionKind::Usable,
        })
    }
}

impl MemoryRegionSource for SyntheticMemoryMapAt {
    fn region_count(&self) -> usize {
        1
    }

    fn region_at(&self, index: usize) -> Option<memory::MemoryRegion> {
        if index != 0 {
            return None;
        }

        Some(memory::MemoryRegion {
            base: self.0,
            length: 0x3000,
            kind: memory::MemoryRegionKind::Usable,
        })
    }
}

impl MemoryRegionSource for SyntheticMemoryMap {
    fn region_count(&self) -> usize {
        1
    }

    fn region_at(&self, index: usize) -> Option<memory::MemoryRegion> {
        if index != 0 {
            return None;
        }

        Some(memory::MemoryRegion {
            base: 0x1000,
            length: 0x3000,
            kind: memory::MemoryRegionKind::Usable,
        })
    }
}

/// Exercise the complete portable PMM handoff -> plan claims -> multi-zone
/// Buddy manager -> allocation -> audit -> release path using synthetic ranges.
/// No physical address is mapped or dereferenced by this contract test.
pub(crate) fn test_claimed_multi_zone_buddy_audit() -> bool {
    use memory::{
        BuddyFreeBlockSlot, BuddyZoneClass, ClaimedBuddyZoneManager, FrameSize,
        MemoryZoneClassPolicy, MemoryZonePlan, PhysicalFrameAllocator,
        PhysicalMemoryDomain, PhysicalMemoryDomainOwner,
    };

    let source = SyntheticBuddyMemoryMap;
    let frame_size = match FrameSize::new(0x1000) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let owner = PhysicalMemoryDomainOwner::new();
    // SAFETY: this test uses one stable, aligned, synthetic range, claimed by
    // exactly one owner. It never maps or dereferences the described addresses.
    let domain = match unsafe { PhysicalMemoryDomain::claim_exclusive(&owner, source) } {
        Ok(value) => value,
        Err(_) => return false,
    };
    let mut pmm_reuse = [0u64; 16];
    let mut pmm = match PhysicalFrameAllocator::new(domain, frame_size, &mut pmm_reuse) {
        Ok(value) => value,
        Err(_) => return false,
    };
    if !exercise_frame_backend_contract(&mut pmm) {
        return false;
    }
    // SAFETY: the generic backend contract returned its token, and the
    // synthetic range has no external mappings, aliases, DMA references, or
    // device users.
    let handoff = match unsafe { pmm.into_handoff_domain() } {
        Ok(value) => value,
        Err(_) => return false,
    };

    let classes = MemoryZoneClassPolicy::new(BuddyZoneClass::new(1), BuddyZoneClass::new(2));
    let mut plans = [MemoryZonePlan::EMPTY; 2];
    let plan_count = match handoff.plan_zones(3, classes, &mut plans) {
        Ok(value) if value == 2 => value,
        _ => return false,
    };
    if plans[0].frame_count() != 8 || plans[1].frame_count() != 8 {
        return false;
    }

    let mut claim_words = [AtomicUsize::new(0)];
    let claims = match handoff.claim_zone_plans(
        3,
        classes,
        &plans[..plan_count],
        &mut claim_words,
    ) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let claim0 = match claims.claim(0) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let claim1 = match claims.claim(1) {
        Ok(value) => value,
        Err(_) => return false,
    };

    let mut free0 = [BuddyFreeBlockSlot::EMPTY; 8];
    let mut free1 = [BuddyFreeBlockSlot::EMPTY; 8];
    let mut bitmap0 = [0u64; 1];
    let mut bitmap1 = [0u64; 1];
    let zone0 = match claim0.into_buddy_allocator(&mut free0, &mut bitmap0) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let zone1 = match claim1.into_buddy_allocator(&mut free1, &mut bitmap1) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let mut zones = [zone0, zone1];
    let mut manager = match ClaimedBuddyZoneManager::new(&mut zones) {
        Ok(value) => value,
        Err(_) => return false,
    };
    if !exercise_frame_backend_contract(&mut manager) {
        return false;
    }

    let initial = match manager.audit() {
        Ok(value) => value,
        Err(_) => return false,
    };
    if initial.zone_count() != 2
        || initial.total_frames() != 16
        || initial.free_frames() != 16
        || initial.allocated_frames() != 0
        || !initial.is_quiescent()
    {
        return false;
    }

    let frame = match manager.allocate_frame(None) {
        Ok(Some(value)) => value,
        _ => return false,
    };
    if frame.frame_count() != 1
        || frame.order() != 0
        || frame.frame_size_bytes() != frame_size.bytes()
        || frame.start_address() == 0
    {
        return false;
    }
    let active = match manager.audit() {
        Ok(value) => value,
        Err(_) => return false,
    };
    if active.allocated_frames() != 1 || active.free_frames() != 15 {
        return false;
    }

    if manager.free_frame(frame).is_err() {
        return false;
    }
    let restored = match manager.audit() {
        Ok(value) => value,
        Err(_) => return false,
    };
    restored.is_quiescent()
        && restored.total_frames() == 16
        && restored.free_frames() == 16
        && restored.allocated_blocks() == 0
        && restored.largest_free_order() == Some(3)
}

pub(crate) fn test_bounded_reuse_workspace() -> bool {
    let source = SyntheticMemoryMap;
    let frame_size = match memory::FrameSize::new(0x1000) {
        Ok(size) => size,
        Err(_) => return false,
    };
    let mut workspace = [0u64; 1];
    // SAFETY: this synthetic test map represents an isolated fake range and
    // no other live test allocator claims that range.
    let domain_owner = memory::PhysicalMemoryDomainOwner::new();
    let domain = match unsafe {
        memory::PhysicalMemoryDomain::claim_exclusive(&domain_owner, source)
    } {
        Ok(domain) => domain,
        Err(_) => return false,
    };
    let mut allocator = match memory::PhysicalFrameAllocator::new(
        domain,
        frame_size,
        &mut workspace,
    ) {
        Ok(allocator) => allocator,
        Err(_) => return false,
    };

    let first = match allocator.allocate_frame() {
        Ok(Some(frame)) => frame,
        _ => return false,
    };
    let second = match allocator.allocate_frame() {
        Ok(Some(frame)) => frame,
        _ => return false,
    };
    let first_address = first.start_address();
    let second_address = second.start_address();

    if allocator.validate_owned_frame(&first).is_err()
        || allocator.validate_owned_frame(&second).is_err()
        || allocator.free_storage_remaining() != 1
    {
        return false;
    }

    if allocator.free_frame(first).is_err()
        || allocator.free_storage_remaining() != 0
    {
        return false;
    }

    let second = match allocator.free_frame(second) {
        Err(failure) if failure.reason() == memory::FrameAllocatorError::FreeStorageFull => {
            failure.into_frame()
        }
        _ => return false,
    };

    let first_again = match allocator.allocate_frame() {
        Ok(Some(frame)) => frame,
        _ => return false,
    };
    if first_again.start_address() != first_address
        || allocator.validate_owned_frame(&first_again).is_err()
        || allocator.free_storage_remaining() != 1
    {
        return false;
    }

    if allocator.free_frame(second).is_err() {
        return false;
    }

    let second_again = match allocator.allocate_frame() {
        Ok(Some(frame)) => frame,
        _ => return false,
    };

    allocator.allocated_frames() == 2
        && allocator.reusable_frames() == 0
        && second_again.start_address() == second_address
}

pub(crate) fn test_allocator_identity_is_unique() -> bool {
    use memory::{FrameAllocatorError, FrameSize, PhysicalFrameAllocator};

    let frame_size = match FrameSize::new(0x1000) {
        Ok(size) => size,
        Err(_) => return false,
    };

    // The synthetic maps describe disjoint fake physical ranges. No physical
    // memory is dereferenced; this isolates token-to-allocator identity checks.
    // Empty slices have no backing storage and may share the same aligned
    // dangling pointer, so a workspace address is not a reliable allocator ID.
    let dangling = core::ptr::NonNull::<u64>::dangling().as_ptr();
    let empty_workspace_a = unsafe { core::slice::from_raw_parts_mut(dangling, 0) };
    let empty_workspace_b = unsafe { core::slice::from_raw_parts_mut(dangling, 0) };
    if empty_workspace_a.as_ptr() != empty_workspace_b.as_ptr() {
        return false;
    }

    // SAFETY: the first synthetic map owns the isolated fake range
    // [0x1000, 0x4000). The domain token is consumed by allocator A.
    let domain_owner_a = memory::PhysicalMemoryDomainOwner::new();
    let domain_a = match unsafe {
        memory::PhysicalMemoryDomain::claim_exclusive(
            &domain_owner_a,
            SyntheticMemoryMap,
        )
    } {
        Ok(domain) => domain,
        Err(_) => return false,
    };
    let allocator_a = match PhysicalFrameAllocator::new(
        domain_a,
        frame_size,
        empty_workspace_a,
    ) {
        Ok(allocator) => allocator,
        Err(_) => return false,
    };
    // SAFETY: this intentionally attempts a second claim through the same
    // one-shot owner; the expected result is a fail-closed rejection.
    if unsafe {
        memory::PhysicalMemoryDomain::claim_exclusive(
            &domain_owner_a,
            SyntheticMemoryMap,
        )
    }
    .err()
        != Some(memory::FrameAllocatorError::PhysicalMemoryDomainAlreadyClaimed)
    {
        return false;
    }
    // SAFETY: allocator B uses a disjoint fake range [0x8000, 0xb000), so
    // its exclusive domain does not overlap allocator A's domain.
    let domain_owner_b = memory::PhysicalMemoryDomainOwner::new();
    let domain_b = match unsafe {
        memory::PhysicalMemoryDomain::claim_exclusive(
            &domain_owner_b,
            SyntheticMemoryMapAt(0x8000),
        )
    } {
        Ok(domain) => domain,
        Err(_) => return false,
    };
    let mut allocator_b = match PhysicalFrameAllocator::new(
        domain_b,
        frame_size,
        empty_workspace_b,
    ) {
        Ok(allocator) => allocator,
        Err(_) => return false,
    };

    let frame_b = match allocator_b.allocate_frame() {
        Ok(Some(frame)) => frame,
        _ => return false,
    };

    allocator_a.validate_owned_frame(&frame_b)
        == Err(FrameAllocatorError::FrameFromDifferentAllocator)
        && allocator_b.validate_owned_frame(&frame_b).is_ok()
}

pub(crate) fn test_shared_physical_frame_reference_management() -> bool {
    use memory::{
        FrameAllocatorError, FrameSize, PhysicalFrameAllocator,
        SharedPhysicalFrameError, SharedPhysicalFrameRegistry,
        SharedPhysicalFrameRelease, SharedPhysicalFrameSlot,
    };

    let frame_size = match FrameSize::new(0x1000) {
        Ok(size) => size,
        Err(_) => return false,
    };
    let mut free_storage = [0u64; 1];
    // SAFETY: this isolated synthetic test exclusively claims its fake range.
    let domain_owner = memory::PhysicalMemoryDomainOwner::new();
    let domain = match unsafe {
        memory::PhysicalMemoryDomain::claim_exclusive(
            &domain_owner,
            SyntheticMemoryMap,
        )
    } {
        Ok(domain) => domain,
        Err(_) => return false,
    };
    let mut allocator = match PhysicalFrameAllocator::new(
        domain,
        frame_size,
        &mut free_storage,
    ) {
        Ok(allocator) => allocator,
        Err(_) => return false,
    };

    let shared_frame = match allocator.allocate_frame() {
        Ok(Some(frame)) => frame,
        _ => return false,
    };
    let filler_frame = match allocator.allocate_frame() {
        Ok(Some(frame)) => frame,
        _ => return false,
    };
    let shared_address = shared_frame.start_address();
    let filler_address = filler_frame.start_address();

    let mut slots = [SharedPhysicalFrameSlot::EMPTY];
    let mut registry = match SharedPhysicalFrameRegistry::new(&mut slots) {
        Ok(registry) => registry,
        Err(_) => return false,
    };
    if registry.capacity() != 1 || registry.used() != 0 || registry.available() != 1 {
        return false;
    }

    let first_reference = match registry.register(shared_frame, &allocator) {
        Ok(reference) => reference,
        Err(error) => {
            let _returned_frame = error.into_frame();
            return false;
        }
    };

    // A full registry must return the original frame token without losing it.
    let filler_frame = match registry.register(filler_frame, &allocator) {
        Err(error) if error.reason() == SharedPhysicalFrameError::WorkspaceFull => {
            error.into_frame()
        }
        Err(error) => {
            let _returned_frame = error.into_frame();
            return false;
        }
        Ok(unexpected_reference) => {
            let _unexpected_reference = unexpected_reference;
            return false;
        }
    };

    let second_reference = match registry.retain(&first_reference) {
        Ok(reference) => reference,
        Err(_) => return false,
    };
    let third_reference = match registry.retain(&first_reference) {
        Ok(reference) => reference,
        Err(_) => return false,
    };

    let observed_address = match registry.frame(&first_reference) {
        Ok(frame) => frame.start_address(),
        Err(_) => return false,
    };
    if observed_address != shared_address
        || registry
            .info(&first_reference)
            .map(|info| info.reference_count())
            != Ok(3)
        || registry.used() != 1
    {
        return false;
    }

    // A reference from one registry must be rejected by another registry and
    // returned intact so its true owner can still release it.
    let mut foreign_slots = [SharedPhysicalFrameSlot::EMPTY];
    let mut foreign_registry = match SharedPhysicalFrameRegistry::new(&mut foreign_slots) {
        Ok(registry) => registry,
        Err(_) => return false,
    };
    let first_reference = match foreign_registry.release(first_reference, &mut allocator) {
        Err(error)
            if error.reason()
                == SharedPhysicalFrameError::ReferenceFromDifferentRegistry =>
        {
            error.into_reference()
        }
        Err(error) => {
            let _returned_reference = error.into_reference();
            return false;
        }
        Ok(_) => return false,
    };
    if !foreign_registry.is_empty() {
        return false;
    }

    if registry.release(first_reference, &mut allocator)
        != Ok(SharedPhysicalFrameRelease::ReferencesRemain { remaining: 2 })
        || registry.release(second_reference, &mut allocator)
            != Ok(SharedPhysicalFrameRelease::ReferencesRemain { remaining: 1 })
        || allocator.allocated_frames() != 2
    {
        return false;
    }

    // Fill the PMM reuse workspace. The final shared-reference release must
    // fail transactionally and leave the frame and reference registered.
    if let Err(failure) = allocator.free_frame(filler_frame) {
        let _returned_frame = failure.into_frame();
        return false;
    }
    let third_reference = match registry.release(third_reference, &mut allocator) {
        Err(error)
            if error.reason()
                == SharedPhysicalFrameError::FrameAllocator(
                    FrameAllocatorError::FreeStorageFull,
                ) =>
        {
            error.into_reference()
        }
        Err(error) => {
            let _returned_reference = error.into_reference();
            return false;
        }
        Ok(_) => return false,
    };

    if registry.used() != 1
        || registry
            .info(&third_reference)
            .map(|info| info.reference_count())
            != Ok(1)
        || allocator.allocated_frames() != 1
        || allocator.reusable_frames() != 1
    {
        return false;
    }

    // Reallocate the filler to make room, then retry the exact same final
    // release. It must now succeed and return the shared frame to the PMM.
    let filler_again = match allocator.allocate_frame() {
        Ok(Some(frame)) if frame.start_address() == filler_address => frame,
        _ => return false,
    };
    if registry.release(third_reference, &mut allocator)
        != Ok(SharedPhysicalFrameRelease::LastReferenceReleased {
            physical_address: shared_address,
        })
        || !registry.is_empty()
        || registry.available() != 1
        || allocator.allocated_frames() != 1
        || allocator.reusable_frames() != 1
    {
        return false;
    }

    let shared_again = match allocator.allocate_frame() {
        Ok(Some(frame)) if frame.start_address() == shared_address => frame,
        _ => return false,
    };

    allocator.validate_owned_frame(&shared_again).is_ok()
        && allocator.validate_owned_frame(&filler_again).is_ok()
        && allocator.allocated_frames() == 2
        && allocator.reusable_frames() == 0
}

/// Synthetic usable RAM for validating reservation-aware allocation.
struct SyntheticReservationMemoryMap;

impl MemoryRegionSource for SyntheticReservationMemoryMap {
    fn region_count(&self) -> usize {
        1
    }

    fn region_at(&self, index: usize) -> Option<memory::MemoryRegion> {
        if index != 0 {
            return None;
        }
        Some(memory::MemoryRegion {
            base: 0x1000,
            length: 0x9000,
            kind: memory::MemoryRegionKind::Usable,
        })
    }
}

struct SyntheticBadReservationMemoryMap;

impl MemoryRegionSource for SyntheticBadReservationMemoryMap {
    fn region_count(&self) -> usize {
        1
    }

    fn region_at(&self, index: usize) -> Option<memory::MemoryRegion> {
        if index != 0 {
            return None;
        }
        Some(memory::MemoryRegion {
            base: 0x1000,
            length: 0x1000,
            kind: memory::MemoryRegionKind::BadMemory,
        })
    }
}

pub(crate) fn test_memory_reservation_contract() -> bool {
    use memory::{
        MemoryReservationError, MemoryReservationKind, MemoryReservationOwner,
        MemoryReservationRegistry, MemoryReservationSlot, ReservationLifetime,
    };

    let source = SyntheticReservationMemoryMap;
    let mut slots = [
        MemoryReservationSlot::EMPTY,
        MemoryReservationSlot::EMPTY,
        MemoryReservationSlot::EMPTY,
        MemoryReservationSlot::EMPTY,
    ];
    let mut registry = MemoryReservationRegistry::new(&mut slots);

    // Insert out of address order. The registry must expose a sorted source,
    // preserve stable IDs, permit same-owner nested claims, and reject
    // overlapping claims that assert different physical owners.
    let active_table_id = match registry.reserve(
        0x7000,
        0x1000,
        MemoryReservationKind::ActivePageTable,
        MemoryReservationOwner::Bootloader,
        ReservationLifetime::UntilActiveAddressSpaceRetired,
    ) {
        Ok(id) => id,
        Err(_) => return false,
    };
    let broad_claim_id = match registry.reserve(
        0x3000,
        0x2000,
        MemoryReservationKind::KernelImage,
        MemoryReservationOwner::Kernel,
        ReservationLifetime::Permanent,
    ) {
        Ok(id) => id,
        Err(_) => return false,
    };
    let nested_claim_id = match registry.reserve(
        0x2800,
        0x1000,
        MemoryReservationKind::BootInfoSnapshot,
        MemoryReservationOwner::Kernel,
        ReservationLifetime::Permanent,
    ) {
        Ok(id) => id,
        Err(_) => return false,
    };

    if registry.reserve(
        0x2800,
        0x1000,
        MemoryReservationKind::Other,
        MemoryReservationOwner::Bootloader,
        ReservationLifetime::ExplicitReleaseOnly,
    ) != Err(MemoryReservationError::ConflictingOwners)
    {
        return false;
    }

    if registry.len() != 3
        || registry.get(active_table_id).is_none()
        || registry.get(broad_claim_id).is_none()
        || registry.get(nested_claim_id).is_none()
        || registry.reservation_at(0).map(|record| record.base()) != Some(0x2800)
        || registry.reservation_at(1).map(|record| record.base()) != Some(0x3000)
        || registry.reservation_at(2).map(|record| record.base()) != Some(0x7000)
        || registry.reservation_at(3).is_some()
        || registry.owner_at_address(0x2fff) != Some(MemoryReservationOwner::Kernel)
        || registry.owner_at_address(0x7000) != Some(MemoryReservationOwner::Bootloader)
    {
        return false;
    }

    let audit = match arch::x86_64::memory_inventory::audit_reservation_coverage(
        &source,
        &registry,
    ) {
        Ok(report) => report,
        Err(_) => return false,
    };
    if audit.record_count() != 3
        || audit.kernel_owned_records() != 2
        || audit.bootloader_owned_records() != 1
        || audit.recorded_bytes() != 0x4000
    {
        return false;
    }

    let frame_size = match memory::FrameSize::new(0x1000) {
        Ok(size) => size,
        Err(_) => return false,
    };

    // Byte-disjoint claims by different owners may still share one allocation
    // frame. The PMM must reject that ambiguous ownership at its frame size.
    let mut frame_owner_slots = [
        MemoryReservationSlot::EMPTY,
        MemoryReservationSlot::EMPTY,
    ];
    let mut frame_owner_registry = MemoryReservationRegistry::new(&mut frame_owner_slots);
    if frame_owner_registry
        .reserve(
            0x2000,
            0x800,
            MemoryReservationKind::Other,
            MemoryReservationOwner::Kernel,
            ReservationLifetime::Permanent,
        )
        .is_err()
        || frame_owner_registry
            .reserve(
                0x2800,
                0x800,
                MemoryReservationKind::Other,
                MemoryReservationOwner::Bootloader,
                ReservationLifetime::ExplicitReleaseOnly,
            )
            .is_err()
    {
        return false;
    }
    let mut frame_owner_workspace = [0u64; 1];
    // SAFETY: this synthetic reservation-validation case claims an isolated
    // fake map; construction is expected to fail before an allocator is made.
    let invalid_domain_owner = memory::PhysicalMemoryDomainOwner::new();
    let invalid_domain = match unsafe {
        memory::PhysicalMemoryDomain::claim_exclusive(
            &invalid_domain_owner,
            SyntheticReservationMemoryMap,
        )
    } {
        Ok(domain) => domain,
        Err(_) => return false,
    };
    if memory::PhysicalFrameAllocator::new_with_reservations(
        invalid_domain,
        frame_size,
        &mut frame_owner_workspace,
        &frame_owner_registry,
    )
    .err()
        != Some(memory::FrameAllocatorError::InvalidReservationSource)
    {
        return false;
    }
    // A rejected allocator construction must release its untransferred domain
    // claim so the same owner can issue a fresh claim.
    // SAFETY: the first claim was released by the failed constructor, and this
    // retry still refers to the same isolated synthetic range.
    let retry_domain = match unsafe {
        memory::PhysicalMemoryDomain::claim_exclusive(
            &invalid_domain_owner,
            SyntheticReservationMemoryMap,
        )
    } {
        Ok(domain) => domain,
        Err(_) => return false,
    };
    drop(retry_domain);
    drop(invalid_domain_owner);

    let mut free_storage = [0u64; 5];
    // SAFETY: this test owns the synthetic map's fake physical range for the
    // lifetime of this one allocator.
    let domain_owner = memory::PhysicalMemoryDomainOwner::new();
    let domain = match unsafe {
        memory::PhysicalMemoryDomain::claim_exclusive(&domain_owner, source)
    } {
        Ok(domain) => domain,
        Err(_) => return false,
    };
    let mut allocator = match memory::PhysicalFrameAllocator::new_with_reservations(
        domain,
        frame_size,
        &mut free_storage,
        &registry,
    ) {
        Ok(allocator) => allocator,
        Err(_) => return false,
    };

    // 9 usable frames minus the union of reservations (three frames in the
    // overlapping range and one active page-table frame) leaves five.
    if allocator.total_frames() != 5 || allocator.reserved_frames() != 4
        || allocator.reservation_count() != 3
    {
        return false;
    }

    let expected = [0x1000, 0x5000, 0x6000, 0x8000, 0x9000];
    let mut frames: [Option<memory::PhysicalFrame<'_>>; 5] =
        [None, None, None, None, None];
    for index in 0..expected.len() {
        let frame = match allocator.allocate_frame() {
            Ok(Some(frame)) => frame,
            _ => return false,
        };
        if frame.start_address() != expected[index] {
            return false;
        }
        let frame_end = frame.start_address() + frame_size.bytes();
        for reservation_index in 0..registry.reservation_count() {
            let reservation = match registry.reservation_at(reservation_index) {
                Some(record) => record,
                None => return false,
            };
            let reservation_end = match reservation.end_exclusive() {
                Some(end) => end,
                None => return false,
            };
            if reservation.base() < frame_end && frame.start_address() < reservation_end {
                return false;
            }
        }
        frames[index] = Some(frame);
    }
    if !matches!(allocator.allocate_frame(), Ok(None)) {
        return false;
    }

    let first = match frames[0].take() {
        Some(frame) => frame,
        None => return false,
    };
    if allocator.free_frame(first).is_err() {
        return false;
    }
    let reused = match allocator.allocate_frame() {
        Ok(Some(frame)) => frame,
        _ => return false,
    };
    if reused.start_address() != expected[0] {
        return false;
    }

    // A bounded registry fails closed on invalid ranges and capacity limits.
    let mut tiny_slots = [MemoryReservationSlot::EMPTY];
    let mut tiny_registry = MemoryReservationRegistry::new(&mut tiny_slots);
    if tiny_registry
        .reserve(
            0x1000,
            0x1000,
            MemoryReservationKind::Other,
            MemoryReservationOwner::Unknown,
            ReservationLifetime::ExplicitReleaseOnly,
        )
        .is_err()
    {
        return false;
    }
    let bad_memory_source = SyntheticBadReservationMemoryMap;
    if arch::x86_64::memory_inventory::audit_reservation_coverage(
        &bad_memory_source,
        &tiny_registry,
    )
    .err()
        != Some(arch::x86_64::memory_inventory::MemoryInventoryError::ReservationInBadMemory)
    {
        return false;
    }
    if tiny_registry
            .reserve(
                0x3000,
                0x1000,
                MemoryReservationKind::Other,
                MemoryReservationOwner::Unknown,
                ReservationLifetime::ExplicitReleaseOnly,
            )
            .err()
            != Some(MemoryReservationError::CapacityFull)
        || tiny_registry
            .reserve(
                u64::MAX - 0x7ff,
                0x1000,
                MemoryReservationKind::Other,
                MemoryReservationOwner::Unknown,
                ReservationLifetime::ExplicitReleaseOnly,
            )
            .err()
            != Some(MemoryReservationError::AddressOverflow)
        || tiny_registry
            .reserve(
                0x5000,
                0,
                MemoryReservationKind::Other,
                MemoryReservationOwner::Unknown,
                ReservationLifetime::ExplicitReleaseOnly,
            )
            .err()
            != Some(MemoryReservationError::EmptyRange)
    {
        return false;
    }

    allocator.allocated_frames() == 5
        && allocator.issued_frames() == 5
        && allocator.reusable_frames() == 0
}
/// Verify that hardware-managed Accessed bits are accepted on intermediate
/// page-table entries while all unrelated permission and reserved flags fail.
pub(crate) fn test_intermediate_page_table_accessed_bit_policy() -> bool {
    arch::x86_64::paging_build::test_intermediate_entry_accessed_bit_policy()
}
