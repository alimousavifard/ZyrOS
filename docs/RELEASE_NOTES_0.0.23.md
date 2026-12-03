# ZyrOS 0.0.23 — Linker-defined kernel image mapping audit

## Goal

Make the complete kernel ELF image layout explicit and inspect every mapped
page before attempting to build a replacement address space.

## Changes

- Export linker symbols for `.text`, `.limine_requests`, `.rodata`, and the
  combined `.data`/`.bss` writable segment.
- Add a fixed-capacity x86-64 kernel image layout descriptor.
- Validate expected segment order, non-empty ranges, page-aligned starts,
  checked end rounding, and non-overlapping page-rounded intervals.
- Audit every 4 KiB page through the active page-table inspector.
- Require supervisor-only mappings and the minimum access required by each
  ELF segment.
- Report writable, executable, and W+X counts for each segment.
- Add synthetic layout-contract tests and mandatory QEMU success markers.

## Safety boundary

This milestone is read-only with respect to active hardware page tables. It
does not activate the detached candidate, write CR3, invalidate TLBs, map the
full boot stack, clone all boot responses, or claim that a complete replacement
address space exists.

## Validation status

ZIP integrity, Cargo metadata, CI YAML, linker symbol declarations, source
markers, and shell syntax are checked during packaging. Rust compilation and
normal/exception QEMU runs must be confirmed by GitHub Actions.
