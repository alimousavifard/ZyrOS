# ADR-079 — Scheduler under candidate root with guard pages

Status: CR3-02 accepted in exact-commit CI run 51457931590 (#394)
on 2026-12-24 for PR #14 head
`0895faa2ad5aa187e120c3a25a5806afdfff041e` in 3m18s total (job
3m14s) with all 30 smoke profiles; squash-merged to `main` as
`cec416652112a7a1bc609056fec68c345429324e`. The first run #393
(51457123335) failed the host timer test on an incomplete
`Snapshot` initializer; fixed in `0895faa` before the green run.
Acceptance recorded with UM-01 (ADR-080). WBS `ZYR.03.03` (virtual memory and address-space
lifecycle) and `ZYR.02.02` (scheduler). Production CR3 activation
remains NO-GO; this package does not change the production boot or
set `rollback_mechanism_verified`.

## Context

CR3-01 (ADR-078) proved sustained operation on the candidate root
with a deterministic workload and one recovered guard fault, and
KS-01b (ADR-077) proved scheduler policy with the periodic LAPIC
tick, FIFO queue, yield/sleep/idle and KH-02 locks — but only under
the boot root, with worker stacks on the HHDM alias and no guard
pages. The missing evidence before user mode is the combination:
preemptive scheduling, interrupt delivery and EOI, heap locking and
stack switching all under the kernel's own candidate root, with
per-stack guard pages that fault exactly and a kill path that
retires the faulting thread without disturbing the accounting.

CR3-01 acceptance is bundled with this package: exact-commit CI run
51450276350 (#391) passed on 2026-12-24 for PR #13 head
`a4a2611c722c45a06341f3d2c8005f9ea9b137ea` in 4m17s total (job
4m14s) with all 29 smoke profiles; squash-merged to `main` as
`e6b42450ce47c90561d4088e788150081d3a8b81`.

## Decision

Separate `cr3-scheduler` image (30th profile, feature
`qemu-cr3-scheduler-test` implying `qemu-kernel-sched-policy-test`,
records `[CR3G-`):

1. The full KS-01b script runs unchanged (four script workers,
   quantum 4, 8 yields, two staggered sleeps, 16 locked heap
   blocks each, boot-as-idle, exact tick/switch identities), plus
   a fifth sacrificial victim worker queued at the FIFO tail. The
   victim allocates nothing, yields nothing and sleeps never, so
   heap, lock and sleep totals are exactly the KS-01b totals.
   Capacity workers 6–8 never run.
2. Worker stacks move to a candidate-only window
   (`0xffff_fe02_0000_0000`, 2 MiB-aligned, disjoint from the APIC
   window and HHDM, preflight-proven unmapped in both roots):
   20 KiB slots with a reserved non-present guard page below each
   16 KiB stack and one trailing guard — 20 stack pages and
   6 guards. Stack pages are supervisor RW/NX borrowed leaves in
   the candidate only; the boot root never maps the window. TCB
   bounds and saved RSP name window addresses; paint, canary and
   watermark access stays on the kernel-image alias, valid under
   both roots. The heap arena and TCBs likewise use the
   kernel-image alias under the candidate; the HHDM alias of the
   zone is never dereferenced under the candidate.
3. The local-APIC page is mirrored into the candidate at the same
   VA/physical page with exact-UC PAT, proven by a fresh complete
   active-root alias audit after publication (the existing
   detached MMIO mapping API is reused; no new builder entry).
   `apic_aliases` counts active plus candidate aliases.
4. Sequence: prepare under the boot root (Buddy zone, arena, TCBs,
   painted stacks), extend the detached candidate (APIC alias,
   stack pages, guard reservations), re-audit (21-blocker mask
   exactly `1 << 19`, CR3 identity, stack/guard/APIC leaves,
   kernel-alias samples for zone/arena/IDT/stack/text, lock depth
   zero, IF=0), print `[CR3G-BASE]`, enable SMEP/SMAP only if
   advertised, switch to the candidate with IF=0 and the timer
   masked, verify CR3/IF and masked LVTT readback through the
   candidate APIC alias, then arm the periodic timer under the
   candidate through the existing callback (`[CR3G-LOAD]`). Both
   CR3 switches have the timer masked; the LVTT is never switched
   unmasked.
5. Guard kill: on its first dispatch the victim asserts lock
   depth zero and touches its guard page through the exact probe
   instruction. The dispatcher kills it only on exact conjunctive
   authorization — vector 14, error 0, CR2 == guard base == probe
   argument, RIP == probe instruction, CPL 0, candidate CR3
   observed active, scheduler current == victim in Running state,
   lock depth zero, not in IRQ, tick ownership Armed, exception
   frame inside the victim window stack, one-shot authorization
   consumed once. Any mismatch is the retained diagnostic halt:
   no resume, no kill, no EOI. On an exact match the victim moves
   Running → Killed (`SchedState::Killed = 7`), `[CR3G-KILL]` is
   printed, and control switches to boot abandoning the exception
   frame; the victim is never resumed and is reaped from Killed.
   A tick latched in IRR during the kill is counted normally; the
   fault path never EOIs. This is a deliberate guard touch, not a
   true stack-overflow descent; the #DF path is not claimed.
6. Closure under the candidate: controlled timer stop, exact
   accounting (switch identity includes the kill; victim runs ==
   victim preemptions + 1; queue maximum 4; first runs 5; exits 4;
   kills 1), teardown (reap including the killed victim, free
   TCBs under lock, watermark/canary for script workers and victim
   separately, return stacks and arena, heap-zero and Buddy
   equality), then switch back with IF=0 and the timer masked,
   restore CR4 exactly, remove every candidate addition under the
   boot root, and require mapping/guard/used-table-frame counts
   restored exactly (empty ancestor tables prune back, so
   `used_final == used_before` deterministically). The transaction
   then unmaps the active APIC alias and the orchestrator reclaims
   all candidate frames; the reclaim record states
   `root_was_active_sched=1 returned_after_switch_back=1
   additions_removed=1` and the replay checker joins
   returned == zeroed == capacity and reclaim used == `used_final`.

The candidate context reaches the engine through a one-shot static
cell installed by the orchestrator immediately before the APIC
transaction and cleared and verified immediately after; it carries
erased pointers to the candidate table and active-root inspector,
the old/candidate CR3 values, the blocker mask and the HHDM
offset. Host models: `src/cr3sched.rs` owns the transition state
machine (Idle → Audited → Mapped → Active → Armed → Killed →
Closed → Returned → Unmapped → Reclaimed, Retained terminal) and
`schedpol.rs` gains the kill transition with host tests. The
replay checker recomputes the mask, additions, identities, kill
CR2 and reclaim join; `[CR3G-` contamination is checked both ways
against `[SCHEDPOL-` and `[CR3S-`.

## Deviations and notes

- No new page-table builder API: the APIC mirror reuses
  `map_mmio_4k` with a fresh alias audit, so `paging_build.rs` is
  untouched.
- `[CR3G-BASE]` and `[CR3G-LOAD]` are printed by the engine in run
  order (before the switch and after arming); the transaction
  report prints only `[CR3G-RESULT]`, carrying the load/prediction
  fields. KS-01b records are unchanged.
- Stack Buddy claims are returned to the profile zone under the
  candidate while their window leaves still exist; the leaves are
  never dereferenced after teardown and are removed after
  switch-back, before candidate reclaim.
- The re-audit samples kernel-alias translations (zone, arena,
  IDT, current stack, engine/worker/victim text) rather than
  walking every critical mapping again; the 21-blocker readiness
  audit already covers the critical set.

## Proves / does not prove

Proves, in the isolated q35 profile only: the full scheduler
policy script — preemption, quantum, yield, sleep/wake, idle,
locked heap — running under the candidate root with candidate-only
guarded stacks, timer delivery and EOI through the candidate APIC
alias, exactly one authorized guard kill with exact accounting,
teardown under the candidate, exact switch-back, candidate
additions removed with counts restored, and full candidate-frame
reclamation, with the production NO-GO mask unchanged.

Does not prove: production activation or rollback as a production
mechanism, true stack-overflow #DF handling, killing a thread that
holds the heap lock or owns heap blocks, boot/IST1 stack guards,
thread creation/reaping while the timer is armed, SMP/TLB
shootdown, PCID behavior, user mappings or ring-3 entry, or
real-hardware behavior. The NO-GO exit still requires CR3-GATE
after UM-01/UM-02.
