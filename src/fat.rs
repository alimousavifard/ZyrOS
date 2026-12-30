// SPDX-License-Identifier: MIT OR Apache-2.0
//! STO-03 (ADR-136): bounded, read-only FAT32 inspection
//! model for the EFI System Partition found by STO-02.
//! STO-04 (ADR-137) adds the fixed-path bootloader lookup
//! (`EFI/BOOT/BOOTX64.EFI`), a bounded streaming file
//! plan with an FNV-1a digest, and PE/COFF header
//! validation. The digest is integrity evidence only,
//! never cryptographic authenticity or Secure Boot.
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
/// Directory cluster chain bound for one path lookup.
pub const MAX_DIR_CLUSTERS: usize = 64;
/// Largest bootloader file inspected (16 MiB).
pub const MAX_BOOT_FILE_BYTES: u32 = 16 * 1024 * 1024;
/// Header bytes captured for PE validation.
pub const PE_HEADER_BYTES: usize = 1024;
/// Fixed 8.3 path components for the x64 fallback loader.
pub const BOOT_DIR_EFI: &[u8; 11] = b"EFI        ";
pub const BOOT_DIR_BOOT: &[u8; 11] = b"BOOT       ";
pub const BOOT_FILE_NAME: &[u8; 11] = b"BOOTX64 EFI";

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
    NotFound,
    NotDir,
    NotFile,
    TooLarge,
    ChainExtra,
    BadPeMagic,
    BadPeOffset,
    BadPeSignature,
    BadPeMachine,
    BadPeSections,
    BadPeOptional,
    BadPeSubsystem,
    BadPeImage,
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
            Self::NotFound => "not-found",
            Self::NotDir => "not-dir",
            Self::NotFile => "not-file",
            Self::TooLarge => "too-large",
            Self::ChainExtra => "chain-extra",
            Self::BadPeMagic => "bad-pe-magic",
            Self::BadPeOffset => "bad-pe-offset",
            Self::BadPeSignature => "bad-pe-signature",
            Self::BadPeMachine => "bad-pe-machine",
            Self::BadPeSections => "bad-pe-sections",
            Self::BadPeOptional => "bad-pe-optional",
            Self::BadPeSubsystem => "bad-pe-subsystem",
            Self::BadPeImage => "bad-pe-image",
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

/// One directory entry found by a fixed-path lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirEntryInfo {
    pub is_dir: bool,
    pub first_cluster: u32,
    pub size: u32,
}

/// Case-insensitive ASCII compare of raw 8.3 names.
fn name_matches(raw: &[u8], target: &[u8; 11]) -> bool {
    raw.len() == 11
        && raw
            .iter()
            .zip(target.iter())
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
}

/// Streaming single-name directory lookup: feed sectors
/// in chain order. Returns `Ok(Some(entry))` on match,
/// `Ok(None)` to continue, and the end-of-directory
/// marker yields `Err(NotFound)`. LFN, deleted, volume
/// label and dot entries are skipped, never decoded.
pub struct DirLookup {
    fat: Fat32,
    target: [u8; 11],
}

impl DirLookup {
    pub const fn new(fat: Fat32, target: &[u8; 11]) -> Self {
        Self {
            fat,
            target: *target,
        }
    }

    pub fn feed(&mut self, sector: &[u8; SECTOR_BYTES]) -> Result<Option<DirEntryInfo>, FatError> {
        for entry in sector.as_chunks::<32>().0 {
            match entry[0] {
                0x00 => return Err(FatError::NotFound),
                0xe5 => continue,
                _ => {}
            }
            let attr = entry[11];
            if attr == 0x0f || attr & 0x08 != 0 {
                continue;
            }
            // Dot entries (`.` / `..`) are navigation
            // metadata, never path components here.
            if entry[0] == b'.' {
                continue;
            }
            if !name_matches(&entry[0..11], &self.target) {
                continue;
            }
            let first_cluster =
                (u32::from(read_u16(entry, 20)) << 16) | u32::from(read_u16(entry, 26));
            if first_cluster != 0 && !self.fat.valid_cluster(first_cluster) {
                return Err(FatError::EntryCluster);
            }
            return Ok(Some(DirEntryInfo {
                is_dir: attr & 0x10 != 0,
                first_cluster,
                size: read_u32(entry, 28),
            }));
        }
        Ok(None)
    }
}

/// Bounded streaming plan for the bootloader file. The
/// chain must cover exactly `needed_clusters` clusters
/// and end with EOC on the last one: a shorter chain is
/// `Truncated`, a longer one is `ChainExtra`. Exactness
/// also excludes accepted loops, because a revisited
/// cluster repeats its successor forever and can never
/// reach the required terminal EOC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootFilePlan {
    pub size: u32,
    pub first_cluster: u32,
    pub needed_clusters: u64,
}

pub fn plan_boot_file(fat: &Fat32, entry: &DirEntryInfo) -> Result<BootFilePlan, FatError> {
    if entry.is_dir {
        return Err(FatError::NotFile);
    }
    if entry.size == 0 {
        return Err(FatError::BadPeMagic);
    }
    if entry.size > MAX_BOOT_FILE_BYTES {
        return Err(FatError::TooLarge);
    }
    if !fat.valid_cluster(entry.first_cluster) {
        return Err(FatError::EntryCluster);
    }
    let cluster_bytes = u64::from(fat.cluster_sectors) * SECTOR_BYTES as u64;
    let needed_clusters = u64::from(entry.size).div_ceil(cluster_bytes);
    Ok(BootFilePlan {
        size: entry.size,
        first_cluster: entry.first_cluster,
        needed_clusters,
    })
}

/// FNV-1a 64-bit streaming digest. Integrity evidence
/// for the boot record only; not a signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fnv1a64(u64);

impl Fnv1a64 {
    pub const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    pub const fn finish(self) -> u64 {
        self.0
    }
}

impl Default for Fnv1a64 {
    fn default() -> Self {
        Self::new()
    }
}

/// Validated PE/COFF facts for the boot record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeInfo {
    pub machine: u16,
    pub subsystem: u16,
    pub sections: u16,
    pub size_of_image: u32,
}

/// Validate a PE32+ EFI application header from the
/// first `PE_HEADER_BYTES` captured bytes. `file_size`
/// is the directory size; every offset must lie inside
/// both the capture and the file.
pub fn parse_pe(header: &[u8], file_size: u32) -> Result<PeInfo, FatError> {
    let available = header.len().min(file_size as usize);
    if available < 64 || &header[0..2] != b"MZ" {
        return Err(FatError::BadPeMagic);
    }
    let pe_offset = read_u32(header, 0x3c) as usize;
    // COFF header is 20 bytes after the 4-byte signature;
    // the optional header must start inside the capture.
    if pe_offset < 64 || pe_offset.checked_add(24).is_none_or(|end| end > available) {
        return Err(FatError::BadPeOffset);
    }
    if &header[pe_offset..pe_offset + 4] != b"PE\0\0" {
        return Err(FatError::BadPeSignature);
    }
    let coff = pe_offset + 4;
    let machine = read_u16(header, coff);
    if machine != 0x8664 {
        return Err(FatError::BadPeMachine);
    }
    let sections = read_u16(header, coff + 2);
    if sections == 0 || sections > 96 {
        return Err(FatError::BadPeSections);
    }
    let optional_size = usize::from(read_u16(header, coff + 16));
    let optional = coff + 20;
    // PE32+ optional header: subsystem at +68,
    // size_of_image at +56; require the standard span.
    if optional_size < 112
        || optional.checked_add(112).is_none_or(|end| end > available)
        || read_u16(header, optional) != 0x20b
    {
        return Err(FatError::BadPeOptional);
    }
    let size_of_image = read_u32(header, optional + 56);
    if size_of_image == 0 || size_of_image > 1024 * 1024 * 1024 || size_of_image % 4096 != 0 {
        return Err(FatError::BadPeImage);
    }
    let subsystem = read_u16(header, optional + 68);
    if subsystem != 10 {
        return Err(FatError::BadPeSubsystem);
    }
    Ok(PeInfo {
        machine,
        subsystem,
        sections,
        size_of_image,
    })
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

    #[test]
    fn dir_lookup_skips_and_matches_case_insensitively() {
        let fat = parse_bpb(&bpb(), PARTITION_SECTORS).unwrap();
        let mut sector = [0u8; SECTOR_BYTES];
        sector[0..32].copy_from_slice(&dir_entry(b".          ", 0x10, 3, 0));
        sector[32..64].copy_from_slice(&dir_entry(b"..         ", 0x10, 2, 0));
        let mut deleted = dir_entry(b"BOOT       ", 0x10, 9, 0);
        deleted[0] = 0xe5;
        sector[64..96].copy_from_slice(&deleted);
        sector[96..128].copy_from_slice(&dir_entry(
            b"\x41\x00B\x00O\x00O\x00T\x00\x00",
            0x0f,
            0,
            0,
        ));
        sector[128..160].copy_from_slice(&dir_entry(b"boot       ", 0x10, 7, 0));
        let mut lookup = DirLookup::new(fat, BOOT_DIR_BOOT);
        assert_eq!(
            lookup.feed(&sector),
            Ok(Some(DirEntryInfo {
                is_dir: true,
                first_cluster: 7,
                size: 0
            }))
        );
        let mut lookup = DirLookup::new(fat, BOOT_FILE_NAME);
        assert_eq!(lookup.feed(&sector), Err(FatError::NotFound));
    }

    #[test]
    fn boot_file_plan_bounds() {
        let fat = parse_bpb(&bpb(), PARTITION_SECTORS).unwrap();
        let file = DirEntryInfo {
            is_dir: false,
            first_cluster: 4,
            size: 1234,
        };
        assert_eq!(plan_boot_file(&fat, &file).unwrap().needed_clusters, 3);
        let dir = DirEntryInfo {
            is_dir: true,
            ..file
        };
        assert_eq!(plan_boot_file(&fat, &dir), Err(FatError::NotFile));
        let huge = DirEntryInfo {
            size: MAX_BOOT_FILE_BYTES + 1,
            ..file
        };
        assert_eq!(plan_boot_file(&fat, &huge), Err(FatError::TooLarge));
        let empty = DirEntryInfo { size: 0, ..file };
        assert_eq!(plan_boot_file(&fat, &empty), Err(FatError::BadPeMagic));
        let stray = DirEntryInfo {
            first_cluster: 999_999,
            ..file
        };
        assert_eq!(plan_boot_file(&fat, &stray), Err(FatError::EntryCluster));
    }

    #[test]
    fn fnv1a64_known_vectors() {
        let mut digest = Fnv1a64::new();
        assert_eq!(digest.finish(), 0xcbf2_9ce4_8422_2325);
        digest.update(b"a");
        assert_eq!(digest.finish(), 0xaf63_dc4c_8601_ec8c);
        let mut digest = Fnv1a64::new();
        digest.update(b"foobar");
        assert_eq!(digest.finish(), 0x8594_4171_f739_67e8);
    }

    fn pe_header() -> [u8; PE_HEADER_BYTES] {
        let mut header = [0u8; PE_HEADER_BYTES];
        header[0..2].copy_from_slice(b"MZ");
        header[0x3c..0x40].copy_from_slice(&128u32.to_le_bytes());
        header[128..132].copy_from_slice(b"PE\0\0");
        header[132..134].copy_from_slice(&0x8664u16.to_le_bytes());
        header[134..136].copy_from_slice(&2u16.to_le_bytes());
        header[148..150].copy_from_slice(&240u16.to_le_bytes());
        header[152..154].copy_from_slice(&0x20bu16.to_le_bytes());
        header[152 + 56..152 + 60].copy_from_slice(&8192u32.to_le_bytes());
        header[152 + 68..152 + 70].copy_from_slice(&10u16.to_le_bytes());
        header
    }

    #[test]
    fn pe_validation_and_classed_rejections() {
        let header = pe_header();
        let info = parse_pe(&header, 4096).unwrap();
        assert_eq!(info.machine, 0x8664);
        assert_eq!(info.subsystem, 10);
        assert_eq!(info.sections, 2);
        let mut bad = pe_header();
        bad[0] = 0;
        assert_eq!(parse_pe(&bad, 4096), Err(FatError::BadPeMagic));
        let mut bad = pe_header();
        bad[0x3c..0x40].copy_from_slice(&4096u32.to_le_bytes());
        assert_eq!(parse_pe(&bad, 4096), Err(FatError::BadPeOffset));
        let mut bad = pe_header();
        bad[128] = 0;
        assert_eq!(parse_pe(&bad, 4096), Err(FatError::BadPeSignature));
        let mut bad = pe_header();
        bad[132..134].copy_from_slice(&0x14cu16.to_le_bytes());
        assert_eq!(parse_pe(&bad, 4096), Err(FatError::BadPeMachine));
        let mut bad = pe_header();
        bad[152..154].copy_from_slice(&0x10bu16.to_le_bytes());
        assert_eq!(parse_pe(&bad, 4096), Err(FatError::BadPeOptional));
        let mut bad = pe_header();
        bad[152 + 68..152 + 70].copy_from_slice(&3u16.to_le_bytes());
        assert_eq!(parse_pe(&bad, 4096), Err(FatError::BadPeSubsystem));
        let mut bad = pe_header();
        bad[152 + 56..152 + 60].copy_from_slice(&8191u32.to_le_bytes());
        assert_eq!(parse_pe(&bad, 4096), Err(FatError::BadPeImage));
        // Header truncated by a short file.
        assert_eq!(parse_pe(&header, 200), Err(FatError::BadPeOptional));
    }
}
