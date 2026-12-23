# ADR-075 — Periodic LAPIC tick with exactly-N delivery and controlled stop

Status: TM-01 accepted. Exact-commit CI run `51390568106` (#385)
succeeded on 2026-12-23 in 4m4s total (job 4m0s) with all 26 smoke
profiles, for PR #10 head
`86a5208883ad6508e148c378c9c28b070ce30241`; squash-merged to
`main` as `dab0fcc807295349feb566644cbf33c533abae85`. KS-01a
(ADR-076) is the next candidate. WBS `ZYR.02.01.02.002` (hardware timer calibration and
one-shot timer): this package discharges the periodic-mode note on
that row. Route enablement (`ZYR.02.01.02.001` IOAPIC device
routing, production-boot interrupts) remains future.

## Scope

KT-01 (cooperative kernel threads, ADR-074, isolated 25th
`kernel-threads` profile) was accepted in exact-commit CI run
`51377921106` (#383), which succeeded on 2026-12-23 in 4m22s total
(job 4m18s) with all 25 smoke profiles, for PR #9 head
`0596ed5d73e769f3f98ebda8b2ed9de766ee78ed`. It was squash-merged
to `main` as `79485b7e1a34dacb222b08f23a8c27afbc7fcc3a`. Threading
is proven cooperatively; scheduling remains future work.

TM-01 proves the tick source the scheduler will run on. A separate
single-BSP q35 `lapic-periodic` image (26th smoke profile, feature
`qemu-lapic-periodic-test`) repeats the WP06-10 calibration and the
WP06-12 read-only audit in this boot, then delivers exactly 16
hardware-periodic LAPIC timer interrupts on vector 0x40 at the
calibrated nominal one-millisecond period. Production boot keeps
interrupts disabled, the divider does not change, and no scheduler,
context switch, thread interaction, heap use, IOAPIC routing or
CR3 change is introduced. KT-01 code is untouched and its IF=0
switch invariant stands.

## Mode decision

Hardware periodic LVTT mode, not repeated one-shot re-arm. One bit
(LVTT bit 17) separates this package from the accepted WP06-13
baseline: staged masked `0x30040`, unmasked `0x20040`, and the
planned initial count reloads in hardware each period. This is the
mechanism KS-01 will actually run on, so TM-01 proves reload
semantics, EOI-per-period discipline and controlled stop directly,
and tick phase does not accumulate handler latency. Repeated
one-shot re-arm would reuse the WP06-13 path but prove less: phase
would drift by handler and entry latency every tick, KS-01 would
still need a periodic-mode proof later, and an initial-count MMIO
write would sit in the handler on every tick permanently instead
of once at stop.

## Order and ownership

1. Require the ADR-067 idle state, IF clear, exact masked LVTT,
   idle ISR and IRR, zero counts and a known divider. Run the
   ADR-069 calibration unchanged; a failed calibration arms
   nothing and touches no gate.
2. Audit SVR, TPR and the non-timer LVT entries exactly as
   ADR-071, with the same reserved-bit rejection. A TPR at or
   above vector 0x40's priority class, or an already enabled SVR
   naming a spurious vector other than 0xff, rejects before
   arming. Derive the one-millisecond load with the shared
   ADR-070 `plan_one_ms` math; no baseline value is hardcoded.
3. Install the 0x40 and 0xff IDT gates and publish the APIC
   window base through a cell that is zero outside the installed
   window. Arm ownership `Idle -> Armed`. Mask any unmasked
   non-timer LVT entry for the armed window, restoring it at
   closure; write SVR `0x1ff` only if the audit found it disabled,
   restoring the baseline at closure.
4. Stage masked periodic LVTT `0x30040`, load the planned count
   inside a PM bracket with exact readback, then unmask
   `0x20040`. With IF still clear, a first expiry could only latch
   IRR; the window opens immediately, well inside one period, and
   the load bracket anchors elapsed time either way.
5. Open one bounded STI window: poll the tick cell with `pause`
   until 16 ticks, at most 16 x 131,072 polls and at most the
   cumulative predicted expiry plus one nominal millisecond of PM
   time, recording each distinct tick observation, then `cli` on
   every path and verify IF clear.
6. The timer handler claims ownership by CAS each period and
   cycles `Armed -> InService -> Acked -> Armed` for ticks 1..15
   and `Armed -> InService -> Acked -> Closed` on tick 16. It
   increments the tick cell exactly once per claimed entry, reads
   ISR bank 2 as in-service evidence every tick, sets the
   need-resched flag, and writes exactly one EOI per tick. It
   never logs, allocates, locks or re-enables IF. A duplicate or
   out-of-window entry halts with IF clear and no EOI. The
   spurious handler counts and never acknowledges (ADR-034), and
   spurious must be zero.
7. Controlled stop: on the 16th tick, before its EOI, the handler
   writes initial-count zero, stopping the periodic timer in
   hardware. This once-only handler MMIO write eliminates the stop
   race — no 17th expiry can occur while the main loop is still
   polling or clearing IF, and no masked-expiry IRR latch can form
   at closure. It is TM-01's bounded-experiment stop; KS-01's
   handler will not do this.
8. Closure per ADR-066: mask LVTT, restore every register written,
   and require in one comparison the audited set, all 12 timer/IRR
   words and all eight ISR banks equal to baseline, with ticks,
   EOIs and ISR evidence exactly 16, spurious zero and the
   need-resched flag set. Only then remove both gates, zero the
   published cell, and run the ADR-067 teardown.

## Timing bounds and coalesced observation

Bounds are PM-tick intervals from the in-boot calibration; no
wall-clock, oscillator or CPU-frequency claim is made (ADR-069/070
boundary). With `pred_min`/`pred_max` the per-period prediction
interval and PM sampled before the tick cell (the WP06-13
measurement-order fix):

- `elapsed_max >= 16 * pred_min` — the 16th tick cannot be
  observed before 16 periods have elapsed.
- `elapsed_min <= 16 * pred_max + 716` — cumulative expiry bound
  plus one bounded 200 us entry-latency allowance. WP06-13's first
  CI failure bounded tick-observation time by expiry prediction
  with no entry-latency allowance; the allowance is applied once,
  to the final observation, not per tick, because periodic phase
  is hardware-set and latency does not accumulate across periods.

Per-tick observation intervals are recorded as evidence, not
acceptance bounds. A host stall may coalesce two observations into
one poll (tick jump of two), accepted and counted, without any
tick being missed in hardware. A jump above two, or an interval
beyond two periods plus the entry allowance, is a classed retained
failure: observation evidence is then too weak to claim per-period
discipline, even though hardware may have behaved.

## Seam to KS-01

TM-01 leaves exactly two artefacts for the scheduler package: the
handler-owned tick cell, incremented exactly once per period with
EOI discipline proven, which KS-01 reads for quantum accounting
without resetting it; and the need-resched flag, set by the handler
on each tick, which nobody clears or acts on here and which the
checker requires set at closure.

Explicitly not decided here: preemption switches from interrupt
context, so saved state is the full interrupt frame, not KT-01's
callee-saved cooperative switch, and the IF=0 invariant KT-01
relied on cannot hold across a preemptive switch. KS-01 must
reconcile handler-exit switching, EOI ordering relative to switch,
and KH-02 lock discipline as its own design. TM-01 proves the
tick; it does not prove any of that.

## Failure semantics

Any ambiguity retains the mapping, frames, gates and ownership
state in the caller and logs no result record. There is no
drain-by-unmask, no blind re-EOI and no retry. A failure record
`[APIC-PERIODIC-FAIL]` carries one of 21 classes (calibration,
audit, tpr-blocks, svr-vector, plan, gates, arm, mask-lvt,
svr-enable, stage, load, unmask, short, coalesced, duplicate,
spurious, isr-evidence, early, late, if-left-set, baseline,
remove) plus the audited registers, LVTT, counts, IRR/ISR bank 2,
the handler snapshot and the elapsed/predicted PM timing, so CI
can distinguish the sub-cases from the serial log alone.

Periodic records are contamination in every other profile. The
host replay (`check_periodic()` / `--require-periodic`)
recomputes the calibration, plan, audit decode, unmasked count,
SVR write count, cumulative bounds, interval and coalescing
bounds, and requires exactly 16 ticks, 16 EOIs, 16 ISR evidence,
zero spurious, the need-resched flag set and restored gates. The
host ownership-cycle model and cumulative-bound boundary tests run
in the standalone timer-lifecycle host test.

## What CI success would and would not prove

It would prove, in the isolated single-BSP q35 image only:
periodic reload delivers exactly 16 ticks at the calibrated
nominal period inside cumulative PM bounds, exactly one EOI and
ISR in-service evidence per tick, spurious-free, with a controlled
handler stop and exact baseline restoration, and all 25 control
profiles uncontaminated.

It would not prove wall-clock period accuracy, behaviour under
load or on real hardware, tick behaviour with threads running,
preemption safety, production-boot readiness, or IOAPIC routing.

## Acceptance gate

TM-01 was accepted in exact-commit CI run `51390568106` (#385)
with all 26 smoke profiles, all controls and the periodic replay
(PR #10, squash-merged to `main` as `dab0fcc`). Local validation covers
formatting, the host ownership-cycle and periodic models, the
Python replay suite, kernel builds and repeated local QEMU boots
of the periodic profile with delivery and threads controls.
