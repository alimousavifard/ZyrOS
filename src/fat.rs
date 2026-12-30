// SPDX-License-Identifier: MIT OR Apache-2.0
//! STO-03 (ADR-136): bounded, read-only FAT32 inspection
//! model for the EFI System Partition found by STO-02.
//!
//! Pure, allocation-free and standalone via
//! `rustc --test src/fat.rs`, like the GPT model. The
//! guest adapter owns block reads; this core validates a
//! FAT32 boot sector (BPB) against the partition size,
//! derives the FAT/data regions with checked arithmetic,
//! classifies FAT chain steps, and scans root-directory
//! sectors into a bounded report. It never authorises a
//! write and never decodes long file names (LFN entries
//! are counted, not interpreted).

/// Logical sector size this model parses (virtio-blk).
pub const SECTOR_BYTES: usize = 512;
/// Entries carried in the bounded root report.
pub const MAX_REPORTED: usize = 4;
/// Root cluster chain bound for one inspection.
pub const MAX_ROOT_CLUSTERS: usize = 64;
/// Largest cluster size inspected, in sectors (32 KiB).
pub const MAX_CLUSTER_SECTORS: u16 = 64;

const FAT32_EOC: u32 = 0x0fff_fff8;
const FAT32_BAD: u32 = 0x0fff_fff7;
const FAT32_MASK: u32 = 0x0fff_ffff;

/// Classed rejection reasons; every one leaves the disk
/// mounted `partitioned` with writes refused (STO-02).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FatError {
    Jump,
    Signature,
    SectorSize,
    ClusterSize,
    ReservedSectors,
    FatCount,
    RootEntryCount,
    TotalSectors,
    Media,
    FatSize,
    ExtFlags,
    FsVersion,
    RootCluster,
    FsInfoSector,
    BackupSector,
    Layout,
    FatCapacity,
    EntryCluster,
    ChainFree,
    ChainBad,
    ChainRange,
    ChainLoop,
    Truncated,
}

impl FatError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Jump => "jump",
            Self::Signature => "signature",
            Self::SectorSize => "sector-size",
            Self::ClusterSize => "cluster-size",
            Self::ReservedSectors => "reserved-sectors",
            Self::FatCount => "fat-count",
            Self::RootEntryCount => "root-entry-count",
            Self::TotalSectors => "total-sectors",
            Self::Media => "media",
            Self::FatSize => "fat-size",
            Self::ExtFlags => "ext-flags",
            Self::FsVersion => "fs-version",
            Self::RootCluster => "root-cluster",
            Self::FsInfoSector => "fsinfo-sector",
            Self::BackupSector => "backup-sector",
            Self::Layout => "layout",
            Self::FatCapacity => "fat-capacity",
            Self::EntryCluster => "entry-cluster",
            Self::ChainFree => "chain-free",
            Self::ChainBad => "chain-bad",
            Self::ChainRange => "chain-range",
            Self::ChainLoop => "chain-loop",
            Self::Truncated => "truncated",
        }
    }
}

/// Validated FAT32 geometry, all sector offsets relative
/// to the partition's first LBA.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fat32 {
    pub cluster_sectors: u16,
    pub fat_start: u64,
    pub fat_sectors: u64,
    pub data_start: u64,
    pub total_sectors: u64,
    pub cluster_count: u64,
    pub root_cluster: u32,
}

impl Fat32 {
    /// First sector of `cluster`, relative to the
    /// partition start. Caller validated the cluster.
    pub const fn cluster_sector(&self, cluster: u32) -> u64 {
        self.data_start + (cluster as u64 - 2) * self.cluster_sectors as u64
    }

    /// Sector (relative) and byte offset of the FAT entry
    /// for `cluster` in the active FAT.
    pub const fn fat_entry_location(&self, cluster: u32) -> (u64, usize) {
        let byte = cluster as u64 * 4;
        (
            self.fat_start + byte / SECTOR_BYTES as u64,
            (byte % SECTOR_BYTES as u64) as usize,
        )
    }

    pub const fn valid_cluster(&self, cluster: u32) -> bool {
        cluster >= 2 && (cluster as u64) < self.cluster_count + 2
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

/// Validate a FAT32 boot sector against the partition
/// size in sectors. The partition size comes from the
/// already-validated GPT entry (STO-02); a BPB claiming
/// more sectors than the partition holds is refused.
pub fn parse_bpb(sector: &[u8; SECTOR_BYTES], partition_sectors: u64) -> Result<Fat32, FatError> {
    if sector[0] != 0xeb && sector[0] != 0xe9 {
        return Err(FatError::Jump);
    }
    if sector[510] != 0x55 || sector[511] != 0xaa {
        return Err(FatError::Signature);
    }
    if read_u16(sector, 11) as usize != SECTOR_BYTES {
        return Err(FatError::SectorSize);
    }
    let cluster_sectors = u16::from(sector[13]);
    if cluster_sectors == 0
        || cluster_sectors > MAX_CLUSTER_SECTORS
        || !cluster_sectors.is_power_of_two()
    {
        return Err(FatError::ClusterSize);
    }
    let reserved = u64::from(read_u16(sector, 14));
    if reserved == 0 || reserved >= partition_sectors {
        return Err(FatError::ReservedSectors);
    }
    let fat_count = u64::from(sector[16]);
    if !(1..=4).contains(&fat_count) {
        return Err(FatError::FatCount);
    }
    if read_u16(sector, 17) != 0 {
        return Err(FatError::RootEntryCount);
    }
    let total16 = u64::from(read_u16(sector, 19));
    let total32 = u64::from(read_u32(sector, 32));
    let total_sectors = if total16 != 0 { total16 } else { total32 };
    if total_sectors == 0 || total_sectors > partition_sectors {
        return Err(FatError::TotalSectors);
    }
    let media = sector[21];
    if media != 0xf0 && media < 0xf8 {
        return Err(FatError::Media);
    }
    if read_u16(sector, 22) != 0 {
        return Err(FatError::FatSize);
    }
    let fat_sectors = u64::from(read_u32(sector, 36));
    if fat_sectors == 0 {
        return Err(FatError::FatSize);
    }
    // Extended flags: bit 7 disables FAT mirroring and
    // bits 0..3 name the active FAT. Anything else set
    // is not a layout this inspection understands.
    let ext_flags = read_u16(sector, 40);
    let active_fat = if ext_flags & 0x0080 != 0 {
        let active = u64::from(ext_flags & 0x000f);
        if active >= fat_count || ext_flags & !0x008f != 0 {
            return Err(FatError::ExtFlags);
        }
        active
    } else if ext_flags != 0 {
        return Err(FatError::ExtFlags);
    } else {
        0
    };
    if read_u16(sector, 42) != 0 {
        return Err(FatError::FsVersion);
    }
    let root_cluster = read_u32(sector, 44);
    if root_cluster < 2 {
        return Err(FatError::RootCluster);
    }
    let fsinfo = read_u16(sector, 48);
    if fsinfo != 0xffff && u64::from(fsinfo) >= reserved {
        return Err(FatError::FsInfoSector);
    }
    let backup = read_u16(sector, 50);
    if backup != 0xffff && u64::from(backup) >= reserved {
        return Err(FatError::BackupSector);
    }
    let fat_start = reserved
        .checked_add(
            active_fat
                .checked_mul(fat_sectors)
                .ok_or(FatError::Layout)?,
        )
        .ok_or(FatError::Layout)?;
    let data_start = reserved
        .checked_add(fat_count.checked_mul(fat_sectors).ok_or(FatError::Layout)?)
        .ok_or(FatError::Layout)?;
    if data_start >= total_sectors {
        return Err(FatError::Layout);
    }
    let cluster_count = (total_sectors - data_start) / u64::from(cluster_sectors);
    if cluster_count == 0 {
        return Err(FatError::Layout);
    }
    // The FAT must be able to address every cluster plus
    // the two reserved entries.
    let fat_entries = fat_sectors * (SECTOR_BYTES as u64 / 4);
    if fat_entries < cluster_count + 2 {
        return Err(FatError::FatCapacity);
    }
    let fat = Fat32 {
        cluster_sectors,
        fat_start,
        fat_sectors,
        data_start,
        total_sectors,
        cluster_count,
        root_cluster,
    };
    if !fat.valid_cluster(root_cluster) {
        return Err(FatError::RootCluster);
    }
    Ok(fat)
}

/// One step of a FAT chain walk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChainStep {
    Next(u32),
    End,
}

/// Classify the raw FAT entry for the current cluster.
/// `visited` holds the clusters already walked (for loop
/// detection); the adapter bounds its length.
pub fn chain_step(fat: &Fat32, raw_entry: u32, visited: &[u32]) -> Result<ChainStep, FatError> {
    let value = raw_entry & FAT32_MASK;
    if value >= FAT32_EOC {
        return Ok(ChainStep::End);
    }
    if value == FAT32_BAD {
        return Err(FatError::ChainBad);
    }
    if value == 0 {
        return Err(FatError::ChainFree);
    }
    if !fat.valid_cluster(value) {
        return Err(FatError::ChainRange);
    }
    if visited.contains(&value) {
        return Err(FatError::ChainLoop);
    }
    Ok(ChainStep::Next(value))
}

/// One reported root-directory entry. The name is the
/// sanitised 8.3 form (`NAME.EXT`, printable ASCII,
/// space-padded fields trimmed); LFN names are counted
/// in the report, never decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootEntry {
    pub name: [u8; 12],
    pub name_len: u8,
    pub is_dir: bool,
    pub size: u32,
}

impl RootEntry {
    pub const EMPTY: Self = Self {
        name: [0; 12],
        name_len: 0,
        is_dir: false,
        size: 0,
    };
}

/// Bounded root-directory scan result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RootReport {
    pub entries: u16,
    pub dirs: u16,
    pub lfn_entries: u16,
    pub reported: [RootEntry; MAX_REPORTED],
    pub reported_len: usize,
    /// The chain continued past the inspection bound.
    pub truncated: bool,
}

impl RootReport {
    pub const EMPTY: Self = Self {
        entries: 0,
        dirs: 0,
        lfn_entries: 0,
        reported: [RootEntry::EMPTY; MAX_REPORTED],
        reported_len: 0,
        truncated: false,
    };
}

/// Streaming root-directory scanner: feed it one sector
/// at a time in chain order. Returns `Ok(false)` once
/// the end-of-directory marker is seen.
pub struct RootScanner {
    fat: Fat32,
    pub report: RootReport,
    ended: bool,
}

impl RootScanner {
    pub const fn new(fat: Fat32) -> Self {
        Self {
            fat,
            report: RootReport::EMPTY,
            ended: false,
        }
    }

    pub fn feed(&mut self, sector: &[u8; SECTOR_BYTES]) -> Result<bool, FatError> {
        if self.ended {
            return Ok(false);
        }
        for entry in sector.as_chunks::<32>().0 {
            match entry[0] {
                0x00 => {
                    self.ended = true;
                    return Ok(false);
                }
                0xe5 => continue,
                _ => {}
            }
            let attr = entry[11];
            if attr == 0x0f {
                self.report.lfn_entries = self.report.lfn_entries.saturating_add(1);
                continue;
            }
            if attr & 0x08 != 0 {
                // Volume label: not a file or directory.
                continue;
            }
            let first_cluster =
                (u32::from(read_u16(entry, 20)) << 16) | u32::from(read_u16(entry, 26));
            if first_cluster != 0 && !self.fat.valid_cluster(first_cluster) {
                return Err(FatError::EntryCluster);
            }
            let is_dir = attr & 0x10 != 0;
            self.report.entries = self.report.entries.saturating_add(1);
            if is_dir {
                self.report.dirs = self.report.dirs.saturating_add(1);
            }
            if self.report.reported_len < MAX_REPORTED {
                let mut name = [0u8; 12];
                let mut len = 0usize;
                for &byte in &entry[0..8] {
                    if byte == b' ' {
                        break;
                    }
                    name[len] = sanitise(byte);
                    len += 1;
                }
                if entry[8] != b' ' {
                    name[len] = b'.';
                    len += 1;
                    for &byte in &entry[8..11] {
                        if byte == b' ' {
                            break;
                        }
                        name[len] = sanitise(byte);
                        len += 1;
                    }
                }
                self.report.reported[self.report.reported_len] = RootEntry {
                    name,
                    name_len: len as u8,
                    is_dir,
                    size: read_u32(entry, 28),
                };
                self.report.reported_len += 1;
            }
        }
        Ok(true)
    }
}

fn sanitise(byte: u8) -> u8 {
    if (0x21..=0x7e).contains(&byte) {
        byte
    } else {
        b'?'
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARTITION_SECTORS: u64 = 16384;

    fn bpb() -> [u8; SECTOR_BYTES] {
        let mut sector = [0u8; SECTOR_BYTES];
        sector[0] = 0xeb;
        sector[1] = 0x58;
        sector[2] = 0x90;
        sector[11..13].copy_from_slice(&512u16.to_le_bytes());
        sector[13] = 1; // sectors per cluster
        sector[14..16].copy_from_slice(&32u16.to_le_bytes()); // reserved
        sector[16] = 2; // FATs
        sector[21] = 0xf8; // media
        sector[32..36].copy_from_slice(&(PARTITION_SECTORS as u32).to_le_bytes());
        sector[36..40].copy_from_slice(&128u32.to_le_bytes()); // FAT size
        sector[44..48].copy_from_slice(&2u32.to_le_bytes()); // root cluster
        sector[48..50].copy_from_slice(&1u16.to_le_bytes()); // FSInfo
        sector[50..52].copy_from_slice(&6u16.to_le_bytes()); // backup
        sector[510] = 0x55;
        sector[511] = 0xaa;
        sector
    }

    #[test]
    fn valid_bpb_geometry() {
        let fat = parse_bpb(&bpb(), PARTITION_SECTORS).unwrap();
        assert_eq!(fat.cluster_sectors, 1);
        assert_eq!(fat.fat_start, 32);
        assert_eq!(fat.data_start, 32 + 2 * 128);
        assert_eq!(fat.cluster_count, PARTITION_SECTORS - 288);
        assert_eq!(fat.cluster_sector(2), 288);
        assert_eq!(fat.fat_entry_location(2), (32, 8));
        assert!(fat.valid_cluster(2));
        assert!(!fat.valid_cluster(1));
    }

    #[test]
    fn bpb_rejections_are_classed() {
        let mut sector = bpb();
        sector[0] = 0;
        assert_eq!(parse_bpb(&sector, PARTITION_SECTORS), Err(FatError::Jump));
        let mut sector = bpb();
        sector[511] = 0;
        assert_eq!(
            parse_bpb(&sector, PARTITION_SECTORS),
            Err(FatError::Signature)
        );
        let mut sector = bpb();
        sector[11..13].copy_from_slice(&1024u16.to_le_bytes());
        assert_eq!(
            parse_bpb(&sector, PARTITION_SECTORS),
            Err(FatError::SectorSize)
        );
        let mut sector = bpb();
        sector[13] = 3;
        assert_eq!(
            parse_bpb(&sector, PARTITION_SECTORS),
            Err(FatError::ClusterSize)
        );
        let mut sector = bpb();
        sector[13] = 128;
        assert_eq!(
            parse_bpb(&sector, PARTITION_SECTORS),
            Err(FatError::ClusterSize)
        );
        let mut sector = bpb();
        sector[17..19].copy_from_slice(&512u16.to_le_bytes());
        assert_eq!(
            parse_bpb(&sector, PARTITION_SECTORS),
            Err(FatError::RootEntryCount)
        );
        let mut sector = bpb();
        sector[32..36].copy_from_slice(&((PARTITION_SECTORS + 1) as u32).to_le_bytes());
        assert_eq!(
            parse_bpb(&sector, PARTITION_SECTORS),
            Err(FatError::TotalSectors)
        );
        let mut sector = bpb();
        sector[36..40].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(
            parse_bpb(&sector, PARTITION_SECTORS),
            Err(FatError::FatCapacity)
        );
        let mut sector = bpb();
        sector[44..48].copy_from_slice(&999_999u32.to_le_bytes());
        assert_eq!(
            parse_bpb(&sector, PARTITION_SECTORS),
            Err(FatError::RootCluster)
        );
        let mut sector = bpb();
        sector[48..50].copy_from_slice(&40u16.to_le_bytes());
        assert_eq!(
            parse_bpb(&sector, PARTITION_SECTORS),
            Err(FatError::FsInfoSector)
        );
    }

    #[test]
    fn active_fat_selection() {
        let mut sector = bpb();
        sector[40..42].copy_from_slice(&0x0081u16.to_le_bytes());
        let fat = parse_bpb(&sector, PARTITION_SECTORS).unwrap();
        assert_eq!(fat.fat_start, 32 + 128);
        let mut sector = bpb();
        sector[40..42].copy_from_slice(&0x0082u16.to_le_bytes());
        assert_eq!(
            parse_bpb(&sector, PARTITION_SECTORS),
            Err(FatError::ExtFlags)
        );
    }

    #[test]
    fn chain_steps_are_classed() {
        let fat = parse_bpb(&bpb(), PARTITION_SECTORS).unwrap();
        assert_eq!(chain_step(&fat, 0x0fff_ffff, &[2]), Ok(ChainStep::End));
        assert_eq!(chain_step(&fat, 3, &[2]), Ok(ChainStep::Next(3)));
        assert_eq!(chain_step(&fat, 0, &[2]), Err(FatError::ChainFree));
        assert_eq!(chain_step(&fat, FAT32_BAD, &[2]), Err(FatError::ChainBad));
        assert_eq!(chain_step(&fat, 999_999, &[2]), Err(FatError::ChainRange));
        assert_eq!(chain_step(&fat, 2, &[2]), Err(FatError::ChainLoop));
    }

    fn dir_entry(name: &[u8; 11], attr: u8, cluster: u32, size: u32) -> [u8; 32] {
        let mut entry = [0u8; 32];
        entry[0..11].copy_from_slice(name);
        entry[11] = attr;
        entry[20..22].copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
        entry[26..28].copy_from_slice(&(cluster as u16).to_le_bytes());
        entry[28..32].copy_from_slice(&size.to_le_bytes());
        entry
    }

    #[test]
    fn root_scan_reports_bounded_entries() {
        let fat = parse_bpb(&bpb(), PARTITION_SECTORS).unwrap();
        let mut sector = [0u8; SECTOR_BYTES];
        sector[0..32].copy_from_slice(&dir_entry(b"ZYROS      ", 0x08, 0, 0));
        sector[32..64].copy_from_slice(&dir_entry(b"\x41\x00B\x00O\x00O\x00T\x00\x00", 0x0f, 0, 0));
        sector[64..96].copy_from_slice(&dir_entry(b"EFI        ", 0x10, 3, 0));
        sector[96..128].copy_from_slice(&dir_entry(b"BOOTX64 EFI", 0x20, 4, 1234));
        sector[128..160].copy_from_slice(&dir_entry(b"README  TXT", 0x20, 5, 42));
        let mut deleted = dir_entry(b"OLD     TXT", 0x20, 6, 1);
        deleted[0] = 0xe5;
        sector[160..192].copy_from_slice(&deleted);
        let mut scanner = RootScanner::new(fat);
        assert_eq!(scanner.feed(&sector), Ok(false));
        let report = scanner.report;
        assert_eq!(report.entries, 3);
        assert_eq!(report.dirs, 1);
        assert_eq!(report.lfn_entries, 1);
        assert_eq!(report.reported_len, 3);
        assert_eq!(&report.reported[0].name[..3], b"EFI");
        assert!(report.reported[0].is_dir);
        assert_eq!(&report.reported[1].name[..11], b"BOOTX64.EFI");
        assert_eq!(report.reported[1].size, 1234);
        assert_eq!(&report.reported[2].name[..10], b"README.TXT");
    }

    #[test]
    fn root_scan_rejects_out_of_range_entry_cluster() {
        let fat = parse_bpb(&bpb(), PARTITION_SECTORS).unwrap();
        let mut sector = [0u8; SECTOR_BYTES];
        sector[0..32].copy_from_slice(&dir_entry(b"BAD     BIN", 0x20, 999_999, 1));
        let mut scanner = RootScanner::new(fat);
        assert_eq!(scanner.feed(&sector), Err(FatError::EntryCluster));
    }
}
