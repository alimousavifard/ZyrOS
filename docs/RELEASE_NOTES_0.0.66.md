# ZyrOS 0.0.66 — Exact source-derived Buddy zone-plan validation (candidate)

## Changed

- Add `MemoryMapZonePlanner::validate_plans` to replay the planner and validate
  a caller-supplied plan slice against the exact ordered output derived from
  the memory map, reservation source, frame size, maximum order, and classes.
- Add distinct errors for descriptor mismatch, plan-count mismatch, and PMM
  accounting frame-count mismatch.
- Add `PhysicalMemoryHandoffDomain::validate_zone_plans`, which validates the
  exact source-derived plan set and requires its frame inventory to match the
  PMM accounting snapshot.
- Extend host integration tests with successful exact validation, wrong-class
  rejection, and truncated-plan rejection before Buddy construction.
- Update package versions and project status documents to 0.0.66; record 0.0.65
  as accepted based on maintainer-provided GitHub Actions #85 result.

## Not changed

- Validation is allocation-free and read-only. It does not claim or transfer
  individual zone ownership.
- `MemoryZonePlan` remains copyable; duplicate plan construction is not
  prevented by this validator.
- The caller remains responsible for external mapping, alias, shared-frame,
  DMA, and device quiescence required by the unsafe ownership contract.
- The normal boot path continues to use `PhysicalFrameAllocator`; Buddy is not
  activated during normal boot.
- No IOMMU, hardware DMA backend, SMP, scheduler, or process model is added.

## Validation status

This is a development candidate based on the maintainer-reported CI-accepted
0.0.65 source candidate. Static metadata, TOML, patch, whitespace, and archive
checks can be run in the packaging environment. Rust/Cargo compilation, host
tests, freestanding checks, ELF inspection, and QEMU boot tests require the
exact-commit GitHub Actions workflow. Do not treat this candidate as accepted
until that workflow passes.
