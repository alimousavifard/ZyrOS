# ADR-083 — Production CR3 activation after verified rollback

Status: GATE-01 accepted. Exact-commit CI Run #403
(`51638438635`, 3m55s total, job 3m52s, all 33 profiles) passed
on `6e6f5c8` on 2026-12-24 after Run #402 (`51543666781`,
1m54s) failed before any QEMU boot on a stale
`docs/resource-workspaces.json` bootstrap-stack size (65536 vs
81920; fix `6e6f5c8`); PR #18 squash-merged to `main` as
`efa5f473baa408d210a3be7c24438c611602e7c1`. WBS `ZYR.03.03`
(virtual memory and address-space lifecycle) and `ZYR.02.03`.
This was the first package that changed the normal production
boot's active root. The default ELF changes
intentionally: 487,904 B, sha256
`c8749aaa087cd1143914e81bacddfd170a491bfd32e16b6eccde5382a20a1f34`
(local release build; was 480,304 B before GATE-01).

## Context

Production CR3 activation was NO-GO from the first candidate-root
work through UM-02b: the readiness audit passed 20 of 21 checks
with exactly one blocker (blocker 19, mask 524288),
`rollback_mechanism_verified`, and every CR3 switch was a
test-only probe or an isolated profile (CR3-01/02, UM-01,
UM-02a/b) that restored the old root before returning. The
isolated evidence proved sustained candidate-root operation,
scheduling and ring-3 processes under candidate roots, and
rollback — but never committed the production boot to the
candidate.

UM-02b acceptance is bundled with this package: exact-commit CI
run 51523387283 (#400) passed on 2026-12-24 for PR #17 head
`645ef32d85efbe821c3bd854b0fc28c32f895e95` in 5m5s total (job
5m1s) with all 33 smoke profiles; squash-merged to `main` as
`1b533acceb4e6fde56f02d5b47def0c2ea476363`.

GATE-01 closes the gate in the normal boot itself, on every
boot, rather than trusting a stored flag: the rollback mechanism
is re-verified with the production mechanism immediately before
the commit it authorizes.

The bootstrap stack grows from 64 KiB to 80 KiB in this package:
the gate and retention code pushed the deepest profile
(`cr3-scheduler`) to 32,664 B headroom, below the 32 KiB gate;
with 80 KiB its observed headroom is 49,016 B. The 32 KiB
headroom gate itself is unchanged.

## Decision

In the normal boot path (no new profile; the profile count
stays 33), after the existing readiness audit reports the exact
pre-gate NO-GO (21 checks, only blocker 19, mask 524288) with
IF=0:

1. **Production rollback probe, every boot.** Arm the transition
   rollback with the active old CR3, switch to the audited
   candidate root, raise a controlled `#UD`, and require the
   dispatcher to restore and verify the exact old root and
   resume. Only a recovered probe with the observed CR3 back at
   the old value and interrupts still disabled sets
   `rollback_mechanism_verified`. Any pre-commit failure is a
   classed `[GATE-FAIL]` retained halt on the old root.
2. **Go re-evaluation.** Readiness is re-evaluated with the
   verified-rollback evidence and must return decision Go with
   blocker mask 0 and all 21 checks passed; anything else halts
   retained before commit.
3. **Permanent commit.** Load the candidate CR3 sustained and
   verify the observed CR3 equals it with IF still 0. The
   candidate root is then the production root for the rest of
   the boot. There is no post-commit rollback: a commit-verify
   failure is a diagnostic retained halt, not a return to the
   old root. The old root is retained (never reclaimed or
   reused), so no frame backing either root can be recycled
   under a live translation.
4. **Retained live table frames.** Only the candidate's live
   page-table frames are retained: `used=9` of `capacity=512`.
   The 503 unused pool frames are returned through the normal
   path. This deviates from the earlier design sketch, which
   retained the whole capacity (`retained=capacity`); retaining
   only live frames is the implemented and documented behaviour,
   and the retained set is audited frame-by-frame against the
   used count before the probe.
5. **Allocator exclusion.** Retained live table frames are
   excluded from every later allocator before it can allocate:
   Buddy via reserve-exact exclusion of each retained frame
   address, and the capacity-fallback PMM via its excluded-
   address set. A frame backing the active root is therefore
   never issued by Buddy or by the fallback PMM.

## Consequences

The production boot runs on the candidate root
permanently, with rollback re-verified on that same boot before
commit, IF=0 throughout the gate, the old root retained, and
the 9 live table frames excluded from Buddy and fallback-PMM
allocation. This does not prove: post-commit rollback (none
exists by design), SMP or TLB shootdown, production user-mode
isolation (UM-01/02 remain isolated-profile evidence), demand
paging, or activation on non-q35 hardware. Failure before
commit remains fail-closed on the old root; failure after
commit halts rather than rolling back.

## Validation

Host gate model (`src/gate.rs`, standalone `rustc --test -D
warnings` like every host-model CI step) covering the
pre-gate-mask, probe, Go and commit state transitions and
rejection of out-of-order or non-zero-mask evaluation; the
`[GATE-BASE]`/`[GATE-ROLLBACK]`/`[GATE-GO]`/`[GATE-ACTIVE]`
records on every normal boot; and exact-commit CI with all 33
smoke profiles as the acceptance gate, passed in Run #403
above.
