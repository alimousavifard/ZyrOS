// SPDX-License-Identifier: MIT OR Apache-2.0
use super::{layout::*, queue::*, PAGE_BYTES};
use crate::arch::x86_64::port_io::*;
use core::sync::atomic::Ordering;
/// NV-07 guest storage adapter (ADR-092): PCI config-space
/// discovery via 0xCF8/0xCFC (bounded bus-0 scan) and a
/// legacy virtio-blk driver over the I/O BAR, polling
/// completion with interrupts suppressed. DMA buffers are
/// Buddy frames claimed and retained by `run_production`
/// (order-2 or order-3 virtqueue + one bounce frame, exact delta in
/// the `[RT-STORE-BASE]` record); the device-writable
/// ranges are exactly those frames, audited by physical
/// address before the queue PFN is published. Modern-only
/// virtio (device 0x1042) is rejected classed: the harness
/// presents the transitional legacy device
/// (`disable-modern=on`), and MMIO capability negotiation
/// is not claimed.
#[derive(Clone, Copy)]
pub(crate) struct VirtioBlk {
    pub(crate) io_base: u16,
    pub(crate) pci_device: u64,
    pub(crate) capacity_sectors: u64,
    pub(crate) queue_size: u16,
    queue_phys: u64,
    bounce_phys: u64,
    hhdm_offset: u64,
    avail_idx: u16,
    used_idx: u16,
    pub(crate) flush_supported: bool,
}

impl VirtioBlk {
    pub(crate) const fn absent() -> Self {
        Self {
            io_base: 0,
            pci_device: 0,
            capacity_sectors: 0,
            queue_size: 0,
            queue_phys: 0,
            bounce_phys: 0,
            hhdm_offset: 0,
            avail_idx: 0,
            used_idx: 0,
            flush_supported: false,
        }
    }

    pub(crate) fn present(&self) -> bool {
        self.io_base != 0 && self.queue_size != 0
    }
}
/// Negotiated queue 0, with no DMA mappings published yet.
pub(crate) struct BlockSetup {
    pci_device: u64,
    io_base: u16,
    queue_size: u16,
    order: u8,
    flush_supported: bool,
}
impl BlockSetup {
    pub(crate) fn order(&self) -> u8 {
        self.order
    }
}

pub(crate) fn prepare_block(pci_device: u64, io_base: u16) -> Result<BlockSetup, u64> {
    // Reset, then ACKNOWLEDGE | DRIVER.
    port_out8(io_base + 0x12, 0);
    for _ in 0..100_000 {
        if port_in8(io_base + 0x12) == 0 {
            break;
        }
    }
    if port_in8(io_base + 0x12) != 0 {
        return Err(1);
    }
    port_out8(io_base + 0x12, 0x03);
    let host_features = port_in32(io_base);
    let flush_supported = host_features & (1 << 9) != 0;
    port_out32(io_base + 0x04, if flush_supported { 1 << 9 } else { 0 });
    // Queue 0: size is device-provided in legacy mode.
    port_out16(io_base + 0x0e, 0);
    let queue_size = port_in16(io_base + 0x0c);
    let order = queue_order(queue_size).ok_or(u64::from(queue_size))?;
    Ok(BlockSetup {
        pci_device,
        io_base,
        queue_size,
        order,
        flush_supported,
    })
}

/// Consume the negotiated geometry only after the actual allocation is audited.
pub(crate) fn virtio_blk_init(
    setup: BlockSetup,
    queue_phys: u64,
    queue_frames: u64,
    bounce_phys: u64,
    hhdm_offset: u64,
) -> Result<VirtioBlk, u64> {
    let BlockSetup {
        pci_device,
        io_base,
        queue_size,
        order,
        flush_supported,
    } = setup;
    port_out16(io_base + 0x0e, 0);
    if port_in16(io_base + 0x0c) != queue_size {
        return Err(u64::from(queue_size));
    }
    if queue_frames != 1u64 << order {
        return Err(queue_frames);
    }
    let queue_bytes = queue_frames * PAGE_BYTES;
    if !queue_phys.is_multiple_of(PAGE_BYTES)
        || !bounce_phys.is_multiple_of(PAGE_BYTES)
        || queue_phys > 0x1_0000_0000 - queue_bytes
        || bounce_phys >= 0x1_0000_0000
        || (queue_phys..queue_phys + queue_bytes).contains(&bounce_phys)
    {
        return Err(queue_phys);
    }
    let mut dev = VirtioBlk {
        io_base,
        pci_device,
        capacity_sectors: 0,
        queue_size,
        queue_phys,
        bounce_phys,
        hhdm_offset,
        avail_idx: 0,
        used_idx: 0,
        flush_supported,
    };
    let used_end = used_offset(dev.queue_size) + 6 + u64::from(queue_size) * 8;
    if used_end > queue_bytes {
        return Err(used_end);
    }
    // Zero the queue and bounce frames through the HHDM
    // before the device can see them; suppress used-ring
    // interrupts (polling completion, IOAPIC untouched).
    // SAFETY: exclusively claimed retained DMA frames.
    unsafe {
        core::ptr::write_bytes(
            (hhdm_offset + queue_phys) as *mut u8,
            0,
            queue_bytes as usize,
        );
        core::ptr::write_bytes(
            (hhdm_offset + bounce_phys) as *mut u8,
            0,
            PAGE_BYTES as usize,
        );
    }
    dma_write16(hhdm_offset, queue_phys + avail_offset(dev.queue_size), 1);
    core::sync::atomic::fence(Ordering::SeqCst);
    port_out32(io_base + 0x08, (queue_phys >> 12) as u32);
    let capacity_lo = u64::from(port_in32(io_base + 0x14));
    let capacity_hi = u64::from(port_in32(io_base + 0x18));
    dev.capacity_sectors = capacity_lo | (capacity_hi << 32);
    if dev.capacity_sectors < crate::storage::SLOT_COUNT as u64 {
        return Err(dev.capacity_sectors);
    }
    // DRIVER_OK.
    port_out8(io_base + 0x12, 0x07);
    if port_in8(io_base + 0x12) & 0x07 != 0x07 {
        return Err(2);
    }
    Ok(dev)
}

/// Publish one request. The caller owns the single bounce frame until completion.
fn publish_request(
    dev: &mut VirtioBlk,
    op: crate::storage::BlockOp,
    sector: u64,
    write_data: Option<&[u8; crate::storage::SECTOR_BYTES]>,
) {
    use crate::storage::BlockOp;
    let hhdm = dev.hhdm_offset;
    let bounce = dev.bounce_phys;
    let request_type: u32 = match op {
        BlockOp::Read => 0,
        BlockOp::Write => 1,
        BlockOp::Flush => 4,
    };
    // Header at bounce+0, data at bounce+512, status at
    // bounce+1024 (preset to a non-success sentinel).
    dma_write32(hhdm, bounce, request_type);
    dma_write32(hhdm, bounce + 4, 0);
    dma_write64(hhdm, bounce + 8, sector);
    if let Some(data) = write_data {
        // SAFETY: bounce frame via HHDM, exclusively owned.
        unsafe {
            core::ptr::copy_nonoverlapping(
                data.as_ptr(),
                (hhdm + bounce + 512) as *mut u8,
                crate::storage::SECTOR_BYTES,
            );
        }
    }
    // SAFETY: as above.
    unsafe {
        core::ptr::write_volatile((hhdm + bounce + 1024) as *mut u8, 0xff);
    }
    // Descriptor chain: 0 header (device-readable),
    // 1 data (writable only for reads), 2 status
    // (device-writable). Flush chains header -> status.
    let desc = dev.queue_phys;
    let write_desc = |index: u64, addr: u64, len: u32, flags: u16, next: u16| {
        super::queue::write_desc(hhdm, desc, index, addr, len, flags, next);
    };
    match op {
        BlockOp::Flush => {
            write_desc(0, bounce, 16, 1, 1);
            write_desc(1, bounce + 1024, 1, 2, 0);
        }
        BlockOp::Read => {
            write_desc(0, bounce, 16, 1, 1);
            write_desc(1, bounce + 512, 512, 1 | 2, 2);
            write_desc(2, bounce + 1024, 1, 2, 0);
        }
        BlockOp::Write => {
            write_desc(0, bounce, 16, 1, 1);
            write_desc(1, bounce + 512, 512, 1, 2);
            write_desc(2, bounce + 1024, 1, 2, 0);
        }
    }
    // Publish descriptor 0 on the avail ring.
    publish(
        dev.io_base,
        hhdm,
        dev.queue_phys,
        dev.queue_size,
        0,
        &mut dev.avail_idx,
        0,
    );
}

fn finish_device(
    dev: &mut VirtioBlk,
    read_out: Option<&mut [u8; crate::storage::SECTOR_BYTES]>,
) -> bool {
    let hhdm = dev.hhdm_offset;
    let bounce = dev.bounce_phys;
    let used = dev.queue_phys + used_offset(dev.queue_size);
    core::sync::atomic::fence(Ordering::Acquire);
    let used_slot = u64::from(dev.used_idx % dev.queue_size);
    // SAFETY: used ring in the retained queue frame.
    let used_id =
        unsafe { core::ptr::read_volatile((hhdm + used + 4 + used_slot * 8) as *const u32) };
    dev.used_idx = dev.used_idx.wrapping_add(1);
    // Acknowledge any ISR state even though interrupts
    // are suppressed and INTx is disabled.
    let _isr = port_in8(dev.io_base + 0x13);
    // SAFETY: status byte in the bounce frame.
    let status = unsafe { core::ptr::read_volatile((hhdm + bounce + 1024) as *const u8) };
    if used_id != 0 || status != 0 {
        return false;
    }
    if let Some(out) = read_out {
        // SAFETY: bounce data sector via HHDM.
        unsafe {
            core::ptr::copy_nonoverlapping(
                (hhdm + bounce + 512) as *const u8,
                out.as_mut_ptr(),
                crate::storage::SECTOR_BYTES,
            );
        }
    }
    true
}

/// Run one request through the bounded model queue and
/// the device, with exact submit/complete accounting.
pub(crate) fn store_execute(
    dev: &mut VirtioBlk,
    queue: &mut crate::storage::RequestQueue,
    op: crate::storage::BlockOp,
    sector: u64,
    write_data: Option<&[u8; crate::storage::SECTOR_BYTES]>,
    mut read_out: Option<&mut [u8; crate::storage::SECTOR_BYTES]>,
) -> bool {
    // Mount has no scheduler yet. Only this bootstrap adapter may spin.
    if !submit(dev, queue, op, sector, write_data) {
        return false;
    }
    for _ in 0..10_000_000 {
        match poll(dev, queue, read_out.as_deref_mut()) {
            Ok(true) => return true,
            Ok(false) => core::hint::spin_loop(),
            Err(()) => return false,
        }
    }
    false
}

pub(crate) fn submit(
    dev: &mut VirtioBlk,
    queue: &mut crate::storage::RequestQueue,
    op: crate::storage::BlockOp,
    sector: u64,
    data: Option<&[u8; crate::storage::SECTOR_BYTES]>,
) -> bool {
    let request = crate::storage::BlockRequest { op, sector };
    if !dev.present() || !queue.submit_device(request, dev.capacity_sectors, data.is_some()) {
        return false;
    }
    // Non-negotiated FLUSH uses the harness write-through cache.
    if op != crate::storage::BlockOp::Flush || dev.flush_supported {
        publish_request(dev, op, sector, data);
    }
    true
}

/// Poll once. A pending request stays at the head and owns its DMA buffer.
pub(crate) fn poll(
    dev: &mut VirtioBlk,
    queue: &mut crate::storage::RequestQueue,
    read_out: Option<&mut [u8; crate::storage::SECTOR_BYTES]>,
) -> Result<bool, ()> {
    let request = queue.head().ok_or(())?;
    if (request.op == crate::storage::BlockOp::Read) != read_out.is_some() {
        return Err(());
    }
    if request.op != crate::storage::BlockOp::Flush || dev.flush_supported {
        let used = dev.queue_phys + used_offset(dev.queue_size);
        let advance = dma_read16(dev.hhdm_offset, used + 2).wrapping_sub(dev.used_idx);
        if advance == 0 {
            return Ok(false);
        }
        if advance != 1 || !finish_device(dev, read_out) {
            return Err(());
        }
    }
    if queue.complete() != Some(request) {
        return Err(());
    }
    Ok(true)
}

/// Append one record to the next slot and flush; commit
/// it as last-good only after both succeed.
pub(crate) fn store_append(
    dev: &mut VirtioBlk,
    queue: &mut crate::storage::RequestQueue,
    state: &mut crate::storage::StoreState,
    record: crate::storage::Record,
    base_lba: u64,
    end_lba: u64,
) -> bool {
    // STO-19: boot appends never overwrite live
    // big-object chunks or the last-good header.
    if state.prepare_append(1).is_none() {
        return false;
    }
    let sector = crate::storage::encode_record(&record);
    let Some(slot) = crate::storage::StoreState::slot_lba(
        base_lba,
        end_lba,
        state.slot_capacity,
        state.next_slot,
    ) else {
        return false;
    };
    if !store_execute(
        dev,
        queue,
        crate::storage::BlockOp::Write,
        slot,
        Some(&sector),
        None,
    ) {
        return false;
    }
    if !store_execute(dev, queue, crate::storage::BlockOp::Flush, 0, None, None) {
        return false;
    }
    state.flushes += 1;
    state.commit_append(record);
    true
}
