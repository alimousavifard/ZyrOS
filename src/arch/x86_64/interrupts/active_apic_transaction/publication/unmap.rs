// SPDX-License-Identifier: MIT OR Apache-2.0
//! Verified teardown of the four-level, single-BSP test window only.

use super::*;

const FAILED: Error = Error::LiveUnmapFailed;

// Only a sticky Accessed transition is legal. These pages are never
// written through their APIC addresses, so a Dirty bit is a conflict.
#[inline(never)]
fn clear_word(word: &AtomicU64, expected: u64) -> Result<u8, Error> {
    if expected & (PRESENT | DIRTY) != PRESENT {
        return Err(FAILED);
    }
    let retries = match word.compare_exchange(expected, 0, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => 0,
        Err(value) if expected & ACCESSED == 0 && value == expected | ACCESSED => {
            word.compare_exchange(value, 0, Ordering::AcqRel, Ordering::Acquire)
                .map_err(|_| FAILED)?;
            1
        }
        Err(_) => return Err(FAILED),
    };
    if word.load(Ordering::Acquire) != 0 {
        return Err(FAILED);
    }
    Ok(retries)
}

// The only callers below use a verified, privately owned path or its
// unique root entry. No pointer or reference escapes this operation.
fn clear(
    reader: &AuditedPathReader<'_>,
    table: u64,
    level: u8,
    index: usize,
    expected: u64,
) -> Result<u8, Error> {
    let observed = reader.load(table, level, index)?;
    if observed & !ACCESSED != expected {
        return Err(FAILED);
    }
    // SAFETY: load verified level, bounds and alignment in the current
    // audited inventory. The zone retains even already detached tables.
    let page = unsafe { reader.direct_map.mapped_page_entries(table) }.map_err(|_| FAILED)?;
    // SAFETY: same aligned writable word. IF is clear on the only BSP.
    let word = unsafe { AtomicU64::from_ptr(page.as_ptr().add(index)) };
    // Once observed set, Accessed must never regress to zero before CAS.
    clear_word(word, observed)
}

// Inventory deduplicates frames. Count the actual edges before changing
// anything so a second path cannot lose a shared mapping.
fn audit_edges(
    reader: &AuditedPathReader<'_>,
    frames: &[u64],
    root: u64,
    base: u64,
    mask: u64,
) -> Result<(), Error> {
    let mut seen = 0u8;
    for record in reader.tables {
        let level = record.level();
        if level == 1 {
            continue;
        }
        let table = record.physical_address();
        // SAFETY: fresh inventory with RW/S/NX HHDM audit, no live borrows.
        let entries =
            unsafe { reader.direct_map.mapped_page_entries(table) }.map_err(|_| FAILED)?;
        for slot in 0..PAGE_TABLE_ENTRY_COUNT {
            // SAFETY: the complete in-bounds page remains mapped throughout.
            let entry = unsafe { load_table_word(entries, slot) }?;
            if entry & (PRESENT | HUGE_PAGE) != PRESENT {
                continue;
            }
            let Some(i) = frames.iter().position(|&pa| pa == entry & mask) else {
                continue;
            };
            let source = if i == 0 { root } else { frames[i - 1] };
            if level as usize != 4 - i
                || source != table
                || slot != page_table_index(base, level)
                || seen & (1 << i) != 0
                || entry & !ACCESSED != frames[i] | PRESENT | WRITABLE | NX_BIT
            {
                return Err(FAILED);
            }
            seen |= 1 << i;
        }
    }
    if seen != 0b111 {
        return Err(FAILED);
    }
    Ok(())
}

// No table gets unlinked until every word of that child reads zero.
// No frame is cleared through a mutable view during this operation.
#[inline(never)]
fn drain(
    reader: &AuditedPathReader<'_>,
    fresh: &PreparedActiveApicTransaction,
    frames: &[u64],
    parent: PageTableParentSlot,
) -> Result<u8, Error> {
    let mut retries = 0;
    for i in 0..fresh.window.page_count() {
        let (page, token) = fresh.evidence.page_at(i).ok_or(FAILED)?;
        let expected =
            page.physical_base() | PRESENT | WRITABLE | NX_BIT | token.pat_index().leaf_flags_4k();
        retries += clear(reader, frames[2], 1, i, expected)?;
    }
    for i in (0..3).rev() {
        let level = (3 - i) as u8;
        for index in 0..PAGE_TABLE_ENTRY_COUNT {
            if reader.load(frames[i], level, index)? != 0 {
                return Err(FAILED);
            }
        }
        let source = if i == 0 {
            parent.table_physical_address
        } else {
            frames[i - 1]
        };
        let index = page_table_index(fresh.window.base().value(), level + 1);
        retries += clear(
            reader,
            source,
            level + 1,
            index,
            frames[i] | PRESENT | WRITABLE | NX_BIT,
        )?;
    }
    Ok(retries)
}

// Take the transaction by value. No error, even after a partial leaf
// removal, can propagate through the normal Buddy release path.
#[inline(never)]
pub(in super::super) fn cycle<
    'frames,
    'plans,
    T: PhysicalFrameToken,
    B: PhysicalFrameBackend<FrameToken = T>,
>(
    mut owner: UnpublishedApicTransaction<'frames, 'plans, T, B>,
    candidate: ApicMmioCandidate,
    active: &PageTableInspector<'_>,
    direct: &DirectMapView,
    storage: &mut [PageTableFrameRecord],
    zone: (u64, u64),
    access: &ParentAccess,
    checkpoint: impl FnOnce(),
) -> UnpublishedApicTransaction<'frames, 'plans, T, B> {
    if let Err(error) = try_cycle(
        &mut owner, candidate, active, direct, storage, zone, access, checkpoint,
    ) {
        owner.halt_retained(error);
    }
    owner
}

#[inline(never)]
fn try_cycle<T: PhysicalFrameToken, B: PhysicalFrameBackend<FrameToken = T>>(
    owner: &mut UnpublishedApicTransaction<'_, '_, T, B>,
    candidate: ApicMmioCandidate,
    active: &PageTableInspector<'_>,
    direct: &DirectMapView,
    storage: &mut [PageTableFrameRecord],
    zone: (u64, u64),
    access: &ParentAccess,
    checkpoint: impl FnOnce(),
) -> Result<(), Error> {
    // Finish the private probe first. Reuse its buffers, never its plans.
    owner.verify_detached(access, candidate, active, direct, storage)?;
    let base = &owner.retained.baseline;
    let held = &owner.held[..owner.retained.frames.len()];
    let frames = &owner.retained.frame_addresses[..held.len()];
    owner.pre.fill_with(|| None);
    let fresh = prepare_active_transaction(candidate, active, direct, storage, owner.pre)?;
    if fresh.baseline() != *base || fresh.window.page_count() != 2 || frames.len() != 3 {
        return Err(FAILED);
    }
    let checked = audit_offline_entries(&fresh, held, &owner.retained.frame_addresses, direct)?;
    owner.post.fill_with(|| None);
    build_window_plans(owner.post, base.window, base.tlb_state)?;
    if !covers_window(owner.post, base.window, base.tlb_state) {
        return Err(FAILED);
    }
    let pre = invalidate_private_window(candidate, base, owner.pre)?;
    let live = publish(
        owner,
        candidate,
        active,
        direct,
        storage,
        &fresh,
        zone,
        checked.entries,
        pre,
        checkpoint,
    )?;
    let reader = AuditedPathReader {
        direct_map: direct,
        tables: &storage[..live.tables],
    };
    let parent = base.target_path.first_missing_parent().ok_or(FAILED)?;
    if live.access != *access
        || reader.parent_alias(active, base)? != live.access
        || live.installed != frames[0] | PRESENT | WRITABLE | NX_BIT
    {
        return Err(FAILED);
    }
    let mask = ((1u64 << active.physical_address_bits()) - 1) & !(PAGE_BYTES - 1);
    audit_edges(
        &reader,
        frames,
        active.root_physical_address(),
        base.window.base().value(),
        mask,
    )?;
    owner.audit_zone()?;
    verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
    owner.pre.fill_with(|| None);
    let count = build_window_plans(owner.pre, base.window, base.tlb_state)?;
    if count != pre || !covers_window(owner.pre, base.window, base.tlb_state) {
        return Err(FAILED);
    }
    let retries = drain(&reader, &fresh, frames, parent)?;
    let invalidated = invalidate_private_window(candidate, base, owner.pre)?;
    if invalidated != count {
        return Err(FAILED);
    }
    // Reacquire the entire mapping plan, including the registry's physical
    // alias audit, while the zone and all frame tokens are still borrowed.
    owner.post.fill_with(|| None);
    let restored = prepare_active_transaction(candidate, active, direct, storage, owner.post)?;
    if restored.baseline() != *base || restored.report.alias_record_count() != 0 {
        return Err(FAILED);
    }
    audit_table_aliases(active, direct, base.pat, zone, frames)?;
    owner.verify_detached(access, candidate, active, direct, storage)?;
    serial::write_str("[APIC-LIVE-UNMAPPED] leaves=2 parents=3 zero_entries=1536 retries=");
    serial::write_dec_u64(retries as u64);
    serial::write_str(" unmap_invlpg=");
    serial::write_dec_u64(invalidated as u64);
    serial::write_str(" tables_restored=");
    serial::write_dec_u64(restored.report.active_table_frame_count() as u64);
    serial::write_str(" target_aliases=0 guards=2 held_tokens=3 root_zero=1 cpu_unchanged=1\r\n");
    Ok(())
}
