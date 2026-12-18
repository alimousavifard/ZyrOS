# ADR-059 — Mask and verify IOAPIC entries on the q35 BSP

WP05 T007, B.4. 2026-12-18. Review of Run 361 at
`d22652b2425771338525d4c30bfdf5d502d66c64`.

## Decision and scope

Run 361 verified T006 discovery, selector restoration and reclamation.
Permit Data writes only in a dedicated qemu-ioapic-mask-test image
under the existing ADR-048 Gate B contract. Keep the B.1 and B.2–B.3
images as controls. Production, rollback, terminal inspection and the
discovery control gain no data writes. This is a local implementation
review for the emulator. It does not establish hardware support.

## Access review

- Require the same unique writable UC leaf at page one, live owner,
  no online AP, IF clear, stable CPU and no concurrent selector users
  as ADR-058. Check the version-specific snapshot against the single
  MADT controller *before* any RTE access. Limit this image to GSI
  0 through 23 on q35. Recheck the CPU after the operation.
- Save and verify the selector independently after discovery. Select
  only even low indices from 0x10 through 0x3e and check the echo.
  Compute each write from its own 32-bit volatile read, retain bits
  selected by 0xafff and set bit 16. Never copy status or reserved
  bits. Check the selector before writing and verify the mask and
  all preserved fields on readback. No high-half writes, arbitrary
  register interface, retries, route changes or interrupt enabling.
- Stream each verified entry to serial without an array or heap.
  Stop on the first error. Attempt and verify selector restoration
  even on partial failure. Never undo a mask to restore an earlier
  unmasked entry. Halt with all ownership tokens retained on ambiguous
  access. The original invalid Local APIC path skips the IOAPIC.
- Keep exact Accessed and Dirty verification on leaf one and normal
  teardown elsewhere. Report completion only after unmapping, flushing,
  alias checks, scrubbing and releasing all three frames.

## Acceptance

Check a complete ordered transcript and cleanup in CI. Compare the
device trace against discovery locally and inject failures before and
during masking. Firmware may already mask all entries. Such a run can
verify the writes and preservation but cannot demonstrate a transition
from an unmasked hardware input. Exercise that case with synthetic data.
T007 and Gate B remain open until exact-commit validation and review.
