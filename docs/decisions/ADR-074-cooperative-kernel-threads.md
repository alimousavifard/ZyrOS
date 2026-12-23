# ADR-074: Cooperative kernel threads (KT-01)

Status: KT-01 accepted in exact-commit CI run `51377921106`
(#383), which succeeded on 2026-12-23 in 4m22s total (job 4m18s)
with all 25 smoke profiles, for PR #9 head
`0596ed5d73e769f3f98ebda8b2ed9de766ee78ed`; squash-merged to
`main` as `79485b7e1a34dacb222b08f23a8c27afbc7fcc3a`. WBS
`ZYR.02.02` (CPU execution and concurrency), first package under
that row; the row is not claimed complete.

## Context

WP06 closed with live LAPIC delivery (ADR-072) and KH-01 proved a
bounded size-class heap core in isolation (ADR-073, accepted in CI
run 51364507606). The kernel still executes only on the boot context:
no thread, context switch or scheduler exists. KH-02 (heap service
wiring, lock discipline, optional `GlobalAlloc`) is deferred until
preemption makes lock discipline a real, testable claim: KT-01's heap
needs are already met by KH-01, thread stacks cannot come from the
heap anyway (largest class is one page), and threads become the
heap's first real consumer. Production CR3 activation remains NO-GO
(`ZYR.03.03`) and is not required here.

## Decision

- **Bounded threads:** at most 8 workers plus the boot context
  (id 0, existing 64 KiB bootstrap stack). The (9th) create fails
  closed. No dynamic thread-count growth, no priorities, no TLS.
- **TCBs from the heap:** one `#[repr(C)]` TCB (<=256 bytes) per
  worker allocated from a KH-01 heap over a 64-frame Buddy arena
  claimed exactly as in the `kernel-heap` profile; heap accounting
  returns to exactly zero live blocks at teardown.
- **Stacks from Buddy:** one order-2 claim (16 KiB) per worker via
  the audited HHDM (supervisor RW NX, ADR-051), painted with the
  bootstrap fill pattern, 256-byte bottom canary zone, watermark
  measured at exit, returned with exact Buddy accounting equality.
  No guard page: that edges toward active-root mapping work and the
  CR3 NO-GO boundary. Overflow past the claim bottom would corrupt
  adjacent HHDM RAM silently; 16 KiB size, canary zone and a
  checker-enforced headroom bound mitigate, and the residual risk is
  owned here until guard pages exist.
- **Switch:** one `global_asm!` routine saving callee-saved
  registers (rbx, rbp, r12-r15) and rsp in the TCB; rip is the
  return address on each stack. Caller-saved registers are clobbered
  per the ABI. RFLAGS is not saved: IF=0 and DF=0 are invariants at
  every switch point (no `sti` in KT-01 code). Segment registers,
  CR3, GDTR/IDTR/TR are unchanged; TSS RSP0/IST1 are untouched.
- **FPU/SSE policy:** FP state is neither saved nor permitted in
  kernel threads until a future package adds fxsave/xsave discipline
  and proves CR0/CR4 FP enablement state. Thread bodies are
  integer-only; the profile ELF is objdump-checked for FP/SSE
  instructions in switch/trampoline/thread paths.
- **Entry/exit:** an asm trampoline is the first return address on a
  fresh stack; it calls `entry(arg)`, then `thread_exit(result)`,
  and never returns. Yield is exactly-once voluntary handoff back to
  the boot context. There is no join primitive: the boot context is
  the only joiner and reaps exited (or never-run) workers after the
  script. Yield after exit, double exit and resume after exit are
  state-machine violations.
- **No policy:** handoff order is a fixed scripted round-robin, not
  a run queue. No preemption, no timer involvement, no LAPIC/IRQ
  change, no blocking primitives, no production-boot change: new
  feature `qemu-kernel-threads-test`, new 25th profile
  `kernel-threads`, code compiled out otherwise.

## Evidence

- Host state machine (`src/thread.rs`): capacity bound, legal
  transitions, exactly-once handoff accounting, misuse rejection
  with state unchanged, fabricated initial-frame layout.
- Isolated `kernel-threads` profile: 4 workers x 64 yields with
  per-thread stack pattern verification, closed-form switch/yield/
  run/result totals (520/256/260), capacity and misuse rejection
  phases, canary/watermark/headroom checks, heap and Buddy exact
  equality at teardown. Any mismatch retains every claim and halts
  with a classed `[THREAD-FAIL]` record; no retry.
- Serial records `[THREAD-BASE]` / `[THREAD-RESULT]` replayed by
  `scripts/check_kernel_threads.py --require-threads`, which
  recomputes expected totals from the script parameters and treats
  thread records in any other profile as contamination.

## Proves / does not prove

CI success proves: context-switch correctness (callee-saved and
stack preservation, exactly-once handoff, clean exit) on q35 single
BSP with IF clear; the heap as a real TCB consumer with exact
accounting; stack claim/return equality; misuse fails closed;
controls are uncontaminated.

It does not prove: preemption, scheduler policy or fairness,
interrupt-context switching, SMP safety, FP/SSE preservation,
guard-page overflow protection, production-boot threading, or
real-hardware behavior. An exception on a worker stack (IF clear, so
only synchronous faults) would use the worker stack or IST1 for
double fault; acceptable in this isolated profile.
