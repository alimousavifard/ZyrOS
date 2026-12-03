ZyrOS 0.0.38 — portable address-space guard-accounting patch

Base: maintainer-reported successful ZyrOS 0.0.37 source package.

Apply from the repository root:

  git pull --ff-only origin main
  git apply --check ZyrOS_0.0.38_portable_guard_accounting.patch
  git apply ZyrOS_0.0.38_portable_guard_accounting.patch
  git diff --check

Then commit and push:

  git add -A
  git commit -m "Synchronize portable address-space guard accounting"
  git push origin main

The patch moves non-present guard reservations into the portable address-space
lifecycle record. Mapping and guard counts are independently tracked, checked
against the native detached x86-64 page table, and both must reach zero before
retirement/destruction. Guard installation and release use rollback if the
native page-table operation and portable registry commit cannot be completed
together.

See docs/RELEASE_NOTES_0.0.38.md and
ZyrOS_0.0.38_APPLY_INSTRUCTIONS.txt for details and validation boundaries.

Rust Build, ELF inspection, and QEMU tests must be confirmed by GitHub Actions
on the exact pushed commit. This milestone does not activate address spaces or
claim production process isolation.
