# ADR-067 — Observe a bounded countdown without enabling IRQ delivery

## Scope

Run 368 verified WP06-07 in an isolated q35 image. That control can
write LVTT only. WP06-08 uses a separate image that can write the
initial count only. Keep the version-only, ISR, restore, software IRQ
and IOAPIC profiles independent. The new probe does not switch CR3,
enable interrupts, or change production code.

## Invariants

1. Require one BSP, IF clear, the existing audited UC window, a
   supported LAPIC, all three tokens, idle ISR and IRR, LVTT 0x10000,
   both counts zero and a valid divider. Recheck LVTT immediately
   before the first write. A mask mismatch prevents the load.
2. Write 0x7fffffff to the initial count. This large positive value
   allows observation without assuming a clock frequency. Read the
   load back, then observe at most 64 current counts. Require a
   positive first sample at most the load and a strictly smaller
   positive last sample. Reject increases, expiry and lack of progress.
   The sample bound limits register accesses, not elapsed time.
3. Always issue the zero count after a load, including failure paths.
   Before logging or releasing anything, compare all twelve timer and
   IRR words and all eight ISR banks to their original values. Accept
   only the exact accessed and dirty LAPIC leaf for teardown. Preserve
   the existing mapping and all tokens on a failed proof.
4. Validate the ordered serial record between the initial sample and
   unmap. Require frame release, successful boot and absence of the
   countdown record from every control. Compare independent QEMU
   device traces to the read-only control and inspect halted LAPIC,
   IF, CR3 and page table slots through QMP.

## Consumer boundary

The host-only model transfers a non-copyable budget of 1 through 255
ticks into an attempt. Only a verified final release can return it.
A firing spends one unit. Cancellation, timeout and setup abort spend
none, including a late entry acknowledged after cancellation. An
exhausted budget has no successor. A retained attempt cannot reissue
its budget. This model has no kernel linkage or scheduling authority.

## Remaining evidence

Masking throughout this experiment prevents it from demonstrating
closure after an unmasked request. An empty IRR and stopped timer are
insufficient for that claim. Next validate reference-clock reads and
wrap handling against FADT metadata in isolation. Before live delivery,
require a reviewed producer completion guarantee, vector ownership,
controller masks and a candidate-root rollback plan under ADR-034.
Keep the mapping held whenever the last delivery cannot be accounted
for. A periodic scheduler still depends on kernel threads.
