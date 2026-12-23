# ADR-072 — One live unmasked one-shot delivery with a real EOI

## Scope

WP06-12 was accepted for its preparatory scope: PR #6, head
`30b9bb100cf312d69667528dc1bdc0f5ddf0a08a`, exact-commit CI run
`51282631768` (#376) succeeded on 2026-12-23 in 3m31s total (job
3m27s) with all 22 smoke profiles passing. It was squash-merged
to `main` as `a3fe51f1996a040bda5a72f706d140ae1f62005b`.

WP06-13 is the live half of the split. A separate single-BSP q35
`lapic-delivery` image (23rd smoke profile) repeats the WP06-10
calibration and the WP06-12 read-only audit in this boot, then
delivers exactly one unmasked one-shot timer interrupt on vector
0x40 and acknowledges it with exactly one real EOI. Production
boot keeps interrupts disabled, the divider does not change, and
no periodic mode, scheduler policy, CR3 transition, heap or extra
frame is introduced. This is the first STI and the first hardware
EOI in the kernel, confined to the isolated image.

The recorded WP06-12 register values live in CI logs, so this
package hardcodes none of them: it re-audits in-boot and requires
its own baseline equality at closure. A TPR at or above vector
0x40's priority class, or an already enabled SVR naming a
spurious vector other than 0xff, rejects before arming.

## Order and ownership

1. Require the ADR-067 idle state, IF clear, exact masked LVTT,
   idle ISR and IRR, zero counts and a known divider. Run the
   ADR-069 calibration unchanged; a failed calibration arms
   nothing and touches no gate.
2. Audit SVR, TPR and the non-timer LVT entries exactly as
   ADR-071, with the same reserved-bit rejection. Derive the
   one-millisecond load with the ADR-070 plan math, now shared
   from the calibration module so masked expiry and live delivery
   use identical arithmetic.
3. Install the 0x40 and 0xff IDT gates (DPL0 interrupt gates,
   IST 0, vacant-slot check, readback) and publish the APIC
   window base to the handler through a cell that is zero outside
   the installed window. Arm ownership `Idle -> Armed`.
4. Mask any unmasked non-timer LVT entry for the armed window,
   restoring it at closure. If the audit found the SVR
   software-enable bit clear, write SVR `0x1ff` and read it back;
   the spurious gate is already installed. Restore the baseline
   SVR at closure if written.
5. Stage masked LVTT `0x10040`, load the planned count inside a
   PM bracket with exact readback, then unmask LVTT `0x00040`.
   With IF still clear, expiry can only latch IRR.
6. Open one bounded STI window: poll the tick cell with `pause`
   for at most 131,072 polls and at most the predicted expiry
   plus one nominal millisecond of PM time from the load bracket,
   then `cli` on every path and verify IF clear.
7. The timer handler may only claim ownership
   `Armed -> InService` by CAS, tick 0 -> 1 exactly once, read
   ISR bank 2 as in-service evidence, write exactly one EOI, and
   transition `InService -> Acked`. It never logs, allocates,
   locks, touches another register or re-enables IF. A duplicate
   or out-of-window entry halts with IF clear and no EOI. The
   spurious handler counts and never acknowledges (ADR-034).
8. Closure per ADR-066: write count zero, mask LVTT, restore
   every LVT entry masked in step 4 and the SVR if written, then
   require in one comparison the audited set, all 12 timer/IRR
   words and all eight ISR banks equal to baseline, with ticks,
   EOIs and ISR evidence exactly one and spurious zero. Only then
   remove both gates, zero the published cell, transition
   `Acked -> Closed`, and run the ADR-067 teardown.

## Failure semantics

Any ambiguity retains the mapping, frames, gates and ownership
state in the caller and logs no result record. There is no
drain-by-unmask, no blind re-EOI and no retry. A failure record
carries the class (`no-delivery`, `duplicate`, `spurious`,
`isr-evidence`, `early`, `late`, `baseline`, and the arming
classes) plus the audited registers, LVTT, counts, IRR/ISR bank 2
the handler snapshot and the elapsed/predicted PM timing, so CI can distinguish the sub-cases —
for example IRR latched without entry versus expiry without a
request versus a stalled counter — from the serial log alone.

Delivery records are contamination in every other profile. The
host replay recomputes the calibration, plan, audit decode,
unmasked count, SVR write count and the observed-interval
overlap with the prediction, and requires exactly one tick, one
EOI, ISR evidence, zero spurious and restored gates.

## What CI success would and would not prove

It would prove, in the isolated single-BSP q35 image only: one
unmasked one-shot expiry delivered vector 0x40 through the LAPIC
inside the predicted PM interval plus a bounded 200 us entry
latency allowance (716 PM ticks past pred_max: the calibrated
prediction bounds expiry, not interrupt entry, and local QEMU
reproduction measured the tick landing 8..=190 PM ticks past a
pred_max only ~13 ticks above pred_min, with exactly-once tick,
EOI and ISR evidence exact; the early bound is unchanged and
anything past the allowance is still `late`); the handler ran exactly once,
ticked once, observed itself in service and EOI'd once; ISR
cleared and IRR stayed idle through stop, mask and restore; every
register and gate returned to the exact in-boot baseline; and all
22 control profiles stayed uncontaminated.

It would not prove real-hardware or other-hypervisor delivery,
periodic mode or repeated ticks, delivery under load or with
other vectors enabled, IOAPIC or external routes, SMP or IPI,
scheduler readiness or preemption, production-boot interrupt
enablement, CR3 safety, wall-clock deadlines, or that a latched
IRR could be cleaned up. Scheduler policy remains separate.

## Acceptance gate

WP06-13 is pending exact-commit CI with all 23 smoke profiles,
all controls and the delivery replay. Local validation covers
formatting, the host ownership and delivery models, the Python
replay suite and kernel builds; QEMU evidence exists only in CI.
