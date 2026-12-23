# ADR-073: Bounded kernel heap core (KH-01)

Status: KH-01 accepted in exact-commit CI run 51364507606 (#381) on
2026-12-23 (PR #8, head `a8e4b51efe6a07575f143c46f103dcffeb937a1d`,
4m6s total, job 4m3s, all 24 smoke profiles); squash-merged to
`main` as `c8a9c5abf53dd6304b629a880e1383d64d82c07f`. WBS `ZYR.03.04` (Runtime memory service and Kernel Heap),
whose stated precondition — the ACPI/IRQ baseline — was met when WP06
closed with live LAPIC delivery (ADR-072).

## Context

The kernel has no heap today: no `GlobalAlloc`, no `extern crate
alloc`, all storage static/BSS or frame-granular. Thread stacks and
control blocks are the first real heap consumers, so a bounded,
fail-closed heap core is proven in isolation before any service wiring
(KH-02) or threads (KT-01). Production CR3 activation remains NO-GO
(`ZYR.03.03`) and is not required here.

## Decision

- **Algorithm:** size-class free lists. Nine payload classes
  (16, 32, 64, 128, 256, 512, 1024, 2048, 4096 bytes); the page class
  serves page-aligned requests exactly. Size classes keep every
  invariant checkable in the host model; boundary-tag coalescing is
  deferred unless utilization evidence demands it.
- **Arena:** a fixed 64-frame (256 KiB) arena claimed from the
  committed Buddy runtime (ADR-019) inside the isolated
  `kernel-heap` profile only, accessed via the audited HHDM
  (supervisor RW NX after ADR-051), returned at teardown with exact
  Buddy accounting equality (free frames, quiescence, largest free
  order). No growth: exhaustion is a clean error.
- **Core:** pure, allocation-free Rust over a caller-provided byte
  slice (`src/memory/heap.rs`), addressed by arena offset so it is
  host-testable without pointers. The kernel adapter owns the single
  offset-to-pointer translation.
- **Block format:** 16-byte header (magic, class) immediately before
  the payload, tail canary after it. Payloads are aligned to their
  class (capped at 4096) relative to the page-aligned arena base.
- **Fail-closed misuse handling:** free validates bounds, alignment,
  magic, class and canary. Double-free and foreign-pointer free are
  errors with heap state unchanged. Freed payloads are poison-filled
  and verified on reuse, so a use-after-free write is detected before
  the block is handed out again. Zero-size, oversize and invalid
  alignment requests are rejected. Exhaustion returns an error; it
  never panics and never overcommits.
- **Accounting:** live blocks/bytes exact at every step, peaks as
  high-water marks, allocation/free totals; all return to zero /
  equality when every block is freed.
- **No service wiring:** no `GlobalAlloc`, no `alloc` crate, no
  production-boot change, no CR3 change. KH-02 decides the kernel
  service API and lock discipline separately.

## Evidence

- Host model tests (`rustc --test src/memory/heap.rs`): class
  selection, alignment per class, non-overlap, double-free/foreign
  rejection, clean exhaustion and recovery, use-after-free and canary
  corruption detection, exact accounting over the scripted workload
  shape.
- Isolated `kernel-heap` QEMU profile (24th): scripted deterministic
  workload (223 blocks across all classes, pattern write/verify,
  free-half/realloc, page-class exhaustion, deliberate double-free /
  foreign / invalid attempts asserted rejected), exact heap
  accounting back to zero, arena returned, Buddy accounting exactly
  equal to baseline. Any mismatch retains the arena and halts with a
  classed `[HEAP-FAIL]` record; no retry.
- Serial records `[HEAP-BASE]` / `[HEAP-RESULT]` replayed by
  `scripts/check_kernel_heap.py --require-heap`, which recomputes
  expected phase-A accounting from the workload parameters and
  treats heap records in any other profile as contamination.

## Proves / does not prove

CI success proves: the allocator core is correct against its model on
host and in the q35 guest over a Buddy-sourced HHDM arena; exhaustion
and misuse fail closed; accounting is exact; controls are
uncontaminated.

It does not prove: `GlobalAlloc`/`alloc` integration safety,
interrupt-context allocation, multi-core safety, production-boot
heap, heap growth, guard-page isolation, real-hardware behavior, or
scheduler readiness. The HHDM alias means heap memory is reachable
via HHDM by construction, as with all kernel RAM in this design.
