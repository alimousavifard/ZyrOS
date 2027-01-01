// SPDX-License-Identifier: MIT OR Apache-2.0
//! STO-11 (ADR-144): AHCI read-only data path, first
//! increment. Bounded controller/port discovery over PCI
//! config space + ABAR MMIO, IDENTIFY DEVICE and single
//! sector READ DMA EXT through one command slot in a
//! caller-claimed DMA frame, polled with bounded waits.
//! No write command is ever constructed; the port is
//! stopped again before returning. Pure decode helpers
//! are host-tested; the MMIO/DMA sequence is the guest
//! proof's job.
//! STO-12 (ADR-145): the port stays started inside a
//! `Session` so the existing GPT/ESP/install-plan
//! discovery can stream bounded single-sector reads
//! over AHCI.
//! STO-15 (ADR-148): the session also carries bounded
//! single-sector WRITE DMA EXT + FLUSH CACHE EXT, but
//! only inside an explicitly armed write window (the
//! data-partition header/store-slot sectors during the
//! consent format, then the mounted store slots). The
//! sink refuses every write outside that window
//! without issuing a command.

use super::pci::{pci_read, pci_write};

const SPIN_BUDGET: u32 = 2_000_000;
/// DMA frame layout: command list 1 KiB, received FIS
/// 256 B, command table 256 B, data sector 512 B.
pub(crate) const DMA_BYTES: u64 = 4096;
const OFF_CMD_LIST: u64 = 0;
const OFF_FIS: u64 = 1024;
const OFF_CMD_TABLE: u64 = 1280;
const OFF_DATA: u64 = 1536;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AhciClass {
    Absent,
    BadBar,
    MmioUnmapped,
    NoPort,
    NotAta,
    BusyTimeout,
    CommandTimeout,
    TaskFileError,
    BadIdentify,
    UnsupportedSectorSize,
    ReadFailed,
    /// STO-12: discovery read budget exhausted; the
    /// accumulated plan is discarded fail-closed.
    ReadBudget,
    /// STO-15: write outside the armed window (or no
    /// window armed); refused without a command.
    WriteRefused,
    WriteFailed,
    WriteBudget,
    FlushFailed,
    Ok,
}

impl AhciClass {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::BadBar => "bad-bar",
            Self::MmioUnmapped => "mmio-unmapped",
            Self::NoPort => "no-port",
            Self::NotAta => "not-ata",
            Self::BusyTimeout => "busy-timeout",
            Self::CommandTimeout => "command-timeout",
            Self::TaskFileError => "task-file-error",
            Self::BadIdentify => "bad-identify",
            Self::UnsupportedSectorSize => "unsupported-sector-size",
            Self::ReadFailed => "read-failed",
            Self::ReadBudget => "read-budget",
            Self::WriteRefused => "write-refused",
            Self::WriteFailed => "write-failed",
            Self::WriteBudget => "write-budget",
            Self::FlushFailed => "flush-failed",
            Self::Ok => "ok",
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Controller {
    pub(crate) slot: u8,
    pub(crate) function: u8,
    pub(crate) abar: u64,
    pub(crate) ports_implemented: u32,
    pub(crate) port: u8,
    pub(crate) signature: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct Identify {
    pub(crate) model: [u8; 40],
    pub(crate) capacity_sectors: u64,
    pub(crate) lba48: bool,
}

/// Decode BAR5 (ABAR): memory BAR, optionally 64-bit
/// (upper half in BAR6). I/O BARs and a zero address are
/// rejected; the address must be 4 KiB aligned.
pub(crate) fn decode_abar(bar5: u32, bar6: u32) -> Option<u64> {
    if bar5 & 1 != 0 {
        return None;
    }
    let kind = (bar5 >> 1) & 0x3;
    let low = u64::from(bar5 & !0xf);
    let address = match kind {
        0 => low,
        2 => low | (u64::from(bar6) << 32),
        _ => return None,
    };
    if address == 0 || address & 0xfff != 0 {
        return None;
    }
    Some(address)
}

/// PxSSTS: DET=3 (device present, PHY established) and
/// IPM=1 (active) is the only usable link state.
pub(crate) fn link_usable(ssts: u32) -> bool {
    ssts & 0xf == 3 && (ssts >> 8) & 0xf == 1
}

/// Parse an IDENTIFY DEVICE block (512 bytes). Model is
/// words 27..47 byte-swapped; capacity is LBA48 words
/// 100..104 when word 83 bit 10 is set, else LBA28 words
/// 60..62. Logical sector size (words 106/117..119) must
/// be 512 when the device reports one.
pub(crate) fn parse_identify(data: &[u8; 512]) -> Result<Identify, AhciClass> {
    let word = |index: usize| u16::from_le_bytes([data[index * 2], data[index * 2 + 1]]);
    if word(0) & 0x8000 != 0 {
        return Err(AhciClass::BadIdentify); // ATAPI, not ATA disk
    }
    if word(106) & 0xc000 == 0x4000 && word(106) & 0x1000 != 0 {
        let size = u32::from(word(117)) | (u32::from(word(118)) << 16);
        if size != 256 {
            return Err(AhciClass::UnsupportedSectorSize);
        }
    }
    let mut model = [0u8; 40];
    for (index, byte) in model.iter_mut().enumerate() {
        let raw = data[54 + index];
        *byte = if raw.is_ascii_graphic() || raw == b' ' {
            raw
        } else {
            b'?'
        };
    }
    // Model words are byte-swapped pairs.
    for pair in model.as_chunks_mut::<2>().0 {
        pair.swap(0, 1);
    }
    let lba48 = word(83) & 0x0400 != 0;
    let capacity = if lba48 {
        u64::from(word(100))
            | (u64::from(word(101)) << 16)
            | (u64::from(word(102)) << 32)
            | (u64::from(word(103)) << 48)
    } else {
        u64::from(word(60)) | (u64::from(word(61)) << 16)
    };
    if capacity == 0 {
        return Err(AhciClass::BadIdentify);
    }
    Ok(Identify {
        model,
        capacity_sectors: capacity,
        lba48,
    })
}

/// Build the 20-byte Register Host-to-Device FIS.
/// Commands ever passed: IDENTIFY (0xec), READ DMA EXT
/// (0x25), WRITE DMA EXT (0x35, window-checked in the
/// session sink) and FLUSH CACHE EXT (0xea, count 0).
pub(crate) fn build_fis(command: u8, lba: u64, count: u16) -> [u8; 20] {
    let mut fis = [0u8; 20];
    fis[0] = 0x27; // Register H2D
    fis[1] = 0x80; // command register update
    fis[2] = command;
    fis[4] = lba as u8;
    fis[5] = (lba >> 8) as u8;
    fis[6] = (lba >> 16) as u8;
    fis[7] = 0x40; // LBA mode
    fis[8] = (lba >> 24) as u8;
    fis[9] = (lba >> 32) as u8;
    fis[10] = (lba >> 40) as u8;
    fis[12] = count as u8;
    fis[13] = (count >> 8) as u8;
    fis
}

/// STO-15: command-header dword 0: CFL=5 FIS dwords,
/// W bit (6) for host-to-device data, PRDTL in bits
/// 16..32 (0 for FLUSH, which moves no data).
pub(crate) fn command_header(write: bool, prdtl: u16) -> u32 {
    5 | if write { 1 << 6 } else { 0 } | (u32::from(prdtl) << 16)
}

/// Classify sector 0/1 for the boot record: protective
/// MBR (0x55aa + type 0xee) and GPT header signature.
pub(crate) fn sector0_flags(sector0: &[u8; 512]) -> (bool, bool) {
    let mbr = sector0[510] == 0x55 && sector0[511] == 0xaa;
    let protective = mbr && (0..4).any(|i| sector0[446 + i * 16 + 4] == 0xee);
    (protective, mbr)
}

pub(crate) fn classify_flags(protective: bool, mbr: bool, sector1: &[u8; 512]) -> &'static str {
    let gpt = &sector1[0..8] == b"EFI PART";
    match (protective, gpt, mbr) {
        (true, true, _) => "protective-mbr+gpt",
        (true, false, _) => "protective-mbr",
        (false, true, _) => "gpt",
        (false, false, true) => "mbr",
        _ => "unknown",
    }
}

fn mmio_read(hhdm: u64, address: u64) -> u32 {
    // SAFETY: caller proved the ABAR page is present in
    // the active root via HHDM before any access; offsets
    // are architected 4-byte HBA/port registers.
    unsafe { core::ptr::read_volatile((hhdm + address) as *const u32) }
}

fn mmio_write(hhdm: u64, address: u64, value: u32) {
    // SAFETY: as mmio_read; writes are limited to GHC.AE,
    // port command/interrupt/status registers of the one
    // discovered port.
    unsafe { core::ptr::write_volatile((hhdm + address) as *mut u32, value) }
}

fn dma_write32(hhdm: u64, physical: u64, value: u32) {
    // SAFETY: physical is inside the caller-claimed,
    // retained DMA frame, HHDM-reachable.
    unsafe { core::ptr::write_volatile((hhdm + physical) as *mut u32, value) }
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

/// Find the first AHCI function on bus 0, decode ABAR and
/// enable memory space + bus mastering (INTx disabled;
/// this path polls). `mmio_mapped` must prove the ABAR
/// page is reachable via HHDM before registers are read.
/// Port discovery reads PI/PxSSTS/PxSIG only.
#[inline(never)]
pub(crate) fn discover(
    hhdm: u64,
    mut mmio_mapped: impl FnMut(u64) -> bool,
) -> Result<Controller, AhciClass> {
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
            if pci_read(slot, function, 8) >> 8 != 0x01_06_01 {
                continue;
            }
            found = Some((slot as u8, function as u8));
            break 'scan;
        }
    }
    let (slot, function) = found.ok_or(AhciClass::Absent)?;
    let bar5 = pci_read(u64::from(slot), u64::from(function), 0x24);
    let bar6 = pci_read(u64::from(slot), u64::from(function), 0x28);
    let abar = decode_abar(bar5, bar6).ok_or(AhciClass::BadBar)?;
    if !mmio_mapped(abar) {
        return Err(AhciClass::MmioUnmapped);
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
        return Err(AhciClass::BadBar);
    }
    // GHC.AE: enable AHCI mode before port registers.
    let ghc = mmio_read(hhdm, abar + 0x04);
    if ghc & (1 << 31) == 0 {
        mmio_write(hhdm, abar + 0x04, ghc | (1 << 31));
    }
    let pi = mmio_read(hhdm, abar + 0x0c);
    let mut first_not_ata = None;
    for port in 0..32u8 {
        if pi & (1u32 << port) == 0 {
            continue;
        }
        let base = abar + 0x100 + u64::from(port) * 0x80;
        if !link_usable(mmio_read(hhdm, base + 0x28)) {
            continue;
        }
        let signature = mmio_read(hhdm, base + 0x24);
        let controller = Controller {
            slot,
            function,
            abar,
            ports_implemented: pi,
            port,
            signature,
        };
        if signature == 0x0000_0101 {
            return Ok(controller);
        }
        first_not_ata.get_or_insert(controller);
    }
    match first_not_ata {
        Some(_) => Err(AhciClass::NotAta),
        None => Err(AhciClass::NoPort),
    }
}

fn port_base(controller: &Controller) -> u64 {
    controller.abar + 0x100 + u64::from(controller.port) * 0x80
}

fn stop_port(hhdm: u64, base: u64) -> bool {
    let cmd = mmio_read(hhdm, base + 0x18);
    mmio_write(hhdm, base + 0x18, cmd & !(1 | (1 << 4))); // clear ST + FRE
    spin_until(|| mmio_read(hhdm, base + 0x18) & ((1 << 15) | (1 << 14)) == 0)
}

/// Issue one bounded command in slot 0. Reads copy the
/// 512-byte DMA result into `out`; writes stage `data`
/// into the DMA sector first (W bit set); FLUSH moves
/// no data (PRDTL=0, count 0). Callers own the policy:
/// the session sink window-checks every write LBA
/// before this is reached.
fn issue(
    hhdm: u64,
    controller: &Controller,
    dma_phys: u64,
    command: u8,
    lba: u64,
    data: Option<&[u8; 512]>,
    out: Option<&mut [u8; 512]>,
) -> Result<(), AhciClass> {
    let base = port_base(controller);
    // Wait for BSY/DRQ to clear.
    if !spin_until(|| mmio_read(hhdm, base + 0x20) & 0x88 == 0) {
        return Err(AhciClass::BusyTimeout);
    }
    let data_phys = dma_phys + OFF_DATA;
    if let Some(data) = data {
        for (index, byte) in data.iter().enumerate() {
            // SAFETY: inside the claimed DMA frame (see
            // dma_write32); byte stores stage the sector.
            unsafe {
                core::ptr::write_volatile((hhdm + data_phys + index as u64) as *mut u8, *byte);
            }
        }
    }
    // Command table: CFIS + one PRDT entry (none for
    // FLUSH).
    for offset in (0..256u64).step_by(4) {
        dma_write32(hhdm, dma_phys + OFF_CMD_TABLE + offset, 0);
    }
    let count = if command == 0xea { 0 } else { 1 };
    let fis = build_fis(command, lba, count);
    for (index, byte) in fis.iter().enumerate() {
        // SAFETY: inside the claimed DMA frame (see
        // dma_write32); byte stores build the FIS.
        unsafe {
            core::ptr::write_volatile(
                (hhdm + dma_phys + OFF_CMD_TABLE + index as u64) as *mut u8,
                *byte,
            );
        }
    }
    let prdtl = if command == 0xea { 0 } else { 1 };
    if prdtl == 1 {
        dma_write32(hhdm, dma_phys + OFF_CMD_TABLE + 0x80, data_phys as u32);
        dma_write32(
            hhdm,
            dma_phys + OFF_CMD_TABLE + 0x84,
            (data_phys >> 32) as u32,
        );
        dma_write32(hhdm, dma_phys + OFF_CMD_TABLE + 0x88, 0);
        dma_write32(hhdm, dma_phys + OFF_CMD_TABLE + 0x8c, 511); // DBC = bytes-1
    }
    // Command header slot 0: CFL=5, W for writes.
    for offset in (0..32u64).step_by(4) {
        dma_write32(hhdm, dma_phys + OFF_CMD_LIST + offset, 0);
    }
    dma_write32(
        hhdm,
        dma_phys + OFF_CMD_LIST,
        command_header(data.is_some(), prdtl),
    );
    dma_write32(hhdm, dma_phys + OFF_CMD_LIST + 4, 0); // PRDBC
    let table_phys = dma_phys + OFF_CMD_TABLE;
    dma_write32(hhdm, dma_phys + OFF_CMD_LIST + 8, table_phys as u32);
    dma_write32(
        hhdm,
        dma_phys + OFF_CMD_LIST + 12,
        (table_phys >> 32) as u32,
    );
    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
    mmio_write(hhdm, base + 0x10, u32::MAX); // clear PxIS
    mmio_write(hhdm, base + 0x38, 1); // PxCI slot 0
    if !spin_until(|| mmio_read(hhdm, base + 0x38) & 1 == 0) {
        return Err(AhciClass::CommandTimeout);
    }
    if mmio_read(hhdm, base + 0x10) & (1 << 30) != 0 {
        return Err(AhciClass::TaskFileError); // PxIS.TFES
    }
    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
    if let Some(out) = out {
        for (index, byte) in out.iter_mut().enumerate() {
            *byte = dma_read8(hhdm, data_phys + index as u64);
        }
    }
    Ok(())
}

/// STO-12 (ADR-145): hard cap on discovery reads in
/// one session. The model bounds already cap GPT
/// entries (32 sectors), ESP chains (64 clusters) and
/// the boot file (16 MiB = 32768 sectors plus chain
/// steps); this budget sits above that worst case and
/// turns any runaway into a classed fail-closed stop.
pub(crate) const MAX_DISCOVERY_READS: u32 = 40_000;

/// STO-15: hard cap on session writes (format sequence
/// is 19 writes; each store append is one). Exhaustion
/// classifies fail-closed instead of writing forever.
pub(crate) const MAX_SESSION_WRITES: u32 = 40_000;

/// STO-12: started AHCI session. The port is
/// programmed once, IDENTIFY runs at open, then bounded
/// single-sector READ DMA EXT reads stream discovery.
/// The first failure is latched: later operations
/// refuse without touching the device, so a mid-scan
/// failure discards the accumulated plan. `close`
/// stops the port.
/// STO-15: WRITE DMA EXT + FLUSH CACHE EXT exist only
/// behind an armed write window; the sink refuses any
/// LBA outside it (GPT/ESP/reserved can never be in
/// the window the caller arms) without a command.
pub(crate) struct Session {
    hhdm: u64,
    controller: Controller,
    dma_phys: u64,
    capacity_sectors: u64,
    reads: u32,
    writes: u32,
    /// Armed write window `[first, end)`; `None` until
    /// the consent format or a formatted-store mount
    /// arms it. Every write is checked here, at the
    /// sink, before any command is built.
    write_window: Option<(u64, u64)>,
    failure: Option<AhciClass>,
}

impl Session {
    #[inline(never)]
    pub(crate) fn open(
        hhdm: u64,
        controller: &Controller,
        dma_phys: u64,
        sector: &mut [u8; 512],
    ) -> Result<(Self, Identify), AhciClass> {
        let cap = mmio_read(hhdm, controller.abar);
        if dma_phys >> 32 != 0 && cap & (1 << 31) == 0 {
            return Err(AhciClass::BadBar); // no 64-bit DMA support
        }
        let base = port_base(controller);
        if !stop_port(hhdm, base) {
            return Err(AhciClass::BusyTimeout);
        }
        let started = start_port(hhdm, controller, dma_phys)
            .and_then(|()| issue(hhdm, controller, dma_phys, 0xec, 0, None, Some(sector)))
            .and_then(|()| parse_identify(sector))
            .and_then(|identify| {
                if identify.lba48 {
                    Ok(identify)
                } else {
                    Err(AhciClass::BadIdentify)
                }
            });
        match started {
            Ok(identify) => Ok((
                Self {
                    hhdm,
                    controller: *controller,
                    dma_phys,
                    capacity_sectors: identify.capacity_sectors,
                    reads: 0,
                    writes: 0,
                    write_window: None,
                    failure: None,
                },
                identify,
            )),
            Err(class) => {
                let _ = stop_port(hhdm, base);
                Err(class)
            }
        }
    }

    pub(crate) fn capacity_sectors(&self) -> u64 {
        self.capacity_sectors
    }

    pub(crate) fn reads(&self) -> u32 {
        self.reads
    }

    pub(crate) fn failure(&self) -> Option<AhciClass> {
        self.failure
    }

    /// One bounded sector read. Out-of-capacity LBAs
    /// and budget exhaustion classify without issuing a
    /// command; device errors latch as `read-failed`
    /// with the precise class kept in `failure`.
    pub(crate) fn read_sector(&mut self, lba: u64, out: &mut [u8; 512]) -> Result<(), AhciClass> {
        if let Some(class) = self.failure {
            return Err(class);
        }
        let result = if lba >= self.capacity_sectors {
            Err(AhciClass::ReadFailed)
        } else if self.reads >= MAX_DISCOVERY_READS {
            Err(AhciClass::ReadBudget)
        } else {
            self.reads += 1;
            issue(
                self.hhdm,
                &self.controller,
                self.dma_phys,
                0x25,
                lba,
                None,
                Some(out),
            )
            .map_err(|class| match class {
                AhciClass::BusyTimeout | AhciClass::CommandTimeout => class,
                _ => AhciClass::ReadFailed,
            })
        };
        if let Err(class) = result {
            self.failure = Some(class);
        }
        result
    }

    pub(crate) fn writes(&self) -> u32 {
        self.writes
    }

    /// STO-15: arm (or narrow/move) the write window.
    /// The caller proves the window lies inside the
    /// ready plan's data partition; the sink then
    /// enforces it on every single write.
    pub(crate) fn arm_write_window(&mut self, first: u64, end: u64) {
        self.write_window = Some((first, end));
    }

    /// One bounded sector write. Refused without a
    /// command when no window is armed, the LBA lies
    /// outside it or beyond capacity, or the write
    /// budget is exhausted; device errors latch.
    pub(crate) fn write_sector(&mut self, lba: u64, data: &[u8; 512]) -> Result<(), AhciClass> {
        if let Some(class) = self.failure {
            return Err(class);
        }
        let in_window = self
            .write_window
            .is_some_and(|(first, end)| (first..end).contains(&lba));
        let result = if !in_window || lba >= self.capacity_sectors {
            Err(AhciClass::WriteRefused)
        } else if self.writes >= MAX_SESSION_WRITES {
            Err(AhciClass::WriteBudget)
        } else {
            self.writes += 1;
            issue(
                self.hhdm,
                &self.controller,
                self.dma_phys,
                0x35,
                lba,
                Some(data),
                None,
            )
            .map_err(|class| match class {
                AhciClass::BusyTimeout | AhciClass::CommandTimeout => class,
                _ => AhciClass::WriteFailed,
            })
        };
        if let Err(class) = result {
            // A refused write is a caller bug, not a
            // device failure: do not latch it, so the
            // session stays usable for legal writes.
            if class != AhciClass::WriteRefused {
                self.failure = Some(class);
            }
        }
        result
    }

    /// FLUSH CACHE EXT. Only meaningful after writes;
    /// refused when no window was ever armed.
    pub(crate) fn flush(&mut self) -> Result<(), AhciClass> {
        if let Some(class) = self.failure {
            return Err(class);
        }
        if self.write_window.is_none() {
            return Err(AhciClass::WriteRefused);
        }
        let result = issue(
            self.hhdm,
            &self.controller,
            self.dma_phys,
            0xea,
            0,
            None,
            None,
        )
        .map_err(|class| match class {
            AhciClass::BusyTimeout | AhciClass::CommandTimeout => class,
            _ => AhciClass::FlushFailed,
        });
        if let Err(class) = result {
            self.failure = Some(class);
        }
        result
    }

    pub(crate) fn close(self) {
        let _ = stop_port(self.hhdm, port_base(&self.controller));
    }
}

fn start_port(hhdm: u64, controller: &Controller, dma_phys: u64) -> Result<(), AhciClass> {
    let base = port_base(controller);
    // Register map: PxCLB 0x00, PxCLBU 0x04, PxFB 0x08,
    // PxFBU 0x0c, PxIS 0x10, PxIE 0x14, PxCMD 0x18.
    mmio_write(hhdm, base, (dma_phys + OFF_CMD_LIST) as u32);
    mmio_write(hhdm, base + 0x04, ((dma_phys + OFF_CMD_LIST) >> 32) as u32);
    mmio_write(hhdm, base + 0x08, (dma_phys + OFF_FIS) as u32);
    mmio_write(hhdm, base + 0x0c, ((dma_phys + OFF_FIS) >> 32) as u32);
    mmio_write(hhdm, base + 0x14, 0); // PxIE poll only
    mmio_write(hhdm, base + 0x10, u32::MAX); // clear PxIS
    let cmd = mmio_read(hhdm, base + 0x18);
    mmio_write(hhdm, base + 0x18, cmd | (1 << 4)); // FRE
    if !spin_until(|| mmio_read(hhdm, base + 0x18) & (1 << 14) != 0) {
        return Err(AhciClass::BusyTimeout);
    }
    let cmd = mmio_read(hhdm, base + 0x18);
    mmio_write(hhdm, base + 0x18, cmd | 1); // ST
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abar_decode() {
        assert_eq!(decode_abar(0xfebf_0004, 0), Some(0xfebf_0000));
        assert_eq!(decode_abar(0x0000_000c, 0x0000_0001), Some(0x1_0000_0000));
        assert_eq!(decode_abar(0xfebf_0001, 0), None); // I/O BAR
        assert_eq!(decode_abar(0x0000_0004, 0), None); // zero
        assert_eq!(decode_abar(0xfebf_1006, 0), None); // reserved kind
    }

    #[test]
    fn link_states() {
        assert!(link_usable(0x113));
        assert!(!link_usable(0x013)); // IPM not active
        assert!(!link_usable(0x111)); // DET not established
        assert!(!link_usable(0));
    }

    #[test]
    fn fis_layout() {
        let fis = build_fis(0x25, 0x0102_0304_0506, 1);
        assert_eq!(fis[0], 0x27);
        assert_eq!(fis[2], 0x25);
        assert_eq!(&fis[4..7], &[0x06, 0x05, 0x04]);
        assert_eq!(fis[7], 0x40);
        assert_eq!(&fis[8..11], &[0x03, 0x02, 0x01]);
        assert_eq!(fis[12], 1);
    }

    #[test]
    fn identify_parse() {
        let mut data = [0u8; 512];
        let put = |data: &mut [u8; 512], word: usize, value: u16| {
            data[word * 2..word * 2 + 2].copy_from_slice(&value.to_le_bytes());
        };
        put(&mut data, 83, 0x0400);
        put(&mut data, 100, 0x1234);
        put(&mut data, 101, 0x0002);
        // Model "QEMU HARDDISK" byte-swapped.
        let model = b"QEMU HARDDISK                           ";
        for i in (0..40).step_by(2) {
            data[54 + i] = model[i + 1];
            data[54 + i + 1] = model[i];
        }
        let parsed = parse_identify(&data).unwrap();
        assert_eq!(parsed.capacity_sectors, 0x0002_1234);
        assert!(parsed.lba48);
        assert_eq!(&parsed.model[..13], b"QEMU HARDDISK");
        put(&mut data, 0, 0x8000);
        assert_eq!(parse_identify(&data).err(), Some(AhciClass::BadIdentify));
    }

    #[test]
    fn write_fis_and_header() {
        // WRITE DMA EXT FIS carries the LBA/count; the
        // header sets W only for writes and PRDTL=0
        // only for FLUSH.
        let fis = build_fis(0x35, 0x0102_0304_0506, 1);
        assert_eq!(fis[2], 0x35);
        assert_eq!(&fis[4..7], &[0x06, 0x05, 0x04]);
        assert_eq!(command_header(false, 1), 5 | (1 << 16));
        assert_eq!(command_header(true, 1), 5 | (1 << 6) | (1 << 16));
        assert_eq!(command_header(false, 0), 5);
        let flush = build_fis(0xea, 0, 0);
        assert_eq!(flush[2], 0xea);
        assert_eq!(flush[12], 0);
    }

    #[test]
    fn boot_sector_classification() {
        let mut s0 = [0u8; 512];
        let mut s1 = [0u8; 512];
        s0[510] = 0x55;
        s0[511] = 0xaa;
        s0[446 + 4] = 0xee;
        s1[0..8].copy_from_slice(b"EFI PART");
        let (p, m) = sector0_flags(&s0);
        assert_eq!(classify_flags(p, m, &s1), "protective-mbr+gpt");
        s1 = [0u8; 512];
        assert_eq!(classify_flags(p, m, &s1), "protective-mbr");
        s0[446 + 4] = 0x83;
        let (p, m) = sector0_flags(&s0);
        assert_eq!(classify_flags(p, m, &s1), "mbr");
    }
}
