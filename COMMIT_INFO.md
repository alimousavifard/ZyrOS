# ZyrOS — B2.0B.2 modular ACPI platform-table snapshots

## Accepted source baseline

- Project: ZyrOS
- Kernel package: `0.0.80` (experimental)
- Exact source commit: `62c5bab0ecb6cb87e54a66773378b3601856c60c`
- Exact-commit GitHub Actions run: `49159012712`
- Result: **Accepted** — Rustfmt, dependency governance, host tests, Clippy,
  Kernel Release, ELF/W^X, ISO and all nine QEMU profiles passed.

## Accepted work package

- Stable WBS: `ZYR.02.01.01.003`
- Legacy milestone aliases: `B2.0B.2`, `K-05` first increment
- Commit subject: `feat(acpi): capture bounded MADT and FADT snapshots`

## Delivered implementation

- `src/boot/acpi/sdt.rs`: bounded SDT header, length, signature and checksum validation.
- `src/boot/acpi/madt.rs`: bounded x86 Local APIC, x2APIC, IOAPIC,
  interrupt-source override and NMI records.
- `src/boot/acpi/fadt.rs`: fixed-feature and legacy/extended PM-timer metadata.
- `src/boot/acpi.rs`: child-table discovery, range validation and immutable
  platform-snapshot publication.
- Dedicated pointer-free BSS storage: **3,008 bytes**.
- Synthetic malformed/valid parser contracts and QEMU diagnostics.

## Exact-commit validation evidence

- Python repository regressions: **363 passed**.
- Host Memory Core: **89 passed** plus one compile-fail documentation test.
- QEMU telemetry Memory Core: **90 passed** plus one compile-fail documentation test.
- Hosted Platform: **33 passed** across four crates.
- Dependency governance: **86 packages inspected; zero policy failures**.
- Rustfmt: both Kernel and Hosted Platform workspaces passed.
- Clippy: both workspaces passed with non-blocking warnings.
- Kernel Release, ELF/W^X and ISO: passed; four `PT_LOAD` segments, no W+X segment.
- QEMU: **9/9 profiles passed** — Normal, Exception, IST1, CR3 rollback,
  HHDM NX rollback and four Buddy capacity-fallback profiles.
- ACPI Normal QEMU diagnostics: RSDT with five entries; MADT revision 3
  (one processor, one IOAPIC, five overrides); FADT revision 3, 244 bytes,
  24-bit PM timer metadata available; all consumed-table checksums valid.
- Bootstrap Stack: peak observed high-water **23,752 bytes**; minimum
  headroom **41,528 bytes** across the nine profiles.
- Runtime allocator telemetry: PMM peak **517 frames**; Buddy peak
  **15 frames** and five blocks across the nine profiles.
- Production ELF: 456,600-byte file; `PT_LOAD` memory union 1,812,439 bytes;
  allocated NOBITS 1,425,408 bytes.
- Resource inventory: 22 registered production objects; 1,419,888 tracked
  symbol bytes; 99.61% named-BSS coverage; no overlap.

## Safety boundaries

This increment performs firmware parsing only. It does not perform MMIO,
port I/O, APIC/IOAPIC register access, PIC masking, timer reads, interrupt
enablement, SMP startup, heap allocation, PMM/Buddy ownership changes or
Production CR3 activation. Production CR3 remains **NO-GO**.

## Resource interpretation

- The 256 MiB QEMU guest is a test configuration, not a minimum-RAM support claim.
- Buddy free-block capacity remains 65,536 slots. The current source-derived
  requirement is 64,951 slots with 585 slots of headroom; this is not live
  occupancy. Runtime Buddy peak allocation is a separate 15-frame measurement.
- The ACPI BSS snapshot is 3,008 bytes. The observed Bootstrap Stack high-water
  increased to 23,752 bytes, leaving 41,528 bytes of measured headroom.
- No workspace capacity reduction is authorized by this run.

## Next work package

- `ZYR.02.01.01.004` — PAT discovery and audited UC MMIO mapping.
- Keep PAT inspection and page-attribute policy separate from actual APIC
  activation. Preserve W^X, alias checks, rollback and production CR3 NO-GO.


## Current implementation candidate — B2.0C PAT/MMIO

- Base accepted source commit: `62c5bab0ecb6cb87e54a66773378b3601856c60c`.
- Stable WBS: `ZYR.02.01.01.004`; ADR-043 Proposed.
- Candidate commit subject: `feat(mmio): add PAT-aware detached UC page mappings`.
- Added CPUID.PAT detection, read-only IA32_PAT capture, typed eight-entry PAT
  decode, exact-UC selection, PAT selector decoding in active/detached page
  table inspection, complete alias audit, PAT-snapshot-bound audit token and
  detached 4 KiB NX UC MMIO mapping.
- QEMU-only synthetic test fixture validates detached map/translate/unmap and
  PAT-index retention. It does not validate live alias safety, activate CR3 or
  access the synthetic IOAPIC address.
- Local validation: **377 Python tests passed**; project metadata check passed.
- Exact pushed-commit CI Run `49211508569` tested commit
  `aebec7735dffef21fa975cbc55ad2d4a76bee28f`. Kernel Rustfmt, dependency
  governance, host tests, Clippy, Kernel Release, ELF/W^X, static workspace
  inventory and ISO all passed. Normal QEMU passed; the Exception QEMU profile
  executed the PAT-aware detached UC MMIO map/translate/unmap test and emitted
  `ZYROS_MMIO_UC_DETACHED_MAPPING_PASSED`, then the expected INT3 exception.
  The profile was rejected only because `scripts/check-stack-telemetry.py`
  did not yet recognize the newly emitted `buddy_mmio_mapping_unmapped`
  checkpoint. Later QEMU profiles and the nine-profile aggregate did not run.
- The corrective change registers that phase in the ordered parser contract,
  adds a synthetic acceptance and missing-phase regression, and documents
  the required checkpoint. This is a test/telemetry contract correction;
  it does not change Kernel MMIO or PAT behavior.
- Exact pushed-commit CI remains the acceptance gate; the local environment
  cannot execute the freestanding Rust/QEMU acceptance workflow.
- Production CR3, real MMIO access, PAT writes and APIC/IOAPIC activation remain
  NO-GO.
