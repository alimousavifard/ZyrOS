# ZyrOS 0.0.34 — Explicit physical-frame zeroing (accepted)

## Purpose

Provide a small, explicit initialization primitive for allocator-issued
physical frames before future subsystems expose their contents to less-trusted
consumers.

## Changes

- Add `FrameWindow::zero_fill`, which volatile-writes zero to every byte in the
  exclusively borrowed frame window.
- Keep the physical-frame allocator non-zeroing; allocation and reuse do not
  imply initialized or cleared contents.
- Extend the live QEMU HHDM test to seed every byte with `0xA5`, zero the full
  frame, verify every byte, retain the existing bounds checks, and leave the
  frame clean for subsequent paging tests.
- Require serial and debug-console zero-fill success markers in all QEMU runs.
- Update the package version and CI artifact name to 0.0.34.

## Validation status

The project maintainer reported that the GitHub Actions Build and QEMU boot-test
workflow succeeded on the pushed 0.0.34 commit.

## Boundaries

This is explicit zero-fill, not automatic zero-on-allocation or zero-on-release.
It does not modify active page tables, CR3, TLB state, interrupt state, or
privilege level. CPL3, scheduler, and production address-space activation remain
disabled.
