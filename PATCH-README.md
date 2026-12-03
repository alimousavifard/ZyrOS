ZyrOS 0.0.36 — detached guard-page reservation patch

Base: maintainer-reported successful ZyrOS 0.0.35 source package.

Apply from the repository root:

  git pull --ff-only origin main
  git apply --check ZyrOS_0.0.36_guard_pages.patch
  git apply ZyrOS_0.0.36_guard_pages.patch
  git diff --check

Then commit and push:

  git add -A
  git commit -m "Add detached guard-page reservation and reclamation"
  git push origin main

The guard marker is a software-only bit in a non-present leaf of a detached
page table. It does not activate the candidate hierarchy or change the active
CR3/TLB state. See docs/RELEASE_NOTES_0.0.36.md and
ZyrOS_0.0.36_APPLY_INSTRUCTIONS.txt for details and validation boundaries.

Rust Build, ELF inspection, and QEMU tests must be confirmed by GitHub Actions
on the exact pushed commit.
