# ZyrOS 0.0.66 — Exact source-derived Buddy zone-plan validation (accepted)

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

The maintainer reports that GitHub Actions #86 passed on commit
`5e86916bca5093552b98f47d1cfa63947e17ad63` in 2m 47s and produced the
0.0.66 ISO (1.42 MB; SHA-256
`a3f20ce9d3ab07baa87809b41ef2a163edc50d92e426a3d6a84adb6690c46bd5`) and boot
diagnostics (23.2 KB; SHA-256
`b42e01d14fc01be677ff6fe6ab3a70c2599449c726a72adb89d6131d9c833a76`).
This milestone is accepted based on that maintainer-provided exact-commit CI
result. The normal boot path remains PMM-backed.
