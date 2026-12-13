# ZyrOS — B2.0B.2 modular ACPI platform-table snapshot candidate

## Accepted source baseline

- Project: ZyrOS
- Kernel package: `0.0.80` (experimental)
- Accepted base commit: `74d9eb8ffcb7497d8f3e4f59b3454fb0b4a81341`
- Accepted CI run: `49147003699`
- Accepted baseline: K-04F3 read-only CR3 post-resume retention audit; all nine QEMU profiles passed, `failure_mask=0`, 512 candidate frames retained, production CR3 remains NO-GO.

## Candidate work package

- Stable WBS: `ZYR.02.01.01.003`
- Legacy milestone aliases: `B2.0B.2`, `K-05` first increment
- Proposed commit subject: `feat(acpi): capture bounded MADT and FADT snapshots`
- Candidate status: **not exact-commit CI accepted**.

## Candidate implementation

- Keep RSDP/root discovery in `src/boot/acpi.rs`.
- Add `src/boot/acpi/sdt.rs` for common SDT header, length and checksum checks.
- Add `src/boot/acpi/madt.rs` for bounded x86 Local APIC, x2APIC, IOAPIC, interrupt-source override and NMI records.
- Add `src/boot/acpi/fadt.rs` for fixed-feature and legacy/extended PM-timer metadata.
- Store the larger pointer-free MADT/FADT records in a dedicated BSS workspace; keep the BootInfo/allocator handoff small.
- Add synthetic valid/malformed parser contracts, QEMU diagnostics, stack checkpoint, resource inventory registration and stable WBS/ADR documentation.

## Safety and non-goals

This increment performs firmware parsing only. It must not perform MMIO, port I/O, APIC/IOAPIC register access, PIC masking, timer reads, interrupt enablement, SMP startup, heap allocation, PMM/Buddy ownership changes or Production CR3 activation. Unknown but well-formed MADT records are skipped; malformed known records and capacity overflow fail closed.

## Local validation boundary

The source candidate is being prepared from the exact accepted source archive and is subject to Python regression and metadata checks. The current local environment has no `rustc`, `cargo`, `rustfmt` or QEMU. Therefore Rust formatting, borrow checking, Clippy, freestanding Kernel build, ELF/W^X, ISO and all nine QEMU profiles remain unverified until exact-commit GitHub CI.

## Latest exact-commit CI evidence

- CI run: `49157301394`
- Tested commit: `311d3f23682d2bd917a3d92847e23f21d0816dad`
- Rustfmt, dependency-license audit, hosted/memory-core tests, Clippy and Kernel Release Build passed.
- ELF footprint generation passed: 354,423 PT_LOAD file bytes; 1,812,439 PT_LOAD memory bytes; 1,425,408 allocated NOBITS bytes.
- Static workspace inventory stopped on the ACPI entry's unsupported `occupancy_status` value `fixed_capacity_snapshot`. The registry contract accepts only `unknown` or `measured`.
- No ISO or QEMU profile ran in this attempt. The ACPI occupancy classification is corrected to `unknown` because no live high-water occupancy measurement exists; fixed-capacity shape remains documented separately.
- Candidate remains **not accepted** until the corrected exact commit passes inventory, ISO and required QEMU evidence.
