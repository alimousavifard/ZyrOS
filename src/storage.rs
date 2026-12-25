// SPDX-License-Identifier: MIT OR Apache-2.0
//! NV-07 persistent storage model (ADR-092): block layer,
//! ramdisk and a deliberately tiny append-slot filesystem.
//!
//! Pure, allocation-free host model, standalone via
//! `rustc --test` (new `MODEL=` CI step; see the prepared
//! `nv07-ci.yml` marker in the package report). The guest
//! adapter owns PCI discovery, legacy virtio-blk port I/O and
//! DMA buffers; this core decides record legality, slot
//! selection, CRC validation and exact request accounting.
//!
//! Filesystem shape: `SLOT_COUNT` fixed 512-byte slots at
//! sectors `0..SLOT_COUNT`. Every state change (boot-counter
//! increment at mount, `write note`) appends one whole record
//! to the next slot with a monotonically increasing sequence
//! number and a CRC-32 over the sector; the device is flushed
//! after each append. Mount scans every slot and the valid
//! record with the highest sequence wins, so a torn write
//! (partial sector, bad CRC) is ignored and the last-good
//! record survives. Slots wrap: the oldest slot is overwritten
//! only after every other slot holds a newer record, so the
//! last-good record is never the slot being written. A record
//! carries the boot counter and the single `note` value
//! (bounded, printable ASCII). There are no directories, no
//! general files and no deletion: this is the Node v0 minimal
//! persistent state, not a general filesystem.

/// Sector size of the block layer (virtio-blk logical block).
pub const SECTOR_BYTES: usize = 512;
/// Append slots in the tiny filesystem (sectors 0..16).
pub const SLOT_COUNT: usize = 16;
/// Maximum note length in bytes.
pub const NOTE_MAX_BYTES: usize = 64;
/// Bounded block request queue depth. The guest executes one
/// request at a time (polling completion) through this queue,
/// so submission beyond the depth is a classed refusal, never
/// an unbounded wait.
pub const QUEUE_DEPTH: usize = 4;
/// DMA frames claimed from Buddy and retained for the device:
/// an order-2 virtqueue (4 frames) plus one bounce frame for
/// the request header, data sector and status byte.
pub const DMA_FRAMES: u64 = 5;
/// Record magic, sector bytes 0..8.
pub const RECORD_MAGIC: &[u8; 8] = b"ZYROSFS1";
/// Record format version stored at bytes 8..12.
pub const RECORD_VERSION: u32 = 1;
/// Byte offset of the note payload inside a record sector.
pub const NOTE_OFFSET: usize = 32;
/// Byte offset of the CRC-32 inside a record sector. The CRC
/// covers every other byte of the sector.
pub const CRC_OFFSET: usize = NOTE_OFFSET + NOTE_MAX_BYTES;

/// CRC-32 (IEEE 802.3, reflected) over `bytes`, continuing a
/// running value so the guest and the model agree byte-exactly
/// with the Python checker (`binascii.crc32`).
pub fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    crc = !crc;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (0u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

/// CRC-32 of one record sector with the CRC field excluded.
pub fn sector_crc(sector: &[u8; SECTOR_BYTES]) -> u32 {
    let crc = crc32_update(0, &sector[..CRC_OFFSET]);
    crc32_update(crc, &sector[CRC_OFFSET + 4..])
}

/// One decoded filesystem record: the whole persistent state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub seq: u64,
    pub boot_count: u64,
    pub note_len: usize,
    pub note: [u8; NOTE_MAX_BYTES],
}

impl Record {
    pub const EMPTY: Self = Self {
        seq: 0,
        boot_count: 0,
        note_len: 0,
        note: [0; NOTE_MAX_BYTES],
    };

    pub fn note_bytes(&self) -> &[u8] {
        &self.note[..self.note_len]
    }
}

/// Why a sector is not a usable record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotClass {
    /// All-zero sector: never written (fresh disk).
    Empty,
    /// Valid magic, version, bounds and CRC.
    Valid,
    /// Non-zero but rejected: torn write or corruption. The
    /// slot is ignored and counted; last-good wins.
    Corrupt,
}

/// Note payload legality: bounded printable ASCII (space
/// through tilde), so console replies stay byte-exact.
pub fn note_is_valid(note: &[u8]) -> bool {
    !note.is_empty()
        && note.len() <= NOTE_MAX_BYTES
        && note.iter().all(|&byte| (0x20..=0x7e).contains(&byte))
}

/// Encode one record into a zeroed sector with its CRC.
pub fn encode_record(record: &Record) -> [u8; SECTOR_BYTES] {
    let mut sector = [0u8; SECTOR_BYTES];
    sector[..8].copy_from_slice(RECORD_MAGIC);
    sector[8..12].copy_from_slice(&RECORD_VERSION.to_le_bytes());
    sector[12..16].copy_from_slice(&(record.note_len as u32).to_le_bytes());
    sector[16..24].copy_from_slice(&record.seq.to_le_bytes());
    sector[24..32].copy_from_slice(&record.boot_count.to_le_bytes());
    sector[NOTE_OFFSET..NOTE_OFFSET + record.note_len]
        .copy_from_slice(&record.note[..record.note_len]);
    let crc = sector_crc(&sector);
    sector[CRC_OFFSET..CRC_OFFSET + 4].copy_from_slice(&crc.to_le_bytes());
    sector
}

/// Classify and decode one sector. Every field is bounds- and
/// CRC-checked; a single flipped byte anywhere is `Corrupt`.
pub fn decode_sector(sector: &[u8; SECTOR_BYTES]) -> (SlotClass, Option<Record>) {
    if sector.iter().all(|&byte| byte == 0) {
        return (SlotClass::Empty, None);
    }
    let stored_crc = u32::from_le_bytes([
        sector[CRC_OFFSET],
        sector[CRC_OFFSET + 1],
        sector[CRC_OFFSET + 2],
        sector[CRC_OFFSET + 3],
    ]);
    if &sector[..8] != RECORD_MAGIC
        || u32::from_le_bytes([sector[8], sector[9], sector[10], sector[11]]) != RECORD_VERSION
        || stored_crc != sector_crc(sector)
    {
        return (SlotClass::Corrupt, None);
    }
    let note_len = u32::from_le_bytes([sector[12], sector[13], sector[14], sector[15]]) as usize;
    let seq = u64::from_le_bytes([
        sector[16], sector[17], sector[18], sector[19], sector[20], sector[21], sector[22],
        sector[23],
    ]);
    let boot_count = u64::from_le_bytes([
        sector[24], sector[25], sector[26], sector[27], sector[28], sector[29], sector[30],
        sector[31],
    ]);
    if note_len > NOTE_MAX_BYTES
        || seq == 0
        || boot_count == 0
        || (note_len > 0 && !note_is_valid(&sector[NOTE_OFFSET..NOTE_OFFSET + note_len]))
        || sector[NOTE_OFFSET + note_len..CRC_OFFSET]
            .iter()
            .any(|&byte| byte != 0)
        || sector[CRC_OFFSET + 4..].iter().any(|&byte| byte != 0)
    {
        return (SlotClass::Corrupt, None);
    }
    let mut record = Record {
        seq,
        boot_count,
        note_len,
        note: [0; NOTE_MAX_BYTES],
    };
    record.note[..note_len].copy_from_slice(&sector[NOTE_OFFSET..NOTE_OFFSET + note_len]);
    (SlotClass::Valid, Some(record))
}

/// Mount scan result over all slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MountScan {
    /// Highest-sequence valid record and its slot, if any.
    pub best: Option<(usize, Record)>,
    pub valid_slots: u64,
    pub empty_slots: u64,
    pub corrupt_slots: u64,
}

/// Scan every slot; the valid record with the highest
/// sequence is last-good. Ties (impossible from this writer,
/// possible after corruption) keep the lower slot.
pub fn scan_slots(slots: &[[u8; SECTOR_BYTES]; SLOT_COUNT]) -> MountScan {
    let mut scan = MountScan {
        best: None,
        valid_slots: 0,
        empty_slots: 0,
        corrupt_slots: 0,
    };
    for (index, sector) in slots.iter().enumerate() {
        match decode_sector(sector) {
            (SlotClass::Empty, _) => scan.empty_slots += 1,
            (SlotClass::Corrupt, _) => scan.corrupt_slots += 1,
            (SlotClass::Valid, Some(record)) => {
                scan.valid_slots += 1;
                let better = match scan.best {
                    None => true,
                    Some((_, best)) => record.seq > best.seq,
                };
                if better {
                    scan.best = Some((index, record));
                }
            }
            (SlotClass::Valid, None) => scan.corrupt_slots += 1,
        }
    }
    scan
}

/// Block request kinds through the bounded queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockOp {
    Read,
    Write,
    Flush,
}

impl BlockOp {
    // Host-model surface; the guest adapter logs ops by class.
    #[allow(dead_code)]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Flush => "flush",
        }
    }
}

/// One queued block request (sector is ignored for flush).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockRequest {
    pub op: BlockOp,
    pub sector: u64,
}

/// Bounded FIFO request queue with exact accounting. The
/// guest submits, executes synchronously with polling
/// completion, then completes the head; the queue therefore
/// never holds more than one request in production, and the
/// depth bound is the classed-refusal contract.
pub struct RequestQueue {
    entries: [Option<BlockRequest>; QUEUE_DEPTH],
    head: usize,
    len: usize,
    submitted: u64,
    completed: u64,
    refused: u64,
}

impl Default for RequestQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl RequestQueue {
    pub const fn new() -> Self {
        Self {
            entries: [None; QUEUE_DEPTH],
            head: 0,
            len: 0,
            submitted: 0,
            completed: 0,
            refused: 0,
        }
    }

    /// Queue one request; `false` (counted) when full.
    pub fn submit(&mut self, request: BlockRequest) -> bool {
        if self.len == QUEUE_DEPTH {
            self.refused += 1;
            return false;
        }
        let tail = (self.head + self.len) % QUEUE_DEPTH;
        self.entries[tail] = Some(request);
        self.len += 1;
        self.submitted += 1;
        true
    }

    /// The head request awaiting execution, if any.
    pub fn head(&self) -> Option<BlockRequest> {
        if self.len == 0 {
            None
        } else {
            self.entries[self.head]
        }
    }

    /// Complete the head request; returns it for accounting.
    pub fn complete(&mut self) -> Option<BlockRequest> {
        let request = self.head()?;
        self.entries[self.head] = None;
        self.head = (self.head + 1) % QUEUE_DEPTH;
        self.len -= 1;
        self.completed += 1;
        Some(request)
    }

    #[allow(dead_code)]
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn submitted(&self) -> u64 {
        self.submitted
    }

    pub fn completed(&self) -> u64 {
        self.completed
    }

    pub fn refused(&self) -> u64 {
        self.refused
    }
}

/// Block-device contract used by the tiny filesystem. The
/// ramdisk below implements it for host tests; the guest
/// virtio-blk adapter implements the same three operations
/// with DMA and polling completion.
// NV-07a host-modelled device surface (ramdisk below);
// the guest virtio adapter implements the same contract
// through its own fallible request path.
#[allow(dead_code)]
pub trait BlockDevice {
    fn read_sector(&mut self, sector: u64, out: &mut [u8; SECTOR_BYTES]) -> bool;
    fn write_sector(&mut self, sector: u64, data: &[u8; SECTOR_BYTES]) -> bool;
    fn flush(&mut self) -> bool;
}

/// NV-07a ramdisk: fixed sectors in memory, host-modelled.
/// Proves the block/filesystem API without PCI or DMA.
#[allow(dead_code)]
pub struct RamDisk {
    pub sectors: [[u8; SECTOR_BYTES]; SLOT_COUNT],
    pub reads: u64,
    pub writes: u64,
    pub flushes: u64,
}

impl Default for RamDisk {
    fn default() -> Self {
        Self::new()
    }
}

impl RamDisk {
    pub const fn new() -> Self {
        Self {
            sectors: [[0; SECTOR_BYTES]; SLOT_COUNT],
            reads: 0,
            writes: 0,
            flushes: 0,
        }
    }
}

impl BlockDevice for RamDisk {
    fn read_sector(&mut self, sector: u64, out: &mut [u8; SECTOR_BYTES]) -> bool {
        match self.sectors.get(sector as usize) {
            Some(data) => {
                out.copy_from_slice(data);
                self.reads += 1;
                true
            }
            None => false,
        }
    }

    fn write_sector(&mut self, sector: u64, data: &[u8; SECTOR_BYTES]) -> bool {
        match self.sectors.get_mut(sector as usize) {
            Some(slot) => {
                slot.copy_from_slice(data);
                self.writes += 1;
                true
            }
            None => false,
        }
    }

    fn flush(&mut self) -> bool {
        self.flushes += 1;
        true
    }
}

/// Mounted tiny-filesystem state: the last-good record, the
/// next append slot and exact operation accounting. The
/// guest keeps one of these in the unified context; every
/// append goes through the request queue and the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoreState {
    pub record: Record,
    pub next_slot: usize,
    pub valid_slots: u64,
    pub corrupt_slots: u64,
    pub note_at_boot: bool,
    pub reads: u64,
    pub writes: u64,
    pub flushes: u64,
}

impl StoreState {
    /// Mount from a slot scan, before the boot append: the
    /// boot counter is the last-good counter (0 on a fresh or
    /// fully corrupt disk) and the next slot follows the
    /// last-good slot, overwriting any torn successor first.
    pub fn mount(scan: &MountScan) -> Self {
        match scan.best {
            Some((slot, record)) => Self {
                record,
                next_slot: (slot + 1) % SLOT_COUNT,
                valid_slots: scan.valid_slots,
                corrupt_slots: scan.corrupt_slots,
                note_at_boot: record.note_len > 0,
                reads: 0,
                writes: 0,
                flushes: 0,
            },
            None => Self {
                record: Record::EMPTY,
                next_slot: 0,
                valid_slots: scan.valid_slots,
                corrupt_slots: scan.corrupt_slots,
                note_at_boot: false,
                reads: 0,
                writes: 0,
                flushes: 0,
            },
        }
    }

    /// The record to append for the boot-counter increment:
    /// sequence and boot counter advance by one, note kept.
    pub fn boot_record(&self) -> Record {
        Record {
            seq: self.record.seq + 1,
            boot_count: self.record.boot_count + 1,
            ..self.record
        }
    }

    /// The record to append for `write note`, or `None` for
    /// an invalid note (nothing is appended then).
    pub fn note_record(&self, note: &[u8]) -> Option<Record> {
        if !note_is_valid(note) {
            return None;
        }
        let mut record = Record {
            seq: self.record.seq + 1,
            boot_count: self.record.boot_count,
            note_len: note.len(),
            note: [0; NOTE_MAX_BYTES],
        };
        record.note[..note.len()].copy_from_slice(note);
        Some(record)
    }

    /// Commit an appended record after the device write and
    /// flush both succeeded: it becomes last-good and the
    /// append cursor advances (wrapping over the oldest).
    pub fn commit_append(&mut self, record: Record) {
        self.record = record;
        self.next_slot = (self.next_slot + 1) % SLOT_COUNT;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(seq: u64, boot: u64, note: &[u8]) -> Record {
        let mut out = Record {
            seq,
            boot_count: boot,
            note_len: note.len(),
            note: [0; NOTE_MAX_BYTES],
        };
        out.note[..note.len()].copy_from_slice(note);
        out
    }

    #[test]
    fn crc32_known_vector() {
        // binascii.crc32(b"123456789") == 0xcbf43926.
        assert_eq!(crc32_update(0, b"123456789"), 0xcbf4_3926);
        assert_eq!(crc32_update(0, b""), 0);
    }

    #[test]
    fn record_round_trip_and_corruption_rejection() {
        let sector = encode_record(&record(3, 2, b"hello-zyros"));
        let (class, decoded) = decode_sector(&sector);
        assert_eq!(class, SlotClass::Valid);
        assert_eq!(decoded, Some(record(3, 2, b"hello-zyros")));
        // One flipped byte anywhere is corruption, including
        // the padding and the CRC field itself.
        for offset in [0, 8, 12, 16, 24, 32, 40, 95, 96, 100, 511] {
            let mut torn = sector;
            torn[offset] ^= 0x01;
            assert_eq!(decode_sector(&torn).0, SlotClass::Corrupt, "{offset}");
        }
        // A torn (half-written) sector is corrupt, not valid.
        let mut torn = [0u8; SECTOR_BYTES];
        torn[..200].copy_from_slice(&sector[..200]);
        torn[200..].fill(0xa5);
        assert_eq!(decode_sector(&torn).0, SlotClass::Corrupt);
        assert_eq!(decode_sector(&[0u8; SECTOR_BYTES]).0, SlotClass::Empty);
    }

    #[test]
    fn scan_picks_last_good_over_torn_newest() {
        let mut slots = [[0u8; SECTOR_BYTES]; SLOT_COUNT];
        slots[0] = encode_record(&record(1, 1, b""));
        slots[1] = encode_record(&record(2, 1, b"hello-zyros"));
        slots[2] = encode_record(&record(3, 2, b"hello-zyros"));
        slots[2][40] ^= 0xff; // torn boot append
        let scan = scan_slots(&slots);
        assert_eq!(scan.valid_slots, 2);
        assert_eq!(scan.corrupt_slots, 1);
        assert_eq!(scan.empty_slots, 13);
        let (slot, best) = scan.best.expect("last-good");
        assert_eq!(slot, 1);
        assert_eq!(best.seq, 2);
        assert_eq!(best.note_bytes(), b"hello-zyros");
        // Mount overwrites the torn slot first.
        let state = StoreState::mount(&scan);
        assert_eq!(state.next_slot, 2);
        assert!(state.note_at_boot);
        assert_eq!(state.boot_record().seq, 3);
        assert_eq!(state.boot_record().boot_count, 2);
    }

    #[test]
    fn ramdisk_append_wrap_and_reboot() {
        let mut disk = RamDisk::new();
        // Three boots, each appending boot + note records,
        // remounting from the ramdisk sectors every time.
        for boot in 1..=3u64 {
            let scan = scan_slots(&disk.sectors);
            let mut state = StoreState::mount(&scan);
            assert_eq!(state.record.boot_count, boot - 1);
            assert_eq!(state.note_at_boot, boot > 1);
            let boot_record = state.boot_record();
            assert!(disk.write_sector(state.next_slot as u64, &encode_record(&boot_record)));
            assert!(disk.flush());
            state.commit_append(boot_record);
            let note = state.note_record(b"hello-zyros").expect("note");
            assert!(disk.write_sector(state.next_slot as u64, &encode_record(&note)));
            assert!(disk.flush());
            state.commit_append(note);
            assert_eq!(state.record.seq, boot * 2);
            assert_eq!(state.record.boot_count, boot);
        }
        assert_eq!((disk.writes, disk.flushes), (6, 6));
        // Wrap: append past the slot count; last-good is
        // still the highest sequence and never overwritten
        // while it is the newest.
        let scan = scan_slots(&disk.sectors);
        let mut state = StoreState::mount(&scan);
        for _ in 0..20 {
            let next = state.note_record(b"wrap").expect("note");
            assert!(disk.write_sector(state.next_slot as u64, &encode_record(&next)));
            state.commit_append(next);
        }
        let scan = scan_slots(&disk.sectors);
        let (_, best) = scan.best.expect("wrapped last-good");
        assert_eq!(best.seq, 26);
        assert_eq!(best.note_bytes(), b"wrap");
        assert_eq!(scan.valid_slots, SLOT_COUNT as u64);
    }

    #[test]
    fn note_validation_and_queue_bounds() {
        assert!(note_is_valid(b"hello-zyros"));
        assert!(note_is_valid(&[b'x'; NOTE_MAX_BYTES]));
        assert!(!note_is_valid(b""));
        assert!(!note_is_valid(&[b'x'; NOTE_MAX_BYTES + 1]));
        assert!(!note_is_valid(b"bad\tnote"));
        assert!(!note_is_valid(&[0x7f]));
        let mut queue = RequestQueue::new();
        for sector in 0..QUEUE_DEPTH as u64 {
            assert!(queue.submit(BlockRequest {
                op: BlockOp::Read,
                sector,
            }));
        }
        assert!(!queue.submit(BlockRequest {
            op: BlockOp::Flush,
            sector: 0,
        }));
        assert_eq!(queue.refused(), 1);
        for sector in 0..QUEUE_DEPTH as u64 {
            assert_eq!(
                queue.complete(),
                Some(BlockRequest {
                    op: BlockOp::Read,
                    sector,
                })
            );
        }
        assert!(queue.is_empty());
        assert_eq!(queue.complete(), None);
        assert_eq!((queue.submitted(), queue.completed()), (4, 4));
        assert_eq!(DMA_FRAMES, 5);
    }
}
