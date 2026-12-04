# ZyrOS 0.0.62 — Boot contract-test modularization and implementation traceability (candidate)

## Changed

- Move seven kernel-side portable contract-test functions and their synthetic
  memory-map fixtures from `src/main.rs` into `src/boot/contract_tests.rs`.
- Preserve the existing call order, boot-time execution, and serial/debug-console
  diagnostic markers. The tests still execute during the current QEMU boot smoke
  path; this is a source-organization change, not a reduction in coverage.
- Move normalized ZyrOS-owned memory-map serial reporting into
  `src/boot/diagnostics.rs`.
- Add `docs/IMPLEMENTATION_MATRIX.md` to distinguish boot-integrated behavior,
  detached page-table features, host-tested contracts, test-only probes, and
  unimplemented subsystems.
- Add `scripts/check-project-metadata.py` and run it in CI to detect drift among
  Cargo package versions, candidate status, roadmap, architecture notes, and
  release notes.
- Add a CI whitespace/error check using `git show --check --oneline HEAD`.
- Record 0.0.61 as accepted based on the maintainer-provided GitHub Actions #78
  result for commit `95a4bd9`.

## Not changed

- The active boot allocator remains `PhysicalFrameAllocator`.
- Buddy zones and the zone planner remain portable components; they are not
  activated in the normal boot PMM.
- Detached page-table candidates remain detached during normal boot.
- The DMA APIs remain contracts without a hardware backend.
- No scheduler, process model, user mode, system calls, filesystem, networking,
  or general device-driver framework is added.

## Validation status

This package is a development candidate. The source refactor and metadata
consistency checks were inspected statically in the packaging environment, but
Rust compilation, host tests, freestanding checks, ELF inspection, and QEMU
boot tests could not be executed there because the Rust toolchain is unavailable.
The exact-commit CI gate for 0.0.62 remains required.
