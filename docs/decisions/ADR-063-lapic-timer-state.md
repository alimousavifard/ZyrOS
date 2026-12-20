# ADR-063 — Inspect the masked q35 LAPIC timer and pending requests

[Run 365](https://github.com/alimousavifard/ZyrOS/actions/runs/50628123850)
passed at `d7e380ac41b1c9913b5cb0480210ec0325ca794e`. The eight ISR
banks were idle and the temporary mapping was removed before release.
Accept WP06-03 for this single-BSP q35 scope.

## WP06-04

Reuse the isolated ISR image and its audited uncacheable page to avoid
another release build, boot or mapping transaction. Leave the version-only,
IOAPIC and software INT controls independent. Sample only after a valid
version and an empty ISR. Recheck IF, CPU state and token ownership.
Use the Intel SDM Volume 3A Local APIC Register Address Map, LVT Timer
and Divide Configuration Register definitions.

The q35 baseline requires LVT Timer at 0x320 to read 0x10000 (masked,
one-shot, vector zero, delivery idle). Require zero initial and current
counts at 0x380 and 0x390. Decode all eight legal divisors at 0x3e0.
Read the eight IRR words from 0x200 to 0x270 at 16-byte intervals.
Reject any pending bit, including a vector other than 0x40. The baseline
is intentionally specific to the tested boot configuration.

Only a small decoded state crosses teardown. Report success or reject a
bad sample after scrub and release. An unsafe ownership or CPU transition
takes the existing retained halt path. No device writes, timer setup, EOI,
interrupt enablement or new production storage. The snapshot is sequential
and cannot guarantee future quiescence.

## Next boundary

Before any programming, model masked setup, bounded waiting, delivery
races, ISR ownership and drain on every exit. Prove that cancellation
cannot release an in-use mapping. Keep physical delivery and scheduler
integration closed until those conditions can be tested independently.
