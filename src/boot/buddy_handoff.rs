// SPDX-License-Identifier: MIT OR Apache-2.0
//! Reversible all-zone Buddy handoff preparation and validation.

use crate::memory;

#[derive(Clone, Copy)]
pub(crate) struct BuddyBatchPreflightReport {
    pub(crate) zone_count: usize,
    pub(crate) total_frames: u64,
    pub(crate) free_block_slots: usize,
    pub(crate) bitmap_words: usize,
    pub(crate) prepared_slot_bytes: usize,
    pub(crate) prepared_storage_bytes: usize,
    pub(crate) committed_slot_bytes: usize,
    pub(crate) committed_storage_bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BuddyBatchPreflightError {
    InvalidPlanSet,
    WorkspaceCapacity,
    WorkspaceLayout,
    ArithmeticOverflow,
    Claim,
    Preparation,
    ManagerValidation,
    ClaimLeak,
}

impl BuddyBatchPreflightError {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidPlanSet => "Buddy batch plan set is empty or inconsistent",
            Self::WorkspaceCapacity => "Buddy batch metadata or descriptor workspace is too small",
            Self::WorkspaceLayout => "Buddy batch descriptor workspace has invalid alignment",
            Self::ArithmeticOverflow => "Buddy batch workspace size arithmetic overflowed",
            Self::Claim => "Buddy batch could not acquire every source-derived zone claim",
            Self::Preparation => "Buddy batch could not prepare every source-derived zone",
            Self::ManagerValidation => {
                "PreparedClaimedBuddyZoneManager rejected the complete prepared set"
            }
            Self::ClaimLeak => "Buddy batch cleanup left one or more zone claims active",
        }
    }
}

/// Construct every source-derived Buddy zone at once and validate the complete
/// prepared set. Rehearsal callers set `retain_prepared_batch=false`, causing
/// every claim to be dropped before PMM restoration. The final C1 caller sets
/// it to true and receives the still-reversible prepared manager for commit.
///
/// The descriptor arenas contain raw `MaybeUninit<u64>` storage. The prepared
/// Option slots are initialized to `None` before a typed slice is formed.
/// Committed output slots remain `MaybeUninit` until the manager's infallible
/// commit moves every prepared allocator into the complete output prefix.
pub(crate) fn prepare_buddy_batch_preflight<'zones, 'claim, 'set, 'workspace, 'source, S>(
    claim_set: &'claim memory::frame::BuddyZonePlanClaimSet<'set, 'source, S>,
    free_blocks_storage: &'workspace mut [memory::BuddyFreeBlockSlot],
    bitmap_storage: &'workspace mut [u64],
    prepared_descriptor_storage: &'zones mut [core::mem::MaybeUninit<u64>],
    committed_descriptor_storage: &'zones mut [core::mem::MaybeUninit<u64>],
    retain_prepared_batch: bool,
) -> Result<
    (
        Option<
            memory::frame::PreparedClaimedBuddyZoneManager<
                'zones,
                'claim,
                'set,
                'workspace,
                'source,
                S,
            >,
        >,
        BuddyBatchPreflightReport,
    ),
    BuddyBatchPreflightError,
>
where
    S: memory::MemoryRegionSource,
{
    type Prepared<'claim, 'set, 'workspace, 'source, S: memory::MemoryRegionSource> =
        memory::PreparedClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S>;
    type Committed<'claim, 'set, 'workspace, 'source, S: memory::MemoryRegionSource> =
        memory::frame::ClaimedBuddyAllocator<'claim, 'set, 'workspace, 'source, S>;

    let zone_count = claim_set.plan_count();
    let summary = claim_set.summary();
    if zone_count == 0 || summary.zone_count() != zone_count {
        return Err(BuddyBatchPreflightError::InvalidPlanSet);
    }

    let prepared_slot_size =
        core::mem::size_of::<Option<Prepared<'claim, 'set, 'workspace, 'source, S>>>();
    let committed_slot_size = core::mem::size_of::<
        core::mem::MaybeUninit<Committed<'claim, 'set, 'workspace, 'source, S>>,
    >();
    let prepared_required_bytes = prepared_slot_size
        .checked_mul(zone_count)
        .ok_or(BuddyBatchPreflightError::ArithmeticOverflow)?;
    let committed_required_bytes = committed_slot_size
        .checked_mul(zone_count)
        .ok_or(BuddyBatchPreflightError::ArithmeticOverflow)?;
    let prepared_capacity_bytes = core::mem::size_of_val(prepared_descriptor_storage);
    let committed_capacity_bytes = core::mem::size_of_val(committed_descriptor_storage);

    let prepared_base = prepared_descriptor_storage.as_mut_ptr();
    let committed_base = committed_descriptor_storage.as_mut_ptr();
    let prepared_alignment =
        core::mem::align_of::<Option<Prepared<'claim, 'set, 'workspace, 'source, S>>>();
    let committed_alignment = core::mem::align_of::<
        core::mem::MaybeUninit<Committed<'claim, 'set, 'workspace, 'source, S>>,
    >();

    if (prepared_base as usize) % prepared_alignment != 0
        || (committed_base as usize) % committed_alignment != 0
    {
        return Err(BuddyBatchPreflightError::WorkspaceLayout);
    }
    if summary.full_capacity_free_block_slots() > free_blocks_storage.len()
        || summary.required_bitmap_words() > bitmap_storage.len()
        || prepared_required_bytes > prepared_capacity_bytes
        || committed_required_bytes > committed_capacity_bytes
    {
        return Err(BuddyBatchPreflightError::WorkspaceCapacity);
    }

    let prepared_slots_ptr =
        prepared_base.cast::<Option<Prepared<'claim, 'set, 'workspace, 'source, S>>>();
    let committed_slots_ptr = committed_base
        .cast::<core::mem::MaybeUninit<Committed<'claim, 'set, 'workspace, 'source, S>>>();

    // SAFETY: capacity and alignment were checked above. Every Option slot is
    // initialized before a reference to the typed slice is created.
    for index in 0..zone_count {
        unsafe {
            prepared_slots_ptr.add(index).write(None);
        }
    }

    let free_blocks_base = free_blocks_storage.as_mut_ptr();
    let free_blocks_capacity = free_blocks_storage.len();
    let bitmap_base = bitmap_storage.as_mut_ptr();
    let bitmap_capacity = bitmap_storage.len();

    let mut free_block_cursor = 0usize;
    let mut bitmap_cursor = 0usize;

    let preparation_result = (|| -> Result<(), BuddyBatchPreflightError> {
        // SAFETY: the slots were initialized to None above, and this mutable
        // slice is the only typed access to the prepared descriptor arena.
        let prepared_slots =
            unsafe { core::slice::from_raw_parts_mut(prepared_slots_ptr, zone_count) };

        for index in 0..zone_count {
            let claim = claim_set
                .claim(index)
                .map_err(|_| BuddyBatchPreflightError::Claim)?;
            let plan = claim.plan();

            let free_slot_count = plan
                .full_capacity_free_block_slots()
                .ok_or(BuddyBatchPreflightError::ArithmeticOverflow)?;
            let bitmap_word_count = plan
                .required_bitmap_words()
                .ok_or(BuddyBatchPreflightError::ArithmeticOverflow)?;
            if free_slot_count == 0 || bitmap_word_count == 0 {
                return Err(BuddyBatchPreflightError::InvalidPlanSet);
            }

            let free_block_end = free_block_cursor
                .checked_add(free_slot_count)
                .ok_or(BuddyBatchPreflightError::ArithmeticOverflow)?;
            if free_block_end > free_blocks_capacity {
                return Err(BuddyBatchPreflightError::WorkspaceCapacity);
            }
            let bitmap_end = bitmap_cursor
                .checked_add(bitmap_word_count)
                .ok_or(BuddyBatchPreflightError::ArithmeticOverflow)?;
            if bitmap_end > bitmap_capacity {
                return Err(BuddyBatchPreflightError::WorkspaceCapacity);
            }

            // SAFETY: checked monotonic cursors partition the free-block and
            // bitmap arrays into disjoint per-zone slices. Each prepared
            // allocator retains only its own pair of slices.
            let free_blocks: &'workspace mut [memory::BuddyFreeBlockSlot] = unsafe {
                core::slice::from_raw_parts_mut(
                    free_blocks_base.add(free_block_cursor),
                    free_slot_count,
                )
            };
            let bitmap: &'workspace mut [u64] = unsafe {
                core::slice::from_raw_parts_mut(bitmap_base.add(bitmap_cursor), bitmap_word_count)
            };

            let prepared = claim
                .prepare_buddy_allocator(free_blocks, bitmap)
                .map_err(|_| BuddyBatchPreflightError::Preparation)?;
            if prepared.plan() != plan {
                drop(prepared);
                return Err(BuddyBatchPreflightError::Preparation);
            }

            prepared_slots[index] = Some(prepared);
            free_block_cursor = free_block_end;
            bitmap_cursor = bitmap_end;
        }

        if free_block_cursor != summary.full_capacity_free_block_slots()
            || bitmap_cursor != summary.required_bitmap_words()
        {
            return Err(BuddyBatchPreflightError::Preparation);
        }
        Ok(())
    })();

    if let Err(error) = preparation_result {
        // SAFETY: no manager borrows the descriptor slice yet. Every initialized
        // Some slot is taken and dropped, releasing its reversible claim.
        let prepared_slots =
            unsafe { core::slice::from_raw_parts_mut(prepared_slots_ptr, zone_count) };
        for slot in prepared_slots.iter_mut() {
            drop(slot.take());
        }
        return Err(error);
    }

    // SAFETY: every prepared slot is Some and committed storage has sufficient
    // capacity/alignment. MaybeUninit slots are valid before initialization.
    let manager_result = unsafe {
        let prepared_slots = core::slice::from_raw_parts_mut(prepared_slots_ptr, zone_count);
        let committed_slots = core::slice::from_raw_parts_mut(committed_slots_ptr, zone_count);
        memory::PreparedClaimedBuddyZoneManager::new(prepared_slots, committed_slots)
    };

    let manager = match manager_result {
        Ok(manager) => manager,
        Err(_) => {
            // `new` performs all checks before returning Err and does not
            // consume any prepared slot or initialize a committed output.
            let prepared_slots =
                unsafe { core::slice::from_raw_parts_mut(prepared_slots_ptr, zone_count) };
            for slot in prepared_slots.iter_mut() {
                drop(slot.take());
            }
            return Err(BuddyBatchPreflightError::ManagerValidation);
        }
    };

    if manager.zone_count() != zone_count
        || manager.total_frames() != summary.frame_count()
        || claim_set.claimed_count() != zone_count
    {
        drop(manager);
        // SAFETY: the prepared manager has been dropped, so its exclusive
        // descriptor borrow has ended. Release every reversible plan claim.
        let prepared_slots =
            unsafe { core::slice::from_raw_parts_mut(prepared_slots_ptr, zone_count) };
        for slot in prepared_slots.iter_mut() {
            drop(slot.take());
        }
        return Err(BuddyBatchPreflightError::ClaimLeak);
    }

    let report = BuddyBatchPreflightReport {
        zone_count,
        total_frames: summary.frame_count(),
        free_block_slots: free_block_cursor,
        bitmap_words: bitmap_cursor,
        prepared_slot_bytes: prepared_slot_size,
        prepared_storage_bytes: prepared_required_bytes,
        committed_slot_bytes: committed_slot_size,
        committed_storage_bytes: committed_required_bytes,
    };
    if retain_prepared_batch {
        return Ok((Some(manager), report));
    }

    // The reversible rehearsal deliberately drops the complete manager and
    // every prepared zone before the claim set is released and PMM restored.
    drop(manager);
    let prepared_slots = unsafe { core::slice::from_raw_parts_mut(prepared_slots_ptr, zone_count) };
    for slot in prepared_slots.iter_mut() {
        drop(slot.take());
    }
    if claim_set.claimed_count() != 0 {
        return Err(BuddyBatchPreflightError::ClaimLeak);
    }
    Ok((None, report))
}
