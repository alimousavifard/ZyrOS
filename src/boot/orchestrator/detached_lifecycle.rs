// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bounded detached page-table and registered address-space lifecycle checks.
//!
//! These boot-time experiments use the existing PMM and fixed stack workspaces.
//! They do not activate a candidate root or change the production paging state.

use crate::arch;
use crate::arch::x86_64::debugcon::write_str as debugcon_write_str;
use crate::arch::x86_64::direct_map::DirectMapView;
use crate::boot::allocator::allocate_frame_or_halt;
use crate::memory::{self, MemoryRegionSource, PhysicalFrameAllocator};

/// Exercise detached page-table ownership, reclamation and exact PMM reuse.
#[inline(never)]
pub(super) fn run_owned_page_table_lifecycle<'allocator, S>(
    direct_map: &DirectMapView,
    frame_allocator: &mut PhysicalFrameAllocator<'allocator, S>,
    page_table_levels: u8,
    physical_address_bits: u8,
)
where
    S: MemoryRegionSource,
{
    const TABLE_FRAME_WORKSPACE_CAPACITY: usize = 5;
    let table_frame_count = page_table_levels as usize;
    let mut table_frame_slots: [Option<memory::PhysicalFrame<'allocator>>;
        TABLE_FRAME_WORKSPACE_CAPACITY] = core::array::from_fn(|_| None);
    let mut original_table_frame_addresses = [0u64; TABLE_FRAME_WORKSPACE_CAPACITY];

    for index in 0..table_frame_count {
        let frame = allocate_frame_or_halt(
            frame_allocator,
            "Owned page-table lifecycle frame allocation",
            "[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n",
        );
        original_table_frame_addresses[index] = frame.start_address();
        table_frame_slots[index] = Some(frame);
    }

    let mut table_frame_activity = [false; TABLE_FRAME_WORKSPACE_CAPACITY];
    let backing_frame = allocate_frame_or_halt(
        frame_allocator,
        "Owned page-table lifecycle backing-frame allocation",
        "[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n",
    );
    let page_size = match memory::PageSize::new(4096) {
        Ok(value) => value,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Owned page-table lifecycle page size is invalid.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let page_permissions = match memory::PagePermissions::new(true, true, false) {
        Ok(value) => value,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Owned page-table lifecycle permissions are invalid.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let table_test_virtual = memory::VirtualAddress::new(0xffff_9000_0000_0000);
    let table_test_mapping = match memory::PageMapping::new(
        table_test_virtual,
        memory::PhysicalAddress::new(backing_frame.start_address()),
        page_size,
        page_permissions,
    ) {
        Ok(value) => value,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Owned page-table lifecycle mapping descriptor is invalid.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let mut ownership_test_table = match unsafe {
        arch::x86_64::paging_build::DetachedPageTable::new(
            direct_map,
            &mut table_frame_slots[..table_frame_count],
            &mut table_frame_activity[..table_frame_count],
            page_table_levels,
            physical_address_bits,
        )
    } {
        Ok(table) => table,
        Err(error) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Owned page-table lifecycle initialization: ",
            );
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if ownership_test_table
        .map_4k(table_test_mapping, &backing_frame)
        .is_err()
        || !matches!(
            ownership_test_table.unmap_4k(table_test_virtual),
            Ok(Some(_))
        )
        || ownership_test_table.mapping_count() != 0
        || ownership_test_table.guard_count() != 0
        || ownership_test_table.used_table_frames() != 1
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Owned page-table lifecycle did not return to an empty root.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let mut reclaimed_table_frames =
        match unsafe { ownership_test_table.into_reclaimable_frames(frame_allocator) } {
            Ok(frames) => frames,
            Err((error, _table)) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Owned page-table frame reclamation preflight: ",
                );
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

    let released_table_frames = match reclaimed_table_frames.release_all() {
        Ok(count) => count,
        Err(error) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Returning owned page-table frames to PMM: ",
            );
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    if released_table_frames != table_frame_count
        || reclaimed_table_frames.remaining_frames() != 0
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Owned page-table frame release count is inconsistent.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    drop(reclaimed_table_frames);

    if table_frame_slots[..table_frame_count]
        .iter()
        .any(Option::is_some)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Released page-table workspace still contains ownership tokens.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let mut reused_table_frames: [Option<memory::PhysicalFrame<'allocator>>;
        TABLE_FRAME_WORKSPACE_CAPACITY] = core::array::from_fn(|_| None);
    for index in 0..table_frame_count {
        let frame = allocate_frame_or_halt(
            frame_allocator,
            "Reused page-table lifecycle frame allocation",
            "[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n",
        );
        if !original_table_frame_addresses[..table_frame_count].contains(&frame.start_address())
            || reused_table_frames[..index]
                .iter()
                .filter_map(|slot| slot.as_ref())
                .any(|previous| previous.start_address() == frame.start_address())
        {
            arch::x86_64::serial::write_str(
                "[FAIL] PMM did not uniquely reuse the reclaimed page-table frames.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
        reused_table_frames[index] = Some(frame);
    }

    for slot in reused_table_frames[..table_frame_count].iter_mut() {
        let Some(frame) = slot.take() else {
            arch::x86_64::serial::write_str(
                "[FAIL] Reused page-table frame token disappeared.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        };
        if let Err(error) = frame_allocator.free_frame(frame) {
            arch::x86_64::serial::write_str("[FAIL] Returning reused page-table frame: ");
            arch::x86_64::serial::write_str(error.reason().as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    }

    if let Err(error) = frame_allocator.free_frame(backing_frame) {
        arch::x86_64::serial::write_str(
            "[FAIL] Returning page-table lifecycle backing frame: ",
        );
        arch::x86_64::serial::write_str(error.reason().as_str());
        arch::x86_64::serial::write_str("\r\n");
        debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    arch::x86_64::serial::write_str("[ OK ] Detached page-table frame ownership, reclamation, and PMM reuse test passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_OWNED_PAGE_TABLE_FRAME_RECLAIM_PASSED\r\n");
}

/// Exercise registry-backed address-space retirement and resource destruction.
#[inline(never)]
pub(super) fn run_registered_address_space_destruction<'allocator, S>(
    direct_map: &DirectMapView,
    frame_allocator: &mut PhysicalFrameAllocator<'allocator, S>,
    page_table_levels: u8,
    physical_address_bits: u8,
)
where
    S: MemoryRegionSource,
{
    const DESTROY_TABLE_FRAME_CAPACITY: usize = 5;
    let allocated_frames_before = frame_allocator.allocated_frames();
    let table_frame_count = page_table_levels as usize;
    if table_frame_count == 0 || table_frame_count > DESTROY_TABLE_FRAME_CAPACITY {
        arch::x86_64::serial::write_str(
            "[FAIL] Registered destruction table-frame capacity is invalid.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let mut table_frame_slots: [Option<memory::PhysicalFrame<'allocator>>;
        DESTROY_TABLE_FRAME_CAPACITY] = core::array::from_fn(|_| None);
    for slot in table_frame_slots[..table_frame_count].iter_mut() {
        *slot = Some(allocate_frame_or_halt(
            frame_allocator,
            "Registered address-space destruction table-frame allocation",
            "[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n",
        ));
    }
    let mut table_frame_activity = [false; DESTROY_TABLE_FRAME_CAPACITY];
    let mut registry_slots = [memory::AddressSpaceSlot::EMPTY; 1];
    let mut registry = memory::AddressSpaceRegistry::new(&mut registry_slots);
    let address_space_id = match registry.create() {
        Ok(id) => id,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Registered destruction record creation failed.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let page_table = match unsafe {
        arch::x86_64::paging_build::DetachedPageTable::new(
            direct_map,
            &mut table_frame_slots[..table_frame_count],
            &mut table_frame_activity[..table_frame_count],
            page_table_levels,
            physical_address_bits,
        )
    } {
        Ok(table) => table,
        Err(error) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Registered destruction page-table initialization: ",
            );
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let mut registered_space = match arch::x86_64::address_space::RegisteredAddressSpace::attach(
        &mut registry,
        address_space_id,
        page_table,
    ) {
        Ok(space) => space,
        Err(error) => {
            arch::x86_64::serial::write_str("[FAIL] Registered destruction adapter attach: ");
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    let backing_frame = allocate_frame_or_halt(
        frame_allocator,
        "Registered destruction backing-frame allocation",
        "[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n",
    );
    let destroy_virtual = memory::VirtualAddress::new(0xffff_9100_0000_0000);
    let destroy_page_size = match memory::PageSize::new(4096) {
        Ok(size) => size,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Registered destruction page size invalid.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let destroy_permissions = match memory::PagePermissions::new(true, true, false) {
        Ok(permissions) => permissions,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Registered destruction permissions invalid.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    let destroy_mapping = match memory::PageMapping::new(
        destroy_virtual,
        memory::PhysicalAddress::new(backing_frame.start_address()),
        destroy_page_size,
        destroy_permissions,
    ) {
        Ok(mapping) => mapping,
        Err(_) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Registered destruction mapping descriptor invalid.\r\n",
            );
            debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };

    if registered_space
        .map_4k(destroy_mapping, &backing_frame)
        .is_err()
        || registered_space.mark_ready().is_err()
    {
        arch::x86_64::serial::write_str("[FAIL] Registered destruction setup failed.\r\n");
        debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    if registered_space.retire()
        != Err(
            arch::x86_64::address_space::RegisteredAddressSpaceError::Registry(
                memory::AddressSpaceError::MappingsRemain,
            ),
        )
        || registered_space.info().map(|info| info.state())
            != Ok(memory::AddressSpaceState::Ready)
        || registered_space.info().map(|info| info.mapping_count()) != Ok(1)
        || registered_space.unmap_4k(destroy_virtual).is_err()
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Registered destruction did not safely reject a live mapping.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    if let Err(error) = frame_allocator.free_frame(backing_frame) {
        arch::x86_64::serial::write_str(
            "[FAIL] Returning registered destruction backing frame: ",
        );
        arch::x86_64::serial::write_str(error.reason().as_str());
        arch::x86_64::serial::write_str("\r\n");
        let _returned_frame = error.into_frame();
        debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    let mut destruction =
        match unsafe { registered_space.begin_backend_destruction(frame_allocator) } {
            Ok(destruction) => destruction,
            Err((error, _space)) => {
                arch::x86_64::serial::write_str(
                    "[FAIL] Registered address-space destruction preflight: ",
                );
                arch::x86_64::serial::write_str(error.as_str());
                arch::x86_64::serial::write_str("\r\n");
                debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
                arch::x86_64::halt_forever();
            }
        };

    let released_count = match destruction.release_all() {
        Ok(count) => count,
        Err(error) => {
            arch::x86_64::serial::write_str(
                "[FAIL] Registered address-space resource release: ",
            );
            arch::x86_64::serial::write_str(error.as_str());
            arch::x86_64::serial::write_str("\r\n");
            debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
            arch::x86_64::halt_forever();
        }
    };
    if released_count != table_frame_count
        || destruction.remaining_frames() != 0
        || !destruction.is_destroyed()
        || destruction.id() != address_space_id
        || destruction.release_all() != Ok(0)
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Registered address-space destruction audit failed.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
        arch::x86_64::halt_forever();
    }
    drop(destruction);

    if registry.used() != 0
        || registry.info(address_space_id).err()
            != Some(memory::AddressSpaceError::UnknownAddressSpace)
        || table_frame_slots[..table_frame_count]
            .iter()
            .any(Option::is_some)
        || frame_allocator.allocated_frames() != allocated_frames_before
    {
        arch::x86_64::serial::write_str(
            "[FAIL] Registered address-space resources remained after destruction.\r\n",
        );
        debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_FAILED\r\n");
        arch::x86_64::halt_forever();
    }

    arch::x86_64::serial::write_str("[ OK ] Registered detached address-space destruction and resource audit test passed\r\n");
    debugcon_write_str("[DEBUG] ZYROS_REGISTERED_ADDRESS_SPACE_DESTROY_PASSED\r\n");
}
