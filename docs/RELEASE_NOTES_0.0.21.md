# ZyrOS 0.0.21 — Bounded critical kernel mapping set

## Scope

Populate an empty detached x86-64 page-table root with the explicitly supplied
critical kernel sentinel pages, then verify them with the existing read-only
activation preflight. No active address-space change is performed.

## Changes

- Add role-specific candidate permission policies: code RX, stack/HHDM RW-NX,
  descriptor-table pages NX while retaining source writability.
- Validate active source translations and required source permissions before
  modifying the candidate.
- Detect conflicting policies for duplicate virtual pages and physical aliases.
- Use caller-provided bounded storage for unique mapped virtual page addresses.
- Derive non-owning physical-page proofs from active supervisor mappings.
- Map each unique sentinel page once into the detached candidate.
- Roll back mappings installed by the current operation on any later failure.
- Run the existing activation preflight against the populated candidate.
- Require the QEMU script to observe the new success marker.

## Safety boundary

This is not a complete kernel address-space image. It maps only the explicit
sentinel pages currently listed by the boot test: selected code addresses,
the stack page containing the byte immediately below the current RSP,
first/last IDT and GDT pages, and the HHDM page containing
the active root. Full kernel text/data/BSS, the full stack, boot responses,
allocator metadata, device mappings, and per-CPU state remain out of scope.
The candidate remains detached; no CR3 write, TLB invalidation, or processor
paging-control change is performed.

## Validation status

Package metadata, workflow YAML, shell syntax, source marker consistency, and
ZIP integrity are checked during packaging. Rust compilation and normal plus
controlled-exception QEMU tests must be confirmed by GitHub Actions.
