// SPDX-License-Identifier: MIT OR Apache-2.0
use super::{layout::*, queue::*, PAGE_BYTES};
use crate::arch::x86_64::port_io::*;
use core::cell::UnsafeCell;
use core::sync::atomic::Ordering;

/// NET-01 bounded kernel RX ring (ADR-112): the
/// dispatcher harvests device completions into it on
/// every pass, waiter or not, copying each frame out
/// of its DMA buffer and reposting the buffer in the
/// same drain. Delivery to netsvc is from the ring; a
/// full ring drops classed (`rx-ring-full`, counted
/// in the ring and in the device `drops`) instead of
/// stranding frames in DMA buffers. It is a static,
/// registered in the resource-workspace inventory,
/// because the dispatcher context that owns the
/// device is constructed by value on the boot stack.
struct RxRingCell(UnsafeCell<crate::net::RxRing>);
// SAFETY: single BSP; harvest and delivery run
// serialized in the dispatcher with IF clear, and
// bring-up resets it before first dispatch.
unsafe impl Sync for RxRingCell {}
static RX_RING: RxRingCell = RxRingCell(UnsafeCell::new(crate::net::RxRing::new()));

fn rx_ring() -> &'static mut crate::net::RxRing {
    // SAFETY: see RxRingCell note; no borrow escapes.
    unsafe { &mut *RX_RING.0.get() }
}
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
    /// NET-01 (ADR-112) independent RX ring lives in
    /// the RX_RING static below, not in this struct:
    /// the dispatcher context is constructed by value
    /// and a 24 KiB ring inside it would overflow the
    /// boot stack. See `rx_ring()`.
    /// NET-01 link state (config status when F_STATUS
    /// negotiated, else assumed-up while present).
    pub(crate) link: crate::net::LinkState,
    status_negotiated: bool,
    last_link_check_tick: u64,
    /// Classed backpressure drops (NET-01): TX refused
    /// with every buffer device-owned, TX refused with
    /// the link down. Both also join `drops`.
    pub(crate) tx_full_drops: u64,
    pub(crate) tx_link_drops: u64,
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
            link: crate::net::LinkState::absent(),
            status_negotiated: false,
            last_link_check_tick: 0,
            tx_full_drops: 0,
            tx_link_drops: 0,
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
    status_negotiated: bool,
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
    // NET-01: also negotiate F_STATUS when offered, so
    // the config-space link field is authoritative.
    // Nothing else is negotiated (no offloads, no
    // mergeable buffers, no control queue).
    let status_negotiated = host_features & crate::net::VIRTIO_NET_F_STATUS != 0;
    let guest_features = crate::net::VIRTIO_NET_F_MAC
        | if status_negotiated {
            crate::net::VIRTIO_NET_F_STATUS
        } else {
            0
        };
    port_out32(io_base + 0x04, guest_features);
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
        status_negotiated,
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
        status_negotiated,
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
    // NET-01 initial link state: config status field
    // (MAC 6 bytes at 0x14, status u16 at 0x1a) when
    // F_STATUS was negotiated, else assumed up.
    dev.status_negotiated = status_negotiated;
    dev.link = if status_negotiated {
        let status = port_in16(io_base + 0x1a);
        crate::net::LinkState::present(
            crate::net::LinkSource::ConfigStatus,
            status & crate::net::VIRTIO_NET_S_LINK_UP != 0,
        )
    } else {
        crate::net::LinkState::present(crate::net::LinkSource::AssumedUp, true)
    };
    *rx_ring() = crate::net::RxRing::new();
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
    // NET-01: a known-down link refuses classed instead
    // of queueing into a dead device; the caller sees
    // the same -EAGAIN as a full TX queue.
    if !dev.link.up() {
        dev.tx_link_drops += 1;
        dev.drops += 1;
        return Err(());
    }
    net_reap_tx(dev);
    let Some(index) = dev.pool.next_free_tx() else {
        dev.tx_full_drops += 1;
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

/// NET-01 independent RX harvest (ADR-112), extending
/// PERF-09 batch drain: every completed RX buffer is
/// copied into the bounded kernel ring and reposted in
/// the same drain (one batched notify), whether or not
/// a process is parked in net_recv. A frame that finds
/// the ring full is a classed `rx-ring-full` drop
/// (ring counter + device `drops`); runt/oversize
/// completions stay classed drops as before. The ISR
/// is read once per non-empty drain. Returns the
/// queued-frame count after the drain. Bounded by the
/// DMA buffer count per call, never a spin; the next
/// dispatcher pass drains whatever arrived meanwhile.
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
                // Copy DMA -> ring, then release and
                // repost the buffer in this same drain
                // so a burst is bounded by the ring, not
                // by the 8 DMA buffers.
                let physical =
                    dev.rx_buffer_phys(index) + crate::net::VIRTIO_NET_HEADER_BYTES as u64;
                // SAFETY: completed RX buffer via HHDM;
                // length class-checked by the pool model.
                let bytes = unsafe {
                    core::slice::from_raw_parts(
                        (dev.hhdm_offset + physical) as *const u8,
                        frame_len,
                    )
                };
                // Copy through a stack frame: the ring
                // lives in the same struct as the pool
                // borrow would conflict with.
                let mut frame = [0u8; crate::net::MAX_FRAME_BYTES];
                frame[..frame_len].copy_from_slice(bytes);
                if rx_ring().push(&frame[..frame_len]).is_ok() {
                    harvested += 1;
                    if dev.pool.copy_out_rx(index).is_err() || dev.pool.release_rx(index).is_err() {
                        dev.drops += 1;
                    }
                } else {
                    // Ring-full backpressure drop.
                    dev.drops += 1;
                    let _ = dev.pool.drop_rx(index);
                }
                repost[repost_count] = index;
                repost_count += 1;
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
        dev.rx_held_max = rx_ring().max_depth();
    }
    rx_ring().len()
}

impl VirtioNet {
    /// Classed ring-full RX drops (NET-01 telemetry).
    pub(crate) fn rx_ring_drops(&self) -> u64 {
        rx_ring().dropped_full()
    }
}

/// Frames queued in the kernel RX ring (NET-01).
pub(crate) fn net_rx_queued_len(dev: &VirtioNet) -> usize {
    rx_ring().len()
}

/// Oldest queued frame length, without consuming it.
pub(crate) fn net_rx_peek_len(dev: &VirtioNet) -> Option<usize> {
    rx_ring().peek().map(|frame| frame.len())
}

/// Consume the oldest queued frame into `out` (the
/// delivery copy; the caller then copyouts to the
/// receiver). Counts the delivered frame. `None` when
/// the ring is empty.
pub(crate) fn net_rx_pop_into(
    dev: &mut VirtioNet,
    out: &mut [u8; crate::net::MAX_FRAME_BYTES],
) -> Option<usize> {
    let frame = rx_ring().peek()?;
    let len = frame.len();
    out[..len].copy_from_slice(frame);
    if rx_ring().pop() != Some(len) {
        dev.drops += 1;
        return None;
    }
    dev.rx_frames += 1;
    Some(len)
}

/// Discard the oldest queued frame without delivery
/// (classed quota drop at delivery, RES-01): the ring
/// accounting stays exact and the frame is gone.
pub(crate) fn net_rx_discard(dev: &mut VirtioNet) -> Option<usize> {
    rx_ring().pop()
}

/// NET-01 link-state poll, throttled to one config
/// read per 16 ticks: returns `Some(up)` exactly on a
/// transition (the caller records it once), `None`
/// otherwise. Without F_STATUS there is nothing to
/// read and the assumed-up state stands. On a down ->
/// up transition the RX queue is re-notified so the
/// device resumes filling posted buffers
/// (reconnect); queued ring frames are kept.
pub(crate) fn net_link_poll(dev: &mut VirtioNet, now: u64) -> Option<bool> {
    if !dev.present() || !dev.status_negotiated {
        return None;
    }
    if now < dev.last_link_check_tick + 16 && dev.last_link_check_tick != 0 {
        return None;
    }
    dev.last_link_check_tick = now;
    let status = port_in16(dev.io_base + 0x1a);
    let up = status & crate::net::VIRTIO_NET_S_LINK_UP != 0;
    if !dev.link.observe(up) {
        return None;
    }
    if up {
        // Reconnect: kick the RX queue; buffers stayed
        // posted across the outage.
        port_out16(dev.io_base + 0x10, 0);
        dev.rx_notifies += 1;
    }
    Some(up)
}

/// Poll one completed RX frame into `out` (self-test
/// path; the frame pipe delivers ring frames).
/// `Err(())` is the caller's -EAGAIN.
pub(crate) fn net_rx(
    dev: &mut VirtioNet,
    out: &mut [u8; crate::net::MAX_FRAME_BYTES],
) -> Result<usize, ()> {
    if rx_ring().is_empty() {
        net_harvest_rx(dev);
    }
    net_rx_pop_into(dev, out).ok_or(())
}
