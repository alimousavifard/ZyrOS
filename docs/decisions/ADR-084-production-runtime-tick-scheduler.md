# ADR-084 — Live production runtime: tick and scheduler in normal boot

Status: GATE-02a accepted. Exact-commit CI Run #405
(`51652696895`, 5m2s total, job 4m58s, all 33 profiles)
passed on `aac2044`; PR #19 squash-merged to `main` as
`c76f0364be69a8be1dbfc4744b7ab5cb305537fa` on 2026-12-24.
WBS `ZYR.03.03` and `ZYR.02.03`. This is the first package
with live interrupts in the normal production boot. The default ELF
changes intentionally: 521,984 B, sha256
`62684989ddb439068ae454c61c032f0053088fbae4bb23ce18bd1fd9e74ca49f`
(local release build; was 487,904 B before GATE-02a).

## Context

GATE-01 (ADR-083) committed normal boot to the kernel's own
root with interrupts still off and no post-commit rollback.
GATE-01 acceptance is bundled with this package: PR #18 (branch
`gate01-production-root`) pushed 61 non-workflow files as
`e0272f3`, `ci.yml` applied manually as `97f998c` (exact match
verified); first exact-commit CI Run #402 (`51543666781`, 1m54s)
failed before any QEMU boot at "Inventory static kernel
workspaces" because `docs/resource-workspaces.json` still
registered `bootstrap-stack` 65536 against the 81920 ELF symbol;
fix `6e6f5c8` (manifest 81920, two stale 64 KiB log labels to
80 KiB, ELF sha updated, size unchanged 487,904 B); exact-commit
CI Run #403 (`51638438635`, 3m55s total, job 3m52s, all 33
profiles) passed on `6e6f5c8`; PR #18 squash-merged to `main` as
`efa5f473baa408d210a3be7c24438c611602e7c1` on 2026-12-24.
Production root active every normal boot; interrupts still off;
no post-commit rollback.

Every APIC/scheduler engine before this package was
transaction-shaped: publish the exact-UC APIC alias into the
then-active Limine root, run, unmap, restore the exact baseline,
return every frame. The production root had no APIC alias at
all. GATE-02a is the first half of the approved GATE-02 split
(tick + scheduler with kernel threads; GATE-02b adds the init
process under ADR-085), isolating the one genuinely new
mechanism — permanent APIC window publication into the
production root — plus first live production interrupts, with
no ring-3 surface.

## Decision

In the normal profile only (no new profile; count stays 33),
after the final Buddy commit, inside the match arm that owns
`boot_buddy_manager`, with IF still 0:

1. **Heap arena.** Claim the KH-01 64-frame arena from Buddy
   via HHDM and keep it. KH-02 IRQ-save lock discipline applies
   from first use.
2. **Permanent APIC publication.** Claim five table frames
   (PDPT, two PDs, two PTs), build the offline subtree, and
   publish the exact-UC alias at `0xffff_fe00_0000_0000` into
   the active production root with one audited atomic PTE CAS
   (ADR-052/053 shape), then audit PAT aliases exactly as
   UM-02b did (`audit_mmio_page_aliases`, exact-UC required,
   exactly one alias, guards absent). No unmap, no baseline
   restore, frames retained under the runtime owner.
3. **Calibration and baseline audit, IF=0.** PM-clock bracketed
   calibration (`calibration::plan_one_ms`, ADR-070 span cap
   retained) and the WP06-12 read-only SVR/TPR/LVT audit with
   reserved-bit rejection: TPR blocking or enabled SVR with the
   wrong spurious vector rejects before arming. Non-timer LVTs
   are masked permanently; SVR `0x1ff` only if disabled.
   IOAPIC entries stay masked as audited; no external IRQ is
   routed.
4. **Permanent gates.** Install 0x40 (timer) and 0xFF
   (spurious) gates before any unmask. The `remove_*` halves
   are not called in production.
5. **Scheduler and workload, IF=0.** The schedpol policy engine
   runs verbatim (FIFO ring, Q=4, reset on dispatch): four
   kernel compute workers on order-2 Buddy stacks mapped into
   the guarded stack window `0xffff_fe02_0000_0000` (guard page
   below each stack, one trailing guard, all non-present,
   published by a second atomic CAS into the retained PDPT),
   TCBs heap-allocated, sleep/yield/heap-lock script with heap
   alloc/free under contention. All frames come from Buddy
   with exact delta accounting: 64 arena + 16 stack + 5 table
   = 85 frames, retained.
6. **Arm and go live.** Stage LVTT masked periodic (`0x30040`),
   load the calibration plan inside a PM bracket, unmask
   (`0x20040`), first dispatch. Workers run IF=1, handler IF=0,
   IST=0, EOI before any switch, each tick classified exactly
   once (worker quantum/solo/preempt, idle), `kernel_ticks == 0`
   asserted. Boot is idle: `sti; hlt`, wake-before-decision,
   id-order exactly-once wake.
7. **Defined terminal state.** On workload completion,
   controlled stop from boot with IF clear: initial count 0,
   LVTT masked, final audit records, then return to
   `terminal_checks::finalize_bootstrap` (one terminal path:
   stack watermark, alive marker, safe halt). Window, gates,
   descriptors, arena and stacks stay published/retained
   (`retained=1`); only the tick stops, so CI terminates
   deterministically and the halted BSP stays inspectable.
8. **Failure semantics.** Post-commit, no rollback: nothing
   returns to the Limine root, restores APIC baseline, or
   unpublishes the window. Failures are classed `[RT-FAIL]`,
   recorded once, halt retained. Spurious entries count, never
   EOI, and `spurious > 0` at terminal audit is a classed
   failure. The 512-tick cap is the watchdog (`class=tick-cap`
   retained halt, timer stopped by the handler before its
   EOI). `kernel_ticks > 0`, EOI≠ticks, ISR evidence≠ticks, or
   classification sum≠ticks fail at audit. Pre-live failures
   halt on the production root with IF still 0; gates install
   only after the publication audit passes and LVTT unmask is
   the last step before first dispatch. A latched IRR bit at
   controlled stop is counted as `closure_latched` (the KS-01b
   closure rule: an expiry after the last exit, before the
   mask, cannot deliver with IF clear; tick/EOI/ISR identities
   are the duplicate-delivery proof).
9. **Profile gating.** The runtime compiles only when none of
   `qemu-buddy-page-table-test`, `qemu-irq-entry-test` or
   `qemu-pm-clock-test` is enabled; every other QEMU test
   feature implies one of those three (asserted over
   `Cargo.toml` by `tests/test_runtime_gate.py`), so the
   telemetry-only normal boot is the only runtime profile and
   isolated evidence is uncontaminated. The capacity-fallback
   arm (PMM restored, no Buddy manager) does not start the
   runtime and records `[RT-SKIP] class=buddy-capacity`:
   expected in capacity profiles, a checker failure in normal.

Timing acceptance is count-based only (the UM-02b lesson): no
late/PM-elapsed bound anywhere. Evidence is identities and
floors — ticks = EOIs = ISR evidence, classification sums to
ticks, preemptions ≥ 4 per worker, sleep observed ≥ requested
(slack recorded, not capped), idle ticks > 0 while sleeping.
Host stalls add ticks and preemptions; identities still hold.
Deferred preemption at heap unlock is exercised by the
heap-contention script and recorded honestly, including zero.

Records: `[RT-BASE]`, `[RT-APIC]`, `[RT-LIVE]`, per-wake
`[RT-WAKE]` (replayed from the engine wake sequence after the
controlled stop; handlers never log), `[RT-RESULT]`
(`terminal=clean`), `[RT-FAIL]`, `[RT-SKIP]`, debugcon
`ZYROS_RUNTIME_LIVE`/`ZYROS_RUNTIME_DONE`. Host model
`src/runtime.rs` (Constructed → Published → Calibrated → Gated
→ Live → Stopping → TerminalClean/Fail, illegal-transition and
double-arm/double-stop rejection, exactly-once stop
accounting) runs standalone in CI as `MODEL=src/runtime.rs`;
`scripts/check_runtime_gate.py --require-runtime` replays the
records, joins `[RT-BASE]` root to `[GATE-ACTIVE]`, recomputes
identities, floors, wake sequence and Buddy delta, and asserts
zero `[RT-` records in isolated profiles (exactly one
`[RT-SKIP]` in capacity profiles).

## Consequences

If accepted, normal boot runs a live periodic tick and
preemptive scheduler on the production root every boot, with
the APIC window and gates permanently published and a defined
clean terminal state. This does not prove: ring-3 in
production (GATE-02b), SMP or TLB shootdown, external IRQ
routing (IOAPIC stays masked), GlobalAlloc (still deferred;
the heap is the bounded KH-01 core under KH-02 discipline),
SMEP/SMAP enforcement (advertised=0 on q35 default CPU,
audited no-op), PCID (deferred, full flush per CR3 switch),
or activation on non-q35 hardware. The v0 workload completes
and stops; a future Node v0 replaces the stop condition with
service supervision.

## Validation

Host runtime model standalone (`rustc --test -D warnings` like
every host-model CI step); checker mutation tests; normal
profile local QEMU boots with runtime records plus controls
`user-preempt`, `cr3-scheduler`, `kernel-sched-policy`,
`lapic-periodic`, `cr3-rollback`, `kernel-heap`; and
exact-commit CI with all 33 smoke profiles as the acceptance
gate. Until that CI passes, GATE-02a is a candidate and live
production interrupts are not accepted.
