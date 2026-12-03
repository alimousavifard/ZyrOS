ZyrOS 0.0.39 — intermediate page-table branch-accounting patch

Base: maintainer-confirmed successful ZyrOS 0.0.38 source package.

Apply from the repository root:

  git pull --ff-only origin main
  git apply --check ZyrOS_0.0.39_page_table_branch_accounting.patch
  git apply ZyrOS_0.0.39_page_table_branch_accounting.patch
  git diff --check

Then commit and push:

  git add -A
  git commit -m "Account for intermediate page-table branches per address space"
  git push origin main

The patch adds a portable count of active intermediate page-table frames below
each detached root. The root frame and mapped data frames are deliberately
excluded. RegisteredAddressSpace verifies the portable count against the native
hierarchy and synchronizes it after successful map/unmap and guard operations.
Retirement and destruction reject remaining intermediate branches.

See docs/RELEASE_NOTES_0.0.39.md and
ZyrOS_0.0.39_APPLY_INSTRUCTIONS.txt for details and validation boundaries.

Rust Build, ELF inspection, and QEMU tests must be confirmed by GitHub Actions
on the exact pushed commit. This milestone does not activate address spaces or
claim production process isolation.
