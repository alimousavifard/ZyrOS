// SPDX-License-Identifier: MIT OR Apache-2.0
//! STO-05 (ADR-138) + STO-06 (ADR-139) + STO-07
//! (ADR-140): target-disk identity, install plan
//! model streamed over up to all 128 GPT entries, and
//! the journaled data-partition format header model.
//!
//! Pure, allocation-free and standalone via
//! `rustc --edition 2021 --test src/install.rs`, like
//! the GPT and FAT models. Inputs are the read-only
//! facts STO-02/03/04 already proved: disk capacity and
//! GUID, the reported GPT partitions with type/unique
//! GUIDs, and whether the ESP FAT volume and its
//! `EFI/BOOT/BOOTX64.EFI` verified. The output is a
//! plan evaluation: identity digest, classed blockers,
//! and the enumerated installer steps. STO-07 adds the
//! format header/journal model; execution exists only
//! behind the explicit operator consent command in the
//! guest, never at boot, and writes stay strictly
//! inside the data partition header sectors.
//!
//! The identity digest is FNV-1a 64-bit over canonical
//! fields. It binds the confirmation token to the exact
//! disk layout the operator saw; it is not cryptographic
//! and proves nothing about authenticity.

/// Minimum data-partition size: 64 MiB in 512-byte
/// sectors. Below this the named-object store plus
/// growth headroom does not fit the delivery plan.
pub const MIN_DATA_SECTORS: u64 = 64 * 1024 * 1024 / 512;
/// Blockers carried in the bounded plan report.
pub const MAX_BLOCKERS: usize = 6;
/// STO-06: partitions the streaming builder accepts
/// (the GPT entry bound). Ranges are kept in a fixed
/// array for the overlap check; no allocation and no
/// storing of whole partition records beyond the ESP
/// and data candidates.
pub const MAX_STREAMED: usize = 128;
/// Exact phrase destructive execution requires
/// alongside the identity confirmation suffix.
pub const CONSENT_PHRASE: &[u8] = b"INSTALL ZYROS";
/// STO-17 (ADR-150): exact phrase primary-GPT repair
/// requires alongside the same identity suffix. A
/// distinct phrase, so install consent can never be
/// replayed as repair consent or the reverse.
pub const REPAIR_CONSENT_PHRASE: &[u8] = b"REPAIR GPT";
/// Enumerated installer steps. STO-07 executes
/// verify-identity, preserve-esp, format-data and
/// verify-readback for the header journal; STO-09
/// executes write-store-identity as first-boot
/// provisioning on the mounted data store.
pub const PLAN_STEPS: [&str; 5] = [
    "verify-identity",
    "preserve-esp",
    "format-data",
    "write-store-identity",
    "verify-readback",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Esp,
    Data,
    /// STO-06: recognised non-target (MSR, BIOS boot):
    /// counted in identity, never blocks, never a
    /// format candidate.
    Reserved,
    Other,
}

impl Class {
    const fn code(self) -> u8 {
        match self {
            Self::Esp => 1,
            Self::Data => 2,
            Self::Reserved => 4,
            Self::Other => 3,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Partition {
    pub index: u16,
    pub class: Class,
    pub first_lba: u64,
    pub last_lba: u64,
    pub type_guid: [u8; 16],
    pub unique_guid: [u8; 16],
}

impl Partition {
    pub const fn size_sectors(&self) -> u64 {
        if self.last_lba >= self.first_lba {
            self.last_lba - self.first_lba + 1
        } else {
            0
        }
    }
}

/// Read-only disk facts from STO-02.
// Host-model surface: the guest streams via PlanBuilder.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Disk {
    pub capacity_sectors: u64,
    pub disk_guid: [u8; 16],
    /// Total used GPT entries. When this differs from
    /// the number streamed into the builder the plan is
    /// blocked (`partition-list-truncated`): exact
    /// ESP/data counts cannot be proven from an
    /// incomplete scan.
    pub partition_count: u16,
}

/// Read-only ESP facts from STO-03/04.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Boot {
    pub fat_ok: bool,
    pub verified: bool,
    pub size: u32,
    pub digest: u64,
}

impl Boot {
    pub const UNVERIFIED: Self = Self {
        fat_ok: false,
        verified: false,
        size: 0,
        digest: 0,
    };
}

/// Classed reasons a dry-run plan is not ready. Every
/// one is fail-closed for any future destructive step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocker {
    PartitionListTruncated,
    PartitionRange,
    PartitionOverlap,
    NoEsp,
    MultipleEsp,
    BootUnverified,
    NoDataPartition,
    MultipleDataCandidates,
    DataTooSmall,
    UnknownPartition,
}

impl Blocker {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PartitionListTruncated => "partition-list-truncated",
            Self::PartitionRange => "partition-range",
            Self::PartitionOverlap => "partition-overlap",
            Self::NoEsp => "no-esp",
            Self::MultipleEsp => "multiple-esp",
            Self::BootUnverified => "boot-unverified",
            Self::NoDataPartition => "no-data-partition",
            Self::MultipleDataCandidates => "multiple-data-candidates",
            Self::DataTooSmall => "data-too-small",
            Self::UnknownPartition => "unknown-partition",
        }
    }
}

/// Dry-run plan evaluation. `ready` means only that a
/// future installer could ask for consent against this
/// identity; it never means execution is available.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub identity: u64,
    pub ready: bool,
    /// STO-10 (ADR-143): layout came from the backup
    /// GPT because the primary did not validate. A
    /// recovered plan may mount an existing formatted
    /// store (identity/journal must still match) but
    /// format execution is refused until the primary
    /// GPT is repaired. Packs into existing padding.
    pub recovered: bool,
    /// STO-12 (ADR-145): layout was discovered over
    /// AHCI sector reads. STO-15 (ADR-148): the exact
    /// consent command may format it through the
    /// window-checked AHCI write sink and a formatted
    /// store mounts from it. Grows `Plan` by 8 bytes
    /// (context 11048 -> 11056, registered).
    pub ahci_source: bool,
    /// STO-14 (ADR-147): layout was discovered over
    /// NVMe sector reads. STO-16 (ADR-149): the exact
    /// consent command may format it through the
    /// window-checked NVMe write sink and a formatted
    /// store mounts from it. Packs into the padding
    /// beside `ahci_source`.
    pub nvme_source: bool,
    pub esp: Option<Partition>,
    /// The single eligible data candidate, when exactly
    /// one exists.
    pub data: Option<Partition>,
    pub esp_count: u16,
    pub data_count: u16,
    pub eligible_data_count: u16,
    /// STO-06: partitions streamed into the builder.
    pub partition_count: u16,
    pub reserved_count: u16,
    pub unknown_count: u16,
    /// STO-07: verified bootloader facts bound into
    /// the format header.
    pub boot_size: u32,
    pub boot_digest: u64,
    pub blockers: [Option<Blocker>; MAX_BLOCKERS],
    pub blockers_len: usize,
}

#[derive(Clone, Copy)]
struct Fnv1a64(u64);

impl Fnv1a64 {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
    fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    fn u16(&mut self, value: u16) {
        self.update(&value.to_le_bytes());
    }
    fn u32(&mut self, value: u32) {
        self.update(&value.to_le_bytes());
    }
    fn u64(&mut self, value: u64) {
        self.update(&value.to_le_bytes());
    }
}

/// Canonical target identity, v2 (STO-06): domain
/// separator, capacity, disk GUID, each partition tuple
/// (index, class, first/last LBA, type GUID, unique
/// GUID) in entry order, the streamed partition count,
/// and the bootloader facts. The count moved after the
/// tuples (v1 had it before) so the digest can be
/// updated while streaming entries before the used
/// count is known; identity values therefore differ
/// from STO-05 for the same layout. Any layout change
/// the operator would care about changes the digest and
/// therefore the consent suffix.
#[allow(dead_code)]
pub fn identity(disk: &Disk, partitions: &[Partition], boot: &Boot) -> u64 {
    let mut builder = PlanBuilder::new(disk.capacity_sectors, disk.disk_guid);
    for partition in partitions {
        builder.observe(*partition);
    }
    builder.finish(None, boot).identity
}

/// STO-06 streaming accumulator: feed each validated
/// GPT entry in index order, then `finish` with the
/// bootloader facts. Bounded state only: class counts,
/// the first ESP, the first eligible data candidate,
/// a fixed 128-entry range array for the overlap
/// check, and the running identity digest. Whole
/// partition records are not stored.
#[derive(Clone, Copy)]
pub struct PlanBuilder {
    capacity_sectors: u64,
    digest: Fnv1a64,
    seen: u16,
    ranges: [(u64, u64); MAX_STREAMED],
    range_bad: bool,
    overlap: bool,
    truncated: bool,
    esp: Option<Partition>,
    esp_count: u16,
    data: Option<Partition>,
    data_count: u16,
    eligible_data_count: u16,
    reserved_count: u16,
    unknown_count: u16,
}

impl PlanBuilder {
    /// Zeroed builder for a static workspace: the
    /// 128-entry range array must never live on the
    /// bootstrap stack (STO-07 stack-headroom fix), so
    /// the guest keeps one builder in a registered
    /// static and resets it in place at mount.
    pub const EMPTY: Self = Self {
        capacity_sectors: 0,
        digest: Fnv1a64(0),
        seen: 0,
        ranges: [(0, 0); MAX_STREAMED],
        range_bad: false,
        overlap: false,
        truncated: false,
        esp: None,
        esp_count: 0,
        data: None,
        data_count: 0,
        eligible_data_count: 0,
        reserved_count: 0,
        unknown_count: 0,
    };

    pub fn new(capacity_sectors: u64, disk_guid: [u8; 16]) -> Self {
        let mut builder = Self::EMPTY;
        builder.reset(capacity_sectors, disk_guid);
        builder
    }

    /// Reset in place (no by-value builder temporary).
    pub fn reset(&mut self, capacity_sectors: u64, disk_guid: [u8; 16]) {
        let mut digest = Fnv1a64::new();
        digest.update(b"zyros-install-plan-v2\0");
        digest.u64(capacity_sectors);
        digest.update(&disk_guid);
        self.capacity_sectors = capacity_sectors;
        self.digest = digest;
        self.seen = 0;
        self.ranges = [(0, 0); MAX_STREAMED];
        self.range_bad = false;
        self.overlap = false;
        self.truncated = false;
        self.esp = None;
        self.esp_count = 0;
        self.data = None;
        self.data_count = 0;
        self.eligible_data_count = 0;
        self.reserved_count = 0;
        self.unknown_count = 0;
    }

    /// Observe one validated partition in entry order.
    pub fn observe(&mut self, partition: Partition) {
        if usize::from(self.seen) >= MAX_STREAMED {
            // Beyond the GPT bound: the scan cannot be
            // proven complete, so the plan blocks.
            self.truncated = true;
            return;
        }
        self.digest.u16(partition.index);
        self.digest.update(&[partition.class.code()]);
        self.digest.u64(partition.first_lba);
        self.digest.u64(partition.last_lba);
        self.digest.update(&partition.type_guid);
        self.digest.update(&partition.unique_guid);
        if partition.first_lba > partition.last_lba
            || partition.last_lba >= self.capacity_sectors
            || partition.unique_guid == [0; 16]
        {
            self.range_bad = true;
        }
        for &(other_first, other_last) in &self.ranges[..usize::from(self.seen)] {
            if partition.first_lba <= other_last && other_first <= partition.last_lba {
                self.overlap = true;
            }
        }
        self.ranges[usize::from(self.seen)] = (partition.first_lba, partition.last_lba);
        self.seen += 1;
        match partition.class {
            Class::Esp => {
                self.esp_count += 1;
                if self.esp.is_none() {
                    self.esp = Some(partition);
                }
            }
            Class::Data => {
                self.data_count += 1;
                if partition.size_sectors() >= MIN_DATA_SECTORS {
                    self.eligible_data_count += 1;
                    if self.data.is_none() {
                        self.data = Some(partition);
                    }
                }
            }
            Class::Reserved => self.reserved_count += 1,
            Class::Other => self.unknown_count += 1,
        }
    }

    /// Finish the plan. `expected_count` is the GPT used
    /// entry count when known; a mismatch with the
    /// streamed count blocks as truncated. Ready
    /// requires: a complete scan, sane non-overlapping
    /// ranges inside the disk, exactly one ESP with a
    /// verified FAT32 volume and bootloader, exactly
    /// one data partition meeting the minimum size, and
    /// no unknown partitions a future format step might
    /// endanger. Reserved partitions never block.
    pub fn finish(&self, expected_count: Option<u16>, boot: &Boot) -> Plan {
        let mut digest = self.digest;
        digest.u16(self.seen);
        digest.update(&[u8::from(boot.fat_ok), u8::from(boot.verified)]);
        digest.u32(boot.size);
        digest.u64(boot.digest);
        let mut blockers = [None; MAX_BLOCKERS];
        let mut blockers_len = 0usize;
        let mut push = |blocker: Blocker| {
            if blockers_len < MAX_BLOCKERS {
                blockers[blockers_len] = Some(blocker);
                blockers_len += 1;
            }
        };
        if self.truncated || expected_count.is_some_and(|count| count != self.seen) {
            push(Blocker::PartitionListTruncated);
        }
        if self.range_bad {
            push(Blocker::PartitionRange);
        }
        if self.overlap {
            push(Blocker::PartitionOverlap);
        }
        match self.esp_count {
            0 => push(Blocker::NoEsp),
            1 => {}
            _ => push(Blocker::MultipleEsp),
        }
        if self.esp_count >= 1 && !(boot.fat_ok && boot.verified && boot.size > 0) {
            push(Blocker::BootUnverified);
        }
        if self.data_count == 0 {
            push(Blocker::NoDataPartition);
        } else if self.eligible_data_count == 0 {
            push(Blocker::DataTooSmall);
        } else if self.eligible_data_count > 1 {
            push(Blocker::MultipleDataCandidates);
        }
        if self.unknown_count > 0 {
            push(Blocker::UnknownPartition);
        }
        Plan {
            identity: digest.0,
            ready: blockers_len == 0,
            recovered: false,
            ahci_source: false,
            nvme_source: false,
            esp: self.esp,
            data: if self.eligible_data_count == 1 {
                self.data
            } else {
                None
            },
            esp_count: self.esp_count,
            data_count: self.data_count,
            eligible_data_count: self.eligible_data_count,
            partition_count: self.seen,
            reserved_count: self.reserved_count,
            unknown_count: self.unknown_count,
            boot_size: boot.size,
            boot_digest: boot.digest,
            blockers,
            blockers_len,
        }
    }
}

/// Evaluate the dry-run plan from a partition slice
/// (host tests and small layouts). Equivalent to
/// streaming the slice through `PlanBuilder` and
/// checking the declared disk partition count.
#[allow(dead_code)]
pub fn evaluate(disk: &Disk, partitions: &[Partition], boot: &Boot) -> Plan {
    let mut builder = PlanBuilder::new(disk.capacity_sectors, disk.disk_guid);
    for partition in partitions {
        builder.observe(*partition);
    }
    builder.finish(Some(disk.partition_count), boot)
}

/// Confirmation suffix: last eight lowercase hex digits
/// of the identity digest. Only meaningful for a ready
/// plan; the guest does not print it for blocked plans.
pub fn confirmation_suffix(identity: u64) -> [u8; 8] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut suffix = [0u8; 8];
    for (index, shift) in (0..32).step_by(4).rev().enumerate() {
        suffix[index] = HEX[((identity >> shift) & 0x0f) as usize];
    }
    suffix
}

/// Consent outcome for the operator command. Only
/// `Accepted` may start the journaled format; every
/// refusal is zero-write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consent {
    Accepted,
    Refused,
}

impl Consent {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "consent=accepted",
            Self::Refused => "consent=refused",
        }
    }
}

/// Check an operator consent attempt against a ready
/// plan: exact phrase plus the identity suffix. The
/// suffix comparison does not early-exit on mismatch.
/// A blocked plan refuses every token.
pub fn check_consent(plan: &Plan, phrase: &[u8], suffix: &[u8]) -> Consent {
    check_phrase_consent(plan, phrase, CONSENT_PHRASE, suffix)
}

/// STO-17: repair consent against a ready recovered
/// plan: exact repair phrase plus the identity suffix.
/// The caller additionally proves the layout really is
/// backup-recovered before any write.
pub fn check_repair_consent(plan: &Plan, phrase: &[u8], suffix: &[u8]) -> Consent {
    check_phrase_consent(plan, phrase, REPAIR_CONSENT_PHRASE, suffix)
}

fn check_phrase_consent(plan: &Plan, phrase: &[u8], wanted: &[u8], suffix: &[u8]) -> Consent {
    let expected = confirmation_suffix(plan.identity);
    let mut difference = u8::from(suffix.len() != expected.len());
    for (index, &want) in expected.iter().enumerate() {
        let got = suffix.get(index).copied().unwrap_or(0);
        difference |= got ^ want;
    }
    if plan.ready && phrase == wanted && difference == 0 {
        Consent::Accepted
    } else {
        Consent::Refused
    }
}

/// STO-07 format header magic (data partition sectors
/// 0 and 1, slots A and B).
pub const FORMAT_MAGIC: &[u8; 8] = b"ZYROSDAT";
pub const FORMAT_VERSION: u16 = 1;
pub const FORMAT_SECTOR_BYTES: usize = 512;
/// STO-18: legacy recorded capacity (zero field) and
/// the hard cap; mirrors `storage::SLOT_COUNT` /
/// `storage::MAX_SLOT_COUNT` so this model stays
/// standalone host-testable.
pub const LEGACY_SLOT_CAPACITY: u32 = 16;
pub const MAX_SLOT_CAPACITY: u32 = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatSlotState {
    Intent,
    Committed,
}

impl FormatSlotState {
    const fn code(self) -> u8 {
        match self {
            Self::Intent => 1,
            Self::Committed => 2,
        }
    }
}

/// One journal header slot, decoded and validated
/// against the ready plan it claims to belong to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatHeader {
    pub state: FormatSlotState,
    pub slot: u8,
    pub generation: u64,
    /// STO-18: recorded store slot capacity; a legacy
    /// header (zero field) reads as 16.
    pub slot_capacity: u32,
}

/// Power-loss classification of the two header slots.
/// `Intent` is an interrupted format that consent may
/// complete at the same generation; `Formatted` is a
/// completed journal; `Corrupt` blocks every write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatState {
    None,
    Intent {
        generation: u64,
        slot_capacity: u32,
    },
    Formatted {
        generation: u64,
        slot_capacity: u32,
    },
    Corrupt {
        reason: &'static str,
    },
    /// No ready plan: headers were not inspected.
    Blocked,
}

impl FormatState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Intent { .. } => "intent",
            Self::Formatted { .. } => "formatted",
            Self::Corrupt { .. } => "corrupt",
            Self::Blocked => "blocked",
        }
    }
    pub const fn generation(self) -> u64 {
        match self {
            Self::Intent { generation, .. } | Self::Formatted { generation, .. } => generation,
            _ => 0,
        }
    }
    /// STO-18: recorded capacity (0 when no journal).
    pub const fn slot_capacity(self) -> u32 {
        match self {
            Self::Intent { slot_capacity, .. } | Self::Formatted { slot_capacity, .. } => {
                slot_capacity
            }
            _ => 0,
        }
    }
}

fn crc32(bytes: &[u8]) -> u32 {
    // CRC-32 IEEE reflected, same polynomial as GPT.
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

/// STO-18: capacity a consent format of this plan
/// records: partition size minus the two headers,
/// capped (see `storage::MAX_SLOT_COUNT`).
pub fn derived_slot_capacity(plan: &Plan) -> u32 {
    match plan.data {
        Some(data) => data
            .size_sectors()
            .saturating_sub(2)
            .min(u64::from(MAX_SLOT_CAPACITY)) as u32,
        None => 0,
    }
}

/// Encode one 512-byte journal header sector for a
/// ready plan. Layout: magic, version, state, slot,
/// generation, identity, data first/last LBA, ESP
/// index, bootloader size/digest, zero padding, CRC32
/// over the first 508 bytes in the last four.
pub fn encode_format_header(
    plan: &Plan,
    state: FormatSlotState,
    slot: u8,
    generation: u64,
) -> [u8; FORMAT_SECTOR_BYTES] {
    let mut sector = [0u8; FORMAT_SECTOR_BYTES];
    let (Some(esp), Some(data)) = (plan.esp, plan.data) else {
        return sector;
    };
    sector[0..8].copy_from_slice(FORMAT_MAGIC);
    sector[8..10].copy_from_slice(&FORMAT_VERSION.to_le_bytes());
    sector[10] = state.code();
    sector[11] = slot;
    sector[12..20].copy_from_slice(&generation.to_le_bytes());
    sector[20..28].copy_from_slice(&plan.identity.to_le_bytes());
    sector[28..36].copy_from_slice(&data.first_lba.to_le_bytes());
    sector[36..44].copy_from_slice(&data.last_lba.to_le_bytes());
    sector[44..46].copy_from_slice(&esp.index.to_le_bytes());
    sector[46..50].copy_from_slice(&plan.boot_size.to_le_bytes());
    sector[50..58].copy_from_slice(&plan.boot_digest.to_le_bytes());
    sector[58..62].copy_from_slice(&derived_slot_capacity(plan).to_le_bytes());
    let crc = crc32(&sector[..508]);
    sector[508..512].copy_from_slice(&crc.to_le_bytes());
    sector
}

enum SlotParse {
    Absent,
    Header(FormatHeader),
    Corrupt(&'static str),
}

fn parse_format_slot(plan: &Plan, sector: &[u8; FORMAT_SECTOR_BYTES], slot: u8) -> SlotParse {
    if &sector[0..8] != FORMAT_MAGIC {
        // No journal claim: old data-partition contents
        // a consented format may overwrite.
        return SlotParse::Absent;
    }
    let stored_crc = u32::from_le_bytes([sector[508], sector[509], sector[510], sector[511]]);
    if crc32(&sector[..508]) != stored_crc {
        return SlotParse::Corrupt("header-crc");
    }
    let version = u16::from_le_bytes([sector[8], sector[9]]);
    let state = match sector[10] {
        1 => FormatSlotState::Intent,
        2 => FormatSlotState::Committed,
        _ => return SlotParse::Corrupt("header-fields"),
    };
    let generation = u64::from_le_bytes(sector[12..20].try_into().unwrap());
    let identity = u64::from_le_bytes(sector[20..28].try_into().unwrap());
    let data_first = u64::from_le_bytes(sector[28..36].try_into().unwrap());
    let data_last = u64::from_le_bytes(sector[36..44].try_into().unwrap());
    let esp_index = u16::from_le_bytes([sector[44], sector[45]]);
    let boot_size = u32::from_le_bytes(sector[46..50].try_into().unwrap());
    let boot_digest = u64::from_le_bytes(sector[50..58].try_into().unwrap());
    let recorded_capacity = u32::from_le_bytes(sector[58..62].try_into().unwrap());
    let (Some(esp), Some(data)) = (plan.esp, plan.data) else {
        return SlotParse::Corrupt("header-fields");
    };
    if version != FORMAT_VERSION
        || sector[11] != slot
        || generation == 0
        || sector[62..508].iter().any(|&byte| byte != 0)
    {
        return SlotParse::Corrupt("header-fields");
    }
    if identity != plan.identity
        || data_first != data.first_lba
        || data_last != data.last_lba
        || esp_index != esp.index
        || boot_size != plan.boot_size
        || boot_digest != plan.boot_digest
    {
        return SlotParse::Corrupt("identity-mismatch");
    }
    // STO-18: zero is a legacy 16-slot header; any
    // other recorded capacity must be in range and fit
    // the partition it claims, else corrupt. It is
    // never reinterpreted upward.
    let slot_capacity = if recorded_capacity == 0 {
        LEGACY_SLOT_CAPACITY
    } else {
        recorded_capacity
    };
    if slot_capacity < LEGACY_SLOT_CAPACITY
        || slot_capacity > MAX_SLOT_CAPACITY
        || u64::from(slot_capacity) > data.size_sectors().saturating_sub(2)
    {
        return SlotParse::Corrupt("capacity");
    }
    SlotParse::Header(FormatHeader {
        state,
        slot,
        generation,
        slot_capacity,
    })
}

/// Classify both header slots against a ready plan.
/// Sequence written by the guest: intent A, flush,
/// committed B, flush, readback, committed A, flush,
/// readback. Any power-loss point therefore leaves
/// none, intent-only, or a committed slot; anything
/// else is corrupt and blocks writes.
pub fn classify_format(
    plan: &Plan,
    slot_a: &[u8; FORMAT_SECTOR_BYTES],
    slot_b: &[u8; FORMAT_SECTOR_BYTES],
) -> FormatState {
    if !plan.ready {
        return FormatState::Blocked;
    }
    let a = parse_format_slot(plan, slot_a, 0);
    let b = parse_format_slot(plan, slot_b, 1);
    match (a, b) {
        (SlotParse::Corrupt(reason), _) | (_, SlotParse::Corrupt(reason)) => {
            FormatState::Corrupt { reason }
        }
        (SlotParse::Absent, SlotParse::Absent) => FormatState::None,
        (SlotParse::Header(header), SlotParse::Absent)
        | (SlotParse::Absent, SlotParse::Header(header)) => match header.state {
            FormatSlotState::Intent => FormatState::Intent {
                generation: header.generation,
                slot_capacity: header.slot_capacity,
            },
            FormatSlotState::Committed => FormatState::Formatted {
                generation: header.generation,
                slot_capacity: header.slot_capacity,
            },
        },
        (SlotParse::Header(first), SlotParse::Header(second)) => {
            if first.generation != second.generation {
                return FormatState::Corrupt {
                    reason: "generation-mismatch",
                };
            }
            if first.slot_capacity != second.slot_capacity {
                return FormatState::Corrupt {
                    reason: "capacity-mismatch",
                };
            }
            match (first.state, second.state) {
                (FormatSlotState::Intent, FormatSlotState::Intent) => FormatState::Intent {
                    generation: first.generation,
                    slot_capacity: first.slot_capacity,
                },
                _ => FormatState::Formatted {
                    generation: first.generation,
                    slot_capacity: first.slot_capacity,
                },
            }
        }
    }
}

/// Generation a consented format would write, or
/// `None` when the state refuses (already formatted,
/// corrupt, or blocked plan). Intent completes at its
/// own generation; none starts generation 1.
pub fn format_generation(state: FormatState) -> Option<u64> {
    match state {
        FormatState::None => Some(1),
        FormatState::Intent { generation, .. } => Some(generation),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPACITY: u64 = 200_000;
    const ESP_FIRST: u64 = 2048;
    const ESP_LAST: u64 = 18431;
    const DATA_FIRST: u64 = 18432;

    fn partition(index: u16, class: Class, first: u64, last: u64, unique: u8) -> Partition {
        let mut unique_guid = [0u8; 16];
        unique_guid[0] = unique;
        Partition {
            index,
            class,
            first_lba: first,
            last_lba: last,
            type_guid: [class.code(); 16],
            unique_guid,
        }
    }

    fn esp() -> Partition {
        partition(0, Class::Esp, ESP_FIRST, ESP_LAST, 1)
    }

    fn data() -> Partition {
        partition(
            1,
            Class::Data,
            DATA_FIRST,
            DATA_FIRST + MIN_DATA_SECTORS - 1,
            2,
        )
    }

    fn disk(count: u16) -> Disk {
        Disk {
            capacity_sectors: CAPACITY,
            disk_guid: [0xa0; 16],
            partition_count: count,
        }
    }

    fn boot() -> Boot {
        Boot {
            fat_ok: true,
            verified: true,
            size: 1500,
            digest: 0x1234_5678_9abc_def0,
        }
    }

    fn blockers(plan: &Plan) -> Vec<&'static str> {
        plan.blockers[..plan.blockers_len]
            .iter()
            .flatten()
            .map(|blocker| blocker.as_str())
            .collect()
    }

    #[test]
    fn ready_plan_and_consent_gate() {
        let plan = evaluate(&disk(2), &[esp(), data()], &boot());
        assert!(plan.ready);
        assert_eq!(plan.blockers_len, 0);
        assert_eq!(plan.esp.unwrap().index, 0);
        assert_eq!(plan.data.unwrap().index, 1);
        let suffix = confirmation_suffix(plan.identity);
        assert_eq!(
            check_consent(&plan, CONSENT_PHRASE, &suffix),
            Consent::Accepted
        );
        assert_eq!(Consent::Accepted.as_str(), "consent=accepted");
        assert_eq!(
            check_consent(&plan, b"install zyros", &suffix),
            Consent::Refused
        );
        assert_eq!(
            check_consent(&plan, CONSENT_PHRASE, b"00000000"),
            Consent::Refused
        );
        assert_eq!(
            check_consent(&plan, CONSENT_PHRASE, &suffix[..7]),
            Consent::Refused
        );
        // STO-17: repair consent is a distinct phrase;
        // neither phrase replays as the other.
        assert_eq!(
            check_repair_consent(&plan, REPAIR_CONSENT_PHRASE, &suffix),
            Consent::Accepted
        );
        assert_eq!(
            check_repair_consent(&plan, CONSENT_PHRASE, &suffix),
            Consent::Refused
        );
        assert_eq!(
            check_consent(&plan, REPAIR_CONSENT_PHRASE, &suffix),
            Consent::Refused
        );
        assert_eq!(
            check_repair_consent(&plan, REPAIR_CONSENT_PHRASE, b"00000000"),
            Consent::Refused
        );
    }

    #[test]
    fn identity_binds_layout_and_bootloader() {
        let base = evaluate(&disk(2), &[esp(), data()], &boot()).identity;
        let mut other_disk = disk(2);
        other_disk.disk_guid[0] ^= 1;
        assert_ne!(
            evaluate(&other_disk, &[esp(), data()], &boot()).identity,
            base
        );
        let mut moved = data();
        moved.last_lba += 1;
        assert_ne!(evaluate(&disk(2), &[esp(), moved], &boot()).identity, base);
        let mut other_boot = boot();
        other_boot.digest ^= 1;
        assert_ne!(
            evaluate(&disk(2), &[esp(), data()], &other_boot).identity,
            base
        );
        let mut renamed = data();
        renamed.unique_guid[0] = 9;
        assert_ne!(
            evaluate(&disk(2), &[esp(), renamed], &boot()).identity,
            base
        );
    }

    #[test]
    fn esp_and_boot_blockers() {
        let no_esp = evaluate(&disk(1), &[data()], &boot());
        assert_eq!(blockers(&no_esp), ["no-esp"]);
        let mut second_esp = esp();
        second_esp.index = 2;
        second_esp.first_lba = DATA_FIRST + MIN_DATA_SECTORS;
        second_esp.last_lba = second_esp.first_lba + 100;
        second_esp.unique_guid[0] = 3;
        let multiple = evaluate(&disk(3), &[esp(), data(), second_esp], &boot());
        assert_eq!(blockers(&multiple), ["multiple-esp"]);
        let unverified = evaluate(&disk(2), &[esp(), data()], &Boot::UNVERIFIED);
        assert_eq!(blockers(&unverified), ["boot-unverified"]);
        assert!(!unverified.ready);
        let suffix = confirmation_suffix(unverified.identity);
        assert_eq!(
            check_consent(&unverified, CONSENT_PHRASE, &suffix),
            Consent::Refused
        );
    }

    #[test]
    fn data_blockers() {
        let none = evaluate(&disk(1), &[esp()], &boot());
        assert_eq!(blockers(&none), ["no-data-partition"]);
        let small = partition(1, Class::Data, DATA_FIRST, DATA_FIRST + 1023, 2);
        let too_small = evaluate(&disk(2), &[esp(), small], &boot());
        assert_eq!(blockers(&too_small), ["data-too-small"]);
        assert!(too_small.data.is_none());
        let mut second = data();
        second.index = 2;
        second.first_lba = DATA_FIRST + MIN_DATA_SECTORS;
        second.last_lba = second.first_lba + MIN_DATA_SECTORS - 1;
        second.unique_guid[0] = 3;
        let mut big_disk = disk(3);
        big_disk.capacity_sectors = second.last_lba + 1000;
        let multiple = evaluate(&big_disk, &[esp(), data(), second], &boot());
        assert_eq!(blockers(&multiple), ["multiple-data-candidates"]);
        assert!(multiple.data.is_none());
        // One eligible plus one small data partition is
        // still exactly one candidate.
        let mut small_tail = small;
        small_tail.index = 2;
        small_tail.first_lba = DATA_FIRST + MIN_DATA_SECTORS;
        small_tail.last_lba = small_tail.first_lba + 1023;
        small_tail.unique_guid[0] = 3;
        let ready = evaluate(&disk(3), &[esp(), data(), small_tail], &boot());
        assert!(ready.ready);
    }

    #[test]
    fn structural_blockers() {
        let truncated = evaluate(&disk(5), &[esp(), data()], &boot());
        assert_eq!(blockers(&truncated), ["partition-list-truncated"]);
        let mut overlapping = data();
        overlapping.first_lba = ESP_LAST;
        let overlap = evaluate(&disk(2), &[esp(), overlapping], &boot());
        assert!(blockers(&overlap).contains(&"partition-overlap"));
        let mut out_of_range = data();
        out_of_range.last_lba = CAPACITY;
        let range = evaluate(&disk(2), &[esp(), out_of_range], &boot());
        assert!(blockers(&range).contains(&"partition-range"));
        let unknown = partition(
            2,
            Class::Other,
            DATA_FIRST + MIN_DATA_SECTORS,
            DATA_FIRST + MIN_DATA_SECTORS + 100,
            3,
        );
        let with_unknown = evaluate(&disk(3), &[esp(), data(), unknown], &boot());
        assert_eq!(blockers(&with_unknown), ["unknown-partition"]);
    }

    #[test]
    fn streaming_beyond_four_with_reserved_ready() {
        // STO-06: ESP + data + three reserved = five
        // partitions, ready; streamed and slice
        // evaluation agree, identity included.
        let base = DATA_FIRST + MIN_DATA_SECTORS;
        let layout = [
            esp(),
            data(),
            partition(2, Class::Reserved, base, base + 2047, 3),
            partition(3, Class::Reserved, base + 2048, base + 4095, 4),
            partition(4, Class::Reserved, base + 4096, base + 6143, 5),
        ];
        let mut big_disk = disk(5);
        big_disk.capacity_sectors = base + 8192;
        let sliced = evaluate(&big_disk, &layout, &boot());
        assert!(sliced.ready);
        assert_eq!(sliced.partition_count, 5);
        assert_eq!(sliced.reserved_count, 3);
        let mut builder = PlanBuilder::new(big_disk.capacity_sectors, big_disk.disk_guid);
        for partition in layout {
            builder.observe(partition);
        }
        let streamed = builder.finish(Some(5), &boot());
        assert_eq!(streamed, sliced);
        // An unknown fifth partition still blocks.
        let mut unknown_layout = layout;
        unknown_layout[4].class = Class::Other;
        let blocked = evaluate(&big_disk, &unknown_layout, &boot());
        assert_eq!(blockers(&blocked), ["unknown-partition"]);
        assert_eq!(blocked.unknown_count, 1);
        assert_ne!(blocked.identity, sliced.identity);
        // Incomplete scan blocks as truncated.
        let mut builder = PlanBuilder::new(big_disk.capacity_sectors, big_disk.disk_guid);
        for partition in &layout[..4] {
            builder.observe(*partition);
        }
        let incomplete = builder.finish(Some(5), &boot());
        assert!(blockers(&incomplete).contains(&"partition-list-truncated"));
        assert!(!incomplete.ready);
    }

    #[test]
    fn steps_are_bounded_and_dry_run() {
        assert_eq!(
            PLAN_STEPS,
            [
                "verify-identity",
                "preserve-esp",
                "format-data",
                "write-store-identity",
                "verify-readback"
            ]
        );
        assert_eq!(MIN_DATA_SECTORS, 131_072);
    }

    #[test]
    fn format_journal_power_loss_states() {
        let plan = evaluate(&disk(2), &[esp(), data()], &boot());
        let zero = [0u8; FORMAT_SECTOR_BYTES];
        assert_eq!(classify_format(&plan, &zero, &zero), FormatState::None);
        assert_eq!(format_generation(FormatState::None), Some(1));
        // Old filesystem contents without the magic are
        // still none: consent may overwrite the headers.
        let mut old = [0x5au8; FORMAT_SECTOR_BYTES];
        old[0..8].copy_from_slice(b"OLDDATA!");
        assert_eq!(classify_format(&plan, &old, &old), FormatState::None);
        let intent_a = encode_format_header(&plan, FormatSlotState::Intent, 0, 1);
        assert_eq!(
            classify_format(&plan, &intent_a, &zero),
            FormatState::Intent {
                generation: 1,
                slot_capacity: 1024,
            }
        );
        assert_eq!(
            format_generation(FormatState::Intent {
                generation: 7,
                slot_capacity: 1024,
            }),
            Some(7)
        );
        let committed_b = encode_format_header(&plan, FormatSlotState::Committed, 1, 1);
        assert_eq!(
            classify_format(&plan, &intent_a, &committed_b),
            FormatState::Formatted {
                generation: 1,
                slot_capacity: 1024,
            }
        );
        let committed_a = encode_format_header(&plan, FormatSlotState::Committed, 0, 1);
        assert_eq!(
            classify_format(&plan, &committed_a, &committed_b),
            FormatState::Formatted {
                generation: 1,
                slot_capacity: 1024,
            }
        );
        assert_eq!(
            format_generation(FormatState::Formatted {
                generation: 1,
                slot_capacity: 1024,
            }),
            None
        );
    }

    #[test]
    fn format_journal_corruption_blocks() {
        let plan = evaluate(&disk(2), &[esp(), data()], &boot());
        let zero = [0u8; FORMAT_SECTOR_BYTES];
        let mut torn = encode_format_header(&plan, FormatSlotState::Committed, 1, 1);
        torn[20] ^= 1;
        assert_eq!(
            classify_format(&plan, &zero, &torn),
            FormatState::Corrupt {
                reason: "header-crc"
            }
        );
        // A header for another identity (valid CRC) is a
        // mismatch, never a format target.
        let mut other_boot = boot();
        other_boot.digest ^= 1;
        let other = evaluate(&disk(2), &[esp(), data()], &other_boot);
        let foreign = encode_format_header(&other, FormatSlotState::Intent, 0, 1);
        assert_eq!(
            classify_format(&plan, &foreign, &zero),
            FormatState::Corrupt {
                reason: "identity-mismatch"
            }
        );
        let intent_a = encode_format_header(&plan, FormatSlotState::Intent, 0, 1);
        let committed_b2 = encode_format_header(&plan, FormatSlotState::Committed, 1, 2);
        assert_eq!(
            classify_format(&plan, &intent_a, &committed_b2),
            FormatState::Corrupt {
                reason: "generation-mismatch"
            }
        );
        // Wrong slot byte with repaired CRC.
        let mut wrong_slot = intent_a;
        wrong_slot[11] = 1;
        let crc = crc32(&wrong_slot[..508]);
        wrong_slot[508..512].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(
            classify_format(&plan, &wrong_slot, &zero),
            FormatState::Corrupt {
                reason: "header-fields"
            }
        );
        let blocked = evaluate(&disk(1), &[esp()], &boot());
        assert_eq!(
            classify_format(&blocked, &intent_a, &zero),
            FormatState::Blocked
        );
        assert_eq!(format_generation(FormatState::Blocked), None);
    }
    #[test]
    fn sto18_recorded_capacity_and_legacy_header() {
        let plan = evaluate(&disk(2), &[esp(), data()], &boot());
        // 64 MiB data partition derives the 1024 cap.
        assert_eq!(derived_slot_capacity(&plan), 1024);
        let zero = [0u8; FORMAT_SECTOR_BYTES];
        // Legacy header: zero capacity field, valid CRC,
        // mounts as exactly 16 and is never widened.
        let mut legacy = encode_format_header(&plan, FormatSlotState::Committed, 0, 1);
        legacy[58..62].copy_from_slice(&0u32.to_le_bytes());
        let crc = crc32(&legacy[..508]);
        legacy[508..512].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(
            classify_format(&plan, &legacy, &zero),
            FormatState::Formatted {
                generation: 1,
                slot_capacity: 16,
            }
        );
        // Out-of-range recorded capacity is corrupt.
        let mut bad = encode_format_header(&plan, FormatSlotState::Committed, 0, 1);
        bad[58..62].copy_from_slice(&2048u32.to_le_bytes());
        let crc = crc32(&bad[..508]);
        bad[508..512].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(
            classify_format(&plan, &bad, &zero),
            FormatState::Corrupt { reason: "capacity" }
        );
        // Slots disagreeing on capacity are corrupt.
        let a = encode_format_header(&plan, FormatSlotState::Committed, 0, 1);
        let mut legacy_b = encode_format_header(&plan, FormatSlotState::Committed, 1, 1);
        legacy_b[58..62].copy_from_slice(&0u32.to_le_bytes());
        let crc = crc32(&legacy_b[..508]);
        legacy_b[508..512].copy_from_slice(&crc.to_le_bytes());
        assert_eq!(
            classify_format(&plan, &a, &legacy_b),
            FormatState::Corrupt {
                reason: "capacity-mismatch"
            }
        );
    }
}
