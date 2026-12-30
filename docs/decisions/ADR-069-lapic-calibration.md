# ADR-069 — Bound the masked LAPIC rate against the ACPI PM timer

## Scope

Run 370 accepted ADR-068. WP06-10 combines the FADT-validated clock
and the audited UC LAPIC mapping in a separate single-BSP q35 image.
The three held frames and the existing candidate facts carry the proof.
Only this image carries the clock through the APIC candidate. No global
clock, heap, IRQ delivery, CR3 transition, EOI or extra frame is needed.

## Order and ownership

1. Require ADR-067's idle state, validated version, IF clear and exact
   masked LVTT. Recheck LVTT before loading the initial count.
2. Write 0x7fffffff and read it back. Bracket three current-count reads
   with PM reads. Between brackets accumulate consecutive modular PM
   deltas. A window ends at the first observation of 57,280 ticks or
   more. Reject over 357,954 ticks or more than 524,288 polls per gap.
   The terminal poll doubles as the next leading PM sample. The upper
   bound is 1,572,869 PM reads including the single reads.
3. Write zero on every normal control-flow path after the load, including
   a bad load, PM timeout or counter expiry. Compare all 12 timer/IRR
   and eight ISR words before calculating a rate or logging. On any
   failure retain the mapping and all tokens. On success prove the
   accessed and dirty leaf, unmap, scrub and release as in ADR-067.
4. Require the three ordered samples and one result before unmap. Replay
   the formula on the host. Reject missing logs, contamination of any
   control and a missing stop, release or final boot marker.

## Error model

For consecutive brackets use n for the decrease in LAPIC counts, g for
the inner PM gap and l and r for the bracket widths. Compute PM deltas
modulo the FADT-selected width. Require n at least two and each bracket
at most 5% of its gap. Integer sampling can move an elapsed difference
by one unit at each clock's resolution. With H = 3,579,545 Hz, round
outward using u64 arithmetic.

- Lower bound = floor((n − 1) × H / (g + l + r + 1)).
- Upper bound = ceil((n + 1) × H / (g − 1)).

Intersect the two intervals. Require a positive lower endpoint and a
nonempty intersection spanning at most 3% of that endpoint. The
initial one-millisecond pilot exceeded this budget under TCG tracing.
Four milliseconds per gap passed until the isolated calibration
profile began failing consistently on hosted runners (PR #91,
three consecutive runs) while the same probe in the normal boot
image passed: the short window is sensitive to the emulated
timer's settling transient and to host scheduling pauses inside
a bracket. Amendment (2026-12-30): discard one 16 ms warmup
window after the load, then measure two 16 ms gaps. The 3%
interval and 5% bracket requirements are unchanged, so the
evidence is strictly longer observation at the same precision,
not a wider bound and not a retry. That alone did not pass on
the hosted runner, so the isolated calibration and prediction
profiles also run under QEMU instruction time
(`-icount shift=5,align=off,sleep=off`, as the expiry proof
already did): the claim is then a rate bound under deterministic
virtual time in the isolated image, while the normal-boot probe
continues to measure the wall-clock ratio in the warm image. Report the observed count
rate at the unchanged divider. Do not infer a CPU or bus frequency.

This bounds quantization and sampling delay under a common stable
rate. It cannot detect complete missed PM wraps or establish oscillator
accuracy, wall-clock deadlines or behavior on a different hypervisor.
A long preemption can invalidate a run. No retries hide such a failure.

## Next gate

Use an independent masked one-shot window to compare observed elapsed
ticks against the prediction with explicit integer rounding and timeout
bounds. Before any unmasked delivery, satisfy ADR-034 and ADR-066 for
vector ownership, delivery closure, EOI and rollback. Retain resources
when a final delivery is ambiguous. Scheduler policy remains separate.
