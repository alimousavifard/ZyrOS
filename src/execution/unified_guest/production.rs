// SPDX-License-Identifier: MIT OR Apache-2.0
//! Normal-boot production engine (`run_production`), storage mount scan and progress watchdog (ARCH-01 split of `unified_guest/mod.rs`; behavior unchanged).
#[allow(unused_imports)]
use super::*;

/// Normal-boot engine (ADR-086, AD-05/06 ADR-098):
/// validation runs the four schedpol kernel test workers
/// plus embedded init (pid 1, entity 5); operational runs
/// no test workers (init is entity 1). Both share one FIFO
/// queue on the GATE-01 production root from the first
/// dispatch.
/// Ownership is retained throughout: heap arena and init
/// frames were claimed by the caller, worker stacks are
/// claimed here and forgotten, the guarded stack window
/// was published by the caller's callback, descriptors,
/// syscall gate and this context stay installed. The timer
/// is armed exactly once by the caller's callback (single
/// gate set, no swap) and controlled-stopped by its close
/// callback after every entity is terminal. Returns the
/// exact evidence snapshot; terminal kill/fail return
/// normally for the caller to record (checker rejects),
/// every other failure halts retained via `fail`.
/// Read and scan every storage slot, returning the mounted
/// state. Slots are read one sector at a time: buffering
/// all 16 (8 KiB) in `run_production`, whose frame stays
/// alive across the whole dispatch loop, permanently cost
/// 8 KiB of bootstrap-stack headroom and broke the IRQ
/// replay gate (>= 32 KiB headroom in the normal control).
/// STO-02 (ADR-135): GPT discovery outcome for the
/// boot record. `NotGpt` keeps the legacy store path
/// byte-identical (no extra reads: sectors 0/1 are the
/// mount scan's first two slots).
#[cfg(zyros_runtime)]
#[derive(Clone, Copy)]
// One bounded instance lives across the boot records;
// boxing would need an allocation before the heap is
// proven, and STO-05 GUIDs widened the Valid variant.
#[allow(clippy::large_enum_variant)]
enum GptOutcome {
    NotGpt,
    Valid(crate::gpt::Gpt),
    /// STO-10 (ADR-143): primary GPT did not validate
    /// (class carried for the boot record) but the
    /// backup GPT at the last LBA validated fully and
    /// agrees with the readable primary fields.
    /// Discovery proceeds read-only; format execution
    /// is refused on a recovered layout.
    Recovered(crate::gpt::Gpt, crate::gpt::GptError, crate::gpt::Header),
    Invalid(crate::gpt::GptError),
}

/// STO-03 (ADR-136): ESP/FAT inspection outcome for the
/// boot record. Only a valid GPT with an ESP partition
/// (STO-06: wherever it sits in the entry array) is
/// inspected, read-only, inside the partitioned mount;
/// writes stay refused either way.
#[cfg(zyros_runtime)]
#[derive(Clone, Copy)]
enum EspOutcome {
    None,
    Valid {
        partition_index: u16,
        cluster_sectors: u16,
        report: crate::fat::RootReport,
        boot: BootOutcome,
    },
    Invalid {
        partition_index: u16,
        error: crate::fat::FatError,
    },
}

/// STO-04 (ADR-137): fixed-path bootloader verification
/// outcome. The FNV-1a digest is integrity evidence for
/// the boot record, not authenticity; writes stay
/// refused either way.
#[cfg(zyros_runtime)]
#[derive(Clone, Copy)]
enum BootOutcome {
    Valid {
        size: u32,
        digest: u64,
        pe: crate::fat::PeInfo,
    },
    Invalid(crate::fat::FatError),
}

/// STO-12 (ADR-145): sector-read source for discovery.
/// The same GPT (incl. backup recovery), ESP/FAT,
/// bootloader and install-plan streaming code runs over
/// virtio-blk (unchanged, demo counters untouched) or
/// over bounded read-only AHCI (STO-12) or NVMe
/// (STO-14) sector reads. Neither disk is ever mounted
/// or written through this abstraction: reads only.
#[cfg(zyros_runtime)]
enum SectorReader<'a> {
    Virtio {
        dev: &'a mut VirtioBlk,
        queue: &'a mut crate::storage::RequestQueue,
    },
    Ahci(&'a mut crate::drivers::ahci::Session),
    Nvme(&'a mut crate::drivers::nvme::Session),
}

#[cfg(zyros_runtime)]
impl SectorReader<'_> {
    fn capacity_sectors(&self) -> u64 {
        match self {
            Self::Virtio { dev, .. } => dev.capacity_sectors,
            Self::Ahci(session) => session.capacity_sectors(),
            Self::Nvme(session) => session.capacity_sectors(),
        }
    }

    fn read(&mut self, lba: u64, sector: &mut [u8; crate::storage::SECTOR_BYTES]) -> bool {
        match self {
            Self::Virtio { dev, queue } => store_execute(
                dev,
                queue,
                crate::storage::BlockOp::Read,
                lba,
                None,
                Some(sector),
            ),
            Self::Ahci(session) => session.read_sector(lba, sector).is_ok(),
            Self::Nvme(session) => session.read_sector(lba, sector).is_ok(),
        }
    }
}

#[cfg(zyros_runtime)]
fn esp_read(
    reader: &mut SectorReader<'_>,
    lba: u64,
    sector: &mut [u8; crate::storage::SECTOR_BYTES],
) -> bool {
    reader.read(lba, sector)
}

/// Read and classify the FAT entry for `cluster`.
#[cfg(zyros_runtime)]
#[inline(never)]
fn esp_chain_step(
    reader: &mut SectorReader<'_>,
    esp_first_lba: u64,
    fat: &crate::fat::Fat32,
    cluster: u32,
    visited: &[u32],
    sector: &mut [u8; crate::storage::SECTOR_BYTES],
) -> Result<crate::fat::ChainStep, crate::fat::FatError> {
    let (fat_sector, entry_offset) = fat.fat_entry_location(cluster);
    if !esp_read(reader, esp_first_lba + fat_sector, sector) {
        return Err(crate::fat::FatError::Truncated);
    }
    let raw = u32::from_le_bytes([
        sector[entry_offset],
        sector[entry_offset + 1],
        sector[entry_offset + 2],
        sector[entry_offset + 3],
    ]);
    crate::fat::chain_step(fat, raw, visited)
}

/// Bounded single-name lookup inside one directory
/// chain (STO-04). Loop detection via the visited set;
/// chain end without a match is `NotFound`.
#[cfg(zyros_runtime)]
#[inline(never)]
fn esp_lookup(
    reader: &mut SectorReader<'_>,
    esp_first_lba: u64,
    fat: &crate::fat::Fat32,
    start_cluster: u32,
    target: &[u8; 11],
    sector: &mut [u8; crate::storage::SECTOR_BYTES],
) -> Result<crate::fat::DirEntryInfo, crate::fat::FatError> {
    if !fat.valid_cluster(start_cluster) {
        return Err(crate::fat::FatError::EntryCluster);
    }
    let mut lookup = crate::fat::DirLookup::new(*fat, target);
    let mut visited = [0u32; crate::fat::MAX_DIR_CLUSTERS];
    let mut visited_len = 0usize;
    let mut cluster = start_cluster;
    loop {
        if visited_len == crate::fat::MAX_DIR_CLUSTERS {
            return Err(crate::fat::FatError::Truncated);
        }
        visited[visited_len] = cluster;
        visited_len += 1;
        let first_sector = esp_first_lba + fat.cluster_sector(cluster);
        for offset in 0..u64::from(fat.cluster_sectors) {
            if !esp_read(reader, first_sector + offset, sector) {
                return Err(crate::fat::FatError::Truncated);
            }
            if let Some(entry) = lookup.feed(sector)? {
                return Ok(entry);
            }
        }
        match esp_chain_step(
            reader,
            esp_first_lba,
            fat,
            cluster,
            &visited[..visited_len],
            sector,
        )? {
            crate::fat::ChainStep::End => return Err(crate::fat::FatError::NotFound),
            crate::fat::ChainStep::Next(next) => cluster = next,
        }
    }
}

/// STO-04: resolve `EFI/BOOT/BOOTX64.EFI`, stream it
/// read-only under the model plan (exact chain length,
/// terminal EOC), digest it, and validate the PE header.
/// Every failure is a classed record; nothing is written.
#[cfg(zyros_runtime)]
#[inline(never)]
fn inspect_boot_file(
    reader: &mut SectorReader<'_>,
    esp_first_lba: u64,
    fat: &crate::fat::Fat32,
    sector: &mut [u8; crate::storage::SECTOR_BYTES],
) -> BootOutcome {
    let invalid = BootOutcome::Invalid;
    let efi = match esp_lookup(
        reader,
        esp_first_lba,
        fat,
        fat.root_cluster,
        crate::fat::BOOT_DIR_EFI,
        sector,
    ) {
        Ok(entry) if entry.is_dir => entry,
        Ok(_) => return invalid(crate::fat::FatError::NotDir),
        Err(error) => return invalid(error),
    };
    let boot = match esp_lookup(
        reader,
        esp_first_lba,
        fat,
        efi.first_cluster,
        crate::fat::BOOT_DIR_BOOT,
        sector,
    ) {
        Ok(entry) if entry.is_dir => entry,
        Ok(_) => return invalid(crate::fat::FatError::NotDir),
        Err(error) => return invalid(error),
    };
    let file = match esp_lookup(
        reader,
        esp_first_lba,
        fat,
        boot.first_cluster,
        crate::fat::BOOT_FILE_NAME,
        sector,
    ) {
        Ok(entry) => entry,
        Err(error) => return invalid(error),
    };
    let plan = match crate::fat::plan_boot_file(fat, &file) {
        Ok(plan) => plan,
        Err(error) => return invalid(error),
    };
    let mut digest = crate::fat::Fnv1a64::new();
    let mut header = [0u8; crate::fat::PE_HEADER_BYTES];
    let mut header_len = 0usize;
    let mut remaining = u64::from(plan.size);
    let mut cluster = plan.first_cluster;
    for index in 0..plan.needed_clusters {
        let first_sector = esp_first_lba + fat.cluster_sector(cluster);
        for offset in 0..u64::from(fat.cluster_sectors) {
            if remaining == 0 {
                break;
            }
            if !esp_read(reader, first_sector + offset, sector) {
                return invalid(crate::fat::FatError::Truncated);
            }
            let take = remaining.min(crate::storage::SECTOR_BYTES as u64) as usize;
            digest.update(&sector[..take]);
            if header_len < header.len() {
                let copy = take.min(header.len() - header_len);
                header[header_len..header_len + copy].copy_from_slice(&sector[..copy]);
                header_len += copy;
            }
            remaining -= take as u64;
        }
        // No visited set for the file chain: the exact
        // needed-cluster count plus terminal EOC below
        // excludes accepted loops (see fat::BootFilePlan).
        match esp_chain_step(reader, esp_first_lba, fat, cluster, &[], sector) {
            Ok(crate::fat::ChainStep::Next(next)) => {
                if index + 1 == plan.needed_clusters {
                    return invalid(crate::fat::FatError::ChainExtra);
                }
                cluster = next;
            }
            Ok(crate::fat::ChainStep::End) => {
                if index + 1 != plan.needed_clusters {
                    return invalid(crate::fat::FatError::Truncated);
                }
            }
            Err(error) => return invalid(error),
        }
    }
    match crate::fat::parse_pe(&header, plan.size) {
        Ok(pe) => BootOutcome::Valid {
            size: plan.size,
            digest: digest.finish(),
            pe,
        },
        Err(error) => invalid(error),
    }
}

/// Read-only ESP inspection: BPB, then the root cluster
/// chain through the FAT, bounded at
/// `fat::MAX_ROOT_CLUSTERS` clusters. Every read goes
/// through the existing single-sector store path; a
/// failed read is a classed truncation, never a halt,
/// because the partitioned mount is already the safe
/// degraded state.
#[cfg(zyros_runtime)]
#[inline(never)]
fn inspect_esp(
    reader: &mut SectorReader<'_>,
    gpt: &crate::gpt::Gpt,
    sector: &mut [u8; crate::storage::SECTOR_BYTES],
) -> EspOutcome {
    let Some(esp) = gpt.esp else {
        return EspOutcome::None;
    };
    let invalid = |error| EspOutcome::Invalid {
        partition_index: esp.index,
        error,
    };
    let partition_sectors = esp.last_lba - esp.first_lba + 1;
    if !reader.read(esp.first_lba, sector) {
        return invalid(crate::fat::FatError::Truncated);
    }
    let fat = match crate::fat::parse_bpb(sector, partition_sectors) {
        Ok(fat) => fat,
        Err(error) => return invalid(error),
    };
    let mut scanner = crate::fat::RootScanner::new(fat);
    let mut visited = [0u32; crate::fat::MAX_ROOT_CLUSTERS];
    let mut visited_len = 0usize;
    let mut cluster = fat.root_cluster;
    loop {
        if visited_len == crate::fat::MAX_ROOT_CLUSTERS {
            scanner.report.truncated = true;
            break;
        }
        visited[visited_len] = cluster;
        visited_len += 1;
        let first_sector = esp.first_lba + fat.cluster_sector(cluster);
        let mut ended = false;
        for offset in 0..u64::from(fat.cluster_sectors) {
            if !reader.read(first_sector + offset, sector) {
                return invalid(crate::fat::FatError::Truncated);
            }
            match scanner.feed(sector) {
                Ok(true) => {}
                Ok(false) => {
                    ended = true;
                    break;
                }
                Err(error) => return invalid(error),
            }
        }
        if ended {
            break;
        }
        let (fat_sector, entry_offset) = fat.fat_entry_location(cluster);
        if !reader.read(esp.first_lba + fat_sector, sector) {
            return invalid(crate::fat::FatError::Truncated);
        }
        let raw = u32::from_le_bytes([
            sector[entry_offset],
            sector[entry_offset + 1],
            sector[entry_offset + 2],
            sector[entry_offset + 3],
        ]);
        match crate::fat::chain_step(&fat, raw, &visited[..visited_len]) {
            Ok(crate::fat::ChainStep::End) => break,
            Ok(crate::fat::ChainStep::Next(next)) => cluster = next,
            Err(error) => return invalid(error),
        }
    }
    let boot = inspect_boot_file(reader, esp.first_lba, &fat, sector);
    EspOutcome::Valid {
        partition_index: esp.index,
        cluster_sectors: fat.cluster_sectors,
        report: scanner.report,
        boot,
    }
}

/// STO-06/10: stream one validated header's entry
/// array into the bounded install-plan builder (reset
/// in the static workspace first) and finish the GPT
/// validation. The builder is discarded by the caller
/// unless this returns Ok: a later entries-CRC failure
/// invalidates everything streamed. `inline(never)`
/// keeps the validator's range array out of the
/// mount/production frames (bootstrap-stack gate).
#[cfg(zyros_runtime)]
#[inline(never)]
fn validate_gpt_entries(
    reader: &mut SectorReader<'_>,
    header: crate::gpt::Header,
    sector: &mut [u8; crate::storage::SECTOR_BYTES],
) -> Result<crate::gpt::Gpt, crate::gpt::GptError> {
    let mut validator = crate::gpt::EntriesValidator::new(header, reader.capacity_sectors());
    install_workspace()
        .builder
        .reset(reader.capacity_sectors(), header.disk_guid);
    for offset in 0..header.entry_array_sectors() {
        if !reader.read(header.entries_lba + offset, sector) {
            return Err(crate::gpt::GptError::Truncated);
        }
        validator.feed_observed(sector, &mut |partition| {
            install_workspace()
                .builder
                .observe(crate::install::Partition {
                    index: partition.index,
                    class: match partition.class {
                        crate::gpt::PartitionClass::Esp => crate::install::Class::Esp,
                        crate::gpt::PartitionClass::Data => crate::install::Class::Data,
                        crate::gpt::PartitionClass::Reserved => crate::install::Class::Reserved,
                        crate::gpt::PartitionClass::Other => crate::install::Class::Other,
                    },
                    first_lba: partition.first_lba,
                    last_lba: partition.last_lba,
                    type_guid: partition.type_guid,
                    unique_guid: partition.unique_guid,
                });
        });
    }
    validator.finish()
}

/// STO-10 (ADR-143): read-only backup GPT recovery.
/// Only attempted when the primary header or its entry
/// array did not validate. The backup header must sit
/// at the last LBA, point back at LBA 1, validate with
/// the same bounded parser, and agree with the
/// readable primary fields; any failure keeps the
/// original primary error class and the partitioned
/// refusal, byte-identical media.
#[cfg(zyros_runtime)]
#[inline(never)]
fn recover_backup_gpt(
    reader: &mut SectorReader<'_>,
    primary: &[u8; crate::storage::SECTOR_BYTES],
    primary_error: crate::gpt::GptError,
    sector: &mut [u8; crate::storage::SECTOR_BYTES],
) -> GptOutcome {
    let invalid = GptOutcome::Invalid(primary_error);
    if reader.capacity_sectors() < 3 {
        return invalid;
    }
    if !reader.read(reader.capacity_sectors() - 1, sector) {
        return invalid;
    }
    let header = match crate::gpt::parse_backup_header(sector, reader.capacity_sectors()) {
        Ok(header) => header,
        Err(_) => return invalid,
    };
    if crate::gpt::backup_consistent(primary, &header, reader.capacity_sectors()).is_err() {
        return GptOutcome::Invalid(crate::gpt::GptError::BackupMismatch);
    }
    match validate_gpt_entries(reader, header, sector) {
        Ok(gpt) => GptOutcome::Recovered(gpt, primary_error, header),
        Err(_) => invalid,
    }
}

/// STO-02/10/12: shared partitioned-disk discovery
/// over any sector-read source: primary GPT, backup
/// recovery, ESP/FAT + bootloader inspection, and
/// install-plan streaming into the static builder.
/// Read failures surface as classed truncations and
/// the builder is only trusted when this returns a
/// valid/recovered outcome (fail-closed).
#[cfg(zyros_runtime)]
#[inline(never)]
fn discover_partitioned(
    reader: &mut SectorReader<'_>,
    second: &[u8; crate::storage::SECTOR_BYTES],
    sector: &mut [u8; crate::storage::SECTOR_BYTES],
) -> (GptOutcome, EspOutcome, bool) {
    let outcome = match crate::gpt::parse_header(second, reader.capacity_sectors()) {
        Ok(header) => match validate_gpt_entries(reader, header, sector) {
            Ok(gpt) => GptOutcome::Valid(gpt),
            Err(error) => recover_backup_gpt(reader, second, error, sector),
        },
        Err(error) => recover_backup_gpt(reader, second, error, sector),
    };
    let plan_builder_ready = matches!(
        outcome,
        GptOutcome::Valid(_) | GptOutcome::Recovered(_, _, _)
    );
    let esp_outcome = match &outcome {
        GptOutcome::Valid(gpt) | GptOutcome::Recovered(gpt, _, _) => {
            inspect_esp(reader, gpt, sector)
        }
        _ => EspOutcome::None,
    };
    (outcome, esp_outcome, plan_builder_ready)
}

/// STO-12 (ADR-145): finish an install plan from a
/// discovery outcome, shared by virtio and AHCI. The
/// builder streamed during discovery is consumed here.
#[cfg(zyros_runtime)]
#[inline(never)]
fn finish_install_plan(
    gpt_outcome: &GptOutcome,
    esp_outcome: &EspOutcome,
    plan_builder_ready: bool,
) -> Option<crate::install::Plan> {
    install_workspace().repair_pending = None;
    match (gpt_outcome, plan_builder_ready) {
        (GptOutcome::Valid(gpt), true) | (GptOutcome::Recovered(gpt, _, _), true) => {
            let boot = match esp_outcome {
                EspOutcome::Valid {
                    boot: BootOutcome::Valid { size, digest, .. },
                    ..
                } => crate::install::Boot {
                    fat_ok: true,
                    verified: true,
                    size: *size,
                    digest: *digest,
                },
                EspOutcome::Valid { .. } => crate::install::Boot {
                    fat_ok: true,
                    ..crate::install::Boot::UNVERIFIED
                },
                _ => crate::install::Boot::UNVERIFIED,
            };
            let mut plan = install_workspace().builder.finish(Some(gpt.count), &boot);
            // STO-10: recovered layouts may mount an
            // existing formatted store but never format.
            plan.recovered = matches!(gpt_outcome, GptOutcome::Recovered(_, _, _));
            // STO-17: stage the validated backup header
            // for consent-gated primary repair; the
            // caller moves it into its source slot.
            if let GptOutcome::Recovered(_, _, backup) = gpt_outcome {
                install_workspace().repair_pending = Some(RepairInfo {
                    identity: plan.identity,
                    backup: *backup,
                });
            }
            Some(plan)
        }
        _ => None,
    }
}

/// STO-12/14 (ADR-145/147): GPT/ESP/install-plan
/// discovery over read-only AHCI or NVMe sector
/// reads. Returns the sector-0/1 boot classification
/// plus the plan (when discovery validated) marked
/// with the matching read-only flag; the disk is
/// never mounted or written. A latched read failure
/// mid-scan discards the plan fail-closed (the
/// builder is only trusted on a valid outcome).
#[cfg(zyros_runtime)]
#[inline(never)]
fn ahci_discovery(
    session: &mut crate::drivers::ahci::Session,
    sector: &mut [u8; crate::storage::SECTOR_BYTES],
) -> Result<(&'static str, Option<crate::install::Plan>), crate::drivers::ahci::AhciClass> {
    let mut first = [0u8; crate::storage::SECTOR_BYTES];
    let mut second = [0u8; crate::storage::SECTOR_BYTES];
    session.read_sector(0, &mut first)?;
    session.read_sector(1, &mut second)?;
    let (protective, mbr) = crate::drivers::ahci::sector0_flags(&first);
    let boot_class = crate::drivers::ahci::classify_flags(protective, mbr, &second);
    if !protective {
        return Ok((boot_class, None));
    }
    let mut reader = SectorReader::Ahci(session);
    let plan = readonly_discovery(&mut reader, &second, sector, "ahci", "ahci").map(|mut plan| {
        plan.ahci_source = true;
        plan
    });
    Ok((boot_class, plan))
}

#[cfg(zyros_runtime)]
#[inline(never)]
fn nvme_discovery(
    session: &mut crate::drivers::nvme::Session,
    sector: &mut [u8; crate::storage::SECTOR_BYTES],
) -> Result<(&'static str, Option<crate::install::Plan>), crate::drivers::nvme::NvmeClass> {
    let mut first = [0u8; crate::storage::SECTOR_BYTES];
    let mut second = [0u8; crate::storage::SECTOR_BYTES];
    session.read_sector(0, &mut first)?;
    session.read_sector(1, &mut second)?;
    let (protective, mbr) = crate::drivers::ahci::sector0_flags(&first);
    let boot_class = crate::drivers::ahci::classify_flags(protective, mbr, &second);
    if !protective {
        return Ok((boot_class, None));
    }
    let mut reader = SectorReader::Nvme(session);
    let plan = readonly_discovery(&mut reader, &second, sector, "nvme", "nvme").map(|mut plan| {
        plan.nvme_source = true;
        plan
    });
    Ok((boot_class, plan))
}

#[cfg(zyros_runtime)]
#[inline(never)]
fn readonly_discovery(
    reader: &mut SectorReader<'_>,
    second: &[u8; crate::storage::SECTOR_BYTES],
    sector: &mut [u8; crate::storage::SECTOR_BYTES],
    source: &str,
    class: &str,
) -> Option<crate::install::Plan> {
    let (gpt_outcome, esp_outcome, plan_builder_ready) =
        discover_partitioned(reader, second, sector);
    let plan = finish_install_plan(&gpt_outcome, &esp_outcome, plan_builder_ready);
    // STO-17: bind repair facts to this source slot.
    let slot = if source == "ahci" { 1 } else { 2 };
    install_workspace().repair[slot] = install_workspace().repair_pending.take();
    print_readonly_discovery(source, class, &gpt_outcome, &esp_outcome, plan);
    plan
}

/// STO-12/14: bounded read-only discovery records,
/// mirroring the virtio GPT/ESP/install-plan records
/// with the source name and read-only refusal class.
#[cfg(zyros_runtime)]
#[inline(never)]
fn print_readonly_discovery(
    source: &str,
    class: &str,
    gpt_outcome: &GptOutcome,
    esp_outcome: &EspOutcome,
    plan: Option<crate::install::Plan>,
) {
    match gpt_outcome {
        GptOutcome::NotGpt => {}
        GptOutcome::Valid(gpt) | GptOutcome::Recovered(gpt, _, _) => {
            serial::write_str("[INFO] GPT source=");
            serial::write_str(source);
            serial::write_str(" partitions=");
            serial::write_dec_u64(u64::from(gpt.count));
            for partition in gpt.reported[..gpt.reported_len].iter().flatten() {
                serial::write_str(" p");
                serial::write_dec_u64(u64::from(partition.index));
                serial::write_str("=");
                serial::write_str(partition.class.as_str());
                serial::write_str(":");
                serial::write_dec_u64(partition.first_lba);
                serial::write_str("-");
                serial::write_dec_u64(partition.last_lba);
            }
            if let GptOutcome::Recovered(_, primary_error, _) = gpt_outcome {
                serial::write_str(" gpt=backup-recovered class=");
                serial::write_str(primary_error.as_str());
            }
            serial::write_str(" store=refused class=");
            serial::write_str(class);
            serial::write_str("\r\n");
        }
        GptOutcome::Invalid(error) => {
            serial::write_str("[INFO] GPT source=");
            serial::write_str(source);
            serial::write_str(" invalid class=");
            serial::write_str(error.as_str());
            serial::write_str(" store=refused class=");
            serial::write_str(class);
            serial::write_str("\r\n");
        }
    }
    match esp_outcome {
        EspOutcome::None => {}
        EspOutcome::Valid {
            partition_index,
            cluster_sectors,
            report,
            boot,
        } => {
            serial::write_str("[INFO] ESP source=");
            serial::write_str(source);
            serial::write_str(" p");
            serial::write_dec_u64(u64::from(*partition_index));
            serial::write_str(" fat32 cluster_sectors=");
            serial::write_dec_u64(u64::from(*cluster_sectors));
            serial::write_str(" root_entries=");
            serial::write_dec_u64(u64::from(report.entries));
            serial::write_str(" dirs=");
            serial::write_dec_u64(u64::from(report.dirs));
            serial::write_str(" lfn=");
            serial::write_dec_u64(u64::from(report.lfn_entries));
            if report.truncated {
                serial::write_str(" truncated=1");
            }
            for entry in &report.reported[..report.reported_len] {
                serial::write_str(" ");
                serial::write_bytes(&entry.name[..entry.name_len as usize]);
                serial::write_str(if entry.is_dir { ":dir:" } else { ":file:" });
                serial::write_dec_u64(u64::from(entry.size));
            }
            serial::write_str(" store=refused class=");
            serial::write_str(class);
            serial::write_str("\r\n");
            match boot {
                BootOutcome::Valid { size, digest, pe } => {
                    serial::write_str("[INFO] ESP source=");
                    serial::write_str(source);
                    serial::write_str(" boot EFI/BOOT/BOOTX64.EFI size=");
                    serial::write_dec_u64(u64::from(*size));
                    serial::write_str(" fnv1a64=");
                    serial::write_hex_u64(*digest);
                    serial::write_str(" pe=ok machine=x86_64 subsystem=efi-app sections=");
                    serial::write_dec_u64(u64::from(pe.sections));
                    serial::write_str(" store=refused class=");
                    serial::write_str(class);
                    serial::write_str("\r\n");
                }
                BootOutcome::Invalid(error) => {
                    serial::write_str("[INFO] ESP source=");
                    serial::write_str(source);
                    serial::write_str(" boot invalid class=");
                    serial::write_str(error.as_str());
                    serial::write_str(" store=refused class=");
                    serial::write_str(class);
                    serial::write_str("\r\n");
                }
            }
        }
        EspOutcome::Invalid {
            partition_index,
            error,
        } => {
            serial::write_str("[INFO] ESP source=");
            serial::write_str(source);
            serial::write_str(" p");
            serial::write_dec_u64(u64::from(*partition_index));
            serial::write_str(" invalid class=");
            serial::write_str(error.as_str());
            serial::write_str(" store=refused class=");
            serial::write_str(class);
            serial::write_str("\r\n");
        }
    }
    if let Some(plan) = plan {
        serial::write_str("[INFO] install-plan source=");
        serial::write_str(source);
        serial::write_str(" identity=");
        serial::write_hex_u64(plan.identity);
        serial::write_str(" partitions=");
        serial::write_dec_u64(u64::from(plan.partition_count));
        serial::write_str(" reserved=");
        serial::write_dec_u64(u64::from(plan.reserved_count));
        serial::write_str(" esp=");
        match plan.esp {
            Some(esp) => {
                serial::write_str("p");
                serial::write_dec_u64(u64::from(esp.index));
                serial::write_str(":");
                serial::write_dec_u64(esp.size_sectors());
            }
            None => serial::write_str("none"),
        }
        serial::write_str(" data=");
        match plan.data {
            Some(data) => {
                serial::write_str("p");
                serial::write_dec_u64(u64::from(data.index));
                serial::write_str(":");
                serial::write_dec_u64(data.size_sectors());
            }
            None => serial::write_str("none"),
        }
        if plan.ready {
            serial::write_str(" ready=1 confirm=");
            serial::write_bytes(&crate::install::confirmation_suffix(plan.identity));
        } else {
            serial::write_str(" ready=0 blockers=");
            for (index, blocker) in plan.blockers[..plan.blockers_len]
                .iter()
                .flatten()
                .enumerate()
            {
                if index > 0 {
                    serial::write_str(",");
                }
                serial::write_str(blocker.as_str());
            }
            serial::write_str(" confirm=none");
        }
        // STO-15/16: a ready, non-recovered AHCI or
        // NVMe plan is consent-gated executable;
        // recovered or blocked plans stay refused.
        serial::write_str(if plan.ready && !plan.recovered {
            " execution=consent-gated class="
        } else {
            " execution=refused class="
        });
        serial::write_str(class);
        serial::write_str(" store=refused\r\n");
    }
}

/// STO-15/16: the session operations the install
/// state machine needs, identical for AHCI and NVMe.
/// Errors collapse to `Err(())`: classification lives
/// in the journal/identity state, not the transport.
#[cfg(zyros_runtime)]
trait InstallSession {
    fn read_sector(&mut self, lba: u64, out: &mut [u8; 512]) -> Result<(), ()>;
    fn write_sector(&mut self, lba: u64, data: &[u8; 512]) -> Result<(), ()>;
    fn flush(&mut self) -> Result<(), ()>;
    fn arm_write_window(&mut self, first: u64, end: u64);
}

#[cfg(zyros_runtime)]
impl InstallSession for crate::drivers::ahci::Session {
    fn read_sector(&mut self, lba: u64, out: &mut [u8; 512]) -> Result<(), ()> {
        crate::drivers::ahci::Session::read_sector(self, lba, out).map_err(|_| ())
    }
    fn write_sector(&mut self, lba: u64, data: &[u8; 512]) -> Result<(), ()> {
        crate::drivers::ahci::Session::write_sector(self, lba, data).map_err(|_| ())
    }
    fn flush(&mut self) -> Result<(), ()> {
        crate::drivers::ahci::Session::flush(self).map_err(|_| ())
    }
    fn arm_write_window(&mut self, first: u64, end: u64) {
        crate::drivers::ahci::Session::arm_write_window(self, first, end);
    }
}

#[cfg(zyros_runtime)]
impl InstallSession for crate::drivers::nvme::Session {
    fn read_sector(&mut self, lba: u64, out: &mut [u8; 512]) -> Result<(), ()> {
        crate::drivers::nvme::Session::read_sector(self, lba, out).map_err(|_| ())
    }
    fn write_sector(&mut self, lba: u64, data: &[u8; 512]) -> Result<(), ()> {
        crate::drivers::nvme::Session::write_sector(self, lba, data).map_err(|_| ())
    }
    fn flush(&mut self) -> Result<(), ()> {
        crate::drivers::nvme::Session::flush(self).map_err(|_| ())
    }
    fn arm_write_window(&mut self, first: u64, end: u64) {
        crate::drivers::nvme::Session::arm_write_window(self, first, end);
    }
}

/// STO-15/16 (ADR-148/149): journal classification
/// and, for a formatted journal, store mount + boot
/// append over the AHCI/NVMe session, mirroring
/// STO-07/08/09 on virtio. Returns (journal state,
/// keep session, mounted). The session is kept only
/// for a consent-executable none/intent journal or a
/// writable mounted store; every other state closes
/// it with zero writes. Boot never writes except the
/// mounted store's boot append inside the armed slot
/// window.
#[cfg(zyros_runtime)]
#[inline(never)]
fn session_install_state<S: InstallSession>(
    session: &mut S,
    source: &'static str,
    read_fail: &'static str,
    boot_fail: &'static str,
    plan: crate::install::Plan,
    store_state: &mut crate::storage::StoreState,
) -> (crate::install::FormatState, bool, bool) {
    use crate::arch::x86_64::serial;
    if !plan.ready {
        return (crate::install::FormatState::Blocked, false, false);
    }
    let data = plan.data.expect("ready plan has data");
    let read_a = session
        .read_sector(data.first_lba, &mut install_workspace().sector)
        .is_ok();
    let read_b = read_a
        && session
            .read_sector(data.first_lba + 1, &mut install_workspace().expected)
            .is_ok();
    let state = if read_b {
        let workspace = install_workspace();
        crate::install::classify_format(&plan, &workspace.sector, &workspace.expected)
    } else {
        crate::install::FormatState::Corrupt {
            reason: "header-read",
        }
    };
    let mut mounted = false;
    let mut identity = None;
    if matches!(state, crate::install::FormatState::Formatted { .. }) {
        let base = data.first_lba + 2;
        let capacity = state.slot_capacity();
        install_workspace().scan.reset();
        install_workspace().big_cache.reset();
        for index in 0..capacity as usize {
            if session
                .read_sector(base + index as u64, &mut install_workspace().sector)
                .is_err()
            {
                fail(read_fail, base + index as u64);
            }
            let workspace = install_workspace();
            workspace.scan.observe(index, &workspace.sector);
            workspace.big_cache.observe(&workspace.sector);
        }
        store_state.mount_at_into(&install_workspace().scan, base, data.last_lba + 1, capacity);
        if store_state.mount_state != crate::storage::MountState::Partitioned {
            let classified = install_workspace().scan.store_identity(plan.identity);
            identity = Some(classified);
            store_state.apply_store_identity(classified, plan.identity);
            if classified.writable() && store_state.writable() {
                // Arm the sink to the store slots only,
                // then the boot append (provision or
                // reuse identity, boot_count increments).
                session.arm_write_window(base, base + u64::from(capacity));
                install_workspace().store_base_lba = base;
                install_workspace().store_end_lba = data.last_lba + 1;
                install_workspace().store_capacity = capacity;
                install_workspace().session_store = true;
                mounted = true;
                if let Some(record) = store_state
                    .boot_record_with_identity(plan.identity)
                    .filter(|_| store_state.prepare_append(1).is_some())
                {
                    let slot = crate::storage::StoreState::slot_lba(
                        base,
                        data.last_lba + 1,
                        capacity,
                        store_state.next_slot,
                    )
                    .unwrap_or(u64::MAX);
                    install_workspace().sector = crate::storage::encode_record(&record);
                    let workspace = install_workspace();
                    if session.write_sector(slot, &workspace.sector).is_err()
                        || session.flush().is_err()
                    {
                        fail(boot_fail, record.seq);
                    }
                    store_state.writes += 1;
                    store_state.flushes += 1;
                    store_state.commit_append(record);
                }
            }
        }
    }
    serial::write_str("[INFO] install-state source=");
    serial::write_str(source);
    serial::write_str(" state=");
    serial::write_str(state.as_str());
    serial::write_str(" generation=");
    serial::write_dec_u64(state.generation());
    serial::write_str(" identity=");
    serial::write_str(match state {
        crate::install::FormatState::None
        | crate::install::FormatState::Intent { .. }
        | crate::install::FormatState::Formatted { .. } => "match",
        crate::install::FormatState::Corrupt {
            reason: "identity-mismatch",
        } => "mismatch",
        _ => "unknown",
    });
    serial::write_str(" slots=");
    serial::write_dec_u64(u64::from(state.slot_capacity()));
    if let crate::install::FormatState::Corrupt { reason } = state {
        serial::write_str(" class=");
        serial::write_str(reason);
    }
    serial::write_str(if mounted {
        " store=mounted-data\r\n"
    } else {
        " store=refused\r\n"
    });
    if let Some(identity) = identity {
        serial::write_str("[INFO] store-identity source=");
        serial::write_str(source);
        serial::write_str(" state=");
        serial::write_str(identity.as_str());
        serial::write_str(" identity=");
        serial::write_hex_u64(plan.identity);
        serial::write_str(" generation=");
        serial::write_dec_u64(state.generation());
        serial::write_str(" boot_count=");
        serial::write_dec_u64(store_state.record.boot_count);
        serial::write_str(" mount=");
        serial::write_str(store_state.mount_state.as_str());
        serial::write_str("\r\n");
    }
    // STO-17: a ready recovered plan also keeps the
    // session for consent-gated primary-GPT repair,
    // even when no store mounted; every other state
    // closes it with zero writes.
    let keep = mounted
        || plan.recovered
        || matches!(
            state,
            crate::install::FormatState::None | crate::install::FormatState::Intent { .. }
        );
    (state, keep, mounted)
}

#[cfg(zyros_runtime)]
#[inline(never)]
fn mount_store(
    dev: &mut VirtioBlk,
    queue: &mut crate::storage::RequestQueue,
) -> (
    crate::storage::StoreState,
    u64,
    u64,
    GptOutcome,
    EspOutcome,
    bool,
) {
    let mut scan = crate::storage::MountScan::new();
    install_workspace().big_cache.reset();
    let mut sector = [0u8; crate::storage::SECTOR_BYTES];
    let mut first = [0u8; crate::storage::SECTOR_BYTES];
    let mut second = [0u8; crate::storage::SECTOR_BYTES];
    for index in 0..crate::storage::SLOT_COUNT {
        if !store_execute(
            dev,
            queue,
            crate::storage::BlockOp::Read,
            index as u64,
            None,
            Some(&mut sector),
        ) {
            fail("store-read", index as u64);
        }
        if index == 0 {
            first = sector;
        } else if index == 1 {
            second = sector;
        }
        scan.observe(index, &sector);
        install_workspace().big_cache.observe(&sector);
    }
    // STO-02: a legacy store disk announces itself with
    // the record magic in sector 0 and is never treated
    // as GPT. Any other disk with a protective MBR is
    // partitioned (or claims to be): validate the GPT
    // read-only and refuse the raw store either way, so
    // boot appends can never overwrite GPT structures.
    // STO-10: a primary that does not validate falls
    // back to the backup GPT, read-only; a valid
    // primary takes no extra reads.
    if &first[0..8] != crate::storage::RECORD_MAGIC && crate::gpt::protective_mbr(&first) {
        let mut reader = SectorReader::Virtio { dev, queue };
        install_workspace().big_cache.reset();
        let (outcome, esp_outcome, plan_builder_ready) =
            discover_partitioned(&mut reader, &second, &mut sector);
        return (
            crate::storage::StoreState::partitioned(),
            0,
            0,
            outcome,
            esp_outcome,
            plan_builder_ready,
        );
    }
    (
        crate::storage::StoreState::mount(&scan),
        scan.valid_slots,
        scan.corrupt_slots,
        GptOutcome::NotGpt,
        EspOutcome::None,
        false,
    )
}

/// STO-13/14 (ADR-146/147): bounded NVMe boot
/// record, kept out of `run_production` so its frame
/// does not grow (bootstrap-stack gate).
#[cfg(zyros_runtime)]
#[inline(never)]
fn nvme_record(
    controller: &crate::drivers::nvme::Controller,
    identify: &crate::drivers::nvme::Identify,
    boot_class: &str,
    reads: u32,
    failure: Option<crate::drivers::nvme::NvmeClass>,
    writes_class: &str,
) {
    use crate::arch::x86_64::serial;
    serial::write_str("[INFO] nvme class=ok slot=");
    serial::write_dec_u64(u64::from(controller.slot));
    serial::write_str(" function=");
    serial::write_dec_u64(u64::from(controller.function));
    serial::write_str(" bar0=");
    serial::write_hex_u64(controller.bar0);
    serial::write_str(" model=");
    let model = &identify.model;
    let end = model
        .iter()
        .rposition(|byte| *byte != b' ' && *byte != 0)
        .map_or(0, |index| index + 1);
    serial::write_bytes(&model[..end]);
    serial::write_str(" serial=");
    let serial_id = &identify.serial;
    let end = serial_id
        .iter()
        .rposition(|byte| *byte != b' ' && *byte != 0)
        .map_or(0, |index| index + 1);
    serial::write_bytes(&serial_id[..end]);
    serial::write_str(" capacity_sectors=");
    serial::write_dec_u64(identify.capacity_sectors);
    serial::write_str(" boot=");
    serial::write_str(boot_class);
    serial::write_str(" reads=");
    serial::write_dec_u64(u64::from(reads));
    if let Some(class) = failure {
        serial::write_str(" read_class=");
        serial::write_str(class.as_str());
    }
    serial::write_str(" writes=");
    serial::write_str(writes_class);
    serial::write_str("\r\n");
}

/// STO-20: map device MMIO pages into the HHDM window.
/// Firmware/Limine HHDM covers RAM, not PCI BARs, so the
/// AHCI ABAR and NVMe BAR0 were `mmio-unmapped` on q35
/// and no guest proof ever reached the device. Walk the
/// production root (the init root shares its HHDM PDPT),
/// claim zeroed table frames from Buddy where a level is
/// missing (retained, counted in store DMA accounting),
/// and install present/RW/NX/PCD/PWT leaves. Existing
/// leaves are left untouched. Returns false on any
/// inconsistency; the caller then classifies unmapped
/// and never dereferences the BAR.
#[cfg(zyros_runtime)]
fn ensure_mmio_mapped<S: MemoryRegionSource>(
    manager: &mut ClaimedBuddyZoneManager<'_, '_, '_, '_, '_, S>,
    hhdm_offset: u64,
    root_phys: u64,
    phys: u64,
    pages: u64,
    claimed: &mut u64,
) -> bool {
    const ADDR_MASK: u64 = 0x000f_ffff_ffff_f000;
    // Present | writable | PWT | PCD | NX (UC- via PAT).
    const LEAF: u64 = 1 | (1 << 1) | (1 << 3) | (1 << 4) | (1 << 63);
    // Present | writable for intermediate tables.
    const TABLE: u64 = 1 | (1 << 1);
    if !phys.is_multiple_of(PAGE_BYTES) || pages == 0 || pages > 8 {
        return false;
    }
    for page in 0..pages {
        let target = phys + page * PAGE_BYTES;
        let va = hhdm_offset + target;
        let mut table = root_phys;
        for (level, shift) in [39u32, 30, 21, 12].into_iter().enumerate() {
            let index = (va >> shift) & 0x1ff;
            let entry = hhdm_read_u64(hhdm_offset, table, index * 8);
            if level == 3 {
                if entry & 1 != 0 {
                    if entry & ADDR_MASK != target {
                        return false;
                    }
                } else {
                    hhdm_write_u64(hhdm_offset, table, index * 8, target | LEAF);
                }
                break;
            }
            if entry & 1 != 0 {
                if entry & (1 << 7) != 0 {
                    // Large-page leaf already covers it.
                    break;
                }
                table = entry & ADDR_MASK;
                continue;
            }
            let allocation = match manager.allocate(0, None) {
                Ok(Some(allocation)) if allocation.frame_count() == 1 => allocation,
                _ => return false,
            };
            let frame = allocation.physical_start();
            // SAFETY: exclusively claimed Buddy frame,
            // zeroed through the audited HHDM before it is
            // linked; retained for the boot (forgotten).
            unsafe {
                core::ptr::write_bytes((hhdm_offset + frame) as *mut u8, 0, PAGE_BYTES as usize);
            }
            #[allow(clippy::forget_non_drop)]
            core::mem::forget(allocation);
            *claimed += 1;
            hhdm_write_u64(hhdm_offset, table, index * 8, frame | TABLE);
            table = frame;
        }
        // SAFETY: invalidate the just-installed HHDM leaf
        // on this CPU; no other CPU runs the guest yet.
        unsafe {
            core::arch::asm!("invlpg [{}]", in(reg) va, options(nostack, preserves_flags));
        }
    }
    true
}

#[cfg(zyros_runtime)]
#[inline(never)]
pub(in crate::execution) fn run_production<S: MemoryRegionSource>(
    manager: &mut ClaimedBuddyZoneManager<'_, '_, '_, '_, '_, S>,
    hhdm_offset: u64,
    arena_virtual: u64,
    arena_bytes: usize,
    stack_window_base: u64,
    publish_stacks: &mut dyn FnMut(&[u64; 4]) -> bool,
    init_frames: [u64; 27],
    production_root: u64,
    arm_timer: &mut dyn FnMut() -> bool,
    close_timer: &mut dyn FnMut() -> bool,
) -> um::ProdSnapshot {
    if activation::interrupts_enabled()
        || stack_window_base != STACK_WINDOW_BASE
        || arena_virtual == 0
        || !arena_virtual.is_multiple_of(PAGE_BYTES)
        || arena_bytes == 0
        || production_root == 0
        || activation::observed_cr3() != production_root
    {
        fail("audit", production_root);
    }
    // SAFETY: caller claimed the arena exclusively from this
    // manager, zeroed it through the audited HHDM, and
    // retains it for the whole boot; the slice is handed to
    // the static heap and never dropped.
    let arena: &'static mut [u8] =
        unsafe { core::slice::from_raw_parts_mut(arena_virtual as *mut u8, arena_bytes) };
    ARENA_BASE.store(arena_virtual, Ordering::Relaxed);
    // SAFETY: see SyncCell note.
    unsafe { *HEAP.0.get() = Some(KernelHeap::new(arena)) };

    // Scenario class resolved once in build.rs (ADR-098).
    let validation = cfg!(zyros_validation);
    let workers = if validation { um::PROD_WORKERS } else { 0 };
    // Worker stacks (validation only): order-2 Buddy claims,
    // painted via HHDM, published into the guarded window by
    // the caller in one audited atomic step before any TCB
    // names a window VA. Operationally no stack frames are
    // claimed and the retained window carries no stack
    // leaves, only its guard.
    let mut stack_allocations: [Option<_>; 4] = [const { None }; 4];
    let mut stack_physical = [0u64; 4];
    let mut stack_kernel_bases = [0u64; 4];
    for slot in 0..workers as usize {
        let allocation = match manager.allocate(STACK_ORDER, None) {
            Ok(Some(allocation)) => allocation,
            _ => fail("stack-claim", slot as u64),
        };
        if allocation.frame_count() != (1u64 << STACK_ORDER)
            || allocation.physical_start() % STACK_BYTES as u64 != 0
        {
            fail("stack-claim", allocation.physical_start());
        }
        let stack_kernel = hhdm_offset + allocation.physical_start();
        stack_kernel_bases[slot] = stack_kernel;
        stack_words(stack_kernel).fill(STACK_FILL_PATTERN);
        stack_physical[slot] = allocation.physical_start();
        stack_allocations[slot] = Some(allocation);
    }
    if !publish_stacks(&stack_physical) {
        fail("stack-publish", stack_window_base);
    }
    for id in 1..=workers {
        let tcb = worker_tcb(id);
        let (saved_rsp, words) = initial_frame(
            stack_base(id),
            unified_trampoline_address(),
            tcb as u64,
            prod_worker_entry as *const () as usize as u64,
            id,
        );
        for (byte_offset, word) in words {
            stack_words(stack_kernel_bases[(id - 1) as usize])[byte_offset / 8] = word;
        }
        // SAFETY: static TCB, not running yet.
        unsafe {
            (*tcb).saved_rsp = saved_rsp;
            (*tcb).stack_base = stack_base(id);
            (*tcb).stack_top = stack_top(id);
            (*tcb).entry = prod_worker_entry as *const () as usize as u64;
            (*tcb).arg = id;
            (*tcb).state = ThreadState::Ready.as_u32();
            (*tcb).run_count = 0;
            (*tcb).preempt_count = 0;
            (*tcb).work_count = 0;
            (*tcb).pattern_errors = 0;
            (*tcb).result = 0;
            if !(*tcb).canary_intact() || !(*tcb).saved_rsp_in_bounds() {
                fail("canary", id);
            }
        }
    }

    // Init root (USR-01, ADR-116): clone the production
    // kernel half byte-exact (APIC/stack windows
    // inherited through shared kernel tables), then load
    // the Rust init ELF (image 13) through the same
    // parse_elf quota path as a spawned program: its
    // segment pages W^X per segment, the data page
    // (magic/pid/boot-flags slots), guard, 16 KiB stack
    // RW/NX. Frames are caller-claimed, zeroed and
    // retained: root, PDPT, PD, PT, segment pages,
    // data, stack[4] -- 27 in total (INIT_FRAMES), and
    // the loader quota (27 frames) is enforced on init
    // exactly as on a child, so an over-quota init image
    // fails closed here instead of booting.
    let init_elf_bytes = match image_elf_bytes(IMAGE_INIT) {
        Some(bytes) => bytes,
        None => fail("init-elf", IMAGE_INIT),
    };
    let init_elf = match parse_elf(init_elf_bytes) {
        Ok(parsed) => parsed,
        Err(error) => fail("init-elf", error.errno() as u64),
    };
    if init_elf.child_frames() != init_frames.len() as u64
        || init_elf.child_frames() > PROCESS_FRAME_QUOTA
    {
        fail("init-elf", init_elf.child_frames());
    }
    let init_entry = init_elf.entry;
    let [root, pdpt, pd, pt, seg0, seg1, seg2, seg3, seg4, seg5, seg6, seg7, seg8, seg9, seg10, seg11, seg12, seg13, seg14, seg15, seg16, seg17, data, stack0, stack1, stack2, stack3] =
        init_frames;
    let segment_frames = [
        seg0, seg1, seg2, seg3, seg4, seg5, seg6, seg7, seg8, seg9, seg10, seg11, seg12, seg13,
        seg14, seg15, seg16, seg17,
    ];
    let stacks = [stack0, stack1, stack2, stack3];
    for physical in init_frames {
        if physical == 0 || physical % PAGE_BYTES != 0 {
            fail("init-frame", physical);
        }
    }
    // Leaf plan, mirroring the spawn loader: segment
    // pages in page-plan order, then data, then stack.
    let mut leaves = [(0u64, 0u64, 0u64); 23];
    let mut leaf_count = 0usize;
    for (index, (page, flags)) in init_elf.page_plan()[..init_elf.page_count() as usize]
        .iter()
        .copied()
        .enumerate()
    {
        let pte = if flags & 0x1 != 0 {
            0x5
        } else if flags & 0x2 != 0 {
            0x7 | NX
        } else {
            0x5 | NX
        };
        leaves[leaf_count] = (page, segment_frames[index], pte);
        leaf_count += 1;
    }
    leaves[leaf_count] = (DATA_VA, data, 0x7 | NX);
    leaf_count += 1;
    for (page, physical) in stacks.into_iter().enumerate() {
        leaves[leaf_count] = (STACK_BASE + page as u64 * PAGE_BYTES, physical, 0x7 | NX);
        leaf_count += 1;
    }
    if leaf_count != leaves.len() {
        fail("init-elf", leaf_count as u64);
    }
    for index in 0..512u64 {
        let value = if index >= 256 {
            hhdm_read_u64(hhdm_offset, production_root, index * 8)
        } else {
            0
        };
        hhdm_write_u64(hhdm_offset, root, index * 8, value);
    }
    hhdm_write_u64(hhdm_offset, root, 0, pdpt | 0x7);
    hhdm_write_u64(hhdm_offset, pdpt, 0, pd | 0x7);
    hhdm_write_u64(hhdm_offset, pd, 2 * 8, pt | 0x7);
    hhdm_write_u64(hhdm_offset, pt, 2 * 8, 1 << 9);
    for (va, physical, flags) in leaves {
        let index = (va - WINDOW_BASE) / PAGE_BYTES;
        if index >= 512 {
            fail("init-clone", va);
        }
        hhdm_write_u64(hhdm_offset, pt, index * 8, physical | flags);
    }
    for index in 256..512u64 {
        let cloned = hhdm_read_u64(hhdm_offset, root, index * 8) & !(1 << 5);
        let production = hhdm_read_u64(hhdm_offset, production_root, index * 8) & !(1 << 5);
        if cloned != production {
            fail("init-clone", index);
        }
    }
    let mut user_leaves = 0u64;
    let mut nonzero = 0u64;
    for index in 0..512u64 {
        let entry = hhdm_read_u64(hhdm_offset, pt, index * 8);
        if entry != 0 {
            nonzero += 1;
        }
        if entry & 0x5 == 0x5 {
            user_leaves += 1;
        }
    }
    if user_leaves != 23 || nonzero != 24 {
        fail("init-clone", user_leaves);
    }
    for (va, physical, flags) in leaves {
        match walk_leaf(hhdm_offset, root, va) {
            Some(entry) if entry == physical | flags => {}
            _ => fail("init-clone", va),
        }
    }
    if walk_leaf(hhdm_offset, root, GUARD_VA).is_some()
        || walk_leaf(hhdm_offset, root, STACK_TOP).is_some()
    {
        fail("init-clone", GUARD_VA);
    }

    // Segment copy page by page into the claimed frames
    // (frames arrive zeroed from the caller, so the
    // memsz tail is bss); stack fill; data-page slots:
    // magic, pid, and the USR-01 boot-flags word
    // selecting the validation script vs the
    // operational operator loop. Reply texts are init's
    // own rodata now, not kernel-written data slots.
    for segment in init_elf.segments.iter().filter_map(|s| *s) {
        let mut done = 0u64;
        while done < segment.filesz {
            let va = segment.vaddr + done;
            let page = va & !0xfff;
            let offset = va - page;
            let chunk = core::cmp::min(PAGE_BYTES - offset, segment.filesz - done);
            let Some((_, frame, _)) = leaves
                .iter()
                .copied()
                .find(|(leaf_va, _, _)| *leaf_va == page)
            else {
                fail("init-elf", page);
            };
            // SAFETY: claimed frame via HHDM; source is
            // the embedded init image.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    init_elf_bytes
                        .as_ptr()
                        .add((segment.offset + done) as usize),
                    (hhdm_offset + frame + offset) as *mut u8,
                    chunk as usize,
                );
            }
            done += chunk;
        }
    }
    // SAFETY: claimed stack frames via HHDM.
    unsafe {
        for physical in stacks {
            core::ptr::write_bytes(
                (hhdm_offset + physical) as *mut u8,
                STACK_FILL,
                PAGE_BYTES as usize,
            );
        }
    }
    hhdm_write_u64(hhdm_offset, data, 0, process_magic(1));
    hhdm_write_u64(hhdm_offset, data, 8, 1);
    hhdm_write_u64(
        hhdm_offset,
        data,
        INIT_BOOT_FLAGS_OFFSET,
        if validation { INIT_BOOT_FLAG_DEMO } else { 0 },
    );
    hhdm_write_u64(hhdm_offset, stack0, 0, CANARY);

    // Kernel samples must stay supervisor-only under the clone.
    let entry_stack_base = core::ptr::addr_of_mut!(ENTRY_STACK) as u64;
    let entry_stack_top = entry_stack_base + ENTRY_STACK_BYTES as u64;
    // SAFETY: profile-static entry stack, exclusively owned
    // here; retained permanently as rsp0 after install.
    unsafe {
        core::ptr::write_bytes(entry_stack_base as *mut u8, ENTRY_FILL, ENTRY_STACK_BYTES);
        core::ptr::write_volatile(entry_stack_base as *mut u64, CANARY);
    }
    let (tss_base, _) = descriptor_tables::tss_range();
    // SAFETY: reading descriptor-table registers at CPL0.
    let idtr = unsafe { activation::read_current_idtr() };
    // SAFETY: as above.
    let gdtr = unsafe { activation::read_current_gdtr() };
    for va in [
        idtr.base(),
        gdtr.base(),
        tss_base,
        entry_stack_base,
        entry_stack_top - PAGE_BYTES,
        init_elf_bytes.as_ptr() as u64,
        APIC_MMIO_WINDOW_BASE,
        arena_virtual,
    ] {
        match walk_leaf(hhdm_offset, root, va) {
            Some(entry) if entry & 1 != 0 && entry & 0x4 == 0 => {}
            _ => fail("init-kernel-audit", va),
        }
    }
    // Worker stack leaves are supervisor-only in validation;
    // operationally the window must carry no stack leaf at
    // all (production isolation, ADR-098).
    for id in 1..=um::PROD_WORKERS {
        let leaf = walk_leaf(hhdm_offset, root, stack_base(id));
        let ok = if id <= workers {
            matches!(leaf, Some(entry) if entry & 1 != 0 && entry & 0x4 == 0)
        } else {
            leaf.is_none()
        };
        if !ok {
            fail("init-kernel-audit", stack_base(id));
        }
    }

    serial::write_str("[RT-INIT-BASE] pid=1 root=");
    serial::write_hex_u64(root);
    serial::write_str(" production_root=");
    serial::write_hex_u64(production_root);
    serial::write_str(" frames=27 user_leaves=23 guard=1 kernel_half_equal=1 image=13 entry=");
    serial::write_hex_u64(init_entry);
    serial::write_str(" segments=");
    serial::write_dec_u64(init_elf.segment_count as u64);
    serial::write_str(" pages=");
    serial::write_dec_u64(init_elf.page_count());
    serial::write_str(" retained=1 if=0\r\n");
    debugcon_write_str("[DEBUG] ZYROS_RUNTIME_INIT_BASE\r\n");

    // Permanent descriptors + rsp0 + DPL3 syscall gate.
    if !descriptor_tables::active_contract_valid() || !exceptions::user_exit_gate_vacant() {
        fail("init-descriptor", 0);
    }
    let (user_cs, user_ss) = match descriptor_tables::install_user_descriptors(entry_stack_top) {
        Some(selectors) => selectors,
        None => fail("init-descriptor", 1),
    };
    if !exceptions::install_user_exit_gate() {
        fail("init-gate", 0);
    }
    if !descriptor_tables::active_contract_valid() {
        fail("init-descriptor", 2);
    }

    report_controller_inventory();

    // NV-07 persistent storage (ADR-092): claim the DMA
    // frames from Buddy (sized virtqueue + bounce,
    // retained, exact accounting), discover the legacy
    // virtio-blk device over PCI config space, mount the
    // tiny append-slot filesystem (CRC scan, last-good
    // wins over a torn/corrupt newest slot) and append
    // the boot-counter record with a flush, all before
    // the first dispatch. STO-01: absence boots degraded
    // (see below); a present-but-broken device is still
    // a classed retained failure.
    let (store_buddy_before, store_ram_frames) = match manager.audit() {
        Ok(accounting) => (accounting.free_frames(), accounting.total_frames()),
        Err(_) => fail("store-audit", 0),
    };
    // STO-01 (ADR-124): absence (or a modern-only
    // function) is a degraded boot, not a halt: no DMA
    // frames are claimed, the mount is `absent`,
    // identity is unknown and appends refuse classed
    // while console/services keep running. A present
    // device that fails prepare/init is still a
    // classed retained failure.
    let (
        storage_dma,
        mut store_dev,
        mut store_queue,
        mut store_state,
        mut store_valid_slots,
        mut store_corrupt_slots,
        mut store_dma_frames,
        store_buddy_after,
        gpt_outcome,
        esp_outcome,
        plan_builder_ready,
    ) = match pci_find_virtio_blk() {
        Err(detail) if detail == 0 || detail == 0x1042 => (
            None,
            VirtioBlk::absent(),
            crate::storage::RequestQueue::new(),
            crate::storage::StoreState::absent(),
            0,
            0,
            0,
            store_buddy_before,
            GptOutcome::NotGpt,
            EspOutcome::None,
            false,
        ),
        Err(detail) => fail("store-absent", detail),
        Ok(found) => {
            let (store_pci_device, store_io_base) = found;
            let setup = match prepare_block(store_pci_device, store_io_base) {
                Ok(setup) => setup,
                Err(detail) => fail("store-prepare", detail),
            };
            let expected_frames = 1u64 << setup.order();
            let queue_allocation = match manager.allocate(setup.order(), None) {
                Ok(Some(allocation)) => allocation,
                _ => fail("store-dma-claim", 0),
            };
            let bounce_allocation = match manager.allocate(0, None) {
                Ok(Some(allocation)) => allocation,
                _ => fail("store-dma-claim", 1),
            };
            let queue_frames = queue_allocation.frame_count();
            let store_dma_frames = queue_frames + 1;
            if queue_frames != expected_frames || bounce_allocation.frame_count() != 1 {
                fail("store-dma-claim", queue_allocation.frame_count());
            }
            let store_buddy_after = match manager.audit() {
                Ok(accounting) => accounting.free_frames(),
                Err(_) => fail("store-audit", 1),
            };
            if store_buddy_before - store_buddy_after != store_dma_frames {
                fail("store-dma-claim", store_buddy_before - store_buddy_after);
            }
            let storage_dma = DeviceDma::new([queue_allocation, bounce_allocation]);
            let mut store_dev = match virtio_blk_init(
                setup,
                storage_dma.address(0),
                queue_frames,
                storage_dma.address(1),
                hhdm_offset,
            ) {
                Ok(dev) => dev,
                Err(detail) => fail("store-init", detail),
            };
            let mut store_queue = crate::storage::RequestQueue::new();
            let (
                store_state,
                store_valid_slots,
                store_corrupt_slots,
                gpt_outcome,
                esp_outcome,
                plan_builder_ready,
            ) = mount_store(&mut store_dev, &mut store_queue);
            (
                Some(storage_dma),
                store_dev,
                store_queue,
                store_state,
                store_valid_slots,
                store_corrupt_slots,
                store_dma_frames,
                store_buddy_after,
                gpt_outcome,
                esp_outcome,
                plan_builder_ready,
            )
        }
    };
    // STO-05/06 (ADR-138/139): install plan from the
    // builder streamed during mount plus the STO-03/04
    // boot facts. STO-07: execution exists only behind
    // the explicit operator consent command.
    let install_plan = finish_install_plan(&gpt_outcome, &esp_outcome, plan_builder_ready);
    // STO-17: bind repair facts to the virtio slot.
    install_workspace().repair[0] = install_workspace().repair_pending.take();
    // STO-07 (ADR-140): read-only journal classification
    // for a ready plan. Boot never writes: intent and
    // corrupt states are reported, and only the exact
    // operator consent command may complete a format.
    let mut install_state = match install_plan {
        Some(plan) if plan.ready => {
            let data = plan.data.expect("ready plan has data");
            let mut slot_a = [0u8; crate::storage::SECTOR_BYTES];
            let mut slot_b = [0u8; crate::storage::SECTOR_BYTES];
            let read_a = store_execute(
                &mut store_dev,
                &mut store_queue,
                crate::storage::BlockOp::Read,
                data.first_lba,
                None,
                Some(&mut slot_a),
            );
            let read_b = read_a
                && store_execute(
                    &mut store_dev,
                    &mut store_queue,
                    crate::storage::BlockOp::Read,
                    data.first_lba + 1,
                    None,
                    Some(&mut slot_b),
                );
            if read_b {
                crate::install::classify_format(&plan, &slot_a, &slot_b)
            } else {
                crate::install::FormatState::Corrupt {
                    reason: "header-read",
                }
            }
        }
        _ => crate::install::FormatState::Blocked,
    };
    // STO-08 (ADR-141): a formatted journal with a
    // ready plan mounts the named-object store at
    // data.first+2 (after the two journal headers),
    // bounded by the partition end. Scan/recovery is
    // the legacy slot scan; every other journal state
    // keeps the partitioned refusal. The scan buffer
    // is the static install workspace sector.
    // STO-09 (ADR-142): classify the store identity
    // against the plan identity in the same scan.
    let mut store_identity: Option<crate::storage::StoreIdentity> = None;
    if let (Some(plan), crate::install::FormatState::Formatted { .. }) =
        (install_plan, install_state)
    {
        let data = plan.data.expect("ready plan has data");
        let base = data.first_lba + 2;
        let capacity = install_state.slot_capacity();
        install_workspace().scan.reset();
        install_workspace().big_cache.reset();
        for index in 0..capacity as usize {
            if !store_execute(
                &mut store_dev,
                &mut store_queue,
                crate::storage::BlockOp::Read,
                base + index as u64,
                None,
                Some(&mut install_workspace().sector),
            ) {
                fail("store-read", base + index as u64);
            }
            // Disjoint fields: no sector copy on stack.
            let workspace = install_workspace();
            workspace.scan.observe(index, &workspace.sector);
            workspace.big_cache.observe(&workspace.sector);
        }
        store_valid_slots = install_workspace().scan.valid_slots;
        store_corrupt_slots = install_workspace().scan.corrupt_slots;
        store_state.mount_at_into(&install_workspace().scan, base, data.last_lba + 1, capacity);
        if store_state.mount_state != crate::storage::MountState::Partitioned {
            let identity = install_workspace().scan.store_identity(plan.identity);
            store_identity = Some(identity);
            store_state.apply_store_identity(identity, plan.identity);
            install_workspace().store_base_lba = base;
            install_workspace().store_end_lba = data.last_lba + 1;
            install_workspace().store_capacity = capacity;
        }
    }
    // STO-02: bounded GPT discovery record before the
    // store base record. Read-only evidence only; the
    // partitioned mount refuses every append/format.
    match gpt_outcome {
        GptOutcome::NotGpt => {}
        GptOutcome::Valid(gpt) | GptOutcome::Recovered(gpt, _, _) => {
            serial::write_str("[INFO] GPT partitions=");
            serial::write_dec_u64(u64::from(gpt.count));
            for partition in gpt.reported[..gpt.reported_len].iter().flatten() {
                serial::write_str(" p");
                serial::write_dec_u64(u64::from(partition.index));
                serial::write_str("=");
                serial::write_str(partition.class.as_str());
                serial::write_str(":");
                serial::write_dec_u64(partition.first_lba);
                serial::write_str("-");
                serial::write_dec_u64(partition.last_lba);
            }
            if let GptOutcome::Recovered(_, primary_error, _) = gpt_outcome {
                serial::write_str(" gpt=backup-recovered class=");
                serial::write_str(primary_error.as_str());
            }
            serial::write_str(" store=refused\r\n");
        }
        GptOutcome::Invalid(error) => {
            serial::write_str("[INFO] GPT invalid class=");
            serial::write_str(error.as_str());
            serial::write_str(" store=refused\r\n");
        }
    }
    // STO-03: bounded ESP/FAT inspection record. The
    // names are sanitised 8.3 forms from the model; LFN
    // entries are counted, never decoded.
    match esp_outcome {
        EspOutcome::None => {}
        EspOutcome::Valid {
            partition_index,
            cluster_sectors,
            report,
            boot,
        } => {
            serial::write_str("[INFO] ESP p");
            serial::write_dec_u64(u64::from(partition_index));
            serial::write_str(" fat32 cluster_sectors=");
            serial::write_dec_u64(u64::from(cluster_sectors));
            serial::write_str(" root_entries=");
            serial::write_dec_u64(u64::from(report.entries));
            serial::write_str(" dirs=");
            serial::write_dec_u64(u64::from(report.dirs));
            serial::write_str(" lfn=");
            serial::write_dec_u64(u64::from(report.lfn_entries));
            if report.truncated {
                serial::write_str(" truncated=1");
            }
            for entry in &report.reported[..report.reported_len] {
                serial::write_str(" ");
                serial::write_bytes(&entry.name[..entry.name_len as usize]);
                serial::write_str(if entry.is_dir { ":dir:" } else { ":file:" });
                serial::write_dec_u64(u64::from(entry.size));
            }
            serial::write_str(" store=refused\r\n");
            // STO-04: bounded bootloader verification
            // record. Digest is integrity evidence only.
            match boot {
                BootOutcome::Valid { size, digest, pe } => {
                    serial::write_str("[INFO] ESP boot EFI/BOOT/BOOTX64.EFI size=");
                    serial::write_dec_u64(u64::from(size));
                    serial::write_str(" fnv1a64=");
                    serial::write_hex_u64(digest);
                    serial::write_str(" pe=ok machine=x86_64 subsystem=efi-app sections=");
                    serial::write_dec_u64(u64::from(pe.sections));
                    serial::write_str(" store=refused\r\n");
                }
                BootOutcome::Invalid(error) => {
                    serial::write_str("[INFO] ESP boot invalid class=");
                    serial::write_str(error.as_str());
                    serial::write_str(" store=refused\r\n");
                }
            }
        }
        EspOutcome::Invalid {
            partition_index,
            error,
        } => {
            serial::write_str("[INFO] ESP p");
            serial::write_dec_u64(u64::from(partition_index));
            serial::write_str(" invalid class=");
            serial::write_str(error.as_str());
            serial::write_str(" store=refused\r\n");
        }
    }
    // STO-05/06/07: bounded plan record. The
    // confirmation suffix is printed only for a ready
    // plan; execution requires the exact consent line.
    if let Some(plan) = install_plan {
        serial::write_str("[INFO] install-plan identity=");
        serial::write_hex_u64(plan.identity);
        serial::write_str(" partitions=");
        serial::write_dec_u64(u64::from(plan.partition_count));
        serial::write_str(" reserved=");
        serial::write_dec_u64(u64::from(plan.reserved_count));
        serial::write_str(" esp=");
        match plan.esp {
            Some(esp) => {
                serial::write_str("p");
                serial::write_dec_u64(u64::from(esp.index));
                serial::write_str(":");
                serial::write_dec_u64(esp.size_sectors());
            }
            None => serial::write_str("none"),
        }
        serial::write_str(" data=");
        match plan.data {
            Some(data) => {
                serial::write_str("p");
                serial::write_dec_u64(u64::from(data.index));
                serial::write_str(":");
                serial::write_dec_u64(data.size_sectors());
            }
            None => serial::write_str("none"),
        }
        if plan.ready {
            serial::write_str(" ready=1 steps=");
            for (index, step) in crate::install::PLAN_STEPS.iter().enumerate() {
                if index > 0 {
                    serial::write_str(",");
                }
                serial::write_str(step);
            }
            serial::write_str(" confirm=");
            serial::write_bytes(&crate::install::confirmation_suffix(plan.identity));
        } else {
            serial::write_str(" ready=0 blockers=");
            for (index, blocker) in plan.blockers[..plan.blockers_len]
                .iter()
                .flatten()
                .enumerate()
            {
                if index > 0 {
                    serial::write_str(",");
                }
                serial::write_str(blocker.as_str());
            }
            serial::write_str(" confirm=none");
        }
        serial::write_str(" execution=consent-gated store=refused\r\n");
        // STO-07: bounded journal state record.
        serial::write_str("[INFO] install-state state=");
        serial::write_str(install_state.as_str());
        serial::write_str(" generation=");
        serial::write_dec_u64(install_state.generation());
        serial::write_str(" identity=");
        serial::write_str(match install_state {
            crate::install::FormatState::None
            | crate::install::FormatState::Intent { .. }
            | crate::install::FormatState::Formatted { .. } => "match",
            crate::install::FormatState::Corrupt {
                reason: "identity-mismatch",
            } => "mismatch",
            _ => "unknown",
        });
        serial::write_str(" slots=");
        serial::write_dec_u64(u64::from(install_state.slot_capacity()));
        if let crate::install::FormatState::Corrupt { reason } = install_state {
            serial::write_str(" class=");
            serial::write_str(reason);
        }
        serial::write_str(
            if matches!(install_state, crate::install::FormatState::Formatted { .. })
                && store_identity.is_none_or(|identity| identity.writable())
            {
                " store=mounted-data\r\n"
            } else {
                " store=refused\r\n"
            },
        );
        // STO-09: bounded store-identity record.
        if let Some(identity) = store_identity {
            serial::write_str("[INFO] store-identity state=");
            serial::write_str(identity.as_str());
            serial::write_str(" identity=");
            serial::write_hex_u64(plan.identity);
            serial::write_str(" generation=");
            serial::write_dec_u64(install_state.generation());
            serial::write_str("\r\n");
        }
    }
    // NV-08 node identity: generated at first boot (or
    // on an NV-07 v1 disk) from the TSC mixed with
    // discovered device/root facts, persisted in the
    // boot record, and preserved verbatim thereafter.
    // A torn identity append falls back to last-good
    // through the CRC slot scan above.
    // FIX-02 (ADR-108): identity generation and the boot
    // append happen only on a writable mount. Corrupt,
    // unsupported-version and read-only mounts enter
    // recovery: last-good (if any) is served, nothing is
    // written, and no new identity is minted.
    let node_id_generated = store_state.writable() && !store_state.has_node_id();
    let tsc: u64;
    // SAFETY: rdtsc is always available on x86-64 and
    // has no side effects beyond reading the counter.
    unsafe {
        let lo: u32;
        let hi: u32;
        core::arch::asm!("rdtsc", out("eax") lo, out("edx") hi,
            options(nomem, nostack, preserves_flags));
        tsc = (u64::from(hi) << 32) | u64::from(lo);
    }
    let identity_seed = tsc
        ^ store_dev.capacity_sectors.rotate_left(17)
        ^ (store_dev.pci_device << 32)
        ^ production_root
        ^ store_buddy_before.rotate_left(41);
    if store_state.writable() {
        // FIX-STO-01 (ADR-126): exhausted seq/boot
        // counters skip the boot append (last-good
        // keeps serving, later appends refuse
        // classed) instead of wrapping to invalid 0.
        if let Some(boot_record) = store_state.boot_record_with_identity(identity_seed) {
            if !store_append(
                &mut store_dev,
                &mut store_queue,
                &mut store_state,
                boot_record,
                install_workspace().store_base_lba,
                install_workspace().store_end_lba,
            ) {
                fail("store-boot-append", boot_record.seq);
            }
        }
    }
    serial::write_str("[RT-STORE-BASE] pci_device=");
    serial::write_dec_u64(store_dev.pci_device);
    serial::write_str(" io_base=");
    serial::write_hex_u64(u64::from(store_dev.io_base));
    for (key, value) in [
        (" capacity_sectors=", store_dev.capacity_sectors),
        (" queue_size=", u64::from(store_dev.queue_size)),
        (" dma_frames=", store_dma_frames),
        (" buddy_free_before=", store_buddy_before),
        (" buddy_free_after=", store_buddy_after),
        (" slots=", u64::from(store_state.slot_capacity)),
        (" valid_slots=", store_valid_slots),
        (" corrupt_slots=", store_corrupt_slots),
        (" boot_count=", store_state.record.boot_count),
        (" seq=", store_state.record.seq),
        (" note_len=", store_state.record.note_len as u64),
        (" note_at_boot=", u64::from(store_state.note_at_boot)),
    ] {
        serial::write_str(key);
        serial::write_dec_u64(value);
    }
    serial::write_str(" mount=");
    serial::write_str(store_state.mount_state.as_str());
    serial::write_str(" unsupported_slots=");
    serial::write_dec_u64(store_state.unsupported_slots);
    serial::write_str(match (store_dev.present(), store_dev.flush_supported) {
        (true, true) => " flush=virtio retained=1\r\n",
        (true, false) => " flush=writethrough retained=1\r\n",
        // STO-01 degraded boot: nothing claimed/retained.
        (false, _) => " flush=writethrough retained=0\r\n",
    });
    debugcon_write_str("[DEBUG] ZYROS_RUNTIME_STORE_BASE\r\n");
    // NV-08 identity on the console and in records,
    // before first dispatch: the demo's boot line.
    serial::write_str("node: id=");
    serial::write_hex_u64(store_state.record.node_id);
    serial::write_str(" boot_count=");
    serial::write_dec_u64(store_state.record.boot_count);
    serial::write_str("\r\n");
    serial::write_str("[RT-NODE-ID] id=");
    serial::write_hex_u64(store_state.record.node_id);
    serial::write_str(" boot_count=");
    serial::write_dec_u64(store_state.record.boot_count);
    serial::write_str(if node_id_generated {
        " generated=1 persisted=1\r\n"
    } else if store_state.writable() || store_state.has_node_id() {
        " generated=0 persisted=1\r\n"
    } else {
        // FIX-02 recovery: identity unknown, not persisted.
        " generated=0 persisted=0 recovery=1\r\n"
    });
    debugcon_write_str("[DEBUG] ZYROS_RUNTIME_NODE_ID\r\n");

    // NW-02 virtio-net (ADR-095): discover the legacy
    // NIC before claiming anything. Absence (or a
    // modern-only function) is a classed path, not a
    // failure: no frames are claimed, the frame pipe
    // reports absent, and the Node v0 demo still
    // passes. A present device claims its DMA frames
    // from Buddy with exact before/after audit,
    // then initializes the raw frame pipe. Only the demo
    // requires an ARP exchange with the slirp gateway.
    // Device initialization failures are fatal in all modes.
    let (net_buddy_before, _) = match manager.audit() {
        Ok(accounting) => (accounting.free_frames(), accounting.total_frames()),
        Err(_) => fail("net-audit", 0),
    };
    let mut network_dma = None;
    let mut net_dma_frames = 0;
    let net_dev = match pci_find_virtio(0x1000, 0x1041) {
        Err(detail) if detail == 0 || detail == 0x1041 => {
            serial::write_str("[RT-NET-BASE] present=0 class=");
            serial::write_str(if detail == 0 { "absent" } else { "modern-only" });
            for (key, value) in [
                (" detail=", detail),
                (" dma_frames=", 0),
                (" buddy_free_before=", net_buddy_before),
                (" buddy_free_after=", net_buddy_before),
            ] {
                serial::write_str(key);
                serial::write_dec_u64(value);
            }
            serial::write_str(" retained=0\r\n");
            serial::write_str("[RT-NET-SELFTEST] result=absent tx=0 rx=0 arp_reply=0 drops=0\r\n");
            VirtioNet::absent()
        }
        Err(detail) => fail("net-bar", detail),
        Ok((net_pci_device, net_io_base)) => {
            let setup = match prepare_net(net_pci_device, net_io_base) {
                Ok(setup) => setup,
                Err(detail) => fail("net-prepare", detail),
            };
            let rx_queue = match manager.allocate(setup.rx_order(), None) {
                Ok(Some(allocation)) => allocation,
                _ => fail("net-dma-claim", 0),
            };
            let tx_queue = match manager.allocate(setup.tx_order(), None) {
                Ok(Some(allocation)) => allocation,
                _ => fail("net-dma-claim", 1),
            };
            let buffers = match manager.allocate(3, None) {
                Ok(Some(allocation)) => allocation,
                _ => fail("net-dma-claim", 2),
            };
            if rx_queue.frame_count() != 1u64 << setup.rx_order()
                || tx_queue.frame_count() != 1u64 << setup.tx_order()
                || buffers.frame_count() != crate::net::BUFFER_FRAMES
            {
                fail("net-dma-claim", buffers.frame_count());
            }
            let net_buddy_after = match manager.audit() {
                Ok(accounting) => accounting.free_frames(),
                Err(_) => fail("net-audit", 1),
            };
            net_dma_frames =
                rx_queue.frame_count() + tx_queue.frame_count() + buffers.frame_count();
            if net_buddy_before - net_buddy_after != net_dma_frames {
                fail("net-dma-claim", net_buddy_before - net_buddy_after);
            }
            let dma = DeviceDma::new([rx_queue, tx_queue, buffers]);
            let mut dev = match virtio_net_init(
                setup,
                dma.address(0),
                dma.address(1),
                dma.address(2),
                hhdm_offset,
            ) {
                Ok(dev) => dev,
                Err(detail) => fail("net-init", detail),
            };
            network_dma = Some(dma);
            serial::write_str("[RT-NET-BASE] present=1 pci_device=");
            serial::write_dec_u64(dev.pci_device);
            serial::write_str(" io_base=");
            serial::write_hex_u64(u64::from(dev.io_base));
            serial::write_str(" mac=");
            write_mac(&dev.mac);
            for (key, value) in [
                (" rx_queue_size=", u64::from(dev.rx_queue_size)),
                (" tx_queue_size=", u64::from(dev.tx_queue_size)),
                (" rx_buffers=", crate::net::RX_BUFFERS as u64),
                (" tx_buffers=", crate::net::TX_BUFFERS as u64),
                (" dma_frames=", net_dma_frames),
                (" buddy_free_before=", net_buddy_before),
                (" buddy_free_after=", net_buddy_after),
            ] {
                serial::write_str(key);
                serial::write_dec_u64(value);
            }
            serial::write_str(
                if dev.link.source() == crate::net::LinkSource::ConfigStatus {
                    " features=mac+status retained=1\r\n"
                } else {
                    " features=mac retained=1\r\n"
                },
            );
            if cfg!(zyros_demo) {
                let (gateway_mac, rx_len) = match net_selftest(&mut dev) {
                    Ok(proof) => proof,
                    Err(detail) => fail("net-selftest", detail),
                };
                serial::write_str(
                "[RT-NET-SELFTEST] result=ok tx=1 rx=1 arp_reply=1 gateway=10.0.2.2 gateway_mac=",
            );
                write_mac(&gateway_mac);
                for (key, value) in [
                    (" tx_len=", 60),
                    (" rx_len=", rx_len),
                    (" drops=", dev.drops),
                ] {
                    serial::write_str(key);
                    serial::write_dec_u64(value);
                }
                serial::write_str("\r\n");
            } else {
                serial::write_str("[RT-NET-SELFTEST] result=skipped reason=local-boot\r\n");
            }
            dev
        }
    };
    // NET-01 initial link state, recorded once in both
    // NIC classes; later transitions record in the
    // dispatcher poll with transitions>=1.
    serial::write_str("[RT-NET-LINK] state=");
    serial::write_str(if net_dev.link.up() { "up" } else { "down" });
    serial::write_str(" source=");
    serial::write_str(net_dev.link.source().as_str());
    serial::write_str(" transitions=0 tick=0\r\n");
    debugcon_write_str("[DEBUG] ZYROS_RUNTIME_NET_BASE\r\n");

    // STO-11/12 (ADR-144/145): AHCI probe + GPT/ESP/
    // install-plan discovery over bounded AHCI sector
    // reads. Discovery is config/MMIO reads only; a DMA
    // frame is claimed (and retained) only when an ATA
    // disk port exists, so diskless boots keep exact
    // Buddy accounting.
    // STO-15 (ADR-148): when no virtio plan exists, the
    // AHCI plan is installed: a formatted store mounts
    // (boot append inside the armed slot window), a
    // none/intent journal keeps the session for the
    // exact consent format, and every other state
    // closes the session with zero writes. A virtio
    // plan keeps priority and the AHCI disk is then
    // discovery-only, exactly as before.
    {
        use crate::drivers::ahci::{self, AhciClass};
        let mapped = |abar: u64| {
            ensure_mmio_mapped(
                manager,
                hhdm_offset,
                production_root,
                abar,
                2,
                &mut store_dma_frames,
            )
        };
        match ahci::discover(hhdm_offset, mapped) {
            Err(class) => {
                serial::write_str("[INFO] ahci class=");
                serial::write_str(class.as_str());
                serial::write_str(" writes=refused\r\n");
            }
            Ok(controller) => {
                let claimed = manager.allocate(0, None);
                match claimed {
                    Ok(Some(allocation)) if allocation.frame_count() == 1 => {
                        // STO-20: retained session DMA frame
                        // joins store DMA accounting so the
                        // final Buddy delta reconciles.
                        store_dma_frames += 1;
                        let dma = DeviceDma::new([allocation]);
                        let dma_phys = dma.address(0);
                        let opened = ahci::Session::open(
                            hhdm_offset,
                            &controller,
                            dma_phys,
                            &mut install_workspace().sector,
                        );
                        dma.retain_until_reset();
                        match opened {
                            Ok((mut session, identify)) => {
                                let outcome =
                                    ahci_discovery(&mut session, &mut install_workspace().sector);
                                let mut writes_class = "refused";
                                let mut reads = session.reads();
                                let mut failure = session.failure();
                                if let Ok((_, Some(plan))) = &outcome {
                                    if install_plan.is_none()
                                        && install_workspace().readonly_plan.is_none()
                                    {
                                        install_workspace().readonly_plan = Some(*plan);
                                        let (state, keep, mounted) = session_install_state(
                                            &mut session,
                                            "ahci",
                                            "ahci-store-read",
                                            "ahci-store-boot-append",
                                            *plan,
                                            &mut store_state,
                                        );
                                        install_state = state;
                                        reads = session.reads();
                                        failure = session.failure();
                                        if mounted {
                                            writes_class = "mounted-data";
                                        } else if keep {
                                            writes_class = "consent-gated";
                                        }
                                        if keep {
                                            install_workspace().session =
                                                Some(RetainedSession::Ahci(session));
                                        } else {
                                            session.close();
                                        }
                                    } else {
                                        session.close();
                                    }
                                } else {
                                    session.close();
                                }
                                match outcome {
                                    Ok((boot_class, plan)) => {
                                        let _ = plan;
                                        serial::write_str("[INFO] ahci class=ok slot=");
                                        serial::write_dec_u64(u64::from(controller.slot));
                                        serial::write_str(" function=");
                                        serial::write_dec_u64(u64::from(controller.function));
                                        serial::write_str(" port=");
                                        serial::write_dec_u64(u64::from(controller.port));
                                        serial::write_str(" abar=");
                                        serial::write_hex_u64(controller.abar);
                                        serial::write_str(" model=");
                                        let model = &identify.model;
                                        let end = model
                                            .iter()
                                            .rposition(|byte| *byte != b' ')
                                            .map_or(0, |index| index + 1);
                                        serial::write_bytes(&model[..end]);
                                        serial::write_str(" capacity_sectors=");
                                        serial::write_dec_u64(identify.capacity_sectors);
                                        serial::write_str(" boot=");
                                        serial::write_str(boot_class);
                                        serial::write_str(" reads=");
                                        serial::write_dec_u64(u64::from(reads));
                                        if let Some(class) = failure {
                                            serial::write_str(" read_class=");
                                            serial::write_str(class.as_str());
                                        }
                                        serial::write_str(" writes=");
                                        serial::write_str(writes_class);
                                        serial::write_str("\r\n");
                                    }
                                    Err(class) => {
                                        serial::write_str("[INFO] ahci class=");
                                        serial::write_str(class.as_str());
                                        serial::write_str(" port=");
                                        serial::write_dec_u64(u64::from(controller.port));
                                        serial::write_str(" reads=");
                                        serial::write_dec_u64(u64::from(reads));
                                        serial::write_str(" writes=refused\r\n");
                                    }
                                }
                            }
                            Err(class) => {
                                serial::write_str("[INFO] ahci class=");
                                serial::write_str(class.as_str());
                                serial::write_str(" port=");
                                serial::write_dec_u64(u64::from(controller.port));
                                serial::write_str(" writes=refused\r\n");
                            }
                        }
                        let _ = AhciClass::Ok;
                    }
                    _ => {
                        serial::write_str("[INFO] ahci class=dma-claim writes=refused\r\n");
                    }
                }
            }
        }
    }

    // STO-13/14 (ADR-146/147): NVMe probe + GPT/ESP/
    // install-plan discovery over bounded NVMe sector
    // reads, mirroring AHCI. Discovery is config reads
    // only; eight DMA frames are claimed (and retained)
    // only when a controller exists, so diskless boots
    // keep exact Buddy accounting.
    // STO-16 (ADR-149): when no virtio or AHCI plan
    // exists, the NVMe plan is installed exactly like
    // AHCI (priority: virtio, then AHCI, then NVMe;
    // discovery records print for every present
    // source, but only the highest-priority plan is
    // installed and its session retained).
    {
        use crate::drivers::nvme;
        let mapped = |bar0: u64| {
            ensure_mmio_mapped(
                manager,
                hhdm_offset,
                production_root,
                bar0,
                4,
                &mut store_dma_frames,
            )
        };
        match nvme::discover(hhdm_offset, mapped) {
            Err(class) => {
                serial::write_str("[INFO] nvme class=");
                serial::write_str(class.as_str());
                serial::write_str(" writes=refused\r\n");
            }
            Ok(controller) => {
                let claimed = manager.allocate(3, None);
                match claimed {
                    Ok(Some(allocation)) if allocation.frame_count() == 8 => {
                        store_dma_frames += 8;
                        let dma = DeviceDma::new([allocation]);
                        let dma_phys = dma.address(0);
                        let opened = nvme::Session::open(
                            hhdm_offset,
                            &controller,
                            dma_phys,
                            &mut install_workspace().sector,
                        );
                        dma.retain_until_reset();
                        match opened {
                            Ok((mut session, identify)) => {
                                let outcome =
                                    nvme_discovery(&mut session, &mut install_workspace().sector);
                                let mut writes_class = "refused";
                                let mut reads = session.reads();
                                let mut failure = session.failure();
                                if let Ok((_, Some(plan))) = &outcome {
                                    if install_plan.is_none()
                                        && install_workspace().readonly_plan.is_none()
                                    {
                                        install_workspace().readonly_plan = Some(*plan);
                                        let (state, keep, mounted) = session_install_state(
                                            &mut session,
                                            "nvme",
                                            "nvme-store-read",
                                            "nvme-store-boot-append",
                                            *plan,
                                            &mut store_state,
                                        );
                                        install_state = state;
                                        reads = session.reads();
                                        failure = session.failure();
                                        if mounted {
                                            writes_class = "mounted-data";
                                        } else if keep {
                                            writes_class = "consent-gated";
                                        }
                                        if keep {
                                            install_workspace().session =
                                                Some(RetainedSession::Nvme(session));
                                        } else {
                                            session.close();
                                        }
                                    } else {
                                        session.close();
                                    }
                                } else {
                                    session.close();
                                }
                                match outcome {
                                    Ok((boot_class, plan)) => {
                                        let _ = plan;
                                        nvme_record(
                                            &controller,
                                            &identify,
                                            boot_class,
                                            reads,
                                            failure,
                                            writes_class,
                                        );
                                    }
                                    Err(class) => {
                                        serial::write_str("[INFO] nvme class=");
                                        serial::write_str(class.as_str());
                                        serial::write_str(" slot=");
                                        serial::write_dec_u64(u64::from(controller.slot));
                                        serial::write_str(" reads=");
                                        serial::write_dec_u64(u64::from(reads));
                                        serial::write_str(" writes=refused\r\n");
                                    }
                                }
                            }
                            Err(class) => {
                                serial::write_str("[INFO] nvme class=");
                                serial::write_str(class.as_str());
                                serial::write_str(" slot=");
                                serial::write_dec_u64(u64::from(controller.slot));
                                serial::write_str(" writes=refused\r\n");
                            }
                        }
                    }
                    _ => {
                        serial::write_str("[INFO] nvme class=dma-claim writes=refused\r\n");
                    }
                }
            }
        }
    }

    // One queue: validation workers 1-4 then init id 5, or
    // operational init alone as id 1, Ready before the
    // single arming.
    let mut table = um::UnifiedTable::for_scenario(validation);
    for _ in 0..workers {
        if table.create(um::EntityKind::KernelWorker).is_err() {
            fail("capacity", table.created() as u64);
        }
    }
    if table.create(um::EntityKind::UserProcess).is_err()
        || table.create(um::EntityKind::KernelWorker).is_ok()
        || !table.validate()
    {
        fail("capacity", workers + 1);
    }
    // SAFETY: see SyncCell note; installed before the first
    // dispatch and retained after controlled stop.
    unsafe {
        *CONTEXT.0.get() = Some(UnifiedContext {
            table,
            lock: IrqLock::new(),
            expect: Expectations {
                user_cs: u64::from(user_cs),
                user_ss: u64::from(user_ss),
                probe_rip: 0,
                wx_rip: 0,
                entry_stack_base,
                entry_stack_top,
                expect_if: true,
            },
            user_frames: [
                // USR-01: entry ABI v1 at the ELF entry
                // point; rsp/rdi/rsi from first_entry.
                {
                    let mut frame = UserFrame::first_entry_preempt(1);
                    frame.rip = init_entry;
                    frame
                },
                UserFrame::default(),
                UserFrame::default(),
                UserFrame::default(),
                UserFrame::default(),
                UserFrame::default(),
                UserFrame::default(),
                UserFrame::default(),
            ],
            user_roots: [root, 0, 0, 0, 0, 0, 0, 0],
            slot_pid: [1, 0, 0, 0, 0, 0, 0, 0],
            spawn: SpawnTable::new(),
            supervisor: Supervisor::for_scenario(validation),
            pending: None,
            waiting_for: 0,
            ipc: IpcTable::new(),
            recv_ptr: [0; 8],
            recv_chan: [0; 8],
            ipc_send_efault: 0,
            ipc_recv_efault: 0,
            ipc_recv_einval: 0,
            write_epipe: 0,
            console_out_msgs: 0,
            console_out_bytes: 0,
            elf_loads: 0,
            elf_rejects: 0,
            line: LineDiscipline::new(),
            echo_batch: EchoBatch::new(),
            input_armed: false,
            injected_index: 0,
            injected_bytes: 0,
            serial_bytes: 0,
            #[cfg(zyros_keyboard)]
            keyboard: crate::drivers::ps2::Keyboard::default(),
            console_polls: 0,
            console_line_len: 0,
            console_lines: 0,
            ack_received: false,
            secret_next_line: false,
            operator: OperatorState::new(),
            opcmd_ptr: 0,
            contained_events: 0,
            quotas: QuotaTable::new(),
            perf_console_tick: 0,
            perf_console_dispatches: 0,
            perf_console_trace_bytes: 0,
            perf_spawn_frames: 0,
            perf_spawn_zero_bytes: 0,
            perf_spawn_zero_skipped_bytes: 0,
            perf_frames_freed: 0,
            perf_child_frames_live: 0,
            perf_child_frames_max: 0,
            io_tracker: crate::unified::IoTracker::new(),
            phase: crate::unified::PhaseTracker::new(),
            store: store_state,
            install_plan: install_plan.or(install_workspace().readonly_plan),
            install_state,
            install_attempts: 0,
            io: None,
            store_dev,
            store_queue,
            net_dev,
            net_recv_ptr: 0,
            net_recv_pid: 0,
            net_recv_deadline: 0,
            net_recv_park_tick: 0,
            ram_frames: store_ram_frames,
            node_health_queries: 0,
            kill_pending: 0,
            kill_esrch: 0,
            kill_eperm: 0,
            init_syscalls: 0,
            init_getpid: 0,
            spawn_ok: 0,
            spawn_enoent: 0,
            spawn_eagain: 0,
            wait_ok: 0,
            wait_echild: 0,
            reaps: 0,
            child_exits: 0,
            child_kills: 0,
            reap_cr3_loads: 0,
            kernel_root: production_root,
            production: true,
            validation,
            hhdm_offset,
            getpid: 0,
            syscalls: 0,
            enosys: 0,
            write_ok: 0,
            write_efault: 0,
            write_einval: 0,
            sleep_einval: 0,
            terminal: 0,
            init_faults: 0,
            actual_cr3_loads: 0,
            setup_loads: 0,
            worker_heap_allocs: 0,
            worker_heap_frees: 0,
        });
        (*boot_tcb()).state = ThreadState::Running.as_u32();
    }
    BSP.current.store(boot_tcb() as u64, Ordering::Relaxed);
    for id in 1..=workers {
        serial::write_str("[RT-LOAD] id=");
        serial::write_dec_u64(id);
        serial::write_str(" kind=kernel_worker stack=");
        serial::write_hex_u64(stack_base(id));
        serial::write_str(" guard=1 frames=4 heap_blocks=16\r\n");
    }
    serial::write_str("[RT-LOAD] id=");
    serial::write_dec_u64(workers + 1);
    serial::write_str(" kind=user_process pid=1 root=");
    serial::write_hex_u64(root);
    serial::write_str(" user_leaves=23 guard=1 frames=27 kernel_half_equal=1\r\n");
    debugcon_write_str("[DEBUG] ZYROS_RUNTIME_LOAD\r\n");

    // SAFETY: clone kernel half is byte-exact shared tables;
    // SMEP/SMAP enabled only if advertised; kernel never
    // dereferences a user VA at CPL0.
    let _prior_cr4 = unsafe { activation::enable_smep_smap_if_advertised() };
    if !arm_timer() {
        fail("arm", 0);
    }
    // NV-02 dispatcher service: child allocation tokens live
    // here (manager lifetimes), pending requests live in the
    // context. Runs IF-clear in boot context before the next
    // dispatch; spawn claims the child's proportional
    // Buddy frames (AD-07: 10 for a blob, tables + stack +
    // data + segment pages for an ELF, quota-bounded) and
    // builds a cloned root; reap returns exactly those.
    let mut child_allocations: [Option<[Option<_>; 24]>; 7] = [const { None }; 7];
    let mut child_frame_counts = [0u64; 7];
    let mut service = || {
        with_context(|context| {
            let Some(pending) = context.pending.take() else {
                return true;
            };
            match pending {
                Pending::Spawn {
                    image,
                    grants,
                    service,
                    uid,
                    auto,
                } => {
                    // REC-01: refusal answer for this
                    // spawn. Init-requested spawns answer
                    // -errno in init's rax; a kernel
                    // auto-respawn has no waiter, so a
                    // refusal marks the service Failed
                    // (operator svc start recovers) and
                    // init's frame is never touched.
                    macro_rules! refuse_spawn {
                        ($errno:expr) => {
                            if auto {
                                context.supervisor.note_auto_spawn_refused(
                                    service,
                                    exceptions::userpreempt::tick_cell(),
                                );
                                agent_note_spawn_refused(service);
                                record_contained(
                                    context,
                                    "svc-auto-restart",
                                    crate::unified::RecoveryAction::RestartService,
                                    service,
                                );
                            } else {
                                context.user_frames[0].rax = (-$errno) as u64;
                            }
                        };
                    }
                    // NV-04/AD-07: ELF images validate before
                    // any frame claim; a malformed or
                    // over-quota image is a classed rejection
                    // for init (-EINVAL, or -ENOMEM for
                    // quota), never a boot failure, and
                    // claims no Buddy frames.
                    let elf = match image_elf_bytes(image) {
                        Some(bytes) => match parse_elf(bytes) {
                            Ok(parsed) => Some((bytes, parsed)),
                            Err(error) => {
                                context.elf_rejects += 1;
                                refuse_spawn!(error.errno());
                                serial::write_str("[RT-ELF-REJECT] image=");
                                serial::write_dec_u64(image);
                                serial::write_str(" class=");
                                serial::write_str(error.as_str());
                                serial::write_str(" errno=");
                                serial::write_dec_u64(error.errno() as u64);
                                serial::write_str(" frames=0\r\n");
                                return true;
                            }
                        },
                        None => None,
                    };
                    // AD-07 proportional allocation: tables +
                    // stack + data page + exactly the distinct
                    // segment pages (10 for a blob). The quota
                    // was enforced in parse_elf; re-check the
                    // claim here so no path can exceed it.
                    let frames_needed = match &elf {
                        Some((_, parsed)) => parsed.child_frames(),
                        None => BLOB_CHILD_FRAMES,
                    };
                    if frames_needed > PROCESS_FRAME_QUOTA {
                        return false;
                    }
                    // PERF-11 (ADR-105): per-service frame
                    // quota, checked on the exact claim
                    // before any frame is claimed. Refusal
                    // is classed `-ENOMEM`, claims nothing,
                    // and init survives.
                    if service != 0
                        && context
                            .supervisor
                            .check_frame_quota(service, frames_needed)
                            .is_err()
                    {
                        context.supervisor.note_reject();
                        refuse_spawn!(ENOMEM);
                        serial::write_str("[RT-SVC-REJECT] svc=");
                        serial::write_dec_u64(service);
                        serial::write_str(" name=");
                        serial::write_str(
                            Supervisor::def(service).map_or("unknown", |def| def.name),
                        );
                        serial::write_str(" class=quota errno=");
                        serial::write_dec_u64(ENOMEM as u64);
                        serial::write_str(" frames=0\r\n");
                        return true;
                    }
                    let buddy_before = match manager.audit() {
                        Ok(accounting) => accounting.free_frames(),
                        Err(_) => return false,
                    };
                    // FIX-03 (ADR-108): transactional claim.
                    // Genuine memory exhaustion refuses the
                    // spawn `-ENOMEM` with every claimed
                    // frame rolled back; other services and
                    // init keep running. The pid is
                    // committed only after the full claim.
                    // Accounting mirrors
                    // `process::simulate_spawn_claim`.
                    if buddy_before < frames_needed {
                        refuse_spawn!(ENOMEM);
                        serial::write_str("[RT-SPAWN-REJECT] image=");
                        serial::write_dec_u64(image);
                        serial::write_str(" class=enomem errno=");
                        serial::write_dec_u64(ENOMEM as u64);
                        serial::write_str(" needed=");
                        serial::write_dec_u64(frames_needed);
                        serial::write_str(" claimed=0 rolled_back=0 buddy_free=");
                        serial::write_dec_u64(buddy_before);
                        serial::write_str("\r\n");
                        return true;
                    }
                    let mut allocations: [Option<_>; 24] = [const { None }; 24];
                    let mut frames = [0u64; 24];
                    for index in 0..frames_needed as usize {
                        let allocation = match manager.allocate(0, None) {
                            Ok(Some(allocation)) => allocation,
                            _ => {
                                // Roll back every frame claimed
                                // so far; a free failure here
                                // is an allocator invariant
                                // break, not exhaustion.
                                for claimed in allocations.iter_mut().take(index) {
                                    if let Some(allocation) = claimed.take() {
                                        if manager.free(allocation).is_err() {
                                            return false;
                                        }
                                    }
                                }
                                refuse_spawn!(ENOMEM);
                                serial::write_str("[RT-SPAWN-REJECT] image=");
                                serial::write_dec_u64(image);
                                serial::write_str(" class=enomem errno=");
                                serial::write_dec_u64(ENOMEM as u64);
                                serial::write_str(" needed=");
                                serial::write_dec_u64(frames_needed);
                                serial::write_str(" claimed=");
                                serial::write_dec_u64(index as u64);
                                serial::write_str(" rolled_back=");
                                serial::write_dec_u64(index as u64);
                                serial::write_str(" buddy_free=");
                                serial::write_dec_u64(buddy_before);
                                serial::write_str("\r\n");
                                return true;
                            }
                        };
                        if allocation.frame_count() != 1
                            || allocation.physical_start() % PAGE_BYTES != 0
                        {
                            return false;
                        }
                        frames[index] = allocation.physical_start();
                        allocations[index] = Some(allocation);
                        // PERF-08 (ADR-104): no pre-zero here.
                        // Frames a later write overwrites in
                        // full (root clone, stack fill,
                        // exact-cover ELF page) never need it;
                        // the rest are zeroed once the leaf
                        // plan below names them.
                    }
                    let (pid, slot) = match context.spawn.commit_spawn_as(1, image, grants, uid) {
                        Ok(pair) => pair,
                        Err(error) => {
                            // FIX-03: commit refused after the
                            // claim; roll every frame back
                            // and refuse classed, never halt.
                            for claimed in allocations.iter_mut() {
                                if let Some(allocation) = claimed.take() {
                                    if manager.free(allocation).is_err() {
                                        return false;
                                    }
                                }
                            }
                            let errno = match error {
                                crate::process::SpawnError::Again => EAGAIN,
                                crate::process::SpawnError::NoEnt => ENOENT,
                                crate::process::SpawnError::InvalidGrant => EINVAL,
                                crate::process::SpawnError::ReceiverBusy => EBUSY,
                                _ => EINVAL,
                            };
                            if errno == EAGAIN {
                                context.spawn_eagain += 1;
                            }
                            refuse_spawn!(errno);
                            serial::write_str("[RT-SPAWN-REJECT] image=");
                            serial::write_dec_u64(image);
                            serial::write_str(" class=commit errno=");
                            serial::write_dec_u64(errno as u64);
                            serial::write_str(" needed=");
                            serial::write_dec_u64(frames_needed);
                            serial::write_str(" claimed=");
                            serial::write_dec_u64(frames_needed);
                            serial::write_str(" rolled_back=");
                            serial::write_dec_u64(frames_needed);
                            serial::write_str(" buddy_free=");
                            serial::write_dec_u64(buddy_before);
                            serial::write_str("\r\n");
                            return true;
                        }
                    };
                    if slot == 0 || slot > 7 {
                        return false;
                    }
                    let [croot, cpdpt, cpd, cpt] = [frames[0], frames[1], frames[2], frames[3]];
                    // Leaf plan: (VA, frame, PTE flags). Blob
                    // children keep the code/data/stack shape;
                    // ELF children map exactly their segment
                    // pages (W^X per segment), the data page
                    // when no segment covers it, and the stack.
                    let mut leaves = [(0u64, 0u64, 0u64); 23];
                    let mut leaf_count = 0usize;
                    let mut next_frame = 4usize;
                    let mut data_frame = 0u64;
                    let mut stack_frames = [0u64; 4];
                    if let Some((_, parsed)) = &elf {
                        // PERF-08: one-pass page plan instead
                        // of rescanning per page via page_at.
                        for (page, flags) in parsed.page_plan()[..parsed.page_count() as usize]
                            .iter()
                            .copied()
                        {
                            let pte = if flags & 0x1 != 0 {
                                0x5
                            } else if flags & 0x2 != 0 {
                                0x7 | NX
                            } else {
                                0x5 | NX
                            };
                            leaves[leaf_count] = (page, frames[next_frame], pte);
                            if page == DATA_VA {
                                data_frame = frames[next_frame];
                            }
                            leaf_count += 1;
                            next_frame += 1;
                        }
                        if data_frame == 0 {
                            data_frame = frames[next_frame];
                            leaves[leaf_count] = (DATA_VA, data_frame, 0x7 | NX);
                            leaf_count += 1;
                            next_frame += 1;
                        }
                    } else {
                        leaves[leaf_count] = (CODE_VA, frames[next_frame], 0x5);
                        leaf_count += 1;
                        next_frame += 1;
                        data_frame = frames[next_frame];
                        leaves[leaf_count] = (DATA_VA, data_frame, 0x7 | NX);
                        leaf_count += 1;
                        next_frame += 1;
                    }
                    for page in 0..4usize {
                        stack_frames[page] = frames[next_frame];
                        leaves[leaf_count] = (
                            STACK_BASE + page as u64 * PAGE_BYTES,
                            stack_frames[page],
                            0x7 | NX,
                        );
                        leaf_count += 1;
                        next_frame += 1;
                    }
                    if next_frame as u64 != frames_needed {
                        return false;
                    }
                    // PERF-08 zeroing, exact set only: the
                    // three lower tables (few entries written
                    // below), the data page and partial
                    // segment/blob pages (bss/edges). Skipped:
                    // root (all 512 entries written below),
                    // stack (STACK_FILL overwrites), and
                    // exact-cover ELF pages (segment copy
                    // overwrites). No frame reaches the child
                    // with stale bytes: every byte is either
                    // zeroed here or written before first run.
                    let mut zeroed_frames = 0u64;
                    let mut zero_frame = |physical: u64| {
                        zeroed_frames += 1;
                        // SAFETY: exclusively claimed frame, HHDM.
                        unsafe {
                            core::ptr::write_bytes(
                                (hhdm_offset + physical) as *mut u8,
                                0,
                                PAGE_BYTES as usize,
                            );
                        }
                    };
                    zero_frame(cpdpt);
                    zero_frame(cpd);
                    zero_frame(cpt);
                    for (va, physical, _) in leaves[..leaf_count].iter().copied() {
                        let stack_page = (STACK_BASE..STACK_TOP).contains(&va);
                        let exact_cover = match &elf {
                            Some((_, parsed)) => parsed.page_fully_file_backed(va),
                            None => false,
                        };
                        if !stack_page && !exact_cover {
                            zero_frame(physical);
                        }
                    }
                    context.perf_spawn_frames += frames_needed;
                    context.perf_spawn_zero_bytes += zeroed_frames * PAGE_BYTES;
                    context.perf_spawn_zero_skipped_bytes +=
                        (frames_needed - zeroed_frames) * PAGE_BYTES;
                    context.perf_child_frames_live += frames_needed;
                    if context.perf_child_frames_live > context.perf_child_frames_max {
                        context.perf_child_frames_max = context.perf_child_frames_live;
                    }
                    for index in 0..512u64 {
                        let value = if index >= 256 {
                            hhdm_read_u64(hhdm_offset, production_root, index * 8)
                        } else {
                            0
                        };
                        hhdm_write_u64(hhdm_offset, croot, index * 8, value);
                    }
                    hhdm_write_u64(hhdm_offset, croot, 0, cpdpt | 0x7);
                    hhdm_write_u64(hhdm_offset, cpdpt, 0, cpd | 0x7);
                    hhdm_write_u64(hhdm_offset, cpd, 2 * 8, cpt | 0x7);
                    hhdm_write_u64(hhdm_offset, cpt, 2 * 8, 1 << 9);
                    for (va, physical, flags) in leaves[..leaf_count].iter().copied() {
                        let index = (va - WINDOW_BASE) / PAGE_BYTES;
                        if index >= 512 {
                            return false;
                        }
                        hhdm_write_u64(hhdm_offset, cpt, index * 8, physical | flags);
                    }
                    if let Some((bytes, parsed)) = &elf {
                        // Segment copy page by page into the
                        // claimed frames (partial pages zeroed
                        // above, so the memsz tail is bss;
                        // exact-cover pages fully overwritten).
                        // Placement
                        // and quota were validated by parse_elf.
                        for segment in parsed.segments.iter().filter_map(|s| *s) {
                            let mut done = 0u64;
                            while done < segment.filesz {
                                let va = segment.vaddr + done;
                                let page = va & !0xfff;
                                let offset = va - page;
                                let chunk =
                                    core::cmp::min(PAGE_BYTES - offset, segment.filesz - done);
                                let Some((_, frame, _)) = leaves[..leaf_count]
                                    .iter()
                                    .copied()
                                    .find(|(leaf_va, _, _)| *leaf_va == page)
                                else {
                                    return false;
                                };
                                // SAFETY: claimed frame via HHDM;
                                // source is the embedded image.
                                unsafe {
                                    core::ptr::copy_nonoverlapping(
                                        bytes.as_ptr().add((segment.offset + done) as usize),
                                        (hhdm_offset + frame + offset) as *mut u8,
                                        chunk as usize,
                                    );
                                }
                                done += chunk;
                            }
                        }
                    }
                    let (blob_start, blob_end) = match image {
                        crate::process::IMAGE_EXIT7 => (
                            zyros_child_exit7_blob_start as *const () as u64,
                            zyros_child_exit7_blob_end as *const () as u64,
                        ),
                        IMAGE_CONSOLE => (
                            zyros_console_blob_start as *const () as u64,
                            zyros_console_blob_end as *const () as u64,
                        ),
                        IMAGE_PING => (
                            zyros_ping_blob_start as *const () as u64,
                            zyros_ping_blob_end as *const () as u64,
                        ),
                        IMAGE_PONG => (
                            zyros_pong_blob_start as *const () as u64,
                            zyros_pong_blob_end as *const () as u64,
                        ),
                        crate::process::IMAGE_SVC_OK => (
                            zyros_svc_ok_blob_start as *const () as u64,
                            zyros_svc_ok_blob_end as *const () as u64,
                        ),
                        IMAGE_WAITER => (
                            zyros_waiter_blob_start as *const () as u64,
                            zyros_waiter_blob_end as *const () as u64,
                        ),
                        _ => (
                            zyros_child_fault_blob_start as *const () as u64,
                            zyros_child_fault_blob_end as *const () as u64,
                        ),
                    };
                    if elf.is_none()
                        && (blob_end <= blob_start || blob_end - blob_start >= PAGE_BYTES)
                    {
                        return false;
                    }
                    let blob_len = (blob_end - blob_start) as usize;
                    // SAFETY: kernel-text blob into claimed code
                    // frame via HHDM; stack fill via HHDM. ELF
                    // images already copied their segments.
                    unsafe {
                        if elf.is_none() {
                            core::ptr::copy_nonoverlapping(
                                blob_start as *const u8,
                                (hhdm_offset + leaves[0].1) as *mut u8,
                                blob_len,
                            );
                        }
                        for physical in stack_frames {
                            core::ptr::write_bytes(
                                (hhdm_offset + physical) as *mut u8,
                                STACK_FILL,
                                PAGE_BYTES as usize,
                            );
                        }
                    }
                    hhdm_write_u64(hhdm_offset, data_frame, 0, process_magic(pid));
                    hhdm_write_u64(hhdm_offset, data_frame, 8, pid);
                    hhdm_write_u64(hhdm_offset, stack_frames[0], 0, CANARY);
                    for (va, physical, flags) in leaves[..leaf_count].iter().copied() {
                        match walk_leaf(hhdm_offset, croot, va) {
                            Some(entry) if entry == physical | flags => {}
                            _ => return false,
                        }
                    }
                    if walk_leaf(hhdm_offset, croot, GUARD_VA).is_some() {
                        return false;
                    }
                    let entity = match context.table.create(um::EntityKind::UserProcess) {
                        Ok(entity) => entity,
                        Err(_) => return false,
                    };
                    if entity != context.table.workers() + 1 + slot as u64 {
                        return false;
                    }
                    child_allocations[slot - 1] = Some(allocations);
                    child_frame_counts[slot - 1] = frames_needed;

                    context.slot_pid[slot] = pid;
                    let primary_gid = context.store.record.user_primary_gid(uid).unwrap_or(uid);
                    context.ipc.claim_receivers(
                        pid,
                        grants,
                        IpcCaller::new(uid, primary_gid, false),
                    );
                    context.user_roots[slot] = croot;
                    context.user_frames[slot] = UserFrame::first_entry_preempt(pid);
                    if let Some((_, parsed)) = &elf {
                        // ELF entry ABI v1: rip = e_entry, the
                        // rest of first_entry_preempt (rsp, rdi
                        // pid, rsi magic) is unchanged.
                        context.user_frames[slot].rip = parsed.entry;
                        context.elf_loads += 1;
                    }
                    if !auto {
                        context.user_frames[0].rax = pid;
                    }
                    context.spawn_ok += 1;
                    let buddy_after = match manager.audit() {
                        Ok(accounting) => accounting.free_frames(),
                        Err(_) => return false,
                    };
                    if buddy_before - buddy_after != frames_needed {
                        return false;
                    }
                    serial::write_str("[RT-SPAWN] pid=");
                    serial::write_dec_u64(pid);
                    serial::write_str(" parent=1 image=");
                    serial::write_dec_u64(image);
                    serial::write_str(" slot=");
                    serial::write_dec_u64(slot as u64);
                    serial::write_str(" root=");
                    serial::write_hex_u64(croot);
                    serial::write_str(" frames=");
                    serial::write_dec_u64(frames_needed);
                    serial::write_str(" buddy_free_before=");
                    serial::write_dec_u64(buddy_before);
                    serial::write_str(" buddy_free_after=");
                    serial::write_dec_u64(buddy_after);
                    serial::write_str(" uid=");
                    serial::write_dec_u64(u64::from(uid));
                    serial::write_str("\r\n");
                    if service != 0 {
                        // NV-05: commit the supervised start now
                        // that the child pid exists; policy,
                        // budget and backoff were checked at the
                        // spawn syscall before any frame claim.
                        let now = exceptions::userpreempt::tick_cell();
                        let restarts = match context.supervisor.commit_start(service, pid, now) {
                            Ok(restarts) => restarts,
                            Err(_) => return false,
                        };
                        if auto {
                            agent_note_spawn_committed(service, pid);
                        }
                        let def = match Supervisor::def(service) {
                            Some(def) => def,
                            None => return false,
                        };
                        serial::write_str("[RT-SVC-START] svc=");
                        serial::write_dec_u64(def.id);
                        serial::write_str(" name=");
                        serial::write_str(def.name);
                        serial::write_str(" image=");
                        serial::write_dec_u64(image);
                        serial::write_str(" pid=");
                        serial::write_dec_u64(pid);
                        serial::write_str(" start=");
                        serial::write_dec_u64(restarts + 1);
                        serial::write_str(" restart=");
                        serial::write_dec_u64(restarts);
                        serial::write_str(" policy=");
                        serial::write_str(def.policy.as_str());
                        serial::write_str(" max_restarts=");
                        serial::write_dec_u64(def.max_restarts);
                        serial::write_str(" backoff_ticks=");
                        serial::write_dec_u64(def.backoff_ticks);
                        serial::write_str(if def.heartbeat {
                            " health=heartbeat"
                        } else {
                            " health=exit-watch"
                        });
                        serial::write_str(" tick=");
                        serial::write_dec_u64(now);
                        // SVC-01: exponential-backoff cap and
                        // graceful-stop deadline for this
                        // service (append-only record fields).
                        serial::write_str(" max_backoff_ticks=");
                        serial::write_dec_u64(def.max_backoff_ticks);
                        serial::write_str(" stop_timeout_ticks=");
                        serial::write_dec_u64(def.stop_timeout_ticks);
                        serial::write_str("\r\n");
                    }
                    if let Some((bytes, parsed)) = &elf {
                        serial::write_str("[RT-ELF-LOAD] pid=");
                        serial::write_dec_u64(pid);
                        serial::write_str(" image=");
                        serial::write_dec_u64(image);
                        serial::write_str(" entry=");
                        serial::write_hex_u64(parsed.entry);
                        serial::write_str(" segments=");
                        serial::write_dec_u64(parsed.segment_count as u64);
                        serial::write_str(" filesz=");
                        serial::write_dec_u64(parsed.filesz_total());
                        serial::write_str(" memsz=");
                        serial::write_dec_u64(parsed.memsz_total());
                        serial::write_str(" checksum=");
                        serial::write_hex_u64(checksum_fnv1a64(bytes));
                        serial::write_str(" pages=");
                        serial::write_dec_u64(parsed.page_count());
                        serial::write_str(" frames=");
                        serial::write_dec_u64(frames_needed);
                        serial::write_str("\r\n");
                    }
                    true
                }
                Pending::Reap { pid, slot, status } => {
                    if slot == 0 || slot > 7 {
                        return false;
                    }
                    let buddy_before = match manager.audit() {
                        Ok(accounting) => accounting.free_frames(),
                        Err(_) => return false,
                    };
                    let child_root = context.user_roots[slot];
                    if activation::observed_cr3() == child_root {
                        // SAFETY: production root retained, IF
                        // clear, tick may be live but no entity is
                        // Running in the dispatcher.
                        unsafe { activation::load_cr3_sustained(production_root) };
                        context.actual_cr3_loads += 1;
                        context.reap_cr3_loads += 1;
                        context.table.note_reap_root_load();
                    }
                    let Some(allocations) = child_allocations[slot - 1].take() else {
                        return false;
                    };
                    let frames_freed = child_frame_counts[slot - 1];
                    if frames_freed == 0 || frames_freed > PROCESS_FRAME_QUOTA {
                        return false;
                    }
                    child_frame_counts[slot - 1] = 0;
                    context.perf_frames_freed += frames_freed;
                    context.perf_child_frames_live =
                        context.perf_child_frames_live.saturating_sub(frames_freed);
                    for allocation in allocations.into_iter().take(frames_freed as usize) {
                        let Some(allocation) = allocation else {
                            return false;
                        };
                        if manager.free(allocation).is_err() {
                            return false;
                        }
                    }
                    let entity = context.table.workers() + 1 + slot as u64;
                    if context.table.remove_exited(entity).is_err() {
                        return false;
                    }

                    context.slot_pid[slot] = 0;
                    context.user_roots[slot] = 0;
                    let buddy_after = match manager.audit() {
                        Ok(accounting) => accounting.free_frames(),
                        Err(_) => return false,
                    };
                    if buddy_after - buddy_before != frames_freed {
                        return false;
                    }
                    serial::write_str("[RT-REAP] pid=");
                    serial::write_dec_u64(pid);
                    serial::write_str(" parent=1 status=");
                    serial::write_dec_u64(status);
                    serial::write_str(" slot=");
                    serial::write_dec_u64(slot as u64);
                    serial::write_str(" frames=");
                    serial::write_dec_u64(frames_freed);
                    serial::write_str(" buddy_free_before=");
                    serial::write_dec_u64(buddy_before);
                    serial::write_str(" buddy_free_after=");
                    serial::write_dec_u64(buddy_after);
                    serial::write_str("\r\n");
                    true
                }
            }
        })
    };
    dispatch_loop(
        production_root,
        production_root,
        user_cs,
        user_ss,
        &mut service,
    );
    if !close_timer() {
        fail("close", 0);
    }
    // Restore the production root if the last dispatch left
    // init's root active (counted as the one setup/teardown
    // load; there was no setup load, boot already ran on
    // the production root).
    if activation::observed_cr3() != production_root {
        // SAFETY: production root tables are retained and
        // the shared kernel half is identical; IF clear,
        // tick stopped, full flush, no PCID.
        unsafe { activation::load_cr3_sustained(production_root) };
        with_context(|c| c.actual_cr3_loads += 1);
        with_context(|c| c.setup_loads += 1);
    }
    if activation::observed_cr3() != production_root || activation::interrupts_enabled() {
        fail("restore", activation::observed_cr3());
    }

    // --- Exact outcome audit ---------------------------------
    let ticks = exceptions::userpreempt::tick_cell();
    let terminal = with_context(|c| c.terminal);
    with_context(|context| {
        let table = &context.table;
        let workers_exact = (1..=context.table.workers()).all(|id| {
            table.entity_yields(id) == um::PROD_WORKER_YIELDS
                && table.entity_sleeps(id) == um::PROD_WORKER_SLEEPS
                && table.entity_wakes(id) == um::PROD_WORKER_SLEEPS
                && table.entity_preemptions(id) >= um::MIN_PREEMPTIONS
                && table.entity_dispatches(id)
                    == table.entity_preemptions(id)
                        + um::PROD_WORKER_YIELDS
                        + um::PROD_WORKER_SLEEPS
                        + 1
        });
        let common = table.all_exited()
            && table.validate()
            && workers_exact
            && ticks > 0
            && (!context.validation || ticks < um::TICK_CAP)
            && ticks
                == table.kernel_worker_ticks()
                    + table.user_quantum_ticks()
                    + table.user_preempt_ticks()
                    + table.idle_ticks()
            && table.dispatcher_ticks() == 0
            && table.irq_ticks() == 0
            && table.user_preempt_ticks() == table.user_preemptions_total()
            && context.worker_heap_allocs == context.table.workers() * um::PROD_WORKER_HEAP_BLOCKS
            && context.worker_heap_frees == context.table.workers() * um::PROD_WORKER_HEAP_BLOCKS
            && context.lock.depth() == 0
            && context.lock.acquisitions() == context.lock.releases()
            && context.lock.max_depth() == u32::from(context.table.workers() > 0)
            && context.actual_cr3_loads
                == table.cr3_loads()
                    + table.idle_cr3_loads()
                    + context.setup_loads
                    + context.reap_cr3_loads
            && context.setup_loads <= 1
            && context.io.is_none()
            && context.pending.is_none()
            && context.spawn.live_or_zombie() == 1;
        if !common {
            fail("accounting-common", table.dispatches());
        }
        match terminal {
            0 => {
                if !table.closed_runtime(ticks, context.validation)
                    || !context.supervisor.quiescent()
                    || !context.ipc.all_queues_empty()
                    || context.waiting_for != 0
                    || context.kill_pending != 0
                    || context.opcmd_ptr != 0
                    || context.net_recv_pid != 0
                    || context.store_queue.submitted()
                        != context.store_queue.completed() + context.store_queue.abandoned()
                    || context.store_queue.refused() != 0
                    || !context.store_queue.is_empty()
                    // STO-01: absent device is the degraded
                    // boot shape, not an invariant break.
                    || !(context.store_dev.present()
                        // STO-20: an AHCI/NVMe session store
                        // mounts with no virtio device.
                        || install_workspace().session_store
                        || context.store.mount_state
                            == crate::storage::MountState::Absent)
                    || (context.store.writable() && context.store.record.node_id == 0)
                    || context.ram_frames == 0
                    || context.operator.power().is_none()
                    || context.spawn.spawned() != context.spawn.reaped()
                {
                    fail("runtime-invariant", table.dispatches());
                }
                #[cfg(zyros_demo)]
                demo::verify(context, ticks);
            }
            1 if context.init_faults == 1 => {}
            2 => {}
            _ => fail("terminal", terminal),
        }
    });
    let mut max_watermark = 0u64;
    // Operationally there are no worker stacks: watermark and
    // headroom report 0, never a fabricated stack geometry.
    let mut min_headroom = if workers > 0 { STACK_BYTES as u64 } else { 0 };
    let mut work_total = 0u64;
    for id in 1..=workers {
        let tcb = worker_tcb(id);
        // SAFETY: exited worker TCB, not running, IF clear.
        unsafe {
            if !(*tcb).canary_intact()
                || (*tcb).pattern_errors != 0
                || (*tcb).work_count != um::PROD_WORKER_WORK_UNITS
                || (*tcb).result != (id << 32) | um::PROD_WORKER_WORK_UNITS
                || (*tcb).preempt_count != with_context(|c| c.table.entity_preemptions(id))
                || (*tcb).run_count != with_context(|c| c.table.entity_dispatches(id))
            {
                fail("accounting", id + 300);
            }
            work_total += (*tcb).work_count;
        }
        let words = stack_words(stack_kernel_bases[(id - 1) as usize]);
        if words[..STACK_CANARY_BYTES / 8]
            .iter()
            .any(|&word| word != STACK_FILL_PATTERN)
        {
            fail("canary", id + 100);
        }
        let first_changed = words
            .iter()
            .position(|&word| word != STACK_FILL_PATTERN)
            .unwrap_or(words.len());
        let headroom = (first_changed * 8) as u64;
        let watermark = STACK_BYTES as u64 - headroom;
        if watermark == 0
            || watermark >= (STACK_BYTES - STACK_CANARY_BYTES) as u64
            || headroom < (STACK_CANARY_BYTES + MIN_STACK_HEADROOM_BYTES) as u64
        {
            fail("headroom", headroom);
        }
        max_watermark = max_watermark.max(watermark);
        min_headroom = min_headroom.min(headroom);
    }
    let spin = hhdm_read_u64(hhdm_offset, data, 32);
    let error_mask = hhdm_read_u64(hhdm_offset, data, 24);
    // PERF-02: the yield/error-mask/spin/sleep data slots
    // are validation script evidence. Operational init
    // never runs that script, so only identity and the
    // stack canary are audited there.
    if terminal == 0
        && (hhdm_read_u64(hhdm_offset, data, 0) != process_magic(1)
            || hhdm_read_u64(hhdm_offset, data, 8) != 1
            || hhdm_read_u64(hhdm_offset, stack0, 0) != CANARY
            || (validation
                && (hhdm_read_u64(hhdm_offset, data, 16) != 1
                    || error_mask != 0x3
                    || spin != COMPUTE_ITERS
                    || hhdm_read_u64(hhdm_offset, data, 40) != 32)))
    {
        fail("init-evidence", error_mask);
    }
    // SAFETY: entry stack exclusively owned; read-only.
    let entry_canary = unsafe { core::ptr::read_volatile(entry_stack_base as *const u64) };
    let mut entry_watermark = 0u64;
    for offset in (8..ENTRY_STACK_BYTES).step_by(8) {
        // SAFETY: inside the entry stack range.
        let word =
            unsafe { core::ptr::read_volatile((entry_stack_base + offset as u64) as *const u64) };
        if word != u64::from_ne_bytes([ENTRY_FILL; 8]) {
            entry_watermark = ENTRY_STACK_BYTES as u64 - offset as u64;
            break;
        }
    }
    if entry_canary != CANARY || entry_watermark == 0 || entry_watermark >= ENTRY_STACK_BYTES as u64
    {
        fail("entry-stack", entry_watermark);
    }
    let heap_accounting = with_heap(|h| h.accounting());
    if heap_accounting.live_blocks != 0
        || heap_accounting.live_bytes != 0
        || heap_accounting.allocations != workers * um::PROD_WORKER_HEAP_BLOCKS
        || heap_accounting.frees != workers * um::PROD_WORKER_HEAP_BLOCKS
    {
        fail("accounting", heap_accounting.live_blocks);
    }
    // Retained permanently: stack tokens are forgotten,
    // never returned to Buddy.
    for allocation in stack_allocations.into_iter().flatten() {
        // Intentional permanent retention of a
        // non-Drop ownership token (QUAL-01).
        #[allow(clippy::forget_non_drop)]
        core::mem::forget(allocation);
    }
    // DMA frames are likewise retained for the boot.
    if let Some(dma) = storage_dma {
        dma.retain_until_reset();
    }
    if let Some(dma) = network_dma {
        dma.retain_until_reset();
    }

    with_context(|context| {
        let table = &context.table;
        let mut preempts = [0u64; um::MAX_ENTITIES];
        for (index, slot) in preempts.iter_mut().enumerate() {
            *slot = table.entity_preemptions(index as u64 + 1);
        }
        let init_id = table.init_entity();
        let initial = (workers + 1) as usize;
        um::ProdSnapshot {
            workers,
            validation,
            terminal,
            dispatches: table.dispatches(),
            switches: 2 * table.dispatches(),
            preemptions: table.preemptions(),
            deferred_preemptions: table.deferred_preemptions(),
            preempts,
            preempt_min: preempts[..initial].iter().copied().min().unwrap_or(0),
            preempt_max: preempts[..initial].iter().copied().max().unwrap_or(0),
            worker_preempt_min: preempts[..workers as usize]
                .iter()
                .copied()
                .min()
                .unwrap_or(0),
            yields: table.yields(),
            sleeps: table.sleeps_total(),
            wakes: table.wakes_total(),
            sleep_switches: table.sleep_switches(),
            wake_sequence: table.wake_sequence(),
            sleep_requested: table.sleep_requested_total(),
            sleep_observed: table.sleep_observed_total(),
            // Validation slack is the workers'; operational
            // slack is init's (the only initial entity).
            sleep_min_slack: if table.sleeps_total() == 0 {
                0
            } else {
                (1..=workers.max(1))
                    .map(|id| table.entity_sleep_slack_min(id))
                    .min()
                    .unwrap_or(0)
            },
            sleep_max_slack: (1..=workers.max(1))
                .map(|id| table.entity_sleep_slack_max(id))
                .max()
                .unwrap_or(0),
            exits: table.exits(),
            resumes: table.resumes(),
            first_runs: table.first_runs(),
            queue_max_len: table.queue_max_len() as u64,
            kernel_worker_ticks: table.kernel_worker_ticks(),
            user_quantum_ticks: table.user_quantum_ticks(),
            user_preempt_ticks: table.user_preempt_ticks(),
            idle_ticks: table.idle_ticks(),
            dispatcher_ticks: table.dispatcher_ticks(),
            irq_ticks: table.irq_ticks(),
            idle_entries: table.idle_entries(),
            idle_dispatches: table.idle_dispatches(),
            transitions: table.transitions(),
            cr3_loads: table.cr3_loads(),
            idle_cr3_loads: table.idle_cr3_loads(),
            cr3_setup_loads: context.setup_loads + context.reap_cr3_loads,
            cr3_total_loads: context.actual_cr3_loads,
            work_total,
            lock_acquisitions: context.lock.acquisitions(),
            lock_releases: context.lock.releases(),
            lock_max_depth: u64::from(context.lock.max_depth()),
            heap_allocs: heap_accounting.allocations,
            heap_frees: heap_accounting.frees,
            heap_live_blocks: heap_accounting.live_blocks,
            worker_heap_allocs: context.worker_heap_allocs,
            worker_heap_frees: context.worker_heap_frees,
            max_watermark,
            min_headroom,
            init_root: root,
            init_exit_code: table.entity_exit_code(init_id),
            init_faults: context.init_faults,
            init_dispatches: table.entity_dispatches(init_id),
            init_syscalls: context.init_syscalls,
            init_yields: table.entity_yields(init_id),
            init_sleeps: table.entity_sleeps(init_id),
            init_wakes: table.entity_wakes(init_id),
            init_sleep_observed: table.entity_sleep_observed(init_id),
            init_sleep_slack_max: table.entity_sleep_slack_max(init_id),
            init_write_ok: context.write_ok,
            init_write_efault: context.write_efault,
            init_write_einval: context.write_einval,
            init_enosys: context.enosys,
            init_getpid: context.init_getpid,
            init_spin: spin,
            init_error_mask: error_mask,
            spawn_ok: context.spawn_ok,
            spawn_enoent: context.spawn_enoent,
            spawn_eagain: context.spawn_eagain,
            wait_ok: context.wait_ok,
            wait_echild: context.wait_echild,
            wait_blocks: table.wait_switches(),
            reaps: context.reaps,
            child_exits: context.child_exits,
            child_kills: context.child_kills,
            child_preemptions: table.user_preemptions_total() - table.entity_preemptions(init_id),
            cr3_user_user_loads: table.user_user_loads(),
            buddy_child_frames: 10,
            ipc_blocks: table.ipc_switches(),
            net_blocks: table.net_switches(),
            ipc_send_ok: context.ipc.send_ok(),
            ipc_recv_ok: context.ipc.recv_ok(),
            ipc_kernel_sends: context.ipc.kernel_sends(),
            ipc_send_eagain: context.ipc.send_eagain(),
            ipc_send_epipe: context.ipc.send_epipe(),
            ipc_send_eperm: context.ipc.send_eperm(),
            ipc_send_efault: context.ipc_send_efault,
            ipc_send_einval: context.ipc.send_einval(),
            ipc_recv_efault: context.ipc_recv_efault,
            ipc_recv_einval: context.ipc_recv_einval,
            init_write_epipe: context.write_epipe,
            console_out_msgs: context.console_out_msgs,
            console_out_bytes: context.console_out_bytes,
            console_line_len: context.console_line_len,
            console_lines: context.console_lines,
            console_injected_bytes: context.injected_bytes,
            console_serial_bytes: context.serial_bytes,
            console_polls: context.console_polls,
            op_cmds: context.operator.commands(),
            op_unknown: context.operator.unknown(),
            op_kills: context.operator.kills(),
            kill_esrch: context.kill_esrch,
            kill_eperm: context.kill_eperm,
            power_shutdown: u64::from(context.operator.power() == Some(POWER_SHUTDOWN)),
            power_reboot: u64::from(context.operator.power() == Some(POWER_REBOOT)),
            elf_loads: context.elf_loads,
            elf_rejects: context.elf_rejects,
            svc_starts: context.supervisor.starts(),
            svc_restarts: context.supervisor.restarts(),
            svc_failed: context.supervisor.failed(),
            svc_stopped: context.supervisor.stopped(),
            svc_heartbeats: context.supervisor.heartbeats(),
            svc_rejects: context.supervisor.rejects(),
            svc_status_queries: context.supervisor.status_queries(),
            store_boot_count: context.store.record.boot_count,
            store_seq: context.store.record.seq,
            store_note_len: context.store.record.note_len as u64,
            store_note_at_boot: u64::from(context.store.note_at_boot),
            store_reads: context.store.reads,
            store_writes: context.store.writes,
            store_flushes: context.store.flushes,
            store_corrupt_slots: context.store.corrupt_slots,
            store_dma_frames,
            store_requests: context.store_queue.submitted(),
            store_io_failures: context.store.io_failures,
            store_formats: context.store.formats,
            node_id: context.store.record.node_id,
            node_health_queries: context.node_health_queries,
            net_present: u64::from(context.net_dev.present()),
            net_tx_frames: context.net_dev.tx_frames,
            net_rx_frames: context.net_dev.rx_frames,
            net_drops: context.net_dev.drops,
            net_eperm: context.net_dev.send_eperm
                + context.net_dev.recv_eperm
                + context.net_dev.mac_eperm,
            net_status_queries: context.net_dev.status_queries,
            net_mac_queries: context.net_dev.mac_queries,
            net_dma_frames,
            perf_console_tick: context.perf_console_tick,
            perf_console_dispatches: context.perf_console_dispatches,
            perf_console_trace_bytes: context.perf_console_trace_bytes,
            perf_trace_bytes: serial::bytes_written(),
            perf_echo_batches: context.echo_batch.batches(),
            perf_echo_bytes: context.echo_batch.bytes(),
            perf_ipc_coalesced: context.ipc.wake_coalesced(),
            perf_wake_scan_skips: context.table.wake_scan_skips(),
            perf_spawn_frames: context.perf_spawn_frames,
            perf_spawn_zero_bytes: context.perf_spawn_zero_bytes,
            perf_spawn_zero_skipped_bytes: context.perf_spawn_zero_skipped_bytes,
            perf_frames_freed: context.perf_frames_freed,
            perf_child_frames_max: context.perf_child_frames_max,
            perf_net_rx_polls: context.net_dev.rx_polls,
            perf_net_rx_harvested: context.net_dev.rx_harvested,
            perf_net_rx_batches: context.net_dev.rx_batches,
            perf_net_rx_held_max: context.net_dev.rx_held_max,
            perf_net_rx_isr_reads: context.net_dev.rx_isr_reads,
            perf_net_rx_notifies: context.net_dev.rx_notifies,
            perf_tx_reap_skips: context.net_dev.tx_reap_skips,
            quota_cpu_ticks: context.quotas.cpu_ticks_total(),
            quota_cpu_throttled_skips: context.quotas.cpu_throttled_skips(),
            quota_cpu_throttle_idles: context.quotas.cpu_throttle_idles(),
            quota_ipc_rejects: context.ipc.quota_rejects(),
            quota_storage_rejects: context.quotas.storage_rejects(),
            quota_net_tx_rejects: context.quotas.net_tx_rejects(),
            quota_net_rx_drops: context.quotas.net_rx_drops(),
            quota_child_rejects: context.quotas.child_rejects(),
            quota_log_drops: context.quotas.console_log_drops() + serial::log_quota_drops(),
            net_rx_ring_drops: context.net_dev.rx_ring_drops(),
            net_rx_queued: net_rx_queued_len(&context.net_dev) as u64,
            net_tx_full_drops: context.net_dev.tx_full_drops,
            net_tx_link_drops: context.net_dev.tx_link_drops,
            net_link_up: u64::from(context.net_dev.link.up()),
            net_link_transitions: context.net_dev.link.transitions(),
            io_timeouts: context.io_tracker.timeouts(),
            io_last_success_tick: context.io_tracker.last_success_any_tick(),
            phase_tick: [
                context.phase.tick(crate::unified::Phase::ConsoleReady),
                context.phase.tick(crate::unified::Phase::NetFirstRx),
                context
                    .phase
                    .tick(crate::unified::Phase::StoreWriteComplete),
                context.phase.tick(crate::unified::Phase::ShutdownRequest),
            ],
            phase_duration: [
                context.phase.duration(crate::unified::Phase::ConsoleReady),
                context.phase.duration(crate::unified::Phase::NetFirstRx),
                context
                    .phase
                    .duration(crate::unified::Phase::StoreWriteComplete),
                context
                    .phase
                    .duration(crate::unified::Phase::ShutdownRequest),
            ],
            phase_over_budget: [
                u64::from(
                    context
                        .phase
                        .over_budget(crate::unified::Phase::ConsoleReady),
                ),
                u64::from(context.phase.over_budget(crate::unified::Phase::NetFirstRx)),
                u64::from(
                    context
                        .phase
                        .over_budget(crate::unified::Phase::StoreWriteComplete),
                ),
                u64::from(
                    context
                        .phase
                        .over_budget(crate::unified::Phase::ShutdownRequest),
                ),
            ],
            net_wait_ticks: context.phase.net_wait_ticks(),
        }
    })
}

/// AD-05/06 progress watchdog check (operational normal boot
/// only; `#[inline(never)]` keeps the validation dispatch
/// loop free of watchdog code against its bounded tick cap).
#[cfg(zyros_runtime)]
#[inline(never)]
pub(super) fn progress_watchdog_check(watchdog: &mut crate::runtime::OperationalWatchdog) {
    // Progress = dispatches. Legitimate external idle
    // is exactly: init parked in opcmd for an operator
    // line, console service alive with an empty output
    // queue, nothing runnable, no pending spawn/reap,
    // store I/O, kill or net-frame wait. That state may
    // last indefinitely (long sti;hlt idle, late
    // command); any other no-progress window is a
    // wedge and fails classed.
    // PERF-04: dispatch progress must not mask a stalled
    // storage request or a wedged heartbeat service.
    // `io::service` already checked the I/O deadline this
    // pass; this is the backstop consult, plus the
    // per-service stall check (heartbeat services only;
    // netsvc/console block legitimately on net/IPC).
    with_context(io::check_overdue);
    let now = exceptions::userpreempt::tick_cell();
    if let Some(svc) = with_context(|c| {
        c.supervisor
            .stalled(now, crate::runtime::PROGRESS_WINDOW_TICKS)
    }) {
        let last_progress = with_context(|c| c.supervisor.last_progress_tick(svc).unwrap_or(0));
        serial::write_str("[RT-SVC-STALLED] svc=");
        serial::write_dec_u64(svc);
        serial::write_str(" name=");
        serial::write_str(Supervisor::def(svc).map_or("unknown", |def| def.name));
        serial::write_str(" age_ticks=");
        serial::write_dec_u64(now.saturating_sub(last_progress));
        serial::write_str(" window=");
        // The deadline that fired is the service's own
        // heartbeat window when it has one (SVC-01
        // oksvc: four heartbeat periods).
        serial::write_dec_u64(
            Supervisor::def(svc)
                .map(|def| def.heartbeat_window_ticks)
                .filter(|window| *window > 0)
                .unwrap_or(crate::runtime::PROGRESS_WINDOW_TICKS),
        );
        serial::write_str(" retained=0 action=restart\r\n");
        // REC-01 (ADR-115): a stalled heartbeat service
        // is contained, not a node halt. Kill it
        // classed heartbeat-missing; the supervisor
        // policy/budget/backoff decision arms kernel
        // auto-restart (or Failed, node up), and the
        // dispatcher reaps/respawns without init.
        with_context(|c| {
            if let Some(pid) = c.supervisor.note_stall(svc) {
                record_contained(
                    c,
                    "svc-stalled",
                    crate::unified::RecoveryAction::RestartService,
                    svc,
                );
                terminate_child(c, pid, Termination::Stall);
            }
        });
    }
    let (progress, external_idle) = with_context(|c| {
        (
            c.table.dispatches(),
            c.opcmd_ptr != 0
                && c.table.queue_len() == 0
                && c.pending.is_none()
                && c.io.is_none()
                && c.kill_pending == 0
                && c.net_recv_pid == 0
                && c.ipc.receiver_live(CHAN_CONSOLE_OUT)
                && c.ipc.queue_len(CHAN_CONSOLE_OUT) == 0,
        )
    });
    if !watchdog.observe(
        exceptions::userpreempt::tick_cell(),
        progress,
        external_idle,
    ) {
        serial::write_str("[RT-RESULT] terminal=watchdog ticks=");
        serial::write_dec_u64(exceptions::userpreempt::tick_cell());
        serial::write_str(" watchdog=progress window=8192 class=no-progress retained=1\r\n");
        fail("progress-watchdog", exceptions::userpreempt::tick_cell());
    }
}
