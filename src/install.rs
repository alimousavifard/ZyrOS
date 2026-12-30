// SPDX-License-Identifier: MIT OR Apache-2.0
//! STO-05 (ADR-138) + STO-06 (ADR-139): target-disk
//! identity and dry-run install plan model, streamed
//! over up to all 128 GPT entries.
//!
//! Pure, allocation-free and standalone via
//! `rustc --edition 2021 --test src/install.rs`, like
//! the GPT and FAT models. Inputs are the read-only
//! facts STO-02/03/04 already proved: disk capacity and
//! GUID, the reported GPT partitions with type/unique
//! GUIDs, and whether the ESP FAT volume and its
//! `EFI/BOOT/BOOTX64.EFI` verified. The output is a
//! plan evaluation only: identity digest, classed
//! blockers, and the enumerated steps a future
//! installer would take. Nothing here authorises or
//! performs a write; there is deliberately no execution
//! path in this increment, and even a correct operator
//! consent token only yields
//! `consent=accepted execution=unavailable-dry-run`.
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
/// Exact phrase a future destructive execution would
/// require alongside the identity confirmation suffix.
// Host-model surface until an execution command exists.
#[allow(dead_code)]
pub const CONSENT_PHRASE: &[u8] = b"INSTALL ZYROS";
/// Enumerated future steps; the last three are NOT
/// executed by this increment.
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
    pub fn new(capacity_sectors: u64, disk_guid: [u8; 16]) -> Self {
        let mut digest = Fnv1a64::new();
        digest.update(b"zyros-install-plan-v2\0");
        digest.u64(capacity_sectors);
        digest.update(&disk_guid);
        Self {
            capacity_sectors,
            digest,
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
        }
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
    pub fn finish(mut self, expected_count: Option<u16>, boot: &Boot) -> Plan {
        self.digest.u16(self.seen);
        self.digest
            .update(&[u8::from(boot.fat_ok), u8::from(boot.verified)]);
        self.digest.u32(boot.size);
        self.digest.u64(boot.digest);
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
            identity: self.digest.0,
            ready: blockers_len == 0,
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

/// Consent outcome. Acceptance still cannot execute:
/// this increment has no destructive path at all.
// Host-model surface until an execution command exists.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consent {
    AcceptedDryRun,
    Refused,
}

impl Consent {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AcceptedDryRun => "consent=accepted execution=unavailable-dry-run",
            Self::Refused => "consent=refused execution=unavailable-dry-run",
        }
    }
}

/// Check an operator consent attempt against a ready
/// plan: exact phrase plus the identity suffix. The
/// suffix comparison does not early-exit on mismatch.
/// A blocked plan refuses every token.
// Host-model surface until an execution command exists.
#[allow(dead_code)]
pub fn check_consent(plan: &Plan, phrase: &[u8], suffix: &[u8]) -> Consent {
    let expected = confirmation_suffix(plan.identity);
    let mut difference = u8::from(suffix.len() != expected.len());
    for (index, &want) in expected.iter().enumerate() {
        let got = suffix.get(index).copied().unwrap_or(0);
        difference |= got ^ want;
    }
    if plan.ready && phrase == CONSENT_PHRASE && difference == 0 {
        Consent::AcceptedDryRun
    } else {
        Consent::Refused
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
            Consent::AcceptedDryRun
        );
        assert_eq!(
            Consent::AcceptedDryRun.as_str(),
            "consent=accepted execution=unavailable-dry-run"
        );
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
}
