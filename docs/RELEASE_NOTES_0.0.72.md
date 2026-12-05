# ZyrOS 0.0.72 — Generic kernel frame provider (candidate)

## Summary

Start the first kernel-side integration stage for the shared physical-frame
backend contract. This candidate introduces a small provider adapter and
generalizes bounded HHDM frame access to backend-specific ownership tokens.

## API and implementation changes

- Add `KernelFrameProvider<B: PhysicalFrameBackend>` for backend audit, frame
  allocation, release, and explicit zero-fill through the active HHDM.
- Keep concrete associated token and error types; no raw-address ownership
  erasure is introduced.
- Reject zero and misaligned allocated frame addresses while returning the
  original token to the caller for recovery.
- Validate normalized backend accounting against the backend frame size.
- Generalize `DirectMapView::view_frame` and `FrameWindow` over
  `PhysicalFrameToken`; the mutable borrow prevents token release while the
  exclusive frame window is alive.
- Add a QEMU boot contract using the real PMM and active Limine HHDM. It
  allocates one frame, zeroes it through the provider, checks the first and
  last bytes, releases it, and verifies that accounting is restored.
- Fix the missing `PhysicalFrameToken` import in
  `src/boot/contract_tests.rs` reported by CI #93.

## Validation status

Static metadata and source checks are expected to run locally. Rust compilation,
freestanding checks, ELF inspection, ISO generation, and QEMU boot validation
remain pending until the exact candidate is pushed to GitHub Actions.

## Safety boundary

PMM remains the normal boot allocator. Buddy is not activated for normal boot,
and no claim is made that its physical ranges are covered by the active HHDM.
`DetachedPageTable` and `RegisteredAddressSpace` still use PMM-specific
`PhysicalFrame` tokens for page-table workspaces and reclamation. The provider's
zero-fill operation is unsafe and requires proof of token provenance, matching
physical-memory domain, complete HHDM coverage, exclusive CPU access, and no
concurrent DMA/device reference. This candidate does not activate CR3, implement
TLB shootdown, or add SMP synchronization.
