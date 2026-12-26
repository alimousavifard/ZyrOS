// SPDX-License-Identifier: MIT OR Apache-2.0
use super::layout::*;
use crate::arch::x86_64::port_io::port_out16;
use core::sync::atomic::Ordering;
pub(super) fn dma_write16(hhdm_offset: u64, physical: u64, value: u16) {
    // SAFETY: physical names an exclusively claimed,
    // retained DMA frame covered by the audited HHDM.
    unsafe {
        core::ptr::write_volatile((hhdm_offset + physical) as *mut u16, value);
    }
}

pub(super) fn dma_read16(hhdm_offset: u64, physical: u64) -> u16 {
    // SAFETY: as dma_write16, read side.
    unsafe { core::ptr::read_volatile((hhdm_offset + physical) as *const u16) }
}

pub(super) fn dma_write32(hhdm_offset: u64, physical: u64, value: u32) {
    // SAFETY: as dma_write16.
    unsafe {
        core::ptr::write_volatile((hhdm_offset + physical) as *mut u32, value);
    }
}

pub(super) fn dma_write64(hhdm_offset: u64, physical: u64, value: u64) {
    // SAFETY: as dma_write16.
    unsafe {
        core::ptr::write_volatile((hhdm_offset + physical) as *mut u64, value);
    }
}

pub(super) fn write_desc(
    hhdm_offset: u64,
    queue_phys: u64,
    index: u64,
    addr: u64,
    len: u32,
    flags: u16,
    next: u16,
) {
    dma_write64(hhdm_offset, queue_phys + index * 16, addr);
    dma_write32(hhdm_offset, queue_phys + index * 16 + 8, len);
    dma_write16(hhdm_offset, queue_phys + index * 16 + 12, flags);
    dma_write16(hhdm_offset, queue_phys + index * 16 + 14, next);
}

/// Publish descriptor `index` on one avail ring and
/// notify the queue. The caller has already written
/// the descriptor and the buffer contents.
pub(super) fn publish(
    io_base: u16,
    hhdm_offset: u64,
    queue_phys: u64,
    queue_size: u16,
    queue_index: u16,
    avail_idx: &mut u16,
    index: u64,
) {
    let avail = queue_phys + avail_offset(queue_size);
    let slot = ring_slot(*avail_idx, queue_size);
    dma_write16(hhdm_offset, avail + 4 + slot * 2, index as u16);
    core::sync::atomic::fence(Ordering::SeqCst);
    *avail_idx = avail_idx.wrapping_add(1);
    dma_write16(hhdm_offset, avail + 2, *avail_idx);
    core::sync::atomic::fence(Ordering::SeqCst);
    port_out16(io_base + 0x10, queue_index);
}

/// PERF-09 (ADR-104): publish several descriptors on
/// one avail ring with a single fence pair and a single
/// queue notify, instead of one notify (a port write /
/// VM exit) per descriptor. Ring order is the slice
/// order; the device sees the same avail sequence.
pub(super) fn publish_many(
    io_base: u16,
    hhdm_offset: u64,
    queue_phys: u64,
    queue_size: u16,
    queue_index: u16,
    avail_idx: &mut u16,
    indices: &[u64],
) {
    if indices.is_empty() {
        return;
    }
    let avail = queue_phys + avail_offset(queue_size);
    for (offset, index) in indices.iter().enumerate() {
        let slot = ring_slot(avail_idx.wrapping_add(offset as u16), queue_size);
        dma_write16(hhdm_offset, avail + 4 + slot * 2, *index as u16);
    }
    core::sync::atomic::fence(Ordering::SeqCst);
    *avail_idx = avail_idx.wrapping_add(indices.len() as u16);
    dma_write16(hhdm_offset, avail + 2, *avail_idx);
    core::sync::atomic::fence(Ordering::SeqCst);
    port_out16(io_base + 0x10, queue_index);
}
