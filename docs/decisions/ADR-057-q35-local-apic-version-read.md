# ADR-057 — First read of the Local APIC Version register on q35

Date 2026-12-18. WP05 T006, B.1. Code review against Run 359,
`f0d2d00ef54ab7d5d0ea126f2b1d6e5628b76064`.

## Review decision

The Gate A.2 replay and live CPU comparison passed in Run 359. This
review approves one aligned 32-bit volatile read of xAPIC Version at
offset `0x30` in a dedicated QEMU test image under the conditions below.
The implementation still requires CI. Approval is limited to the q35
test harness with one BSP, IF clear, four-level paging and 256 MiB.
The production kernel, normal test, terminal inspection and every
rollback and capacity test must exclude this operation.

## Call site and ownership

1. In `apic_mapping.rs`, fresh evidence requires xAPIC mode on the BSP
   and reconciles the APIC base with the registry. Page zero is the
   Local APIC. Require its physical base to equal `0xfee00000` and its
   virtual base to equal the fixed APIC window. No caller supplies an
   offset, register selector, transfer width or pointer.
2. In `publication.rs`, require completed post-install invalidation and
   `audit_window` before accessing the target. The audit verifies both
   guards, physical identity, one alias, exact UC, 4 KiB supervisor
   RW/NX leaves and no unexpected dirty bit. The cancellation receipt
   authorizes only teardown. Reject combined test features at compile
   time. Exclude the terminal branch entirely.
3. In `publication/unmap.rs`, use only the uninterrupted path after
   checking the live parent, unique edges, retained zone and teardown
   plan. Recheck the CPU snapshot, PAT, APIC base and IF immediately
   before the read. The same stack frame exclusively owns all three
   tokens. Keep the operation inline and let only a copied integer
   survive. No pointer, reference, callback or device handle escapes.
4. The fixed offset is naturally aligned and wholly within the first
   page. The QEMU device implements this read without a trap. Use
   `core::ptr::read_volatile` with a raw pointer outside Rust allocations.
   The page walker may set Accessed. Existing compare-and-exchange
   clears permit Accessed and reject Dirty or a different mapping.
5. Retain the result until the ordinary five clears, four invalidations,
   fresh absence audit, scrub and Buddy accounting finish. Decode using
   the Gate A.1 decoder only after all frames return. A missing or
   malformed result fails the boot without a successful version report.
   An uncertain mapping or failed teardown halts with ownership held.
   There is no general recovery from a CPU exception during MMIO.

## Acceptance and exclusions

Require one read record between verified publication and unmap. Require
one independently decoded result after the release record. Reject either
record in the other profiles. Keep the existing Gate A.2 controls intact.
Compare the read against a QEMU device trace during local validation.
The mapping receipt counts accesses up to verification only.

This is a code review of the repository and an implementation decision,
with no claim of independent human sign-off. No Local APIC writes,
IOAPIC selector access, interrupt enablement, masking, routing, SMP or
physical device support is approved. Review indirect IOAPIC access
separately before implementing the remainder of T006.

Register layout follows [ADR-048](ADR-048-xapic-ioapic-discovery-safe-initialization.md)
and its Intel SDM Volume 3A Version register reference. The memory access
contract follows [Rust read_volatile](https://doc.rust-lang.org/core/ptr/fn.read_volatile.html).
