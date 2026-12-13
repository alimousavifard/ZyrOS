# ZyrOS physical-memory accounting

- **Status:** R-01C accepted by exact-commit CI #236; revalidated by CI #245.
- **Original accepted source:** `297a3e3f889b83a161424bd1faffdfccacef230e`.
- **Original acceptance run:** GitHub Actions `48767814294`, completed successfully in 1m 40s.
- **Latest revalidation:** source `7105d702bce882df36d9ffe6b4a3526e351ce9d2`, run `48979417619`.
- **Numeric reference snapshot:** CI #235, source `47a99f74d80e5cbf7d418b902d67923e8789158e`.
- **QEMU profile:** normal, 256 MiB configured guest RAM.
- **Collection:** host-side parser over existing serial diagnostics, ELF footprint JSON and the static workspace registry.
- **Kernel runtime changes:** none. The collector adds no allocation, logging or counter overhead to the Kernel.

## Purpose and accounting rules

R-01C joins existing memory-map, reservation, PMM, page-table, HHDM and Buddy diagnostics into one machine-readable report. The collector fails closed when a required marker is missing, duplicated or arithmetically inconsistent.

The report keeps these domains separate:

1. Firmware/bootloader memory-map address ranges by type.
2. Reservation-record count and the sum of claim lengths.
3. PMM frame inventory after reservations.
4. Active page-table frames and HHDM mapping coverage.
5. Buddy metadata requirements and committed-zone totals.
6. Runtime observations compared with the static workspace registry.
7. ELF/load-image sizes, which remain contextual and are never added to PMM totals.

A map's `RESERVED` bytes are not proof of installed RAM. They can include MMIO holes and device apertures. Reservation claim-byte sums can count overlapping same-owner claims more than once. HHDM coverage is mapping coverage, not consumed RAM. PMM frame inventory is not the amount of memory currently allocated to the Kernel.

## Numeric reference snapshot from CI #235

### Memory map

The normalized Limine snapshot contains 20 non-overlapping entries:

| Kind | Regions | Bytes | MiB |
|---|---:|---:|---:|
| `USABLE` | 3 | 263,770,112 | 251.551 |
| `BOOTLOADER_RECLAIMABLE` | 4 | 1,572,864 | 1.500 |
| `EXECUTABLE_AND_MODULES` | 1 | 2,555,904 | 2.438 |
| `FRAMEBUFFER` | 1 | 4,096,000 | 3.906 |
| `RESERVED_MAPPED` | 2 | 16,384 | 0.016 |
| `RESERVED` | 9 | 13,153,801,216 | 12,544.442 |

The sum of all described address ranges is 13,425,812,480 bytes (12,803.853 MiB). This is an address-map total, **not** a physical installed-RAM total; the large `RESERVED` total includes address ranges that may represent MMIO or device apertures.

### PMM frame reconciliation

The PMM uses 4 KiB frames. The observed map and allocator figures reconcile exactly:

| Component | Frames | Bytes | MiB |
|---|---:|---:|---:|
| Aligned `USABLE` source | 64,397 | 263,770,112 | 251.551 |
| Raw aligned `BOOTLOADER_RECLAIMABLE` source | 384 | 1,572,864 | 1.500 |
| Excluded reservations within allocatable ranges | 11 | 45,056 | 0.043 |
| Admitted reclaimed bootloader frames | 373 | 1,527,808 | 1.457 |
| **PMM total frame inventory** | **64,770** | **265,297,920** | **253.008** |

Equations:

- `64,397 + 373 = 64,770` PMM frames.
- `384 - 11 = 373` admitted bootloader-reclaimable frames.
- `64,397 + 384 - 11 = 64,770` allocatable PMM frames.
- `64,770 × 4,096 = 265,297,920` PMM bytes.

All 11 active page-table frames are classified in bootloader-reclaimable memory in this run. Their 45,056 bytes are part of the 11 reserved allocatable frames; they are **not** additional to the reserved-frame total.

### Reservations, PMM quiescence and HHDM

- Reservation ledger: 647 records; 636 Kernel-owned and 11 Bootloader-owned.
- `claim_bytes=2,650,112` (2.527 MiB) is the sum of record lengths. It is **not** a unique-range union and must not be compared directly with the PMM's 11 reserved frames.
- Active page tables: 11 frames (45,056 bytes).
- HHDM audit: 7 regions, 828 mapping spans, 64,781 pages and 265,342,976 bytes (253.051 MiB).
- HHDM bytes reconcile to PMM total bytes plus the 11 reserved allocatable frames: `265,297,920 + 45,056 = 265,342,976`.
- The HHDM audit covers the raw `USABLE` plus `BOOTLOADER_RECLAIMABLE` ranges. It reports mapping coverage, not Kernel RAM consumption.

The late PMM snapshot, immediately before the one-way PMM-to-Buddy ownership transfer, reports:

| Counter | Frames |
|---|---:|
| Total | 64,770 |
| Issued at least once | 517 |
| Reusable | 517 |
| Never issued | 64,253 |
| Allocated at snapshot | 0 |
| Free inventory at snapshot | 64,770 |

`issued=517` is a cumulative issued-frame count at this checkpoint, not a peak-concurrent-allocation counter. The Kernel does not yet emit a reliable peak concurrent PMM allocation measurement.

### Buddy plan and metadata

- Source-derived plan: 55 zones, 64,770 frames, maximum order 14.
- Buddy metadata requirement: 1,564,624 bytes (1.492 MiB).
- Free-block slots required: 64,770 of 65,536 slots; 766 slots (18,384 bytes) of declared capacity remain. This is 98.83% of slot capacity and is the tightest observed static capacity margin.
- Bitmap: 1,047 of 2,048 words.
- Zone-claim words: 1 of 2.
- Prepared descriptors: 8,800 of 65,536 bytes.
- Committed descriptors: 8,800 of 65,536 bytes.
- Committed Buddy-zone snapshot: 55 zone records, 64,770 free frames, zero allocated frames after the boot self-tests.

The free-block count is the source-derived number of slots required to cover every PMM frame. It is not a live count of occupied free-block metadata entries.

## Runtime workspace observations

The normal-profile diagnostics can compare several current requirements or counts with their statically declared capacities:

| Workspace | Observed requirement/state | Capacity | Utilization | Interpretation |
|---|---:|---:|---:|---|
| Memory reservations | 647 records | 1,024 | 63.18% | Records at the boot audit |
| Active page-table frames | 11 frames | 128 | 8.59% | Active hardware table frames |
| Buddy zone plans | 55 zones | 128 | 42.97% | Source-derived zone count |
| Buddy free-block slots | 64,770 slots | 65,536 | 98.83% | Required capacity, not occupancy |
| Buddy bitmap | 1,047 words | 2,048 | 51.12% | Required words |
| Buddy zone claims | 1 word | 2 | 50.00% | Required atomic claim words |
| Prepared descriptors | 8,800 bytes | 65,536 | 13.43% | Preflight requirement |
| Committed descriptors | 8,800 bytes | 65,536 | 13.43% | Preflight requirement |
| PMM reusable storage | 517 entries | 640 | 80.78% | Quiescent snapshot, not peak |
| Candidate page-table tokens | 10 slots | 512 | 1.95% | Used before cleanup; all slots zeroed and returned; candidate root never active |
| Buddy alias inventory | 32 entries | 128 | 25.00% | Normal-profile alias audit |
| Critical mapping workspace | 637 records | 1,024 | 62.21% | Verified mapping descriptors |
| Critical page workspace | 617 pages | 1,024 | 60.25% | Unique pages mapped into detached candidate |
| Kernel GDT | 88 bytes | 8,192 | 1.07% | Active GDTR limit plus one |
| Kernel IDT | 4,096 bytes | 4,096 | 100.00% | Full architectural IDT table |

Additional normal-profile observations:

- BootInfo captured 20 memory-map entries.
- ACPI root-table snapshot contained 5 entries (the parser's fixed maximum is 256).
- Bootstrap stack high-water was 16,408 bytes, with 48,872 bytes of headroom in this profile. Across the nine CI #235 profiles, final headroom ranged from 48,600 to 49,784 bytes. This is not yet a worst-case proof for all future exception, interrupt or rollback call paths.

These observations are not all equivalent to peak occupancy. The JSON report preserves an interpretation for each measurement. A count derived from a preflight requirement must not be mislabeled as a live allocator occupancy counter.

## Optimization implications

1. **Do not shrink Buddy free-block capacity now.** The current 256 MiB guest requires 64,770 of 65,536 slots, leaving only 766. A smaller static array would be unsafe for this baseline. The next useful work is to validate the existing deterministic PMM fallback at different RAM sizes and then consider a compact slot representation or a proven adaptive metadata budget.
2. **Review the 128 KiB Buddy page-table test pool and 8 KiB alias inventory.** The static inventory marks this as a P0 validation-only candidate. Separate it from ordinary production boot only after a distinct validation profile preserves the complete CI experiment and a proven cleanup/ownership protocol exists.
3. **Do not shrink PMM free storage from the 517/640 snapshot.** This is one quiescent count, not the maximum free-list requirement across memory-map shapes or fallback paths.
4. **Prepared/committed descriptor capacities have headroom in this profile.** The 8,800-byte preflight requirement is not proof that smaller fixed capacities are safe on other hardware.
5. **Keep the IDT complete.** Its 4 KiB table is fully required by the current 256-vector architecture. The large GDT backing is a possible later compatibility review, not an immediate reduction.
6. **Do not infer a minimum supported RAM size.** One successful 256 MiB QEMU profile and four capacity-fallback tests do not establish a complete low-memory support matrix.

## Implementation and CI integration

`scripts/physical_memory_accounting.py` consumes:

- `build/qemu-normal-serial.log`;
- `build/resource-footprint/resource-footprint.json`;
- `docs/resource-workspaces.json`.

It validates memory-map ordering and non-overlap, aligned frame arithmetic, reservation-record parity, reclaim accounting, page-table ownership, HHDM coverage, Buddy metadata element-size arithmetic, PMM quiescence, Buddy committed-zone totals and workspace capacity bounds.

It writes:

- `physical-memory-accounting.json`;
- `physical-memory-accounting.md`.

The CI workflow runs it after the existing QEMU profiles and publishes both reports inside the existing `zyros-resource-footprint-baseline` artifact and the GitHub Actions job summary. The collector adds no Kernel runtime counters and does not remove or relax any existing security, Clippy, Rustfmt, W^X, rollback, fallback or QEMU gate.

## Exact-commit acceptance — CI #236

The R-01C collector and its CI integration were accepted on exact source commit
`297a3e3f889b83a161424bd1faffdfccacef230e` by GitHub Actions run
`48767814294` / CI #236. The run completed successfully in 1m 40s and produced
the resource-footprint artifact containing the machine-readable and Markdown
physical-memory reports. The numeric tables above are retained as the CI #235
reference snapshot; this acceptance records the collector and CI gate, not a
newly transcribed set of #236 artifact values.

## Limitations and next phase

- This report is based on the current normal QEMU profile, not a matrix of RAM sizes or physical devices.
- Unique reservation-byte union is not emitted by the current Kernel diagnostics; only the record-length sum and PMM frame exclusions are reported.
- Peak concurrent PMM/Buddy allocation is not available.
- Static workspace occupancy is only known where existing diagnostics expose a count or preflight requirement.
- Steady-state workload memory is unavailable because ZyrOS does not yet have a sustained user workload.
- No allocator capacity, stack size, page-table behavior, ownership rule or security invariant changes in R-01C.

R-01D1 and R-01D2A are now accepted measurement extensions; R-01D3 compacted
the Buddy free-block slot representation in CI #243. Allocator peak-concurrent
occupancy remains unavailable until a separately reviewed counter design is
justified. R-02 should validate constrained-memory boot and exhaustion/fallback
behavior before any capacity is reduced. See
[RESOURCE_STACK_HIGH_WATER.md](RESOURCE_STACK_HIGH_WATER.md).


## Revalidation — CI #243

Exact-commit CI #243 (`2e46d1aff65e8a6ae9b89e308859f51499923207`, run
`48840697858`) revalidated the physical-memory collector after R-01D3.

The normal QEMU profile reports:

| Metric | CI #243 value |
|---|---:|
| Memory-map entries | 20 |
| ACPI root-table entries | 5 |
| Reservation records | 518 |
| PMM allocatable frames | 64,898 |
| Original usable frames | 64,526 |
| Reclaimed bootloader frames | 372 |
| Reserved frames inside allocatable ranges | 10 |
| Active page-table frames | 10 |
| Buddy zones | 58 |
| Buddy free-block slots required | 64,898 |
| Buddy free-block slot capacity | 65,536 |
| Buddy bitmap words required | 1,053 |
| Prepared / committed descriptor requirement | 9,600 / 9,600 bytes |
| Critical table-frame tokens at audit | 9 |
| Physical-alias audit records | 32 |
| Critical mappings / pages | 509 / 489 |
| PMM reusable frames in quiescent snapshot | 517 |

The 16-byte slot representation reduces the static Buddy free-block array to
1,048,576 bytes. The current total Buddy metadata requirement is 1,048,720
bytes. The 64,898 slot requirement leaves 638 slots of capacity; it is a
source-derived requirement, not live occupancy or a peak-fragmentation value.

R-01D4 ([ADR-040](decisions/ADR-040-buddy-page-table-validation-build.md)) was
accepted by exact-commit CI #245 and revalidated by Run `49119570605`. The
default production ELF excludes the 128 KiB Buddy page-table test pool and 8 KiB
alias inventory, while all eight specialized QEMU profiles retain the full
experiment. The physical-memory collector accepts the absent normal-profile
alias inventory and all PMM/Buddy accounting remains reconciled. R-01D5 adds a
separate QEMU-only runtime allocator high-water report; it does not change the
accounting semantics in this document.


## Latest normal-profile revalidation — Run 49119570605

The exact-commit Run `49119570605` physical-memory report uses the default
production ELF with the Buddy page-table validation-only backing pool and alias
inventory excluded. The normal profile reconciles all memory-map, reservation,
PMM, HHDM and Buddy ownership categories.

| Metric | Run 49119570605 normal profile |
|---|---:|
| Memory-map entries | 20 |
| ACPI root-table entries | 5 |
| Reservation records | 472 |
| PMM allocatable frames | 64,952 |
| PMM allocatable inventory | 253.719 MiB |
| Reclaimed bootloader source | 349 frames / 1.363 MiB |
| Active page-table frames | 10 |
| HHDM coverage audited | 253.758 MiB |
| Buddy zones | 58 |
| Buddy metadata requirement | 1,049,520 bytes |
| PMM reusable frames at quiescent snapshot | 517 |
| Critical mappings / pages | 463 / 443 |

The QEMU guest remains configured with 256 MiB; this is not a minimum-RAM
support claim. The PMM snapshot remains quiescent and is not a peak-concurrent
allocation measurement. R-01D5 is accepted and revalidated by Run `49119570605`;
its separate telemetry report records a 517-frame PMM peak and 15-frame Buddy
peak without changing this read-only accounting report.
