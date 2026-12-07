# Changelog

All notable project changes are recorded here. This file tracks source changes and validation evidence; it does not imply that an experimental candidate is a stable release.

## Unreleased — C1.3.8 validated by exact-commit CI #143

### Fixed and validated
- Accept only the x86-64 hardware-managed Accessed bit when validating intermediate page-table entries.
- Continue rejecting unrelated intermediate-entry flags, including User, NX, Huge, cache-control, Dirty, Global and software-available bits.
- Resolve the CI #142 candidate kernel/stack translation regression; the CI #143 post-`IRETQ` audit reports a zero failure mask.
- Validate root identity, candidate workspace inventory, kernel translation, resumed-stack range/translation and PMM retention after `IRETQ`.
- Preserve the test-only CR3 rollback boundary and keep production CR3 activation at `NO-GO`.

### Repository and governance baseline
- Consolidate maintained documentation into status, architecture, roadmap, development, security, licensing and ADR indexes.
- Establish MIT OR Apache-2.0 licensing for project-authored ZyrOS materials, SPDX identifiers, RHELMA provenance notice and consistent Cargo license metadata.
- Keep the hosted `platform/` workspace separate from the freestanding Kernel and remove unused direct dependencies and duplicate notices.
- Remove generated per-version apply guides, patch bundles, temporary manifests and one-off migration artifacts from the repository source set.

### Exact-commit validation
- GitHub Actions #143 passed on commit `ac547545deb0b1fef24d89cb12c3f9948b89c112`.
- Kernel build, ELF checks, host memory-core tests, hosted platform tests, ISO generation and all five QEMU profiles passed.
- CR3 post-resume audit: `failure_mask=0x0000000000000000`.
- Production CR3 activation remains `NO-GO`; candidate page-table reclamation remains deferred.

### Remaining before repository release readiness
- Commit a generated lockfile for the separate `platform/` workspace.
- Complete transitive dependency license and vulnerability/advisory review.
- Establish CI formatting and lint acceptance gates.
- Define supported hardware, release tagging and artifact-signing policies.
