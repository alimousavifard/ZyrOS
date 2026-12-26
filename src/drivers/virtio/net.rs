// SPDX-License-Identifier: MIT OR Apache-2.0
use super::{layout::*, queue::*, PAGE_BYTES};
use crate::arch::x86_64::port_io::*;
use core::sync::atomic::Ordering;
/// NW-02 guest net adapter (ADR-095): legacy virtio-net
/// over the I/O BAR, polling, exactly the NV-07
/// virtio-blk pattern with a second device class and
/// two queues (RX 0, TX 1). The kernel owns the device
/// and the DMA pool; the protocol stack stays in the
/// supervised ring-3 net service (NW-03), which reaches
/// frames only through the grant-gated ABI v0.8 frame
/// pipe plus the v0.9 `net_mac` query.
/// DMA frames are Buddy claims retained by
/// `run_production` (4 or 8 frames per queue plus
/// 8 packet-buffer frames, exact delta in
/// `[RT-NET-BASE]`); the device-writable ranges are
/// exactly the RX buffers and both used rings, the
/// device-readable ranges the TX buffers and both
/// descriptor/avail rings, audited by physical address
/// before either queue PFN is published. Only
/// VIRTIO_NET_F_MAC is negotiated: no checksum/TSO/GSO
/// offload, no mergeable RX buffers, no control queue.
/// Buffer ownership transitions go through the NW-01
/// `BufferPool` model, so double-post and
/// use-after-complete are rejected by construction.
#[derive(Clone, Copy)]
pub(crate) struct VirtioNet {
    pub(crate) io_base: u16,
    pub(crate) pci_device: u64,
    pub(crate) mac: crate::net::Mac,
    pub(crate) rx_queue_size: u16,
    pub(crate) tx_queue_size: u16,
    rx_queue_phys: u64,
    tx_queue_phys: u64,
    buffers_phys: u64,
    hhdm_offset: u64,
    rx_avail_idx: u16,
    tx_avail_idx: u16,
    rx_used_idx: u16,
    tx_used_idx: u16,
    pool: crate::net::BufferPool,
    /// Completed TX frames (reaped from the used ring).
    pub(crate) tx_frames: u64,
    /// RX frames copied out to a caller (self-test or
    /// the frame pipe); classed drops are separate.
    pub(crate) rx_frames: u64,
    /// Classed drops: runt/oversize RX completions and
    /// TX submissions refused with every buffer owned.
    pub(crate) drops: u64,
    /// Frame-pipe calls refused for lack of GRANT_NET.
    pub(crate) send_eperm: u64,
    pub(crate) recv_eperm: u64,
    /// Init `net_status` queries.
    pub(crate) status_queries: u64,
    /// Net-service `net_mac` queries (NW-03).
    pub(crate) mac_queries: u64,
    pub(crate) mac_eperm: u64,
    /// PERF-09 (ADR-104) batch RX: completed frames held
    /// in their DMA buffers (pool state Filled) in FIFO
    /// order as (buffer index, frame length), harvested
    /// in one used-ring drain and delivered one per
    /// net_recv park without re-polling the device or
    /// copying through a stack buffer.
    rx_held: [(u8, u16); crate::net::RX_BUFFERS],
    rx_held_head: usize,
    rx_held_count: usize,
    /// Device polls (used-ring drains), frames harvested
    /// into the held queue, harvests that found at least
    /// one frame, deepest held queue, ISR reads (one per
    /// non-empty drain, was one per frame), RX repost
    /// notifies, and TX reap polls skipped because no TX
    /// buffer is outstanding.
    pub(crate) rx_polls: u64,
    pub(crate) rx_harvested: u64,
    pub(crate) rx_batches: u64,
    pub(crate) rx_held_max: u64,
    pub(crate) rx_isr_reads: u64,
    pub(crate) rx_notifies: u64,
    pub(crate) tx_reap_skips: u64,
    tx_outstanding: u64,
}

impl VirtioNet {
    pub(crate) const fn absent() -> Self {
        Self {
            io_base: 0,
            pci_device: 0,
            mac: [0; 6],
            rx_queue_size: 0,
            tx_queue_size: 0,
            rx_queue_phys: 0,
            tx_queue_phys: 0,
            buffers_phys: 0,
            hhdm_offset: 0,
            rx_avail_idx: 0,
            tx_avail_idx: 0,
            rx_used_idx: 0,
            tx_used_idx: 0,
            pool: crate::net::BufferPool::new(),
            tx_frames: 0,
            rx_frames: 0,
            drops: 0,
            send_eperm: 0,
            recv_eperm: 0,
            status_queries: 0,
            mac_queries: 0,
            mac_eperm: 0,
            rx_held: [(0, 0); crate::net::RX_BUFFERS],
            rx_held_head: 0,
            rx_held_count: 0,
            rx_polls: 0,
            rx_harvested: 0,
            rx_batches: 0,
            rx_held_max: 0,
            rx_isr_reads: 0,
            rx_notifies: 0,
            tx_reap_skips: 0,
            tx_outstanding: 0,
        }
    }

    pub(crate) fn present(&self) -> bool {
        self.io_base != 0 && self.rx_queue_size != 0
    }

    /// RX buffer `index` physical address (2 per frame).
    fn rx_buffer_phys(&self, index: usize) -> u64 {
        self.buffers_phys + (index as u64) * crate::net::BUFFER_BYTES as u64
    }

    /// TX buffer `index` physical address, after the
    /// 4 RX buffer frames.
    fn tx_buffer_phys(&self, index: usize) -> u64 {
        self.buffers_phys
            + (crate::net::RX_BUFFERS as u64 + index as u64) * crate::net::BUFFER_BYTES as u64
    }
}

/// Post (or repost) RX buffers to the device: model
/// transition first, then descriptors + one batched
/// avail publish / notify (PERF-09). A buffer the model
/// refuses is skipped, never double-posted.
fn net_post_rx_batch(dev: &mut VirtioNet, indices: &[usize]) -> usize {
    let mut posted = [0u64; crate::net::RX_BUFFERS];
    let mut count = 0usize;
    for &index in indices {
        if dev.pool.post_rx(index).is_err() {
            continue;
        }
        write_desc(
            dev.hhdm_offset,
            dev.rx_queue_phys,
            index as u64,
            dev.rx_buffer_phys(index),
            crate::net::BUFFER_BYTES as u32,
            2, // VIRTQ_DESC_F_WRITE
            0,
        );
        posted[count] = index as u64;
        count += 1;
    }
    if count > 0 {
        let (io_base, hhdm, queue_phys, queue_size) = (
            dev.io_base,
            dev.hhdm_offset,
            dev.rx_queue_phys,
            dev.rx_queue_size,
        );
        publish_many(
            io_base,
            hhdm,
            queue_phys,
            queue_size,
            0,
            &mut dev.rx_avail_idx,
            &posted[..count],
        );
        dev.rx_notifies += 1;
    }
    count
}

fn net_post_rx(dev: &mut VirtioNet, index: usize) -> bool {
    net_post_rx_batch(dev, &[index]) == 1
}

pub(crate) struct NetSetup {
    pci_device: u64,
    io_base: u16,
    sizes: [u16; 2],
    orders: [u8; 2],
}
impl NetSetup {
    pub(crate) fn rx_order(&self) -> u8 {
        self.orders[0]
    }
    pub(crate) fn tx_order(&self) -> u8 {
        self.orders[1]
    }
}

/// Read both ring sizes before claiming or publishing either DMA region.
pub(crate) fn prepare_net(pci_device: u64, io_base: u16) -> Result<NetSetup, u64> {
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
    if host_features & crate::net::VIRTIO_NET_F_MAC == 0 {
        return Err(u64::from(host_features));
    }
    port_out32(io_base + 0x04, crate::net::VIRTIO_NET_F_MAC);
    let mut sizes = [0; 2];
    let mut orders = [0; 2];
    for index in 0..2 {
        port_out16(io_base + 0x0e, index as u16);
        let size = port_in16(io_base + 0x0c);
        orders[index] = queue_order(size).ok_or(u64::from(size))?;
        sizes[index] = size;
    }
    Ok(NetSetup {
        pci_device,
        io_base,
        sizes,
        orders,
    })
}

pub(crate) fn virtio_net_init(
    setup: NetSetup,
    rx_queue_phys: u64,
    tx_queue_phys: u64,
    buffers_phys: u64,
    hhdm_offset: u64,
) -> Result<VirtioNet, u64> {
    let NetSetup {
        pci_device,
        io_base,
        sizes,
        orders,
    } = setup;
    let rx_bytes = PAGE_BYTES << orders[0];
    let tx_bytes = PAGE_BYTES << orders[1];
    let regions = [
        (rx_queue_phys, rx_bytes),
        (tx_queue_phys, tx_bytes),
        (buffers_phys, crate::net::BUFFER_FRAMES * PAGE_BYTES),
    ];
    for (index, &(start, bytes)) in regions.iter().enumerate() {
        if start % PAGE_BYTES != 0
            || start > 0x1_0000_0000 - bytes
            || regions[..index]
                .iter()
                .any(|&(other, len)| start < other + len && other < start + bytes)
        {
            return Err(start);
        }
    }
    let mut dev = VirtioNet::absent();
    dev.io_base = io_base;
    dev.pci_device = pci_device;
    dev.rx_queue_phys = rx_queue_phys;
    dev.tx_queue_phys = tx_queue_phys;
    dev.buffers_phys = buffers_phys;
    dev.hhdm_offset = hhdm_offset;
    // Zero both queue blocks and the buffer frames
    // through the HHDM before the device can see them.
    // SAFETY: exclusively claimed retained DMA frames.
    unsafe {
        core::ptr::write_bytes(
            (hhdm_offset + rx_queue_phys) as *mut u8,
            0,
            rx_bytes as usize,
        );
        core::ptr::write_bytes(
            (hhdm_offset + tx_queue_phys) as *mut u8,
            0,
            tx_bytes as usize,
        );
        core::ptr::write_bytes(
            (hhdm_offset + buffers_phys) as *mut u8,
            0,
            (crate::net::BUFFER_FRAMES * PAGE_BYTES) as usize,
        );
    }
    for (queue_index, queue_phys) in [(0u16, rx_queue_phys), (1u16, tx_queue_phys)] {
        port_out16(io_base + 0x0e, queue_index);
        let queue_size = port_in16(io_base + 0x0c);
        if queue_size != sizes[queue_index as usize] {
            return Err(u64::from(queue_size));
        }
        // Suppress used-ring interrupts (polling, IOAPIC
        // untouched), then publish the queue PFN.
        dma_write16(hhdm_offset, queue_phys + avail_offset(queue_size), 1);
        core::sync::atomic::fence(Ordering::SeqCst);
        port_out32(io_base + 0x08, (queue_phys >> 12) as u32);
        if queue_index == 0 {
            dev.rx_queue_size = queue_size;
        } else {
            dev.tx_queue_size = queue_size;
        }
    }
    // MAC from device config space (offset 0x14 in the
    // legacy I/O layout); must be a unicast address.
    for (index, byte) in dev.mac.iter_mut().enumerate() {
        *byte = port_in8(io_base + 0x14 + index as u16);
    }
    if dev.mac == [0; 6] || dev.mac[0] & 1 != 0 {
        return Err(2);
    }
    // DRIVER_OK, then post the whole RX ring.
    port_out8(io_base + 0x12, 0x07);
    if port_in8(io_base + 0x12) & 0x07 != 0x07 {
        return Err(3);
    }
    let all: [usize; crate::net::RX_BUFFERS] = core::array::from_fn(|index| index);
    if net_post_rx_batch(&mut dev, &all) != crate::net::RX_BUFFERS {
        return Err(4);
    }
    Ok(dev)
}

/// Reap completed TX buffers from the used ring
/// (non-blocking); returns how many completed. NW-04
/// budgets one poll to NET_TX_REAP_BUDGET completions
/// (one full TX ring): a corrupt or flooded used ring
/// cannot make a dispatcher poll unbounded, and any
/// remaining completions reap on later polls, so the
/// exact tx_frames total is unchanged.
pub(crate) fn net_reap_tx(dev: &mut VirtioNet) -> u64 {
    // PERF-09: no outstanding TX buffer means the used
    // ring cannot advance; skip the volatile poll the
    // dispatcher used to pay on every pass.
    if dev.tx_outstanding == 0 {
        dev.tx_reap_skips += 1;
        return 0;
    }
    let mut reaped = 0u64;
    let mut budget = crate::net::TX_BUFFERS as u64;
    let used = dev.tx_queue_phys + used_offset(dev.tx_queue_size);
    while budget > 0 && dma_read16(dev.hhdm_offset, used + 2) != dev.tx_used_idx {
        budget -= 1;
        let slot = u64::from(dev.tx_used_idx % dev.tx_queue_size);
        // SAFETY: used ring in the retained queue frame.
        let used_id = unsafe {
            core::ptr::read_volatile((dev.hhdm_offset + used + 4 + slot * 8) as *const u32)
        };
        dev.tx_used_idx = dev.tx_used_idx.wrapping_add(1);
        dev.tx_outstanding = dev.tx_outstanding.saturating_sub(1);
        if used_id >= crate::net::TX_BUFFERS as u32
            || dev.pool.complete_tx(used_id as usize).is_err()
        {
            // Device completed a buffer we never
            // submitted: classed drop, state preserved.
            dev.drops += 1;
            continue;
        }
        dev.tx_frames += 1;
        reaped += 1;
    }
    if reaped > 0 {
        let _isr = port_in8(dev.io_base + 0x13);
    }
    reaped
}

/// Submit one raw frame for transmission. `Err(())` is
/// the caller's -EAGAIN: every TX buffer is
/// device-owned even after reaping completions.
pub(crate) fn net_tx(dev: &mut VirtioNet, frame: &[u8]) -> Result<(), ()> {
    net_reap_tx(dev);
    let Some(index) = dev.pool.next_free_tx() else {
        dev.drops += 1;
        return Err(());
    };
    if dev.pool.claim_tx(index).is_err() || dev.pool.submit_tx(index, frame.len()).is_err() {
        dev.drops += 1;
        return Err(());
    }
    let buffer = dev.tx_buffer_phys(index);
    // SAFETY: TX buffer frame via HHDM, exclusively
    // owned and not yet device-owned at copy time.
    unsafe {
        core::ptr::write_bytes(
            (dev.hhdm_offset + buffer) as *mut u8,
            0,
            crate::net::VIRTIO_NET_HEADER_BYTES,
        );
        core::ptr::copy_nonoverlapping(
            frame.as_ptr(),
            (dev.hhdm_offset + buffer + crate::net::VIRTIO_NET_HEADER_BYTES as u64) as *mut u8,
            frame.len(),
        );
    }
    write_desc(
        dev.hhdm_offset,
        dev.tx_queue_phys,
        index as u64,
        buffer,
        (crate::net::VIRTIO_NET_HEADER_BYTES + frame.len()) as u32,
        0,
        0,
    );
    let (io_base, hhdm, queue_phys, queue_size) = (
        dev.io_base,
        dev.hhdm_offset,
        dev.tx_queue_phys,
        dev.tx_queue_size,
    );
    publish(
        io_base,
        hhdm,
        queue_phys,
        queue_size,
        1,
        &mut dev.tx_avail_idx,
        index as u64,
    );
    dev.tx_outstanding += 1;
    Ok(())
}

/// PERF-09 batch RX harvest (ADR-104): drain every
/// completed RX buffer from the used ring in one poll
/// (bounded by the ring size, never a spin), holding
/// good frames in their DMA buffers in FIFO order for
/// one-per-park delivery. Classed drops are reposted
/// with a single batched notify; the ISR is read once
/// per non-empty drain instead of once per frame.
/// Returns the held-frame count after the drain.
pub(crate) fn net_harvest_rx(dev: &mut VirtioNet) -> usize {
    dev.rx_polls += 1;
    let used = dev.rx_queue_phys + used_offset(dev.rx_queue_size);
    let mut harvested = 0u64;
    let mut completions = 0u64;
    let mut repost = [0usize; crate::net::RX_BUFFERS];
    let mut repost_count = 0usize;
    for _ in 0..crate::net::RX_BUFFERS {
        if dma_read16(dev.hhdm_offset, used + 2) == dev.rx_used_idx {
            break;
        }
        let slot = u64::from(dev.rx_used_idx % dev.rx_queue_size);
        // SAFETY: used ring in the retained queue frame.
        let (used_id, used_len) = unsafe {
            (
                core::ptr::read_volatile((dev.hhdm_offset + used + 4 + slot * 8) as *const u32),
                core::ptr::read_volatile((dev.hhdm_offset + used + 4 + slot * 8 + 4) as *const u32),
            )
        };
        dev.rx_used_idx = dev.rx_used_idx.wrapping_add(1);
        completions += 1;
        if used_id >= crate::net::RX_BUFFERS as u32 {
            dev.drops += 1;
            continue;
        }
        let index = used_id as usize;
        let frame_len = (used_len as usize)
            .checked_sub(crate::net::VIRTIO_NET_HEADER_BYTES)
            .unwrap_or(0);
        match dev.pool.complete_rx(index, frame_len) {
            Ok(None) => {
                // Hold in the DMA buffer; the pool keeps
                // it Filled until delivery copies it out.
                if dev.rx_held_count >= crate::net::RX_BUFFERS {
                    // Cannot happen: held + device-owned
                    // is bounded by the buffer count, and
                    // this buffer just left device-owned.
                    dev.drops += 1;
                    let _ = dev.pool.drop_rx(index);
                    repost[repost_count] = index;
                    repost_count += 1;
                    continue;
                }
                let tail = (dev.rx_held_head + dev.rx_held_count) % crate::net::RX_BUFFERS;
                dev.rx_held[tail] = (index as u8, frame_len as u16);
                dev.rx_held_count += 1;
                harvested += 1;
            }
            Ok(Some(_class)) => {
                // Runt/oversize: classed drop, repost.
                dev.drops += 1;
                repost[repost_count] = index;
                repost_count += 1;
            }
            Err(_) => {
                dev.drops += 1;
            }
        }
    }
    if completions > 0 {
        let _isr = port_in8(dev.io_base + 0x13);
        dev.rx_isr_reads += 1;
    }
    if repost_count > 0 {
        net_post_rx_batch(dev, &repost[..repost_count]);
    }
    if harvested > 0 {
        dev.rx_batches += 1;
        dev.rx_harvested += harvested;
        if dev.rx_held_count as u64 > dev.rx_held_max {
            dev.rx_held_max = dev.rx_held_count as u64;
        }
    }
    dev.rx_held_count
}

/// Frames currently held for delivery (PERF-09).
pub(crate) fn net_rx_held_len(dev: &VirtioNet) -> usize {
    dev.rx_held_count
}

/// Oldest held frame as (DMA physical address of the
/// frame bytes, length), without consuming it: the
/// dispatcher copies straight from the DMA buffer into
/// the receiver, eliminating the intermediate stack
/// buffer copy (and its per-poll zero-init).
pub(crate) fn net_rx_held_frame(dev: &VirtioNet) -> Option<(u64, usize)> {
    if dev.rx_held_count == 0 {
        return None;
    }
    let (index, len) = dev.rx_held[dev.rx_held_head];
    Some((
        dev.rx_buffer_phys(index as usize) + crate::net::VIRTIO_NET_HEADER_BYTES as u64,
        len as usize,
    ))
}

/// Consume the oldest held frame after the caller has
/// copied it out: pool CopiedOut -> Free, repost, count
/// the delivered frame. Returns its length.
pub(crate) fn net_rx_consume_held(dev: &mut VirtioNet) -> Option<usize> {
    if dev.rx_held_count == 0 {
        return None;
    }
    let (index, len) = dev.rx_held[dev.rx_held_head];
    dev.rx_held_head = (dev.rx_held_head + 1) % crate::net::RX_BUFFERS;
    dev.rx_held_count -= 1;
    let index = index as usize;
    if dev.pool.copy_out_rx(index).is_err() || dev.pool.release_rx(index).is_err() {
        dev.drops += 1;
        return None;
    }
    dev.rx_frames += 1;
    let _ = net_post_rx(dev, index);
    Some(len as usize)
}

/// Poll one completed RX frame into `out` (self-test
/// path; the frame pipe delivers held frames directly).
/// `Err(())` is the caller's -EAGAIN.
pub(crate) fn net_rx(
    dev: &mut VirtioNet,
    out: &mut [u8; crate::net::MAX_FRAME_BYTES],
) -> Result<usize, ()> {
    if dev.rx_held_count == 0 {
        net_harvest_rx(dev);
    }
    let Some((physical, len)) = net_rx_held_frame(dev) else {
        return Err(());
    };
    // SAFETY: held RX buffer via HHDM; length was
    // class-checked by the ownership model at harvest.
    unsafe {
        core::ptr::copy_nonoverlapping(
            (dev.hhdm_offset + physical) as *const u8,
            out.as_mut_ptr(),
            len,
        );
    }
    net_rx_consume_held(dev).ok_or(())
}
