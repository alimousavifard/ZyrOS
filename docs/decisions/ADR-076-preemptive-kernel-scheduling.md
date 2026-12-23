# ADR-076 — Preemptive kernel-thread scheduling mechanism

Status: KS-01a accepted in exact-commit CI run `51408585145`
(#387), which succeeded on 2026-12-23 in 3m51s total (job 3m47s)
with all 27 smoke profiles, for PR #11 head
`7d686270f07557a23ff0c6c52a42a72ee8e312c4`; squash-merged to
`main` as `10dafd272029b1e8a6be0ed9fcbcbf72ae9460a7`. WBS
`ZYR.02.02` (CPU execution and concurrency): this package proves
the preemption mechanism only. Scheduling policy, blocked/wait
states and KH-02 heap service wiring are KS-01b (ADR-077).

## Scope

TM-01 (periodic LAPIC tick, ADR-075, isolated 26th `lapic-periodic`
profile) was accepted in exact-commit CI run `51390568106` (#385),
which succeeded on 2026-12-23 in 4m4s total (job 4m0s) with all 26
smoke profiles, for PR #10 head
`86a5208883ad6508e148c378c9c28b070ce30241`. It was squash-merged to
`main` as `dab0fcc807295349feb566644cbf33c533abae85`. KT-01 proved
cooperative switching with IF clear; TM-01 proved the tick with a
need-resched seam nobody acted on. KS-01a joins them: the tick
preempts a running kernel worker and another worker resumes at its
exact interrupted instruction.

KS-01 is split. KS-01a (this package) is the mechanism: fixed
rotation, quantum one tick, four script workers, no run queue, no
blocked state, no yield in the script, no KH-02. KS-01b adds policy
and service wiring on top of the proven mechanism. A separate
single-BSP q35 `kernel-sched` image (27th smoke profile, feature
`qemu-kernel-sched-test`) repeats the WP06-10 calibration and the
WP06-12 read-only audit in this boot. Production boot is unchanged:
interrupts stay disabled there, and no IOAPIC routing, `GlobalAlloc`
or CR3 change is introduced.

## Mechanism decision

Dispatch happens in the IRQ handler after the TM-01 discipline, in
this exact order per tick: CAS claim of tick ownership, tick cell
increment, ISR bank-2 evidence read, exactly one EOI, then schedule.
EOI precedes the switch so the LAPIC never holds an in-service
vector across a context change and the next period can deliver to
whichever worker is running. The switch itself is the unchanged
KT-01 `zyros_context_switch`: it saves callee-saved registers and
rsp, so the outgoing worker's `saved_rsp` points into its IRQ frame
on its own stack, and resuming it returns through the handler exit
path to `iretq`, which restores the exact interrupted instruction,
flags and stack. The first run of a worker still arrives through a
fabricated frame; the KS-01a trampoline executes `sti` immediately
before the worker entry and `cli` immediately after it returns, so
worker code is the only code that runs with IF=1. Handler, schedule
and switch all run with IF=0. The handler runs on the interrupted
thread's stack (IST index 0); each worker stack is 16 KiB with the
KT-01 canary and painted watermark, and headroom of at least the
canary plus 2048 bytes is required at teardown.

Selection is fixed rotation over the four script workers, skipping
exited ones; there is no run-queue data structure to prove yet.
Worker exit clears IF, marks the worker exited and switches to the
boot context, which dispatches the next worker in rotation. Switch
accounting is therefore exact by construction:
`switches = preemptions + exits + boot_dispatches`, with
`exits = boot_dispatches = first_runs = 4` on success, and
`ticks = preemptions + solo_ticks + stop_ticks`. Each worker
completes exactly 6,000,000 work units (integer mix with stack
pattern verification) and must observe at least 4 preemptions
before exit; per-worker preemption counts are recorded individually
(`preempt1`..`preempt4`), each worker's run count is its preemption
count plus one, and results are `(id << 32) | work_units`.

## Bounds, cap and closure

Acceptance is count-based. `ticks = hardware_eoi = isr_evidence`,
`spurious = 0`, `need_resched = 0` at closure, heap accounting
returns to zero (8 TCB allocations, 8 frees, none live), Buddy free
frames return to the zone baseline, and APIC registers return to
the audited baseline. The tick cap is 512: on reaching it the
handler writes initial-count zero before its EOI, sets the abort
flag, and the stop tick switches the current worker back to boot;
the run then fails classed (`tick-cap`) with everything retained.
PM elapsed time is a loose cross-check only: the early bound
(`elapsed_max >= ticks * pred_min`) is stall-immune, and the late
bound allows 16 stall-slack periods plus the one-period exit tail
above `ticks * pred_max`, so host scheduling stalls do not fail a
mechanically correct run while a wrong period still does.

Closure stops, masks and restores every register written and
requires baseline equality with one named exception: a single IRR
bit for vector 0x40 may remain latched after the final stop,
because an expiry can pend between the last EOI and the stop write.
It is recorded as `closure_latched`/`irr_pending` in {0, 1}; any
other IRR or ISR difference is a classed `baseline` failure. The
replay checker allows exactly this bit and nothing else. Any
ambiguity — duplicate entry, spurious delivery, EOI or evidence
mismatch, accounting mismatch, timing outside bounds — retains
ownership, gates and claims with a classed `[SCHED-FAIL]` record;
there is no drain, re-EOI or retry.

## Resource source deviation

KT-01 claimed its arena and stacks from the final committed Buddy
manager late in boot; TM-01 ran inside the APIC publication
transaction because that is where the APIC mapping lives. Those
lifetimes do not overlap: by final-manager time the mapping is
unmapped and the gates removed, and the transaction's experiment
zone cannot hold worker stacks. KS-01a therefore runs inside the
transaction like TM-01 and claims its resources from a dedicated
profile-only Buddy zone: a 256 KiB kernel-image BSS buffer (compiled
only under `qemu-kernel-sched-test`, verified page by page through
the kernel alias and HHDM before use) holding a 32-frame order-5
zone under a separate one-shot domain owner, following the Buddy
page-table experiment pattern. The heap arena is an 8-frame order-3
claim (KT-01 used 64 frames) and the four never-run capacity
workers hold heap TCBs without stacks (KT-01 gave every capacity
worker a stack). The mechanism does not depend on the stack source;
Buddy claim, return and accounting equality are the same operations
and are checked exactly. This deviation is confined to the isolated
profile and does not change production memory layout.

## Evidence

Host: the scheduler state machine and tick-ownership model in
`src/sched.rs` (10 tests) and the probe accounting, closure-latch,
timing-bound and failure-class tests in the timer-lifecycle host
model (82 tests total) pass with `-D warnings`. The replay checker
`scripts/check_kernel_sched.py` recomputes calibration, load,
prediction and every identity from the serial log and rejects
`[SCHED-` records in any other profile; the APIC publication
checker accounts the calibration rows and the same contamination
rule. Local QEMU (8.2.2, q35, 1 BSP, 256M, `scripts/test-qemu.sh`
exactly as CI): 12/12 `kernel-sched` boots passed with 102–164
ticks, 110–172 switches, per-worker preemptions 23–42 (minimum 4),
0–1 solo ticks, and `closure_latched=1` observed once, exercising
the named allowance. Controls: `kernel-threads` passed;
`lapic-periodic` passed 4 of 5 boots, one `class=short` host-stall
failure of the kind TM-01 already recorded locally. These are local
results only; acceptance requires exact-commit CI with all 27
profiles.

## Proves / does not prove

Proves, in the isolated profile: tick-driven preemption of running
kernel workers with exact-instruction resume, one EOI per tick
under switching, fixed-rotation dispatch from IRQ exit, clean exit
through boot, exact switch/tick/work accounting, and heap, Buddy
and APIC restoration. Does not prove: scheduling policy or
fairness, quantum above one tick, blocked/idle states, locks or
KH-02, `GlobalAlloc`, SMP, user-mode preemption, guard pages,
production-boot scheduling, or real-hardware timing.
