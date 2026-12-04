# ZyrOS 0.0.65 — Checked PMM-to-domain handoff (candidate)

## Changed

- Add `PhysicalFrameHandoffError` and `PhysicalFrameHandoffFailure`.
- Add unsafe `PhysicalFrameAllocator::into_handoff_domain`, which checks the
  PMM accounting snapshot before consuming the allocator.
- Refuse handoff when counters/workspace accounting are inconsistent or any
  PMM-issued `PhysicalFrame` token remains outstanding.
- Preserve the original allocator in the failure value so callers can recover,
  return outstanding tokens, and retry.
- Add `PhysicalMemoryHandoffDomain` to retain the original one-shot domain
  claim, normalized memory map, reservation source, frame size, and accounting.
- Add zone replanning from the exact transferred memory-map and reservation
  sources, plus a parts-returning path for controlled PMM reconstruction.
- Extend host integration tests to exercise PMM-to-domain handoff, exact zone
  plan parity, sequential Buddy allocation/release, and explicit teardown order.

## Not changed

- The normal boot path continues to use `PhysicalFrameAllocator`.
- No Buddy allocator is activated during normal boot.
- This is not yet a lifetime-bound or single-use Buddy-zone ownership transfer.
- The unsafe caller must independently prove that page-table mappings,
  direct-map aliases, shared-frame references, DMA operations, and device
  accesses have ended and remain quiescent through the handoff.
- Buddy zone plans remain descriptive/copyable; duplicate plan use and metadata
  backing remain caller obligations under the existing unsafe constructor.
- DMA hardware, active page-table switching, SMP, scheduling, drivers, and
  system services are unchanged.

## Validation status

This is a development candidate based on the 0.0.64 source snapshot. The
packaging environment checks metadata consistency, patch application, whitespace,
source structure, and archive integrity. Rust compilation, host tests,
freestanding checks, ELF inspection, and QEMU boot tests require the exact-commit
GitHub Actions run. The candidate must not be treated as accepted until that
workflow passes.
