# ADR-021: Buddy C1.2 bounded-metadata failure semantics

- Status: Proposed
- Date: 2026-12-06
- Supersedes: none
- Related: ADR-018 atomic Buddy zone manager commit; ADR-020 Buddy runtime hardening

## Context

CI #130 accepted commit `bad54aa67562af037646dcb9f75adb6343a89c5b`.
Normal, IST and Exception profiles commit 58 claimed Buddy zones covering
64,792 frames. The runtime test allocates Orders 0–3 simultaneously, verifies
15 allocated frames are aligned and disjoint, frees all tokens and restores
the complete inventory.

The next risk to close is allocator behavior when bounded metadata is
exhausted. A successful allocation path alone does not prove that a failed
allocation preserves allocator state.

## Decision

C1.2 adds a deterministic host integration test over one 32-frame claimed
zone with three `BuddyFreeBlockSlot` entries. The test verifies:

1. an order above the zone maximum returns `InvalidOrder`;
2. an unmatched class returns `Ok(None)`;
3. two Order-3 allocations succeed;
4. a third Order-3 allocation returns `MetadataFull`;
5. aggregate frame and block accounting is unchanged by the failed request;
6. releasing the two live tokens restores all 32 frames and coalesces to Order 5.

The claimed allocation token remains move-only. A compile-fail doctest
documents that safe Rust cannot pass the same token to `free` twice. Runtime
tests continue to cover forged stale duplicate tokens at the underlying
Buddy allocator and preservation of foreign claimed tokens on rejection.

## Explicit non-goals

- Do not weaken `MetadataFull` into `Ok(None)`.
- Do not mutate allocator metadata before all allocation preconditions pass.
- Do not add unsafe token cloning or runtime double-free probes that violate
  the move-only API.
- Do not modify Limine-inherited active HHDM permissions in this phase.
- Do not activate the candidate CR3 or claim production rollback readiness.
- Do not introduce SMP synchronization or a global allocator service yet.

## Acceptance

The exact candidate commit must pass:
- host `zyros-memory-core` tests, including the new integration test and
  compile-fail doctest;
- freestanding `cargo check` for `x86_64-unknown-none`;
- hosted Platform Contracts tests;
- Kernel build and ELF validation;
- normal, Exception, IST1 and CR3 rollback QEMU profiles.

The active HHDM test alias W+X report and CR3 `NO-GO` remain explicit,
separately tracked security gates.
