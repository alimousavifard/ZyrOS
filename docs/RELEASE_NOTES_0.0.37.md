# ZyrOS 0.0.37 — guarded shared kernel-region transactions (candidate)

## Purpose

Compose the detached guard-page primitive from 0.0.36 with the existing
transactional shared-kernel-region mapper. A kernel region may now reserve a
leading and/or trailing guard page and install matching guard markers in two
distinct detached address spaces.

## Changes

- Add `KernelMappingRegion::with_guard_pages` with optional leading/trailing
  4 KiB guards and canonical supervisor-high-half validation.
- Expose leading/trailing guard addresses and the complete reserved virtual
  interval.
- Include guard pages in virtual-overlap checks while keeping physical alias
  checks limited to the actual mapped backing interval.
- Install both guard markers in both detached roots before mapping region pages.
- Roll back partial guard installation and mapped-page batches; mark the region
  `Inconsistent` if rollback cannot restore both roots.
- Verify guard markers in both roots during unmap preflight before any mapped
  leaf is removed.
- Release guard markers only after all mapped pages have been removed.
- Add QEMU tests for guarded interval bounds, overlap with a guard, marker
  presence in both roots, map collision, guard mismatch preflight, successful
  unmap, and paired cleanup.
- Require the normal QEMU smoke test to find the guarded-region success marker.

## Validation status

The source package is based on the maintainer-reported successful 0.0.36
Build and QEMU workflow. Patch application and structural checks are performed
in the preparation environment. Rust compilation, ELF inspection, normal boot,
exception, IST1, CR3 rollback, and guarded-region QEMU tests must be confirmed
by GitHub Actions on the exact pushed 0.0.37 commit.

## Boundaries

- All new guard and mapping operations target detached candidate roots.
- The normal active root, CR3, TLB state, interrupt state, and privilege level
  remain unchanged.
- This does not install a live guard under the bootstrap or IST stack and does
  not claim production process isolation.
