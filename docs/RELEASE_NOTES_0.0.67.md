# ZyrOS 0.0.67 — Exclusive, domain-bound Buddy zone claims (accepted)

## Changed

- Add a per-domain active claim-set gate to `PhysicalMemoryHandoffDomain`.
- Add caller-owned `AtomicUsize` claim words with capacity and zero-state checks.
- Add move-only `BuddyZonePlanClaim` tokens and reject duplicate plan indices.
- Add `ClaimedBuddyAllocator` with domain-bound allocation and release methods,
  forwarding physical DMA-placement constraints and exposing explicit
  read-only inspection without exposing the underlying allocator.
- Add `ClaimedBuddyAllocation` tokens that keep the domain borrow alive even if
  the allocator wrapper is dropped before the allocation token.
- Commit the one-shot physical-domain owner after successful Buddy construction.
- Release a plan bit when Buddy construction fails, allowing retry.
- Change `PhysicalMemoryHandoffDomain::into_domain_parts` to refuse rollback while
  a claim set is active or after Buddy ownership has been committed.
- Add host integration tests for duplicate claims, distinct plan claims,
  out-of-range indices, workspace sizing/initialization, failed-construction
  retry, cross-zone free rejection, allocation-token lifetime, and rollback
  refusal after a successful Buddy construction.
- Update package versions and project status documents to 0.0.67; record 0.0.66
  as accepted based on the maintainer-reported GitHub Actions #86 result.

## Safety boundary

- The API is not wired into normal kernel boot and does not yet compose claimed
  allocators into a multi-zone manager.
- The unsafe PMM-to-domain handoff still requires proof that external CPU and
  device references, mappings, aliases, shared references, and DMA activity are
  quiescent.
- A successful Buddy construction permanently commits the one-shot domain
  owner. Dropping the claimed allocator does not release the physical range;
  this intentionally fails closed and can leak capacity after accidental drop.
- The atomic claim workspace must remain valid and unmodified outside the claim
  API for the claim-set lifetime. Independently created overlapping domain
  owners remain an unsafe caller violation.

## Validation status

Development candidate. Static metadata, TOML, whitespace, patch, and archive
checks are performed during packaging. Rust/Cargo compilation, host tests,
freestanding checks, ELF inspection, and QEMU boot tests must pass on the exact
pushed commit in GitHub Actions before this candidate is accepted.


Acceptance record:
- GitHub Actions #87 passed on commit `519fbf4`.
- The workflow produced `zyros-0.0.67-iso` (1.42 MB) and
  `zyros-boot-diagnostics` (23.2 KB), per maintainer-provided result.
