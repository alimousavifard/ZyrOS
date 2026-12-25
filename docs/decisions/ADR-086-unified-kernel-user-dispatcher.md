# ADR-086 — Unified kernel+user dispatcher (NV-01a isolation, NV-01b production flip)

Status: NV-01a and NV-01b accepted in exact-commit CI (NV-01b: PR #22 conflicted with documentation standardization and was closed; PR #23 Runs #427/#428 failed metadata/whitespace gates, Run #429 `51761846321` passed all 34 profiles, squash-merged `5677a34`). WBS `ZYR.02.03` and `ZYR.03.03`. The Node v0 design assigns ADR-086 to NV-01 as a whole, so NV-01b extends this ADR rather than creating ADR-087 (reserved for NV-02). Version stays 0.0.80. Default ELF (NV-01b local release build): 548,264 B, sha256
`e69fd8d87e03cf7061642e1a19dc8bdf585e57df83cb8b863dd057ff1a0549ca`.

## Context

NV-01a accepted: PR #21; exact-commit CI Run #409 (51672441202, 4m1s) failed at the final unified replay because the checker rejected the designed `[RT-SKIP]` in the Buddy capacity logs (fixed); Runs #410/#411 failed on a `lapic-expiry` host flake (local evidence: 10/10 clean unloaded, 3/5 failures under CPU load with `held_tokens=3`, cfg isolation verified); Run #412 (51743834001, 4m24s, all 34 profiles) passed; squash-merged to `main` as `6914536`.

GATE-02b acceptance was bundled with this package: exact-commit
CI Run #407 (`51658720873`, 12m44s, all 33 profiles) passed;
PR #20 squash-merged to `main` as
`80df46298dbe71b866beb247e2b0d17daf3974f0` on 2026-12-24.
Embedded init (pid 1) runs in normal boot on its own cloned
root under the live tick after the worker phase, with
`terminal=clean` on clean exit. Acceptance is recorded in
STATUS, README, PROJECT_COMPLETION, WBS, ADR-085 and the
decisions index.

Production ran two sequential phases with two
dispatchers: schedpol kernel workers, then solo init. Node v0
needs one dispatcher owning one queue with both entity kinds.
NV-01a proved that mechanism in isolation, reusing the proven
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
- NV-01a proved the mechanism in isolation only; the
  production flip is NV-01b below.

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
ELF byte-identical to GATE-02b as recorded above. Exact-commit CI then accepted NV-01a as recorded in Context.

## NV-01b — production flip (candidate pending exact-commit CI)

Normal boot now runs one unified dispatcher instead of the two
sequential GATE-02 phases and their timer-gate swap. The four
schedpol kernel workers (ids 1-4, guarded stacks, full
compute/yield/sleep/heap-lock script) and embedded init (id 5,
pid 1, cloned root, GATE-02b proof script unchanged: getpid=1,
banner write length+checksum, compute with preemptions,
sleep(32), yield, `-EFAULT`/`-ENOSYS` probes, exit(0)) are
queued together in one FIFO queue (Q=4) before the single
arming and are concurrent from the first dispatch. One
permanent gate set (timer 0x40, spurious 0xFF, syscall 0x80),
one arm, one controlled stop: `terminal=clean` on init
exit(0) with all workers exited; an authorized init fault is
`terminal=kill` (kernel alive, no restart, workers complete);
a non-zero init exit is `terminal=fail`; the checker rejects
kill/fail. Tick classification is exactly once across
kernel_worker/user_quantum/user_preempt/idle with
dispatcher/IRQ ticks asserted 0, EOI exactly once before any
switch, CR3 loaded only on required root transitions, idle
entry, and at most one teardown restore (`cr3_setup_loads`
0 or 1; there is no initial setup load because boot already
runs on the production root). Sleep/wake is unified
(9 sleeps/wakes, requested 112 ticks, observed >= requested,
slack recorded never capped). Evidence stays count-based
with the 1024-tick watchdog and no late timing bound.

Records extend `[RT-`: `[RT-BASE]` (workers=4 users=1
entities=5), `[RT-APIC]`, `[RT-INIT-BASE]`, five `[RT-LOAD]`
(four workers + init, all before `[RT-LIVE]`, proving queue
composition at arming), one `[RT-LIVE]`, `[RT-INIT-WRITE]`,
`[RT-INIT-EXIT]`, eight `[RT-WAKE]`, one `[RT-RESULT]`
(20 records; `[RT-INIT-LIVE]` is gone and the checker rejects
it as stale). `scripts/check_runtime_gate.py` replays the
unified identities: classification sum, dispatch-end
identity, root-transition matrix with
`cr3_loads = trans_ku + trans_uk`, exact script totals
(yields 33, sleeps/wakes 9, resumes 4, exits 5, queue max 5),
exact Buddy delta 95, and init evidence. Isolated profiles
assert zero `[RT-` records except exactly one designed
`[RT-SKIP] class=buddy-capacity retained=1` in each of the
four Buddy capacity-fallback logs (the Run #409 lesson:
replay covers the capacity classes). Profile count stays
34; `unified-sched` remains as the isolated regression proof.

Accounting change: worker TCBs are static (unified design),
so production heap allocs/frees are 64/64 and heap-lock
acquisitions/releases 128/128, not the GATE-02a 72/72 and
144/144 that included heap-allocated capacity TCBs. Idle is
classified but not floored above zero: concurrent
workers+init do not force an all-blocked window by script
construction (unlike the NV-01a staggered sleeps);
`idle_dispatches <= idle_entries` still holds, and local
boots observed idle_ticks=32 (init's sleep after workers
finish) without that being claimed as a guarantee.
`deferred_preemptions` was 0 in every local boot and is not
claimed. No spawn, IPC, console, priority or networking;
those remain later Node v0 packages (NV-02 is ADR-087).

Local validation (QEMU 8.2.2): normal boot 12/12 PASS with
the runtime checker clean each time (ticks 246-274,
preemptions 52-59, init preemptions 23-30, dispatches
103-110, idle_ticks 32, deferred 0, Buddy delta 95).
Exact-commit CI with all 34 profiles is still required
before accepting NV-01b.
