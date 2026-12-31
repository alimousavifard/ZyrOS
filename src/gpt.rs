// SPDX-License-Identifier: MIT OR Apache-2.0
//! STO-02 (ADR-135): bounded, read-only GPT partition
//! discovery model.
//!
//! Pure, allocation-free and standalone via
//! `rustc --test src/gpt.rs`, like the PCI inventory and
//! PS/2 models. The guest adapter owns block reads; this
//! core decides whether a disk carries a protective MBR,
//! whether the GPT header and partition-entry array are
//! intact, and which partitions may be reported. It never
//! authorises a write: a valid GPT, and equally a
//! protective MBR whose GPT does not validate, means the
//! disk must not be used as the raw named-object store.
//!
//! Bounds are deliberate: at most 128 entries, at most
//! 16 KiB of entry array (32 sectors), entry sizes
//! 128..=512. Larger tables are classed refusals, not
//! partial reads.

/// Logical sector size this model parses (virtio-blk).
pub const SECTOR_BYTES: usize = 512;
/// Maximum partition entries examined.
pub const MAX_ENTRIES: u32 = 128;
/// Maximum partition-entry array size in bytes.
pub const MAX_ENTRY_ARRAY_BYTES: u64 = 16 * 1024;
/// Partitions carried in the bounded report.
pub const MAX_REPORTED: usize = 4;

const HEADER_SIGNATURE: &[u8; 8] = b"EFI PART";
const HEADER_REVISION: u32 = 0x0001_0000;
const HEADER_MIN_BYTES: u32 = 92;
/// EFI System Partition type GUID, stored little-endian.
const ESP_GUID: [u8; 16] = [
    0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9, 0x3b,
];
/// Linux filesystem data type GUID, stored little-endian.
const LINUX_DATA_GUID: [u8; 16] = [
    0xaf, 0x3d, 0xc6, 0x0f, 0x83, 0x84, 0x72, 0x47, 0x8e, 0x79, 0x3d, 0x69, 0xd8, 0x47, 0x7d, 0xe4,
];
/// Microsoft basic data type GUID, stored little-endian.
const MS_BASIC_DATA_GUID: [u8; 16] = [
    0xa2, 0xa0, 0xd0, 0xeb, 0xe5, 0xb9, 0x33, 0x44, 0x87, 0xc0, 0x68, 0xb6, 0xb7, 0x26, 0x99, 0xc7,
];
/// Microsoft Reserved type GUID (STO-06), stored
/// little-endian. Recognised non-target: counted in
/// the install identity, never a format candidate and
/// never a blocker.
const MS_RESERVED_GUID: [u8; 16] = [
    0x16, 0xe3, 0xc9, 0xe3, 0x5c, 0x0b, 0xb8, 0x4d, 0x81, 0x7d, 0xf9, 0x2d, 0xf0, 0x02, 0x15, 0xae,
];
/// BIOS boot type GUID (STO-06), stored little-endian.
/// Same recognised non-target treatment as MSR.
const BIOS_BOOT_GUID: [u8; 16] = [
    0x48, 0x61, 0x68, 0x21, 0x49, 0x64, 0x6e, 0x6f, 0x74, 0x4e, 0x65, 0x65, 0x64, 0x45, 0x46, 0x49,
];

/// CRC-32 (IEEE 802.3, reflected), GPT's checksum.
pub fn crc32(bytes: &[u8]) -> u32 {
    crc32_update(0, bytes)
}

/// Continuing CRC-32 so the guest can stream the entry
/// array one sector at a time without buffering it.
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

/// Classed rejection reasons; every one is fail-closed
/// for store writes when a protective MBR is present.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GptError {
    // Host-model surface: the guest checks the
    // protective MBR before calling the parser.
    #[allow(dead_code)]
    ProtectiveMbr,
    HeaderSignature,
    HeaderRevision,
    HeaderSize,
    HeaderCrc,
    HeaderLba,
    DiskGuid,
    UsableRange,
    EntryArrayBounds,
    EntryCount,
    EntrySize,
    EntriesCrc,
    EntryRange,
    EntryOverlap,
    Truncated,
    /// STO-10: backup header disagrees with the
    /// readable primary fields (alternate LBA or disk
    /// GUID), so the backup cannot be trusted as this
    /// disk's other copy.
    BackupMismatch,
}

impl GptError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ProtectiveMbr => "protective-mbr",
            Self::HeaderSignature => "header-signature",
            Self::HeaderRevision => "header-revision",
            Self::HeaderSize => "header-size",
            Self::HeaderCrc => "header-crc",
            Self::HeaderLba => "header-lba",
            Self::DiskGuid => "disk-guid",
            Self::UsableRange => "usable-range",
            Self::EntryArrayBounds => "entry-array-bounds",
            Self::EntryCount => "entry-count",
            Self::EntrySize => "entry-size",
            Self::EntriesCrc => "entries-crc",
            Self::EntryRange => "entry-range",
            Self::EntryOverlap => "entry-overlap",
            Self::Truncated => "truncated",
            Self::BackupMismatch => "backup-mismatch",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartitionClass {
    Esp,
    Data,
    /// STO-06: recognised non-target (MSR, BIOS boot).
    Reserved,
    Other,
}

impl PartitionClass {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Esp => "esp",
            Self::Data => "data",
            Self::Reserved => "reserved",
            Self::Other => "other",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Partition {
    /// Zero-based entry index in the GPT array.
    pub index: u16,
    pub class: PartitionClass,
    pub first_lba: u64,
    pub last_lba: u64,
    /// Raw stored type GUID (STO-05 identity input).
    pub type_guid: [u8; 16],
    /// Raw stored unique partition GUID (STO-05).
    pub unique_guid: [u8; 16],
}

/// Bounded discovery result: total used partitions plus
/// the first few, in entry order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gpt {
    /// Raw stored disk GUID from the header (STO-05).
    pub disk_guid: [u8; 16],
    pub count: u16,
    /// First ESP in entry order, wherever it sits
    /// (STO-06): ESP inspection must not depend on the
    /// bounded four-partition report.
    pub esp: Option<Partition>,
    pub reported: [Option<Partition>; MAX_REPORTED],
    pub reported_len: usize,
}

impl Gpt {
    pub const EMPTY: Self = Self {
        disk_guid: [0; 16],
        count: 0,
        esp: None,
        reported: [None; MAX_REPORTED],
        reported_len: 0,
    };
}

/// Validated GPT header facts the adapter needs to read
/// the entry array.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub disk_guid: [u8; 16],
    /// STO-10: this header's own LBA (1 primary,
    /// capacity-1 backup) and the alternate header LBA.
    pub my_lba: u64,
    pub alternate_lba: u64,
    pub entries_lba: u64,
    pub entry_count: u32,
    pub entry_size: u32,
    pub entries_crc: u32,
    pub first_usable_lba: u64,
    pub last_usable_lba: u64,
}

impl Header {
    /// Sectors the entry array occupies (0 when the
    /// header declares no entries).
    pub const fn entry_array_sectors(&self) -> u64 {
        let bytes = self.entry_count as u64 * self.entry_size as u64;
        bytes.div_ceil(SECTOR_BYTES as u64)
    }

    pub const fn entry_array_bytes(&self) -> u64 {
        self.entry_count as u64 * self.entry_size as u64
    }
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    let mut value = 0u64;
    for index in 0..8 {
        value |= u64::from(bytes[offset + index]) << (index * 8);
    }
    value
}

/// Whether sector 0 is a protective MBR: boot signature
/// present and at least one partition entry of type
/// 0xEE. Hybrid MBRs also match, deliberately: any 0xEE
/// entry means GPT structures may exist and raw store
/// writes could destroy them.
pub fn protective_mbr(sector: &[u8; SECTOR_BYTES]) -> bool {
    if sector[510] != 0x55 || sector[511] != 0xaa {
        return false;
    }
    (0..4).any(|entry| sector[446 + entry * 16 + 4] == 0xee)
}

/// Validate the primary GPT header at LBA 1 against
/// the disk capacity. The protective MBR must already
/// have been confirmed by the caller (or is re-checked
/// here when `mbr` is supplied through `parse`).
pub fn parse_header(
    sector: &[u8; SECTOR_BYTES],
    capacity_sectors: u64,
) -> Result<Header, GptError> {
    parse_header_at(sector, capacity_sectors, false)
}

/// STO-10 (ADR-143): validate the backup GPT header at
/// the last LBA. Same bounded checks as the primary,
/// mirrored: `my_lba` must be the last sector,
/// `alternate_lba` must point back at LBA 1, and the
/// entry array must sit after the last usable LBA and
/// end at or before the backup header, never inside
/// the usable range a partition could claim.
pub fn parse_backup_header(
    sector: &[u8; SECTOR_BYTES],
    capacity_sectors: u64,
) -> Result<Header, GptError> {
    parse_header_at(sector, capacity_sectors, true)
}

/// STO-10: cross-check a validated backup header
/// against whatever primary fields are still readable.
/// A primary sector without the GPT signature carries
/// no usable claim and is skipped; a signed primary
/// whose alternate-LBA or disk GUID disagrees with the
/// backup means the two copies describe different
/// disks/layouts, so recovery refuses instead of
/// guessing which copy is current.
pub fn backup_consistent(
    primary: &[u8; SECTOR_BYTES],
    backup: &Header,
    capacity_sectors: u64,
) -> Result<(), GptError> {
    if &primary[0..8] != HEADER_SIGNATURE {
        return Ok(());
    }
    let my_lba = read_u64(primary, 24);
    let alternate_lba = read_u64(primary, 32);
    if (my_lba != 0 && my_lba != 1)
        || (alternate_lba != 0 && alternate_lba != capacity_sectors.saturating_sub(1))
        || (primary[56..72] != [0; 16] && primary[56..72] != backup.disk_guid)
    {
        return Err(GptError::BackupMismatch);
    }
    Ok(())
}

/// STO-17 (ADR-150): reconstruct the primary header
/// sector from a validated backup header. The entry
/// array is copied verbatim to LBA 2 by the caller, so
/// the entries CRC carries over unchanged; only
/// `my_lba`, `alternate_lba` and `entries_lba` move and
/// the header CRC is recomputed over a 92-byte header
/// with the rest of the sector zeroed. Refuses (`None`)
/// when the backup facts cannot describe a primary:
/// the backup must sit at the last LBA pointing back
/// at LBA 1, and the usable range must start after the
/// reconstructed primary array, so repair can never
/// overwrite a partition the backup layout claims.
pub fn primary_header_sector(backup: &Header, capacity_sectors: u64) -> Option<[u8; SECTOR_BYTES]> {
    if capacity_sectors < 3
        || backup.my_lba != capacity_sectors - 1
        || backup.alternate_lba != 1
        || backup.first_usable_lba < 2 + backup.entry_array_sectors()
        || backup.last_usable_lba >= capacity_sectors - 1
        || backup.disk_guid == [0; 16]
    {
        return None;
    }
    let mut sector = [0u8; SECTOR_BYTES];
    sector[0..8].copy_from_slice(HEADER_SIGNATURE);
    sector[8..12].copy_from_slice(&HEADER_REVISION.to_le_bytes());
    sector[12..16].copy_from_slice(&HEADER_MIN_BYTES.to_le_bytes());
    sector[24..32].copy_from_slice(&1u64.to_le_bytes());
    sector[32..40].copy_from_slice(&(capacity_sectors - 1).to_le_bytes());
    sector[40..48].copy_from_slice(&backup.first_usable_lba.to_le_bytes());
    sector[48..56].copy_from_slice(&backup.last_usable_lba.to_le_bytes());
    sector[56..72].copy_from_slice(&backup.disk_guid);
    sector[72..80].copy_from_slice(&2u64.to_le_bytes());
    sector[80..84].copy_from_slice(&backup.entry_count.to_le_bytes());
    sector[84..88].copy_from_slice(&backup.entry_size.to_le_bytes());
    sector[88..92].copy_from_slice(&backup.entries_crc.to_le_bytes());
    let crc = crc32(&sector[..HEADER_MIN_BYTES as usize]);
    sector[16..20].copy_from_slice(&crc.to_le_bytes());
    Some(sector)
}

fn parse_header_at(
    sector: &[u8; SECTOR_BYTES],
    capacity_sectors: u64,
    backup: bool,
) -> Result<Header, GptError> {
    if capacity_sectors < 3 {
        return Err(GptError::HeaderLba);
    }
    if &sector[0..8] != HEADER_SIGNATURE {
        return Err(GptError::HeaderSignature);
    }
    if read_u32(sector, 8) != HEADER_REVISION {
        return Err(GptError::HeaderRevision);
    }
    let header_size = read_u32(sector, 12);
    if !(HEADER_MIN_BYTES..=SECTOR_BYTES as u32).contains(&header_size) {
        return Err(GptError::HeaderSize);
    }
    let stored_crc = read_u32(sector, 16);
    let mut header = [0u8; SECTOR_BYTES];
    header.copy_from_slice(sector);
    header[16..20].copy_from_slice(&[0; 4]);
    if crc32(&header[..header_size as usize]) != stored_crc {
        return Err(GptError::HeaderCrc);
    }
    let my_lba = read_u64(sector, 24);
    let alternate_lba = read_u64(sector, 32);
    let lba_ok = if backup {
        my_lba == capacity_sectors - 1 && alternate_lba == 1
    } else {
        my_lba == 1 && alternate_lba < capacity_sectors && alternate_lba > my_lba
    };
    if !lba_ok {
        return Err(GptError::HeaderLba);
    }
    let first_usable_lba = read_u64(sector, 40);
    let last_usable_lba = read_u64(sector, 48);
    if first_usable_lba < 2
        || first_usable_lba > last_usable_lba
        || last_usable_lba >= capacity_sectors
    {
        return Err(GptError::UsableRange);
    }
    if sector[56..72] == [0; 16] {
        // STO-05: target identity needs a real disk GUID.
        return Err(GptError::DiskGuid);
    }
    let entries_lba = read_u64(sector, 72);
    let entry_count = read_u32(sector, 80);
    let entry_size = read_u32(sector, 84);
    let entries_crc = read_u32(sector, 88);
    if entry_count > MAX_ENTRIES {
        return Err(GptError::EntryCount);
    }
    if entry_count > 0 && (!(128..=512).contains(&entry_size) || !entry_size.is_multiple_of(8)) {
        return Err(GptError::EntrySize);
    }
    let array_bytes = u64::from(entry_count) * u64::from(entry_size);
    if array_bytes > MAX_ENTRY_ARRAY_BYTES {
        return Err(GptError::EntryArrayBounds);
    }
    if entry_count > 0 {
        let array_sectors = array_bytes.div_ceil(SECTOR_BYTES as u64);
        let end = entries_lba.checked_add(array_sectors);
        let bounds_ok = if backup {
            // Backup array: after the usable range, ending
            // at or before the backup header itself.
            entries_lba > last_usable_lba && end.is_some_and(|end| end <= my_lba)
        } else {
            entries_lba >= 2 && end.is_some_and(|end| end <= capacity_sectors)
        };
        if !bounds_ok {
            return Err(GptError::EntryArrayBounds);
        }
    }
    Ok(Header {
        disk_guid: sector[56..72].try_into().unwrap_or([0; 16]),
        my_lba,
        alternate_lba,
        entries_lba,
        entry_count,
        entry_size,
        entries_crc,
        first_usable_lba,
        last_usable_lba,
    })
}

/// Streaming entry-array validator: feed sectors in
/// order, then `finish`. Keeps only ranges of used
/// entries (for the overlap check) and the bounded
/// report, so the guest needs no 16 KiB buffer.
pub struct EntriesValidator {
    header: Header,
    capacity_sectors: u64,
    crc: u32,
    fed_bytes: u64,
    ranges: [(u64, u64); MAX_ENTRIES as usize],
    result: Gpt,
    error: Option<GptError>,
}

impl EntriesValidator {
    pub fn new(header: Header, capacity_sectors: u64) -> Self {
        Self {
            header,
            capacity_sectors,
            crc: 0,
            fed_bytes: 0,
            ranges: [(0, 0); MAX_ENTRIES as usize],
            result: Gpt {
                disk_guid: header.disk_guid,
                ..Gpt::EMPTY
            },
            error: None,
        }
    }

    /// Feed the next chunk of the entry array. Chunks
    /// may be whole sectors; only the declared array
    /// bytes are consumed, padding in the final sector
    /// is ignored. Entries are validated as they
    /// complete, so a chunk boundary inside an entry is
    /// handled by the caller feeding sector-aligned data
    /// with entry sizes dividing the sector or spanning
    /// it: this validator requires chunks to contain
    /// whole entries, which sector feeds guarantee when
    /// `entry_size` divides 512 or is a multiple of it
    /// within the 128..=512 bound.
    pub fn feed(&mut self, chunk: &[u8]) {
        self.feed_observed(chunk, &mut |_| {});
    }

    /// STO-06: like `feed`, but every validated used
    /// entry is handed to `observe` in entry order as it
    /// completes, so callers can stream all 128 entries
    /// into a bounded accumulator instead of storing
    /// them. Entries are only observed after range and
    /// overlap validation; a later CRC failure still
    /// invalidates the whole table via `finish`.
    pub fn feed_observed<F: FnMut(Partition)>(&mut self, chunk: &[u8], observe: &mut F) {
        if self.error.is_some() {
            return;
        }
        let total = self.header.entry_array_bytes();
        let remaining = total.saturating_sub(self.fed_bytes);
        let take = remaining.min(chunk.len() as u64) as usize;
        let bytes = &chunk[..take];
        self.crc = crc32_update(self.crc, bytes);
        let entry_size = self.header.entry_size as usize;
        if entry_size == 0 {
            self.fed_bytes += take as u64;
            return;
        }
        let first_index = (self.fed_bytes / entry_size as u64) as usize;
        if !self.fed_bytes.is_multiple_of(entry_size as u64) || !take.is_multiple_of(entry_size) {
            // Misaligned feed: cannot validate entries
            // soundly, refuse rather than guess.
            if self.fed_bytes + take as u64 >= total && !take.is_multiple_of(entry_size) {
                self.error = Some(GptError::Truncated);
            }
            self.fed_bytes += take as u64;
            return;
        }
        for (offset, entry) in bytes.chunks_exact(entry_size).enumerate() {
            if let Some(partition) = self.observe_entry(first_index + offset, entry) {
                observe(partition);
            }
            if self.error.is_some() {
                break;
            }
        }
        self.fed_bytes += take as u64;
    }

    fn observe_entry(&mut self, index: usize, entry: &[u8]) -> Option<Partition> {
        let type_guid: [u8; 16] = entry[0..16].try_into().unwrap_or([0; 16]);
        if type_guid == [0; 16] {
            return None;
        }
        let unique_guid: [u8; 16] = entry[16..32].try_into().unwrap_or([0; 16]);
        let first_lba = read_u64(entry, 32);
        let last_lba = read_u64(entry, 40);
        if unique_guid == [0; 16]
            || first_lba > last_lba
            || first_lba < self.header.first_usable_lba
            || last_lba > self.header.last_usable_lba
            || last_lba >= self.capacity_sectors
        {
            self.error = Some(GptError::EntryRange);
            return None;
        }
        for &(other_first, other_last) in &self.ranges[..self.result.count as usize] {
            if first_lba <= other_last && other_first <= last_lba {
                self.error = Some(GptError::EntryOverlap);
                return None;
            }
        }
        let slot = self.result.count as usize;
        self.ranges[slot] = (first_lba, last_lba);
        self.result.count += 1;
        let class = if type_guid == ESP_GUID {
            PartitionClass::Esp
        } else if type_guid == LINUX_DATA_GUID || type_guid == MS_BASIC_DATA_GUID {
            PartitionClass::Data
        } else if type_guid == MS_RESERVED_GUID || type_guid == BIOS_BOOT_GUID {
            PartitionClass::Reserved
        } else {
            PartitionClass::Other
        };
        let partition = Partition {
            index: index as u16,
            class,
            first_lba,
            last_lba,
            type_guid,
            unique_guid,
        };
        if class == PartitionClass::Esp && self.result.esp.is_none() {
            self.result.esp = Some(partition);
        }
        if self.result.reported_len < MAX_REPORTED {
            let at = self.result.reported_len;
            self.result.reported[at] = Some(partition);
            self.result.reported_len += 1;
        }
        Some(partition)
    }

    pub fn finish(self) -> Result<Gpt, GptError> {
        if let Some(error) = self.error {
            return Err(error);
        }
        if self.fed_bytes < self.header.entry_array_bytes() {
            return Err(GptError::Truncated);
        }
        if self.crc != self.header.entries_crc {
            return Err(GptError::EntriesCrc);
        }
        Ok(self.result)
    }
}

/// Validate a fully buffered entry array (host tests and
/// any caller that already holds the bytes).
// Host-model surface; the guest streams sectors instead.
#[allow(dead_code)]
pub fn parse_entries(
    header: Header,
    entries: &[u8],
    capacity_sectors: u64,
) -> Result<Gpt, GptError> {
    if (entries.len() as u64) < header.entry_array_bytes() {
        return Err(GptError::Truncated);
    }
    let mut validator = EntriesValidator::new(header, capacity_sectors);
    validator.feed(entries);
    validator.finish()
}

/// Whole-table convenience parse for host tests.
// Host-model surface; the guest parses in stages.
#[allow(dead_code)]
pub fn parse(
    mbr: &[u8; SECTOR_BYTES],
    header_sector: &[u8; SECTOR_BYTES],
    entries: &[u8],
    capacity_sectors: u64,
) -> Result<Gpt, GptError> {
    if !protective_mbr(mbr) {
        return Err(GptError::ProtectiveMbr);
    }
    let header = parse_header(header_sector, capacity_sectors)?;
    parse_entries(header, entries, capacity_sectors)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPACITY: u64 = 32768;

    fn protective() -> [u8; SECTOR_BYTES] {
        let mut mbr = [0u8; SECTOR_BYTES];
        mbr[446 + 4] = 0xee;
        mbr[446 + 8..446 + 12].copy_from_slice(&1u32.to_le_bytes());
        mbr[446 + 12..446 + 16].copy_from_slice(&u32::MAX.to_le_bytes());
        mbr[510] = 0x55;
        mbr[511] = 0xaa;
        mbr
    }

    fn entry(type_guid: [u8; 16], first: u64, last: u64, unique: u8) -> [u8; 128] {
        let mut entry = [0u8; 128];
        entry[0..16].copy_from_slice(&type_guid);
        entry[16] = unique;
        entry[32..40].copy_from_slice(&first.to_le_bytes());
        entry[40..48].copy_from_slice(&last.to_le_bytes());
        entry
    }

    fn table(entries: &[[u8; 128]]) -> ([u8; SECTOR_BYTES], Vec<u8>) {
        let mut array = vec![0u8; 128 * 128];
        for (index, entry) in entries.iter().enumerate() {
            array[index * 128..(index + 1) * 128].copy_from_slice(entry);
        }
        let mut header = [0u8; SECTOR_BYTES];
        header[0..8].copy_from_slice(HEADER_SIGNATURE);
        header[8..12].copy_from_slice(&HEADER_REVISION.to_le_bytes());
        header[12..16].copy_from_slice(&92u32.to_le_bytes());
        header[24..32].copy_from_slice(&1u64.to_le_bytes());
        header[32..40].copy_from_slice(&(CAPACITY - 1).to_le_bytes());
        header[40..48].copy_from_slice(&2048u64.to_le_bytes());
        header[48..56].copy_from_slice(&(CAPACITY - 34).to_le_bytes());
        header[56] = 0x5a;
        header[72..80].copy_from_slice(&2u64.to_le_bytes());
        header[80..84].copy_from_slice(&128u32.to_le_bytes());
        header[84..88].copy_from_slice(&128u32.to_le_bytes());
        header[88..92].copy_from_slice(&crc32(&array).to_le_bytes());
        let crc = crc32(&header[..92]);
        header[16..20].copy_from_slice(&crc.to_le_bytes());
        (header, array)
    }

    fn fix_header_crc(header: &mut [u8; SECTOR_BYTES]) {
        header[16..20].copy_from_slice(&[0; 4]);
        let crc = crc32(&header[..92]);
        header[16..20].copy_from_slice(&crc.to_le_bytes());
    }

    #[test]
    fn valid_esp_and_data_partitions() {
        let (header, array) = table(&[
            entry(ESP_GUID, 2048, 18431, 1),
            entry(LINUX_DATA_GUID, 18432, 30719, 2),
        ]);
        let gpt = parse(&protective(), &header, &array, CAPACITY).unwrap();
        assert_eq!(gpt.count, 2);
        assert_eq!(gpt.reported_len, 2);
        assert_eq!(gpt.reported[0].unwrap().class, PartitionClass::Esp);
        assert_eq!(gpt.reported[0].unwrap().first_lba, 2048);
        assert_eq!(gpt.reported[1].unwrap().class, PartitionClass::Data);
        assert_eq!(gpt.reported[1].unwrap().last_lba, 30719);
    }

    #[test]
    fn zero_used_entries_is_valid() {
        let (header, array) = table(&[]);
        let gpt = parse(&protective(), &header, &array, CAPACITY).unwrap();
        assert_eq!(gpt.count, 0);
    }

    #[test]
    fn missing_protective_mbr_rejected() {
        let (header, array) = table(&[entry(ESP_GUID, 2048, 18431, 1)]);
        assert_eq!(
            parse(&[0; SECTOR_BYTES], &header, &array, CAPACITY),
            Err(GptError::ProtectiveMbr)
        );
        let mut mbr = protective();
        mbr[446 + 4] = 0x83;
        assert!(!protective_mbr(&mbr));
    }

    #[test]
    fn bad_header_crc_and_signature_rejected() {
        let (mut header, array) = table(&[entry(ESP_GUID, 2048, 18431, 1)]);
        header[40] ^= 1;
        assert_eq!(
            parse(&protective(), &header, &array, CAPACITY),
            Err(GptError::HeaderCrc)
        );
        let (mut header, array) = table(&[]);
        header[0] = b'X';
        fix_header_crc(&mut header);
        assert_eq!(
            parse(&protective(), &header, &array, CAPACITY),
            Err(GptError::HeaderSignature)
        );
    }

    #[test]
    fn bad_entries_crc_rejected() {
        let (header, mut array) = table(&[entry(ESP_GUID, 2048, 18431, 1)]);
        array[100] ^= 1;
        assert_eq!(
            parse(&protective(), &header, &array, CAPACITY),
            Err(GptError::EntriesCrc)
        );
    }

    #[test]
    fn truncated_array_rejected() {
        let (header, array) = table(&[entry(ESP_GUID, 2048, 18431, 1)]);
        assert_eq!(
            parse(&protective(), &header, &array[..512], CAPACITY),
            Err(GptError::Truncated)
        );
    }

    #[test]
    fn overlapping_partitions_rejected() {
        let (header, array) = table(&[
            entry(ESP_GUID, 2048, 18431, 1),
            entry(LINUX_DATA_GUID, 18431, 30719, 2),
        ]);
        assert_eq!(
            parse(&protective(), &header, &array, CAPACITY),
            Err(GptError::EntryOverlap)
        );
    }

    #[test]
    fn out_of_capacity_and_inverted_ranges_rejected() {
        let (header, array) = table(&[entry(ESP_GUID, 2048, CAPACITY, 1)]);
        assert_eq!(
            parse(&protective(), &header, &array, CAPACITY),
            Err(GptError::EntryRange)
        );
        let (header, array) = table(&[entry(ESP_GUID, 9000, 8000, 1)]);
        assert_eq!(
            parse(&protective(), &header, &array, CAPACITY),
            Err(GptError::EntryRange)
        );
        let (header, array) = table(&[entry(ESP_GUID, 100, 8000, 1)]);
        assert_eq!(
            parse(&protective(), &header, &array, CAPACITY),
            Err(GptError::EntryRange)
        );
    }

    #[test]
    fn excessive_entry_count_and_size_rejected() {
        let (mut header, array) = table(&[]);
        header[80..84].copy_from_slice(&129u32.to_le_bytes());
        fix_header_crc(&mut header);
        assert_eq!(
            parse(&protective(), &header, &array, CAPACITY),
            Err(GptError::EntryCount)
        );
        let (mut header, array) = table(&[]);
        header[84..88].copy_from_slice(&64u32.to_le_bytes());
        fix_header_crc(&mut header);
        assert_eq!(
            parse(&protective(), &header, &array, CAPACITY),
            Err(GptError::EntrySize)
        );
    }

    #[test]
    fn reserved_classes_and_late_esp_stream() {
        // STO-06: ESP beyond the four-partition report is
        // still found, reserved GUIDs classify as such,
        // and every used entry streams to the observer.
        let entries = [
            entry(MS_RESERVED_GUID, 2048, 4095, 1),
            entry(BIOS_BOOT_GUID, 4096, 6143, 2),
            entry(MS_RESERVED_GUID, 6144, 8191, 3),
            entry(BIOS_BOOT_GUID, 8192, 10239, 4),
            entry(ESP_GUID, 10240, 18431, 5),
            entry(LINUX_DATA_GUID, 18432, 30719, 6),
        ];
        let (header_sector, array) = table(&entries);
        let header = parse_header(&header_sector, CAPACITY).unwrap();
        let mut validator = EntriesValidator::new(header, CAPACITY);
        let mut seen = [None; 8];
        let mut seen_len = 0usize;
        for sector in array.chunks_exact(SECTOR_BYTES) {
            validator.feed_observed(sector, &mut |partition| {
                seen[seen_len] = Some(partition);
                seen_len += 1;
            });
        }
        let gpt = validator.finish().unwrap();
        assert_eq!(gpt.count, 6);
        assert_eq!(gpt.reported_len, MAX_REPORTED);
        assert_eq!(seen_len, 6);
        assert_eq!(seen[0].unwrap().class, PartitionClass::Reserved);
        assert_eq!(seen[1].unwrap().class, PartitionClass::Reserved);
        assert_eq!(gpt.esp.unwrap().index, 4);
        assert_eq!(seen[5].unwrap().class, PartitionClass::Data);
    }

    #[test]
    fn streaming_sector_feeds_match_buffered_parse() {
        let (header_sector, array) = table(&[
            entry(ESP_GUID, 2048, 18431, 1),
            entry(MS_BASIC_DATA_GUID, 18432, 30719, 2),
        ]);
        let header = parse_header(&header_sector, CAPACITY).unwrap();
        assert_eq!(header.entry_array_sectors(), 32);
        let mut validator = EntriesValidator::new(header, CAPACITY);
        for sector in array.chunks_exact(SECTOR_BYTES) {
            validator.feed(sector);
        }
        let gpt = validator.finish().unwrap();
        assert_eq!(gpt.count, 2);
        assert_eq!(gpt.reported[1].unwrap().class, PartitionClass::Data);
    }
    fn backup_table(entries: &[[u8; 128]]) -> ([u8; SECTOR_BYTES], Vec<u8>) {
        // Mirror layout: array in the 32 sectors before
        // the backup header at the last LBA.
        let (mut header, array) = table(entries);
        header[24..32].copy_from_slice(&(CAPACITY - 1).to_le_bytes());
        header[32..40].copy_from_slice(&1u64.to_le_bytes());
        header[72..80].copy_from_slice(&(CAPACITY - 33).to_le_bytes());
        fix_header_crc(&mut header);
        (header, array)
    }

    #[test]
    fn backup_header_and_entries_validate() {
        let (header, array) = backup_table(&[
            entry(ESP_GUID, 2048, 18431, 1),
            entry(LINUX_DATA_GUID, 18432, 30719, 2),
        ]);
        let parsed = parse_backup_header(&header, CAPACITY).unwrap();
        assert_eq!(parsed.my_lba, CAPACITY - 1);
        assert_eq!(parsed.alternate_lba, 1);
        assert_eq!(parsed.entries_lba, CAPACITY - 33);
        let gpt = parse_entries(parsed, &array, CAPACITY).unwrap();
        assert_eq!(gpt.count, 2);
        assert_eq!(gpt.esp.unwrap().index, 0);
        // The same sector is not a primary header.
        assert_eq!(parse_header(&header, CAPACITY), Err(GptError::HeaderLba));
    }

    #[test]
    fn backup_header_rejections_are_classed() {
        let (mut header, _) = backup_table(&[entry(ESP_GUID, 2048, 18431, 1)]);
        header[40] ^= 1;
        assert_eq!(
            parse_backup_header(&header, CAPACITY),
            Err(GptError::HeaderCrc)
        );
        // Alternate must point back at the primary.
        let (mut header, _) = backup_table(&[]);
        header[32..40].copy_from_slice(&2u64.to_le_bytes());
        fix_header_crc(&mut header);
        assert_eq!(
            parse_backup_header(&header, CAPACITY),
            Err(GptError::HeaderLba)
        );
        // Entry array inside the usable range refuses.
        let (mut header, _) = backup_table(&[]);
        header[72..80].copy_from_slice(&2048u64.to_le_bytes());
        fix_header_crc(&mut header);
        assert_eq!(
            parse_backup_header(&header, CAPACITY),
            Err(GptError::EntryArrayBounds)
        );
        // Entry array running into the header refuses.
        let (mut header, _) = backup_table(&[]);
        header[72..80].copy_from_slice(&(CAPACITY - 16).to_le_bytes());
        fix_header_crc(&mut header);
        assert_eq!(
            parse_backup_header(&header, CAPACITY),
            Err(GptError::EntryArrayBounds)
        );
    }

    #[test]
    fn backup_consistency_cross_checks_primary() {
        let (primary, _) = table(&[entry(ESP_GUID, 2048, 18431, 1)]);
        let (backup_sector, _) = backup_table(&[entry(ESP_GUID, 2048, 18431, 1)]);
        let backup = parse_backup_header(&backup_sector, CAPACITY).unwrap();
        // Corrupt-CRC primary still cross-checks clean:
        // signature, alternate LBA and GUID agree.
        let mut corrupt = primary;
        corrupt[40] ^= 1;
        assert_eq!(backup_consistent(&corrupt, &backup, CAPACITY), Ok(()));
        // Unsigned primary carries no claim to check.
        assert_eq!(
            backup_consistent(&[0; SECTOR_BYTES], &backup, CAPACITY),
            Ok(())
        );
        // Foreign disk GUID in the primary refuses.
        let mut foreign = primary;
        foreign[56] ^= 0xff;
        assert_eq!(
            backup_consistent(&foreign, &backup, CAPACITY),
            Err(GptError::BackupMismatch)
        );
        // Alternate pointing elsewhere refuses.
        let mut elsewhere = primary;
        elsewhere[32..40].copy_from_slice(&999u64.to_le_bytes());
        assert_eq!(
            backup_consistent(&elsewhere, &backup, CAPACITY),
            Err(GptError::BackupMismatch)
        );
    }

    #[test]
    fn primary_header_reconstructed_from_backup() {
        // STO-17: the rebuilt primary validates with
        // the same parser and the verbatim entry array,
        // and reconstruction is idempotent.
        let (backup_sector, array) = backup_table(&[
            entry(ESP_GUID, 2048, 18431, 1),
            entry(LINUX_DATA_GUID, 18432, 30719, 2),
        ]);
        let backup = parse_backup_header(&backup_sector, CAPACITY).unwrap();
        let primary = primary_header_sector(&backup, CAPACITY).unwrap();
        let parsed = parse_header(&primary, CAPACITY).unwrap();
        assert_eq!(parsed.my_lba, 1);
        assert_eq!(parsed.alternate_lba, CAPACITY - 1);
        assert_eq!(parsed.entries_lba, 2);
        assert_eq!(parsed.disk_guid, backup.disk_guid);
        assert_eq!(parsed.entries_crc, backup.entries_crc);
        let gpt = parse_entries(parsed, &array, CAPACITY).unwrap();
        assert_eq!(gpt.count, 2);
        assert_eq!(primary_header_sector(&backup, CAPACITY), Some(primary));
        // A primary header is not a backup to rebuild from.
        assert_eq!(primary_header_sector(&parsed, CAPACITY), None);
        // Usable range starting inside the rebuilt
        // primary array refuses: repair must never
        // overwrite a claimed partition.
        let mut tight = backup;
        tight.first_usable_lba = 34;
        assert!(primary_header_sector(&tight, CAPACITY).is_some());
        tight.first_usable_lba = 33;
        assert_eq!(primary_header_sector(&tight, CAPACITY), None);
    }
}
