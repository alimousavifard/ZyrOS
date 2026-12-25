# ADR-086 — Unified kernel+user dispatcher in isolation

Status: NV-01a candidate, pending exact-commit CI with all 34
smoke profiles. WBS `ZYR.02.03` and `ZYR.03.03`. This is the
first Node v0 mechanism package: one run queue dispatching
kernel workers and user processes together, proven in a new
isolated profile `unified-sched` (34th) before any production
flip (NV-01b). The normal boot is unchanged: the default ELF
is byte-identical to GATE-02b (548,224 B, sha256
`356fef87d126f152a2de138b8fde0e9dd87bdd65a75350598ad268b75007dc5b`,
local release build). Version stays 0.0.80.

## Context

GATE-02b acceptance is bundled with this package: exact-commit
CI Run #407 (`51658720873`, 12m44s, all 33 profiles) passed;
PR #20 squash-merged to `main` as
`80df46298dbe71b866beb247e2b0d17daf3974f0` on 2026-12-24.
Embedded init (pid 1) runs in normal boot on its own cloned
root under the live tick after the worker phase, with
`terminal=clean` on clean exit. Acceptance is recorded in
STATUS, README, PROJECT_COMPLETION, WBS, ADR-085 and the
decisions index.

Production still runs two sequential phases with two
dispatchers: schedpol kernel workers, then solo init. Node v0
needs one dispatcher owning one queue with both entity kinds.
NV-01a proves that mechanism in isolation, reusing the proven
engines: schedpol (KS-01b) worker script/heap/lock, user
preemption (UM-02b) entry/syscall/tick machinery, CR3-02
guarded worker stacks under a candidate root, and the
GATE-02 runtime record discipline. No spawn, no IPC, no
priority, no production boot change.

## Decision

Isolated profile `unified-sched`
(feature `qemu-unified-sched-test`, which implies the
schedpol and user-preempt features for shared infrastructure;
their probe engines are gated out under it):

1. **One queue, four entities, boot idle.** A single FIFO run
   queue holds 2 kernel workers (ids 1-2, guarded 16 KiB
   stacks in the CR3-02 window, schedpol subset:
   compute/yield/sleep/heap-lock) and 2 user processes
   (ids 3-4, pids 1-2, each on its own cloned root, compute
   canary/sleep/yield, exit 42/7). The boot context is the
   dispatcher and the idle entity (`sti;hlt;cli` on the
   kernel root). Quantum Q=4; tick cap 1024 is a watchdog;
   evidence is count-based with no late timing bound.
2. **Script.** Every entity first sleeps a staggered interval
   (32/64/96/128 ticks; users getpid+yield first), so all
   four block and boot idle is forced. Workers then compute
   6,000,000 work units over 8 rounds with 8 heap blocks
   (free-lag 4) under the KH-02 IRQ lock, spin until 4 own
   preemptions, yield 4 times, sleep again (24/32), and exit
   with a checked result. Users compute 24,000,000 iterations
   with a magic/register canary, yield, and exit 42/7.
   Totals are exact: yields 12, sleeps/wakes 6, sleep
   requested 376 ticks, getpid 2, user syscalls 10, exits 4.
3. **Tick classification exactly once.** Every tick is
   classified as exactly one of `kernel_worker`,
   `user_quantum`, `user_preempt`, or `idle`;
   `dispatcher_ticks` and `irq_ticks` are asserted 0. EOI is
   issued exactly once per tick before any switch
   (`ticks = hardware_eoi = isr_evidence`, spurious 0). The
   handler authorizes the interrupted context (ring, root,
   stack window) before classifying.
4. **Root discipline.** The kernel root is the candidate root
   extended with the exact-UC APIC alias and the guarded
   worker-stack window (mappings +9, guards +3); it carries
   zero user leaves before, during and after. Both user roots
   are clones of that extended kernel half plus their own
   user branch (6 user leaves, guard, 16 KiB stack; 10 frames
   each, 20 claimed/returned). CR3 is loaded only on required
   root-class transitions between consecutive dispatches,
   idle entry, and setup/teardown (setup loads exactly 2).
   The checker recomputes the 3x3 root-transition matrix,
   dispatch CR3 loads as its off-diagonal sum, and the total.
5. **Dispatch identity.** Every dispatch ends exactly once —
   preemption, yield, sleep switch, getpid resume, or exit —
   so `dispatches = preemptions + yields + sleep_switches +
   resumes + exits` and `switches = 2 * dispatches`, all
   recomputed by the checker.
6. **Host model.** `src/unified.rs` is a pure unified-table
   state machine for both entity kinds: FIFO queue, quantum,
   sleep/wake, idle, tick classification, root transitions,
   illegal transitions rejected without state change. It runs
   as a standalone `MODEL=` CI step (8 host tests) and is the
   same table the guest engine drives.
7. **Records and isolation.** `[USCHED-BASE]`, four
   `[USCHED-LOAD]`, one `[USCHED-RESULT]` (6 records;
   `[USCHED-FAIL]` on retained failure), replayed by
   `scripts/check_unified_sched.py`. Contamination is checked
   both ways against `[RT-`, `[SCHEDPOL-` and `[UPRE-`
   records, and the profile is registered in the APIC
   publication checker.

## Deviations and honest limits

- Quantum expiry always preempts to the boot dispatcher, even
  when the expiring entity is alone in the queue; the
  dispatcher may immediately redispatch it. This differs from
  the schedpol solo-tick and UM-02b solo rules and is
  deliberate: one uniform dispatch end.
- `deferred_preemptions` was 0 in every local boot. The
  unlock-check path exists in the model and engine, but no
  guest-observed deferred preemption is claimed; the debt
  carries to NV-01b.
- Guarded worker stacks are audited (guards non-present in
  the kernel root and both clones) but no guard-victim kill
  runs in NV-01a: the scope is exactly two workers, and the
  kill was already proven in CR3-02.
- Users issue no write syscall, so there is no
  `[USCHED-WRITE]` record; write evidence stays with
  UM-02a/02b and GATE-02b.
- Timer arm/close callback failure is a retained halt
  (`[USCHED-FAIL]`) rather than an abort snapshot return;
  the checker requires FAIL absent on a clean run.
- This proves the mechanism in isolation only. Production
  still runs the two GATE-02 phases; the unified dispatcher
  reaches normal boot in NV-01b, not here.

## Consequences

- Profile count 33 -> 34 (`unified-sched`); CI gains a
  standalone unified-model host step, the isolated build/QEMU
  steps, `--require-unified-sched` in the APIC replay, and a
  unified replay step.
- NV-01b can flip production to one dispatcher with the
  mechanism already proven; spawn/IPC remain later Node v0
  packages.

## Validation (local, before CI)

QEMU 8.2.2, 12/12 `unified-sched` boots PASS with the
checker clean each time: ticks 301-337, preemptions 64-74
(per entity worker1 7, worker2 7-8, user1 23-29, user2
27-31, min 7), dispatches 88-98, switches 176-196,
kernel_worker_ticks 58-64, user_quantum_ticks 155-182,
user_preempt_ticks 50-59, idle_ticks 31-38, CR3 loads 44-56
plus 1 idle and 2 setup (total 47-59), sleep observed
exactly 376 with slack 0, exits 42/7, Buddy free 32 -> 32
with 0 allocated after, heap allocs/frees 16/16 live 0,
lock acquisitions/releases 32/32, frames claimed/returned
20/20, mappings/guards/used restored exact,
`deferred_preemptions=0`, entry watermark 640, worker
watermark 1024-1136, worker headroom 15248-15360.
Controls PASS with zero `[USCHED-` contamination: normal
boot (RT records present, ticks 151, buddy delta 95),
`user-preempt` (ticks 282), `kernel-sched-policy`
(ticks 198), `cr3-scheduler` (ticks 155). All 13 `MODEL=`
host steps pass standalone (unified model 8 tests; timer
lifecycle 135 including the unified probe mocks). Default
ELF byte-identical to GATE-02b as recorded above. Exact-
commit CI with all 34 profiles is still required before
accepting NV-01a.
