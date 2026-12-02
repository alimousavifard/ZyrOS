# ZyrOS 0.0.14 — Portable address-space lifecycle

## Scope

Add a minimal, architecture-neutral registry for the identity and lifecycle of
logical address spaces. The registry is bounded by caller-provided storage and
does not require a heap.

## Changes

- Add stable, monotonically increasing `AddressSpaceId` values.
- Add `Building`, `Ready`, and `Retired` lifecycle states.
- Add caller-owned `AddressSpaceSlot` workspace entries.
- Track successful mapping additions and removals reported by a backend.
- Reject retirement while reported mappings remain.
- Permit destruction only after retirement and a zero mapping count.
- Reuse registry slots without reusing old identifiers.
- Add QEMU smoke coverage for capacity, ID monotonicity, state transitions,
  mapping accounting, underflow, retirement guards, destruction, and slot reuse.

## Architecture boundary

This registry is bookkeeping only. It does not create or destroy page tables,
change CR3, invalidate TLB entries, own backing frames, or prove that a logical
mapping count matches hardware state. A platform backend must report a mapping
change only after the corresponding operation succeeds. The current detached
x86-64 page-table builder remains detached and is not connected to an active
address-space switch.

## Validation status

GitHub Actions CI #18 completed successfully for the pushed 0.0.14 commit,
including the kernel build and QEMU boot-test job. The successful CI result was
reported by the project owner on 2026-12-02.
