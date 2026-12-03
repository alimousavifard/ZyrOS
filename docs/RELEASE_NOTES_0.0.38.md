# ZyrOS 0.0.38 — portable address-space guard accounting (accepted)

## Purpose

Make non-present guard reservations part of the platform-neutral address-space
lifecycle contract. Previously, the x86-64 adapter knew about guard counts,
but the portable registry's retirement invariant only counted present mappings.

## Changes

- Add `guard_count` to `AddressSpaceRecord` and `AddressSpaceInfo`.
- Expose `AddressSpaceInfo::guard_count()` for read-only lifecycle inspection.
- Add checked `record_guard_added` and `record_guard_removed` operations to the
  portable registry and exclusive record handles.
- Add distinct overflow, underflow, and outstanding-guard errors.
- Reject retirement while either mappings or guards remain.
- Reject destruction unless the record is retired and both counts are zero.
- Synchronize registered x86-64 guard reservation and release with portable
  accounting using rollback on failed commits.
- Check native and portable mapping/guard counts during attachment and before
  every registered operation.
- Extend the portable lifecycle and QEMU guard lifecycle tests.

## Validation status

The project maintainer confirmed that the Build kernel and boot-test in
QEMU GitHub Actions job succeeded on the pushed 0.0.38 commit. This confirms
the configured build and boot workflow, not production address-space activation.

## Boundaries

- Address-space roots remain detached.
- No active CR3 switch, TLB invalidation, live stack guard, or external
  interrupt enable is introduced.
- CPL3 and production process isolation remain unimplemented.
