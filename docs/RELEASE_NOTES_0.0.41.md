# ZyrOS 0.0.41 — Registered address-space destruction and resource auditing

## Added

- `DetachedPageTable::validate_reclaimable` provides a read-only preflight for
  empty-root state, zero mappings/guards/branches, complete frame workspace,
  allocator identity, and allocator return capacity.
- `RegisteredAddressSpace::begin_destruction` composes registry retirement
  with detached page-table reclamation preflight. Failed preflight returns the
  original adapter and leaves its record state unchanged.
- `ReclaimedRegisteredAddressSpace` keeps the retired registry record occupied
  while page-table frames are being returned. It destroys the registry slot
  only after all frame tokens have been accepted by the physical allocator.
- `AddressSpaceRecordHandle::destroy_retired` centralizes the invariant checks
  required to clear a retired registry slot.
- The existing registry `destroy` method now delegates to the same checked
  record-handle operation.
- Retryable release errors preserve the failed frame token and do not clear the
  registry slot prematurely.

## Ownership boundary

- Only page-table frame tokens in the detached table workspace are reclaimed.
- Mapped data frames remain caller-owned and must be unmapped/released by their
  owner separately.
- The destruction entry point is unsafe: the caller must prove that the root
  has never been loaded into CR3 on any CPU and no CPU or external code retains
  references to its page-table frames.
- This does not implement active-root teardown, TLB shootdown, SMP quiescence,
  process isolation, or production context switching.
- Normal boot continues to use the existing active address space.

## Validation

- Added read-only page-table reclaim preflight and integrated lifecycle tests.
- Rust Build and QEMU results are pending CI on the exact pushed commit.

## CI follow-up: mutable reclaimability preflight

- Changed `DetachedPageTable::validate_reclaimable` to take `&mut self`,
  matching `table_is_empty` and `read_entry`, which require exclusive access
  while inspecting the detached page-table workspace through the direct map.
- Changed `RegisteredAddressSpace::begin_destruction` to take `mut self` so it
  can perform that preflight before consuming the registered address space.
- This resolves E0596 without changing destruction preconditions, ownership
  transfer, or rollback behavior. Build and QEMU remain pending until the
  corrected commit passes GitHub Actions.
