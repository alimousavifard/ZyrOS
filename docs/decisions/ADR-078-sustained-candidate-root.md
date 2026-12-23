# ADR-078 — Sustained candidate-root operation in isolation

Status: CR3-01 accepted in exact-commit CI run 51450276350 (#391)
on 2026-12-24 for PR #13 head
`a4a2611c722c45a06341f3d2c8005f9ea9b137ea` (4m17s total, job
4m14s, all 29 smoke profiles); squash-merged to `main` as
`e6b42450ce47c90561d4088e788150081d3a8b81`. WBS `ZYR.03.03` (virtual memory and address-space
lifecycle). Production CR3 activation remains NO-GO; this package
does not change the production boot or set
`rollback_mechanism_verified`.

## Context

Candidate CR3 load plus resumable rollback was proven test-only in
ADR-027, active-table NX mutation in ADR-051, and the 21-blocker
readiness model reports exactly one blocker in normal boot:
`RollbackMechanismNotVerified`. The missing evidence is not loading
CR3 but living on the kernel's own root: sustained execution, fault
diagnosability on own tables, switch back, and candidate-frame
reclamation after the root was actually active.

KS-01b acceptance is bundled with this package: exact-commit CI run
51415155561 (#389) passed on 2026-12-23 for PR #12 head
`d4910e383609b3a42cf0efd28a0dd4f129ef2948` in 4m20s total (job
4m17s) with all 28 smoke profiles; squash-merged to `main` as
`87be57d27cd846851cafcd7b8e8531080eb0510a`.

## Decision

Separate `cr3-sustained` image (29th profile, feature
`qemu-cr3-sustained-test`, records `[CR3S-`):

1. In-boot 21-blocker audit; the mask must equal exactly
   `1 << 19` (`RollbackMechanismNotVerified`) before any switch.
   The replay checker recomputes the mask; a Go decision or any
   additional blocker fails classed and retained.
2. Switch CR3 to the detached candidate root (IF=0, audited flush
   policy). SMEP/SMAP are enabled in CR4 only when CPUID leaf 7
   advertises them, audited in the records, and CR4 is restored
   exactly after switching back. On the q35 default CPU neither is
   advertised, so the audited values are 0.
3. Deterministic workload under the candidate: serial record,
   HHDM readback of the candidate root entry (A/D bits masked),
   a 16-frame Buddy arena claim from a dedicated 32-frame
   profile-only Buddy zone, 64 heap blocks with pattern
   write/verify/free and double-free rejection, and 8 Buddy
   claim/return pairs. Heap live accounting returns to zero and
   the Buddy zone returns to exactly 32 free frames.
4. Exactly one controlled guard `#PF`: a deliberately unmapped
   guard address (proven unmapped in the candidate by translation
   before the switch) is read by an exact probe instruction. The
   dispatcher resumes only on exact vector 14, error code 0,
   CR2 equal to the guard address, saved RIP equal to the probe,
   CPL 0, and candidate CR3 still active. No transition rollback
   is armed in this profile; any mismatch is the non-returning
   diagnostic halt. The authorization is one-shot.
5. Switch back to the exact old CR3, verify PMM baseline and claim
   words, then return to the normal flow, which zero-fills and
   returns all candidate table frames. The reclaim record in this
   profile states `root_was_active_sustained=1
   returned_after_switch_back=1` instead of `root_never_active=1`;
   the replay checker joins it with the sustained records and
   requires returned == zeroed == capacity. This is the first
   candidate-frame reclamation evidence after activation, still
   profile-scoped.

Host model `src/cr3s.rs` owns the transition state machine
(Idle → Audited → CandidateActive → FaultRecovered → Returned →
Reclaimed, Retained terminal) with exactly-once accounting.

## Deviations and notes

- The Buddy zone is a dedicated profile-only zone over a
  128 KiB-aligned BSS buffer inside the kernel-image reservation
  (the committed Buddy runtime does not exist yet at the candidate
  audit point, and the candidate frames are PMM-owned). Arena
  access uses the kernel-image alias mapped identically in both
  roots; HHDM evidence is the separate root-entry readback.
- The guard address is a single unmapped page below the canonical
  lower-half boundary, not yet a per-stack guard; guard pages for
  thread stacks are CR3-02.
- Reclamation runs through the existing normal reclaim path after
  switch-back rather than inside the profile module; the checker
  joins the two records.

## Proves / does not prove

Proves, in the isolated q35 profile only: sustained kernel
operation on its own candidate root (serial, HHDM, heap, Buddy),
exact guard-fault authorization and resume under the candidate,
exact switch-back, and full candidate-frame reclamation after
activation, with the production NO-GO mask unchanged.

Does not prove: production activation, rollback as a production
mechanism, SMP/TLB shootdown, scheduler under the candidate root,
user mappings or ring-3 entry, PCID behavior, or real-hardware
behavior. The NO-GO exit still requires the readiness model to
reach Go in a normal boot with a production-path rollback
mechanism (CR3-GATE, after CR3-02/UM-01/UM-02).
