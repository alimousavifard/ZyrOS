# ADR-071 — Audit delivery registers and gate lifetime before live delivery

## Scope

WP06-11 was accepted for its masked scope: PR #5, head
`f1599cd9392c50d7e56c68e4a346060ecbcfe83f`, exact-commit CI run
`51276198068` succeeded on 2026-12-23 with the
`Build kernel and boot-test in QEMU` job completing in 3m37s and
all 21 smoke profiles passing, including masked prediction and
real masked expiry. It was squash-merged to `main` as
`95c4b27ea9ccfadf83ad37b2660a8a8f0dc42ae7`.

WP06-12 is the preparatory half of the split toward live delivery.
A separate single-BSP q35 `lapic-delivery-prep` image repeats the
WP06-10 calibration unchanged, then audits the delivery-relevant
registers no earlier profile observed, installs and removes the
timer and spurious IDT gates inside the APIC transaction lifetime,
and proves the whole register set unchanged afterwards. Production
boot, the divider and interrupt state do not change. No SVR write,
unmask, STI, EOI, CR3 transition, heap, scheduler policy or extra
frame is introduced. Live delivery is WP06-13.

## Why measure before delivering

Masked counting never needed the SVR software-enable and spurious
vector state, the task priority register, or the non-timer LVT
entries (thermal, performance, LINT0, LINT1, error). Delivery
needs all of them: firmware or Limine may have left an entry
unmasked, and the first STI would then be able to deliver a vector
nobody audited. Combining baseline discovery with the first STI
and the first EOI would make a CI failure indistinguishable
between a surprising firmware baseline and a delivery bug. This
package therefore records exact values instead of requiring
guessed ones, so WP06-13 can require the recorded baseline
exactly, following the project's one-unknown-per-package method.

## Order and ownership

1. Require the ADR-067 idle state, validated version, IF clear,
   exact masked LVTT, idle ISR and IRR, zero counts and a known
   divider. The three held frames and audited UC mapping carry
   the proof.
2. Run the ADR-069 calibration unchanged: load `0x7fffffff`,
   bracket three current-count reads with PM reads over two
   four-millisecond gaps, write zero on every normal control-flow
   path after the load, and compare all 12 timer/IRR words and
   eight ISR banks with the baseline before using the rate
   interval. A failed calibration audits nothing and touches no
   gate.
3. Read SVR (0xF0), TPR (0x80) and the LVT thermal, performance,
   LINT0, LINT1 and error entries (0x330–0x370) once each. Reject
   architecturally reserved bits: SVR outside vector, software
   enable, focus-checking disable and EOI broadcast suppression;
   TPR outside the low priority byte; an LVT entry outside vector,
   delivery mode, delivery status and mask, with polarity, remote
   IRR and trigger mode additionally defined for the LINT entries.
   An unmasked non-timer LVT entry is recorded and counted, not
   rejected, unless its vector is below the external range and
   could never be delivered. LVTT must remain exactly `0x10000`
   and IRR/ISR idle.
4. Install DPL0 interrupt gates for vectors 0x40 and 0xFF with
   IST 0, after verifying both IDT slots vacant, the IDTR base and
   limit exact, a ring-zero code selector, and IF clear. Read
   both gates back exactly, then restore both slots to vacant and
   verify, on every path including a readback mismatch. The gate
   targets are fail-closed stubs that halt if ever entered; with
   LVTT masked and IF clear no delivery can occur, and entry
   would itself be the retained failure. This proves gate
   install and restoration inside the APIC transaction lifetime,
   which the software-INT probes (WP06-01/02) ran outside.
5. Re-read the audited set, all 12 timer/IRR words and all eight
   ISR banks and require exact equality with the baseline before
   calculating or logging any result. On any failure retain the
   mapping and all tokens. On success prove the accessed and
   dirty leaf, unmap, scrub and release as in ADR-067.
6. Require the three calibration samples, the rate record, one
   preparation baseline record and one preparation result, in
   that order, before unmap. Replay the calibration and recompute
   the audit decode, reserved-bit checks and unmasked count on
   the host. Preparation records are contamination in every
   other profile.

The preparation phases therefore perform only the two calibration
initial-count writes. No LVTT, divider, EOI, SVR or IOAPIC write
is authorized by this profile.

## Ownership model

The host model gains the delivery ownership state machine for
WP06-13: `Idle → Armed → InService → Acked → Closed`, with
`Retained` reachable from every state on ambiguity. Exactly one
timer entry (vector 0x40) and exactly one EOI are legal, in that
order; a duplicate entry, an entry outside the armed window, an
EOI without entry, a second EOI and closure before acknowledgement
all retain ownership without a tick or an EOI. A spurious entry
(vector 0xFF) is counted and never acknowledged, and any spurious
entry blocks closure. Closure requires the resolved single
request — one tick, one EOI, zero spurious — per ADR-066. The
model is exercised on the host only in this package; no guest EOI
write exists yet.

## What this proves and does not prove

With exact-commit CI, this proves only, in the isolated
single-BSP q35 image: the recorded SVR, TPR and non-timer LVT
baseline values and unmasked count; that both IDT gates install,
read back and restore to vacant inside the transaction lifetime
with IF clear; that the audited registers, timer/IRR words and
ISR banks are unchanged afterwards; and that the ownership model
rejects every illegal transition on the host.

It does not prove unmasked delivery, delivery closure, EOI
safety, spurious behaviour, or anything about real hardware, a
different hypervisor, periodic mode, other vectors, IOAPIC
routes, SMP, scheduler readiness, production-boot interrupt
enablement, CR3 safety or wall-clock deadlines. The recorded
baseline is a q35-plus-Limine observation, not an architectural
guarantee.

## Acceptance and next gate

Require exact-commit CI with all 22 smoke profiles, the separate
APIC publication check and the delivery-prep replay before
accepting WP06-12. Host tests cover reserved bits in every
audited register, undeliverable unmasked vectors, recorded
unmasked entries, gate failure, drift in every restored word,
record mutation and control isolation, and every illegal
ownership transition.

WP06-13 may then attempt one unmasked one-shot delivery with a
real EOI in its own isolated image, requiring the baseline
recorded here exactly, satisfying ADR-034 and ADR-066 for vector
ownership, delivery closure, EOI and rollback. Retain resources
when a final delivery is ambiguous. Scheduler policy remains
separate.
