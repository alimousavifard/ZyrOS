// SPDX-License-Identifier: MIT OR Apache-2.0
//! STO-13 (ADR-146): NVMe read-only data path, first
//! increment. Bounded controller discovery over PCI
//! config space + BAR0 MMIO, admin queue bring-up,
//! Identify Controller/Namespace, one I/O queue pair
//! and single-sector Read commands for LBAs 0/1, all
//! polled with bounded waits in caller-claimed DMA
//! frames. No write/flush/format command is ever
//! constructed; the controller is shut down
//! (CC.EN=0) before returning. Pure decode/command
//! helpers are host-tested; the MMIO/DMA sequence is
//! the guest proof's job.
//! STO-14 (ADR-147): the controller stays enabled
//! inside a `Session` so the existing GPT/ESP/
//! install-plan discovery can stream bounded
//! single-sector reads over NVMe; still no write
//! command, never mounted, shut down on close.

use super::pci::{pci_read, pci_write};

const SPIN_BUDGET: u32 = 5_000_000;
/// DMA layout in two claimed frames: admin SQ, admin
/// CQ, I/O SQ, I/O CQ (1 KiB each, depth <= 16), then
/// one 4 KiB data page (Identify / sector reads).
pub(crate) const DMA_BYTES: u64 = 8192;
const OFF_ADMIN_SQ: u64 = 0;
const OFF_ADMIN_CQ: u64 = 1024;
const OFF_IO_SQ: u64 = 2048;
const OFF_IO_CQ: u64 = 3072;
const OFF_DATA: u64 = 4096;
const MAX_DEPTH: u32 = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum NvmeClass {
    Absent,
    BadBar,
    MmioUnmapped,
    Unsupported,
    ControllerTimeout,
    ControllerFatal,
    AdminFailed,
    IoFailed,
    BadIdentify,
    UnsupportedSectorSize,
    ReadFailed,
    /// STO-14: discovery read budget exhausted; the
    /// accumulated plan is discarded fail-closed.
    ReadBudget,
}

impl NvmeClass {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::BadBar => "bad-bar",
            Self::MmioUnmapped => "mmio-unmapped",
            Self::Unsupported => "unsupported",
            Self::ControllerTimeout => "controller-timeout",
            Self::ControllerFatal => "controller-fatal",
            Self::AdminFailed => "admin-failed",
            Self::IoFailed => "io-failed",
            Self::BadIdentify => "bad-identify",
            Self::UnsupportedSectorSize => "unsupported-sector-size",
            Self::ReadFailed => "read-failed",
            Self::ReadBudget => "read-budget",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Controller {
    pub(crate) slot: u8,
    pub(crate) function: u8,
    pub(crate) bar0: u64,
}

#[derive(Clone, Copy)]
pub(crate) struct Identify {
    pub(crate) model: [u8; 40],
    pub(crate) serial: [u8; 20],
    pub(crate) capacity_sectors: u64,
}

/// Decode BAR0: memory BAR, optionally 64-bit (upper
/// half in BAR1). I/O BARs and a zero address are
/// rejected; the address must be 4 KiB aligned (the
/// register/doorbell page).
pub(crate) fn decode_bar0(bar0: u32, bar1: u32) -> Option<u64> {
    if bar0 & 1 != 0 {
        return None;
    }
    let kind = (bar0 >> 1) & 0x3;
    let low = u64::from(bar0 & !0xf);
    let address = match kind {
        0 => low,
        2 => low | (u64::from(bar1) << 32),
        _ => return None,
    };
    if address == 0 || address & 0xfff != 0 {
        return None;
    }
    Some(address)
}

/// CAP decode: queue depth this increment will use,
/// doorbell stride in bytes, and whether the
/// controller is supportable at all (NVM command set,
/// 4 KiB minimum page size). MQES is zero-based.
pub(crate) fn parse_cap(cap: u64) -> Option<(u32, u64)> {
    let mqes = (cap & 0xffff) as u32 + 1;
    let dstrd = (cap >> 32) & 0xf;
    let css = (cap >> 37) & 0xff;
    let mpsmin = (cap >> 48) & 0xf;
    if mqes < 2 || css & 1 == 0 || mpsmin != 0 {
        return None;
    }
    Some((mqes.min(MAX_DEPTH), 4u64 << dstrd))
}

fn sanitize(raw: &[u8], out: &mut [u8]) {
    for (byte, source) in out.iter_mut().zip(raw.iter()) {
        *byte = if source.is_ascii_graphic() || *source == b' ' {
            *source
        } else {
            b'?'
        };
    }
}

/// Identify Controller prefix: serial bytes 4..24,
/// model bytes 24..64; `nn` (number of namespaces,
/// bytes 516..520) is read separately by the caller
/// because only the first 512 bytes are staged.
pub(crate) fn parse_identify_controller(
    data: &[u8; 512],
    nn: u32,
) -> Result<([u8; 40], [u8; 20]), NvmeClass> {
    if nn == 0 {
        return Err(NvmeClass::BadIdentify);
    }
    let mut model = [0u8; 40];
    let mut serial = [0u8; 20];
    sanitize(&data[24..64], &mut model);
    sanitize(&data[4..24], &mut serial);
    Ok((model, serial))
}

/// Identify Namespace prefix: NSZE (bytes 0..8) and
/// the active LBA format (FLBAS byte 26 selecting an
/// LBAF entry at 128 + 4*index: metadata size u16,
/// LBADS byte). Only 512-byte sectors with no metadata
/// are supported in this increment.
pub(crate) fn parse_identify_namespace(data: &[u8; 512]) -> Result<u64, NvmeClass> {
    let nsze = u64::from_le_bytes(data[0..8].try_into().unwrap_or([0; 8]));
    if nsze == 0 {
        return Err(NvmeClass::BadIdentify);
    }
    let nlbaf = data[25];
    let format = data[26] & 0x0f;
    if format > nlbaf {
        return Err(NvmeClass::BadIdentify);
    }
    let entry = 128 + usize::from(format) * 4;
    let metadata = u16::from_le_bytes([data[entry], data[entry + 1]]);
    let lbads = data[entry + 2];
    if lbads != 9 || metadata != 0 {
        return Err(NvmeClass::UnsupportedSectorSize);
    }
    Ok(nsze)
}

/// One 64-byte submission queue entry as dwords.
/// Only Identify, Set Features (number of queues),
/// Create I/O CQ/SQ and Read opcodes are ever passed;
/// there is no write path.
pub(crate) fn build_command(
    opcode: u8,
    cid: u16,
    nsid: u32,
    prp1: u64,
    cdw10: u32,
    cdw11: u32,
    cdw12: u32,
) -> [u32; 16] {
    let mut cmd = [0u32; 16];
    cmd[0] = u32::from(opcode) | (u32::from(cid) << 16);
    cmd[1] = nsid;
    cmd[6] = prp1 as u32;
    cmd[7] = (prp1 >> 32) as u32;
    cmd[10] = cdw10;
    cmd[11] = cdw11;
    cmd[12] = cdw12;
    cmd
}

/// Read command: one 512-byte block (NLB=0) at `lba`
/// into PRP1. CDW12 carries NLB in bits 15:0.
pub(crate) fn build_read(cid: u16, nsid: u32, lba: u64, prp1: u64) -> [u32; 16] {
    build_command(0x02, cid, nsid, prp1, lba as u32, (lba >> 32) as u32, 0)
}

/// Completion status field (CQE dword 3 bits 31:17);
/// zero is success. Phase is bit 16, CID bits 15:0.
pub(crate) fn completion_status(dw3: u32) -> u32 {
    dw3 >> 17
}

fn mmio_read(hhdm: u64, address: u64) -> u32 {
    // SAFETY: caller proved the BAR0 page is present in
    // the active root via HHDM before any access;
    // offsets are architected controller/doorbell
    // registers inside that page.
    unsafe { core::ptr::read_volatile((hhdm + address) as *const u32) }
}

fn mmio_write(hhdm: u64, address: u64, value: u32) {
    // SAFETY: as mmio_read; writes are limited to
    // CC/AQA/ASQ/ACQ and queue doorbells.
    unsafe { core::ptr::write_volatile((hhdm + address) as *mut u32, value) }
}

fn dma_write32(hhdm: u64, physical: u64, value: u32) {
    // SAFETY: physical is inside the caller-claimed,
    // retained DMA frames, HHDM-reachable.
    unsafe { core::ptr::write_volatile((hhdm + physical) as *mut u32, value) }
}

fn dma_read32(hhdm: u64, physical: u64) -> u32 {
    // SAFETY: as dma_write32, read side.
    unsafe { core::ptr::read_volatile((hhdm + physical) as *const u32) }
}

fn dma_read8(hhdm: u64, physical: u64) -> u8 {
    // SAFETY: as dma_write32, read side.
    unsafe { core::ptr::read_volatile((hhdm + physical) as *const u8) }
}

fn spin_until(mut ready: impl FnMut() -> bool) -> bool {
    for _ in 0..SPIN_BUDGET {
        if ready() {
            return true;
        }
        core::hint::spin_loop();
    }
    ready()
}

/// Find the first NVMe function (class 01/08, any
/// programming interface) on bus 0, decode BAR0 and
/// enable memory space + bus mastering (INTx
/// disabled; this path polls). `mmio_mapped` must
/// prove the BAR0 page is reachable via HHDM before
/// registers are read.
#[inline(never)]
pub(crate) fn discover(
    hhdm: u64,
    mmio_mapped: impl Fn(u64) -> bool,
) -> Result<Controller, NvmeClass> {
    let _ = hhdm;
    let mut found = None;
    'scan: for slot in 0..32u64 {
        let id = pci_read(slot, 0, 0);
        if id == u32::MAX || id & 0xffff == 0 {
            continue;
        }
        let header = pci_read(slot, 0, 0x0c);
        let functions = if header & (1 << 23) != 0 { 8 } else { 1 };
        for function in 0..functions {
            if function > 0 {
                let fid = pci_read(slot, function, 0);
                if fid == u32::MAX || fid & 0xffff == 0 {
                    continue;
                }
            }
            // Class 01 (mass storage), subclass 08 (NVMe).
            if pci_read(slot, function, 8) >> 16 != 0x0108 {
                continue;
            }
            found = Some((slot as u8, function as u8));
            break 'scan;
        }
    }
    let (slot, function) = found.ok_or(NvmeClass::Absent)?;
    let bar0 = pci_read(u64::from(slot), u64::from(function), 0x10);
    let bar1 = pci_read(u64::from(slot), u64::from(function), 0x14);
    let bar = decode_bar0(bar0, bar1).ok_or(NvmeClass::BadBar)?;
    if !mmio_mapped(bar) {
        return Err(NvmeClass::MmioUnmapped);
    }
    let command = pci_read(u64::from(slot), u64::from(function), 0x04);
    pci_write(
        u64::from(slot),
        u64::from(function),
        0x04,
        (command & 0xffff_0000) | (command & 0xffff) | 0x0406,
    );
    let readback = pci_read(u64::from(slot), u64::from(function), 0x04) & 0xffff;
    if readback & 0x0406 != 0x0406 {
        return Err(NvmeClass::BadBar);
    }
    Ok(Controller {
        slot,
        function,
        bar0: bar,
    })
}

struct Queue {
    sq_offset: u64,
    cq_offset: u64,
    sq_doorbell: u64,
    cq_doorbell: u64,
    depth: u32,
    tail: u32,
    cq_head: u32,
    phase: bool,
}

struct Probe {
    hhdm: u64,
    bar0: u64,
    dma_phys: u64,
    admin: Queue,
    io: Queue,
    cid: u16,
}

impl Probe {
    fn submit(&mut self, io: bool, command: [u32; 16]) -> Result<u32, NvmeClass> {
        let fail = if io {
            NvmeClass::IoFailed
        } else {
            NvmeClass::AdminFailed
        };
        let (sq, cq, sq_db, cq_db, depth, tail, head, phase) = {
            let queue = if io { &self.io } else { &self.admin };
            (
                queue.sq_offset,
                queue.cq_offset,
                queue.sq_doorbell,
                queue.cq_doorbell,
                queue.depth,
                queue.tail,
                queue.cq_head,
                queue.phase,
            )
        };
        for (index, dword) in command.iter().enumerate() {
            dma_write32(
                self.hhdm,
                self.dma_phys + sq + u64::from(tail) * 64 + index as u64 * 4,
                *dword,
            );
        }
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        let next_tail = (tail + 1) % depth;
        mmio_write(self.hhdm, self.bar0 + sq_db, next_tail);
        let cqe = self.dma_phys + cq + u64::from(head) * 16;
        let expected = u32::from(phase) << 16;
        if !spin_until(|| dma_read32(self.hhdm, cqe + 12) & (1 << 16) == expected) {
            return Err(NvmeClass::ControllerTimeout);
        }
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        let result = dma_read32(self.hhdm, cqe);
        let dw3 = dma_read32(self.hhdm, cqe + 12);
        let queue = if io { &mut self.io } else { &mut self.admin };
        queue.tail = next_tail;
        queue.cq_head = (head + 1) % depth;
        if queue.cq_head == 0 {
            queue.phase = !queue.phase;
        }
        mmio_write(self.hhdm, self.bar0 + cq_db, queue.cq_head);
        if completion_status(dw3) != 0 {
            return Err(fail);
        }
        Ok(result)
    }

    fn admin(
        &mut self,
        opcode: u8,
        nsid: u32,
        prp1: u64,
        cdw10: u32,
        cdw11: u32,
    ) -> Result<u32, NvmeClass> {
        self.cid = self.cid.wrapping_add(1);
        let command = build_command(opcode, self.cid, nsid, prp1, cdw10, cdw11, 0);
        self.submit(false, command)
    }

    fn copy_data(&self, out: &mut [u8; 512]) {
        for (index, byte) in out.iter_mut().enumerate() {
            *byte = dma_read8(self.hhdm, self.dma_phys + OFF_DATA + index as u64);
        }
    }

    fn shutdown(&self) {
        // CC.EN=0 and bounded wait for CSTS.RDY=0; a
        // stuck controller is left disabled-commanded,
        // never written through.
        mmio_write(self.hhdm, self.bar0 + 0x14, 0);
        let _ = spin_until(|| mmio_read(self.hhdm, self.bar0 + 0x1c) & 1 == 0);
    }
}

/// STO-14 (ADR-147): hard cap on discovery reads in
/// one session, mirroring AHCI (ADR-145). The model
/// bounds already cap GPT entries, ESP chains and the
/// boot file; this budget sits above that worst case
/// and turns any runaway into a classed fail-closed
/// stop.
pub(crate) const MAX_DISCOVERY_READS: u32 = 40_000;

/// STO-14: enabled read-only NVMe session. The
/// controller is brought up once, Identify runs at
/// open, then bounded single-sector Read commands
/// stream discovery. The first failure is latched:
/// later reads refuse without touching the device, so
/// a mid-scan failure discards the accumulated plan.
/// `close` shuts the controller down (CC.EN=0); every
/// open failure path after enable also shuts down.
/// No write/flush/format command exists in this
/// module.
pub(crate) struct Session {
    probe: Probe,
    capacity_sectors: u64,
    reads: u32,
    failure: Option<NvmeClass>,
}

impl Session {
    #[inline(never)]
    pub(crate) fn open(
        hhdm: u64,
        controller: &Controller,
        dma_phys: u64,
        sector: &mut [u8; 512],
    ) -> Result<(Self, Identify), NvmeClass> {
        let bar0 = controller.bar0;
        let cap = u64::from(mmio_read(hhdm, bar0)) | (u64::from(mmio_read(hhdm, bar0 + 4)) << 32);
        let (depth, stride) = parse_cap(cap).ok_or(NvmeClass::Unsupported)?;
        // Disable first if firmware/another agent left
        // the controller enabled, then wait not-ready.
        if mmio_read(hhdm, bar0 + 0x14) & 1 != 0 {
            mmio_write(hhdm, bar0 + 0x14, 0);
        }
        if !spin_until(|| mmio_read(hhdm, bar0 + 0x1c) & 1 == 0) {
            return Err(NvmeClass::ControllerTimeout);
        }
        for offset in (0..DMA_BYTES).step_by(4) {
            dma_write32(hhdm, dma_phys + offset, 0);
        }
        let queue = |sq_offset: u64, cq_offset: u64, index: u64| Queue {
            sq_offset,
            cq_offset,
            sq_doorbell: 0x1000 + (2 * index) * stride,
            cq_doorbell: 0x1000 + (2 * index + 1) * stride,
            depth,
            tail: 0,
            cq_head: 0,
            phase: true,
        };
        let mut probe = Probe {
            hhdm,
            bar0,
            dma_phys,
            admin: queue(OFF_ADMIN_SQ, OFF_ADMIN_CQ, 0),
            io: queue(OFF_IO_SQ, OFF_IO_CQ, 1),
            cid: 0,
        };
        // AQA/ASQ/ACQ, then CC: IOSQES=6 (64B),
        // IOCQES=4 (16B), MPS=0 (4 KiB), AMS/CSS=0,
        // EN=1.
        mmio_write(hhdm, bar0 + 0x24, ((depth - 1) << 16) | (depth - 1));
        mmio_write(hhdm, bar0 + 0x28, (dma_phys + OFF_ADMIN_SQ) as u32);
        mmio_write(hhdm, bar0 + 0x2c, ((dma_phys + OFF_ADMIN_SQ) >> 32) as u32);
        mmio_write(hhdm, bar0 + 0x30, (dma_phys + OFF_ADMIN_CQ) as u32);
        mmio_write(hhdm, bar0 + 0x34, ((dma_phys + OFF_ADMIN_CQ) >> 32) as u32);
        mmio_write(hhdm, bar0 + 0x14, 0x0046_0001);
        let ready = spin_until(|| mmio_read(hhdm, bar0 + 0x1c) & 0b11 != 0);
        let csts = mmio_read(hhdm, bar0 + 0x1c);
        if !ready || csts & 1 == 0 {
            probe.shutdown();
            return Err(if csts & 0b10 != 0 {
                NvmeClass::ControllerFatal
            } else {
                NvmeClass::ControllerTimeout
            });
        }
        match Self::identify(&mut probe, sector) {
            Ok(identify) => Ok((
                Self {
                    probe,
                    capacity_sectors: identify.capacity_sectors,
                    reads: 0,
                    failure: None,
                },
                identify,
            )),
            Err(class) => {
                probe.shutdown();
                Err(class)
            }
        }
    }

    #[inline(never)]
    fn identify(probe: &mut Probe, sector: &mut [u8; 512]) -> Result<Identify, NvmeClass> {
        let data = probe.dma_phys + OFF_DATA;
        // Identify Controller (CNS=1), then Namespace
        // 1 (CNS=0). Only the first 512 bytes are
        // staged; NN is read from the DMA page.
        probe.admin(0x06, 0, data, 1, 0)?;
        let nn = dma_read32(probe.hhdm, data + 516);
        probe.copy_data(sector);
        let (model, serial) = parse_identify_controller(sector, nn)?;
        probe.admin(0x06, 1, data, 0, 0)?;
        probe.copy_data(sector);
        let capacity = parse_identify_namespace(sector)?;
        // Set Features: number of queues = 1 CQ + 1 SQ.
        probe.admin(0x09, 0, 0, 0x07, 0)?;
        // Create I/O CQ (qid 1, physically contiguous,
        // no interrupts), then I/O SQ (qid 1 on CQ 1).
        let depth = probe.io.depth;
        probe.admin(
            0x05,
            0,
            probe.dma_phys + OFF_IO_CQ,
            ((depth - 1) << 16) | 1,
            1,
        )?;
        probe.admin(
            0x01,
            0,
            probe.dma_phys + OFF_IO_SQ,
            ((depth - 1) << 16) | 1,
            (1 << 16) | 1,
        )?;
        Ok(Identify {
            model,
            serial,
            capacity_sectors: capacity,
        })
    }

    pub(crate) fn capacity_sectors(&self) -> u64 {
        self.capacity_sectors
    }

    pub(crate) fn reads(&self) -> u32 {
        self.reads
    }

    pub(crate) fn failure(&self) -> Option<NvmeClass> {
        self.failure
    }

    /// One bounded sector read. Out-of-capacity LBAs
    /// and budget exhaustion classify without issuing
    /// a command; device errors latch, with the
    /// precise class kept in `failure`.
    pub(crate) fn read_sector(&mut self, lba: u64, out: &mut [u8; 512]) -> Result<(), NvmeClass> {
        if let Some(class) = self.failure {
            return Err(class);
        }
        let result = if lba >= self.capacity_sectors {
            Err(NvmeClass::ReadFailed)
        } else if self.reads >= MAX_DISCOVERY_READS {
            Err(NvmeClass::ReadBudget)
        } else {
            self.reads += 1;
            self.probe.cid = self.probe.cid.wrapping_add(1);
            let command = build_read(self.probe.cid, 1, lba, self.probe.dma_phys + OFF_DATA);
            match self.probe.submit(true, command) {
                Ok(_) => {
                    self.probe.copy_data(out);
                    Ok(())
                }
                Err(NvmeClass::ControllerTimeout) => Err(NvmeClass::ControllerTimeout),
                Err(_) => Err(NvmeClass::ReadFailed),
            }
        };
        if let Err(class) = result {
            self.failure = Some(class);
        }
        result
    }

    pub(crate) fn close(self) {
        self.probe.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar0_decode() {
        assert_eq!(decode_bar0(0xfebf_0004, 0), Some(0xfebf_0000));
        assert_eq!(decode_bar0(0x0000_000c, 0x0000_0001), Some(0x1_0000_0000));
        assert_eq!(decode_bar0(0xfebf_0001, 0), None); // I/O BAR
        assert_eq!(decode_bar0(0x0000_0004, 0), None); // zero
        assert_eq!(decode_bar0(0xfebf_1006, 0), None); // reserved kind
    }

    #[test]
    fn cap_parse() {
        // MQES=63, DSTRD=0, CSS bit0, MPSMIN=0.
        let cap = 63 | (1u64 << 37);
        assert_eq!(parse_cap(cap), Some((16, 4)));
        // DSTRD=2 => 16-byte doorbell stride.
        assert_eq!(parse_cap(cap | (2u64 << 32)), Some((16, 16)));
        assert_eq!(parse_cap(63), None); // no NVM command set
        assert_eq!(parse_cap(cap | (1u64 << 48)), None); // MPSMIN
        assert_eq!(parse_cap(1u64 << 37), None); // MQES depth 1
    }

    #[test]
    fn identify_parse() {
        let mut data = [0u8; 512];
        data[4..11].copy_from_slice(b"serial1");
        data[24..35].copy_from_slice(b"QEMU NVMe C");
        let (model, serial) = parse_identify_controller(&data, 1).unwrap();
        assert_eq!(&model[..11], b"QEMU NVMe C");
        assert_eq!(&serial[..7], b"serial1");
        assert_eq!(
            parse_identify_controller(&data, 0).err(),
            Some(NvmeClass::BadIdentify)
        );
        let mut ns = [0u8; 512];
        ns[0..8].copy_from_slice(&131_072u64.to_le_bytes());
        ns[25] = 0; // NLBAF
        ns[26] = 0; // FLBAS format 0
        ns[128 + 2] = 9; // LBADS 512
        assert_eq!(parse_identify_namespace(&ns), Ok(131_072));
        ns[128 + 2] = 12; // 4 KiB sectors
        assert_eq!(
            parse_identify_namespace(&ns),
            Err(NvmeClass::UnsupportedSectorSize)
        );
        ns[128 + 2] = 9;
        ns[26] = 1; // format beyond NLBAF
        assert_eq!(parse_identify_namespace(&ns), Err(NvmeClass::BadIdentify));
    }

    #[test]
    fn command_layout() {
        let read = build_read(7, 1, 0x0102_0304_0506, 0x1_0000_1000);
        assert_eq!(read[0], 0x02 | (7 << 16));
        assert_eq!(read[1], 1);
        assert_eq!(read[6], 0x1000);
        assert_eq!(read[7], 1);
        assert_eq!(read[10], 0x0304_0506);
        assert_eq!(read[11], 0x0102);
        assert_eq!(read[12], 0); // NLB=0: one block
        assert_eq!(completion_status(1 << 16), 0);
        assert_eq!(completion_status((0x281 << 17) | (1 << 16)), 0x281);
    }
}
