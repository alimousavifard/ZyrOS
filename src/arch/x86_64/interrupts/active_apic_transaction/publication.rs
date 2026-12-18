// SPDX-License-Identifier: MIT OR Apache-2.0
//! Single-BSP publication. The terminal profile holds every frame until
//! halt. Other Buddy profiles must prove teardown before returning control.

use super::*;
use crate::arch::x86_64::serial;
#[cfg(feature = "qemu-apic-publication-test")]
use crate::arch::x86_64::{debugcon, halt_forever};

#[cfg(not(feature = "qemu-apic-publication-test"))]
mod unmap;
#[cfg(not(feature = "qemu-apic-publication-test"))]
pub(super) use unmap::cycle;
use ActiveApicTransactionPlanError as Error;

const INVALID: Error = Error::PublishedWindowInvalid;
const TEST_ZONE_FRAMES: u64 = 16;

// Only this profile accepts the complete private four-level suffix.
// Bound every alias of every held frame to its two known RW/S/NX WB views.
fn audit_table_aliases(
    active: &PageTableInspector<'_>,
    direct: &DirectMapView,
    pat: PatSnapshot,
    zone: (u64, u64),
    frames: &[u64],
) -> Result<(), Error> {
    for &physical in frames {
        let offset = physical.checked_sub(zone.0).ok_or(INVALID)?;
        if offset >= TEST_ZONE_FRAMES * PAGE_BYTES {
            return Err(Error::OfflineFrameInvalid);
        }
        let hhdm = direct.offset().checked_add(physical).ok_or(INVALID)?;
        let kernel = zone.1.checked_add(offset).ok_or(INVALID)?;
        let mut aliases = [PageTableLeafRecord::EMPTY; 2];
        if hhdm == kernel
            || active
                .collect_physical_aliases(physical, PAGE_BYTES, &mut aliases)
                .map_err(|_| INVALID)?
                != 2
        {
            return Err(INVALID);
        }
        for expected in [hhdm, kernel] {
            let alias = aliases
                .iter()
                .find(|a| a.virtual_base() == expected)
                .ok_or(INVALID)?;
            let perm = alias.permissions();
            if alias.page_size_bytes() != PAGE_BYTES
                || alias.physical_base() != physical
                || !perm.is_writable()
                || perm.is_user_accessible()
                || perm.is_executable()
                || pat.entry_at(alias.pat_index()) != Some(PatMemoryType::WriteBack)
            {
                return Err(INVALID);
            }
        }
    }
    Ok(())
}

// SAFETY: the caller must keep the exact audited HHDM page and all three
// children live, with IF clear, no other writers and no overlapping views.
// A failed CAS is terminal. No retry can overwrite a competing publication.
#[inline(never)]
unsafe fn install(
    direct: &DirectMapView,
    parent: PageTableParentSlot,
    child: u64,
) -> Result<u64, Error> {
    let index = parent.entry_index as usize;
    if parent.raw_entry != 0
        || parent.table_level != 4
        || index >= PAGE_TABLE_ENTRY_COUNT
        || child == 0
        || child % PAGE_BYTES != 0
        || direct.frame_size().bytes() != PAGE_BYTES
    {
        return Err(Error::PublicationFailed);
    }
    // SAFETY: parent_access proved the sole writable HHDM alias.
    let entries = unsafe { direct.mapped_page_entries(parent.table_physical_address) }
        .map_err(|_| Error::PublicationFailed)?;
    let slot = entries.as_ptr().wrapping_add(index);
    if slot as usize % core::mem::align_of::<AtomicU64>() != 0 {
        return Err(Error::PublicationFailed);
    }
    let desired = child | PRESENT | WRITABLE | NX_BIT;
    // SAFETY: aligned in-page word. End this borrow before any other walk.
    let word = unsafe { AtomicU64::from_ptr(slot) };
    word.compare_exchange(0, desired, Ordering::AcqRel, Ordering::Acquire)
        .map_err(|_| Error::PublicationFailed)?;
    Ok(desired)
}

fn audit_window(
    active: &PageTableInspector<'_>,
    fresh: &PreparedActiveApicTransaction,
    reader: &AuditedPathReader<'_>,
    frames: &[u64],
) -> Result<(), Error> {
    let window = fresh.window;
    for guard in [window.leading_guard(), window.trailing_guard()] {
        if active.translate(guard).map_err(|_| INVALID)?.is_some() {
            return Err(INVALID);
        }
    }
    reader.confirm_absent_parent(
        fresh
            .leading_guard_path
            .first_missing_parent()
            .ok_or(INVALID)?,
    )?;
    for (i, &physical) in frames.iter().enumerate() {
        let level = (frames.len() - i) as u8;
        if let Some(&next) = frames.get(i + 1) {
            let index = page_table_index(window.base().value(), level);
            if reader.load(physical, level, index)? & !ACCESSED
                != next | PRESENT | WRITABLE | NX_BIT
            {
                return Err(INVALID);
            }
        } else if reader.load(physical, 1, window.page_count())? != 0 {
            return Err(INVALID);
        }
    }
    for i in 0..window.page_count() {
        let va = window.page_at(i).ok_or(INVALID)?;
        let (page, leaf) = fresh.evidence.page_at(i).ok_or(INVALID)?;
        let pa = page.physical_base();
        let tr = active.translate(va).map_err(|_| INVALID)?.ok_or(INVALID)?;
        let perm = tr.permissions();
        let mut aliases = [PageTableLeafRecord::EMPTY; 1];
        let count = active
            .collect_physical_aliases(pa, PAGE_BYTES, &mut aliases)
            .map_err(|_| INVALID)?;
        let alias = aliases[0];
        let expected = pa | PRESENT | WRITABLE | NX_BIT | leaf.pat_index().leaf_flags_4k();
        // Accessed may change on a page walk. Dirty is unexpected here.
        if tr.physical_address().value() != pa
            || tr.page_size_bytes() != PAGE_BYTES
            || !perm.is_writable()
            || perm.is_user_accessible()
            || perm.is_executable()
            || tr.pat_index() != leaf.pat_index().value()
            || fresh.evidence.pat_snapshot().entry(leaf.pat_index()) != PatMemoryType::Uncacheable
            || count != 1
            || alias.virtual_base() != va.value()
            || alias.physical_base() != pa
            || alias.table_physical_address() != frames[frames.len() - 1]
            || alias.entry_index() != i
            || alias.raw_entry() & !ACCESSED != expected
        {
            return Err(INVALID);
        }
        serial::write_str("[APIC-LIVE-LEAF] va=");
        serial::write_hex_u64(va.value());
        serial::write_str(" pa=");
        serial::write_hex_u64(pa);
        serial::write_str(" pat_uc_index=");
        serial::write_dec_u64(tr.pat_index() as u64);
        serial::write_str(" bytes=4096 rw=1 supervisor=1 nx=1 global=0 aliases=1\r\n");
    }
    Ok(())
}

#[cfg(feature = "qemu-apic-publication-test")]
#[inline(never)]
pub(super) fn run<T: PhysicalFrameToken, B: PhysicalFrameBackend<FrameToken = T>>(
    owner: UnpublishedApicTransaction<'_, '_, T, B>,
    candidate: ApicMmioCandidate,
    active: &PageTableInspector<'_>,
    direct: &DirectMapView,
    storage: &mut [PageTableFrameRecord],
    fresh: &PreparedActiveApicTransaction,
    zone: (u64, u64),
    entries: usize,
    pre: usize,
    checkpoint: impl FnOnce(),
) -> ! {
    if let Err(error) = publish(
        &owner, candidate, active, direct, storage, fresh, zone, entries, pre, checkpoint,
    ) {
        owner.halt_retained(error);
    }
    debugcon::write_str("[DEBUG] ZYROS_APIC_LIVE_VERIFIED\r\n");
    halt_forever()
}

// Evidence of a live path. Only the terminal image may retain it without
// teardown. In every other profile this receipt authorizes removal only.
#[cfg_attr(feature = "qemu-apic-publication-test", allow(dead_code))]
struct Published {
    access: ParentAccess,
    installed: u64,
    tables: usize,
}

// A cancellation is a known caller decision after our CAS. Never turn
// a failed CAS, a partial INVLPG batch or an audit error into a request
// to reclaim potentially shared frames.
enum PostInstall {
    Continue(usize),
    #[cfg(not(feature = "qemu-apic-publication-test"))]
    Cancel(unmap::Cut),
}

fn post_install(
    candidate: ApicMmioCandidate,
    base: &OfflineBaseline,
    plans: &WindowPlans,
) -> Result<PostInstall, Error> {
    #[cfg(not(feature = "qemu-apic-publication-test"))]
    if cfg!(feature = "qemu-buddy-capacity-bitmap-test") {
        return Ok(PostInstall::Cancel(unmap::Cut::Installed));
    }
    let post = invalidate_private_window(candidate, base, plans)?;
    #[cfg(not(feature = "qemu-apic-publication-test"))]
    if cfg!(feature = "qemu-buddy-capacity-prepared-descriptors-test") {
        return Ok(PostInstall::Cancel(unmap::Cut::Flushed(post)));
    }
    Ok(PostInstall::Continue(post))
}

#[inline(never)]
fn publish<T: PhysicalFrameToken, B: PhysicalFrameBackend<FrameToken = T>>(
    owner: &UnpublishedApicTransaction<'_, '_, T, B>,
    candidate: ApicMmioCandidate,
    active: &PageTableInspector<'_>,
    direct: &DirectMapView,
    storage: &mut [PageTableFrameRecord],
    fresh: &PreparedActiveApicTransaction,
    zone: (u64, u64),
    entries: usize,
    pre: usize,
    checkpoint: impl FnOnce(),
) -> Result<Published, Error> {
    let base = &owner.retained.baseline;
    let n = owner.retained.frames.len();
    let frames = &owner.retained.frame_addresses[..n];
    let before = base.report.active_table_frame_count() as usize;
    owner.check_unlinked()?;
    owner.audit_zone()?;
    let parent = base
        .target_path
        .first_missing_parent()
        .ok_or(Error::ParentAccessInvalid)?;
    let ready = if cfg!(feature = "qemu-apic-publication-test") {
        !owner.live_zero_cas && owner.recovery == Recovery::Unattempted
    } else {
        owner.live_zero_cas && owner.recovery == Recovery::Invalidated
    };
    if !ready
        || active.levels() != 4
        || parent.table_physical_address != active.root_physical_address()
        || owner.zone_frames != TEST_ZONE_FRAMES
        || n != 3
        || before + n > storage.len()
        || entries != n * PAGE_TABLE_ENTRY_COUNT
        || pre != base.window.page_count() + APIC_GUARD_PAGE_COUNT
        || frames[0] >> active.physical_address_bits() != 0
    {
        return Err(Error::PublicationFailed);
    }
    audit_table_aliases(active, direct, base.pat, zone, frames)?;
    let reader = AuditedPathReader {
        direct_map: direct,
        tables: &storage[..before],
    };
    let access = reader.parent_access(active, base)?;
    verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
    // SAFETY: fresh preflight verified the exact suffix and zero parent.
    // No active access overlaps the CAS. The owner stays held until verified teardown or halt.
    let installed = unsafe { install(direct, parent, frames[0]) }?;
    serial::write_str("[APIC-LIVE-PUBLISHED] parent_level=4 parent_index=");
    serial::write_dec_u64(parent.entry_index as u64);
    serial::write_str(" entry=");
    serial::write_hex_u64(installed);
    serial::write_str(" publications=1 retries=0 pre_invlpg=");
    serial::write_dec_u64(pre as u64);
    serial::write_str("\r\n");

    let (post, rollback) = match post_install(candidate, base, owner.post)? {
        PostInstall::Continue(count) => (count, false),
        #[cfg(not(feature = "qemu-apic-publication-test"))]
        PostInstall::Cancel(cut) => {
            owner.check_unlinked()?;
            owner.audit_zone()?;
            verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
            // Complete a missing flush exactly once. A completed batch
            // is already checked by invalidate_private_window on return.
            (cut.finish_flush(candidate, base, owner.post)?, true)
        }
    };
    if post != pre
        || reader.load(
            parent.table_physical_address,
            4,
            parent.entry_index as usize,
        )? & !ACCESSED
            != installed
    {
        return Err(INVALID);
    }
    let after = active
        .inventory_table_frames(storage)
        .map_err(|_| Error::PageTableInventoryFailed)?;
    if after != before + n {
        return Err(Error::PageTableInventoryFailed);
    }
    let tables = &storage[..after];
    audit_active_table_hhdm(active, direct, tables)?;
    audit_table_aliases(active, direct, base.pat, zone, frames)?;
    let live = AuditedPathReader {
        direct_map: direct,
        tables,
    };
    #[cfg(not(feature = "qemu-apic-publication-test"))]
    if rollback {
        // An incomplete publication has no success receipt. Independently
        // prove every word, including unused slots, before entering unmap.
        unmap::audit_words(&live, fresh, frames, 0, n)?;
    }
    audit_window(active, fresh, &live, frames)?;
    let state = owner.audit_zone()?;
    checkpoint();
    verify_cpu_state(candidate, base.pat, base.paging_state, base.tlb_state)?;
    if rollback {
        serial::write_str("[APIC-LIVE-ROLLBACK-ONLY] checked_words=1536 targets=");
    } else {
        serial::write_str("[APIC-LIVE-VERIFIED] targets=");
    }
    serial::write_dec_u64(base.window.page_count() as u64);
    serial::write_str(" guards=2 post_invlpg=");
    serial::write_dec_u64(post as u64);
    serial::write_str(" tables_before=");
    serial::write_dec_u64(before as u64);
    serial::write_str(" tables_after=");
    serial::write_dec_u64(after as u64);
    serial::write_str(" held_tokens=");
    serial::write_dec_u64(state.allocated_frames());
    serial::write_str(" free_frames=");
    serial::write_dec_u64(state.available_frames());
    serial::write_str(" cpu_unchanged=1 mmio_dereferences=0 terminal=");
    serial::write_dec_u64(cfg!(feature = "qemu-apic-publication-test") as u64);
    serial::write_str("\r\n");
    Ok(Published {
        access,
        installed,
        tables: after,
    })
}
