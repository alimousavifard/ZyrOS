# ADR-070 — Check masked one-shot prediction and expiry against the calibrated rate

## Scope

[Run 371](https://github.com/alimousavifard/ZyrOS/actions/runs/50653516581)
passed on `main` at `37415ea299afbfcce2a3b2866e9970b1f10fa748` on
2026-12-20. Its `Build kernel and boot-test in QEMU` job completed
successfully, so WP06-10 satisfies the exact-commit CI gate in ADR-069.

WP06-11 uses two separate single-BSP q35 images. The
`lapic-prediction` image first repeats the WP06-10 calibration, then
runs one independent masked one-shot window that was not used to fit
the rate interval. The `lapic-expiry` image repeats the same
calibration, then examines real masked expiry: it stages the masked
timer vector, loads a small count derived from the fitted rate, and
polls the current count to zero. Keeping expiry in its own image
leaves the prediction, calibration, countdown and restore images as
unchanged controls and makes expiry records contamination anywhere
else. Production boot, the divider and interrupt state do not change.
No unmasked delivery, EOI, CR3 transition, heap, scheduler policy or
extra frame is introduced.

## Order and ownership

1. Require the ADR-067 idle state, validated version, IF clear, exact
   masked LVTT, idle ISR and IRR, zero counts and a known divider.
   The three held frames and audited UC mapping carry the proof.
2. Run the ADR-069 calibration unchanged: load `0x7fffffff`, bracket
   three current-count reads with PM reads over two four-millisecond
   gaps, write zero on every normal control-flow path after the load,
   and compare all 12 timer/IRR words and eight ISR banks with the
   baseline before using the rate interval.
3. Recheck LVTT immediately before the second load. Write
   `0x7fffffff` again and read it back. Bracket two current-count
   reads with PM reads over one further four-millisecond gap. The
   terminal PM poll of the wait doubles as the leading sample of the
   second bracket, as in ADR-069.
4. Write zero on every normal control-flow path after the second
   load, including a bad load, PM timeout, reversal or counter
   expiry. Compare all 12 timer/IRR words and eight ISR banks with
   the baseline before calculating or logging any result. On any
   failure retain the mapping and all tokens. On success prove the
   accessed and dirty leaf, unmap, scrub and release as in ADR-067.
5. Require the three calibration samples, the rate record, the two
   prediction samples and one prediction result, in that order,
   before unmap. Replay every formula on the host. Reject missing
   records, contamination of any control and a missing stop, release
   or final boot marker.

The prediction phases therefore perform four initial-count writes in
total: two loads and two unconditional stops. No LVTT, divider, EOI,
SVR or IOAPIC write is authorized by that profile.

The expiry image instead continues after step 2 as follows:

6. Recheck the idle baseline and LVTT. Derive the expiry load from
   the lower rate endpoint (below) and reject an out-of-range plan
   before any expiry write.
7. Write LVTT `0x10040` and read it back exactly. Both the staged and
   restored LVTT values keep the mask set, so neither write enables
   delivery. A bad staging readback loads nothing.
8. Bracket the initial-count load with PM reads, read the load back
   exactly, then poll the current count with a PM bracket around
   every read. The count must stay at or below the load, never
   increase, show at least one positive sample, and reach zero
   within 131,072 polls and 357,954 PM ticks of the load bracket.
9. Wait one further nominal millisecond of PM time and require the
   count to still be zero, proving one-shot expiry did not reload.
10. On every normal control-flow path after staging, write initial
    count zero, restore LVTT `0x10000`, and compare all 12 timer/IRR
    words and eight ISR banks with the baseline before calculating
    or logging any result. On success prove the accessed and dirty
    leaf, unmap, scrub and release as in ADR-067. Require the
    calibration records, one expiry load record, three expiry
    samples (last positive, first zero, confirmed zero) and one
    expiry result, in that order, before unmap.

If masked expiry latches vector `0x40` in IRR, this design has no
cleanup path: writing count zero stops the timer but does not clear
IRR, restoring masked LVTT does not clear IRR, EOI clears ISR state
for an interrupt that entered (none has), and unmasking to deliver
the request would violate ADR-034 and ADR-066 closure rules. The
honest outcome is therefore fail-closed: the exact baseline
comparison in step 10 fails, the mapping and all tokens are
retained, no result record is logged, and the isolated profile
halts distinctly. Acceptance requires IRR and ISR to remain zero;
a latched IRR is a retained failure for CI to distinguish, never a
cleanup success.

## Prediction and error model

Let `[lo, hi]` be the ADR-069 rate interval in counts per second at
the unchanged divider. For the independent window use `n` for the
observed decrease in LAPIC counts, `g` for the inner PM gap between
brackets, and `l` and `r` for the two bracket widths. Compute PM
deltas modulo the FADT-selected width. Require `n` at least two, a
positive final count, `14,320 <= g <= 357,954`, at most 131,072 PM
polls in the gap, and each bracket at most 5% of `g`. A stall,
reversal, expiry or exhausted poll budget rejects the run; no retry
hides such a failure.

With `H = 3,579,545` Hz, the integer-bin model of ADR-069 bounds the
PM elapsed ticks between the two count reads by

- `E_min = g - 1`
- `E_max = g + l + r + 1`

The predicted elapsed LAPIC counts, rounded outward with checked
`u64` arithmetic and one count of quantization at either end, are

- `pred_min = floor(lo * E_min / H) - 1`
- `pred_max = ceil(hi * E_max / H) + 1`

Require a positive `pred_min`, a predicted span of at most 15% of
`pred_min`, and `pred_min <= n <= pred_max`. The 15% cap keeps the
prediction from becoming vacuous when bracket uncertainty is at its
admitted maximum; the calibration interval itself remains capped at
3% by ADR-069.

This proves only that one later masked countdown window in the same
boot is consistent with the rate interval fitted from the two earlier
windows, under a common stable rate.

For expiry, derive the load for a nominal one-millisecond expiry
from the lower endpoint, requiring `100,000 <= N <= 10,000,000`:

- `N = floor(lo * 3,580 / H)`
- `pred_min_pm = ceil(H * N / hi) - 1`
- `pred_max_pm = floor(H * N / lo) + 1`

The expiry instant lies after the last positive count read and no
later than the first zero count read, so relative to the bracketed
load write the observed elapsed PM ticks are bounded by

- `elapsed_min_pm = delta(load_after, last_positive_before) - 1`
- `elapsed_max_pm = delta(load_before, first_zero_after) + 1`

with deltas modulo the FADT-selected width and one tick of integer
quantization at either end. Require each PM bracket at most 5% of
`pred_min_pm`, both interval spans at most 15% of `pred_min_pm`,
and the observed and predicted intervals to overlap. Early or late
expiry, a stall, a reversal, a reload after zero, any IRR or ISR
bit, and any baseline drift reject the run; no retry hides such a
failure.

Together the two images prove only that a later masked countdown
window and one masked expiry to zero in the same boot are consistent
with the fitted rate interval, that the count stayed at zero, and
that IRR/ISR remained idle through stop and LVTT restoration in this
QEMU profile. They cannot detect complete missed PM wraps, establish
oscillator accuracy, wall-clock deadlines, unmasked delivery,
delivery closure, EOI safety, or behaviour on real hardware, a
different hypervisor or a different divider. A long preemption can
invalidate a run.

## Acceptance and next gate

Require exact-commit CI with all 21 smoke profiles, the separate
APIC publication check and both the prediction and expiry replays
before accepting WP06-11. Host tests cover both PM widths,
wraparound, boundary rounding, timeout, reversal, expiry, bad load,
bad staging, restoration faults including a latched IRR bank, and
observed counts or expiry times outside the predicted intervals.

Before any unmasked delivery, satisfy ADR-034 and ADR-066 for vector
ownership, delivery closure, EOI and rollback. Retain resources when
a final delivery is ambiguous. Scheduler policy remains separate.
