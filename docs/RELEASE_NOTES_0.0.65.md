# ZyrOS 0.0.65 — Checked PMM-to-domain handoff (accepted)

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

GitHub Actions #85 passed on commit `6b51683` (full commit:
`6b516839c31be17523f3348333f5226981f71799`) and produced the 0.0.65 ISO
(1.42 MB) and boot diagnostics (23.2 KB), according to the maintainer-provided
run result. This accepted milestone does not imply normal-boot Buddy activation
or eliminate the documented unsafe caller obligations.
