# ADR-085 — Embedded init process in normal boot

Status: GATE-02b accepted in exact-commit CI Run #407
(`51658720873`, 12m44s, all 33 profiles); PR #20 squash-merged
to `main` as `80df46298dbe71b866beb247e2b0d17daf3974f0` on
2026-12-24. WBS `ZYR.03.03` and `ZYR.02.03`. This is the
second half of the approved GATE-02 split and the first ring-3
code in the normal production boot. The default ELF changes intentionally:
548,224 B, sha256 `356fef87d126f152a2de138b8fde0e9dd87bdd65a75350598ad268b75007dc5b` (local release build; was
521,984 B after GATE-02a).

## Context

GATE-02a acceptance is bundled with this package: PR #19
(branch `gate02a-production-runtime`) pushed 30 non-workflow
files as `2eb66bd`, `ci.yml` applied manually as `aac2044`
(exact match verified); exact-commit CI Run #405
(`51652696895`, 5m2s total, job 4m58s, all 33 profiles)
passed on `aac2044`; PR #19 squash-merged to `main` as
`c76f0364be69a8be1dbfc4744b7ab5cb305537fa` on 2026-12-24.
Live periodic tick and the schedpol scheduler with kernel
workers run in normal boot; controlled stop `terminal=clean`;
count-based evidence; profile count 33.

UM-02a/02b proved processes, syscall ABI v0.1, timer
preemption and sleep in isolation. GATE-02b proves exactly
one process — embedded init, pid 1 — under the production
root and live tick. No second process, no spawning: fork/exec
is Node v0 contract work (Issue #3).

## Decision

Normal profile only, after the GATE-02a worker phase has
completed and its tick controlled-stopped (sequential phases
in one boot; the APIC window, arena and worker stacks stay
retained):

1. **Init frames.** Claim 10 Buddy frames (root, PDPT, PD,
   PT, code, data, 4 stack pages), zeroed and retained.
   Exact Buddy delta for the whole runtime becomes 95 frames
   (64 arena + 16 worker stacks + 5 table + 10 init).
2. **Cloned root.** Kernel half (PML4[256..512]) copied
   byte-exact from the production root (accessed bit masked
   on readback), so the APIC and guarded-stack windows are
   inherited through shared kernel tables. User window is
   the UM-02 layout at `0x400000`: code RX, data RW/NX,
   guard marker, 16 KiB stack RW/NX; exactly 6 user leaves,
   audited by HHDM walk; kernel samples (IDT/GDT/TSS, entry
   stack, blob, APIC window) supervisor-only under the clone.
3. **Permanent ring-3 surface.** User descriptors appended
   after the TSS, dedicated 16 KiB rsp0 entry stack, DPL3
   `int 0x80` syscall gate — all permanent, no `remove_*`
   half runs in production. Timer gates swap schedpol ->
   user-preempt with IF clear and the tick stopped/masked,
   then stage/load/unmask exactly as the worker arm.
4. **Init script (proves the ABI in production, nothing
   more).** Embedded position-independent blob
   (`zyros_init_blob_*`): `getpid` must return 1; `write`
   the 11-byte banner `ZYROS-INIT\n` (evidence is len + FNV
   checksum via bounded copyin, cap 256, never deref user
   VA); 24M-iteration compute with register canary and
   data-magic verification across preemptions; `sleep(32)`
   and verify wake; `yield`; one `-EFAULT` bad-pointer
   write and one `-ENOSYS` unknown syscall, both must
   return and continue; `exit(0)`.
5. **Solo preemption.** Init is the only process, so quantum
   expiry preempts to the dispatcher instead of counting a
   solo tick: frame saved bit-exact, CR3 reloaded on the
   next dispatch, dispatcher slice IF-clear and bounded so
   no tick lands in kernel code (`init_kernel_ticks=0`
   asserted). Floor is 4 preemptions; sleep wakes through
   boot idle `sti; hlt` with wake-before-decision.
6. **Terminal semantics.** Clean `exit(0)` records
   `[RT-INIT-EXIT] terminal=clean`, controlled tick stop,
   production CR3 restored, final audit, alive marker, safe
   halt; everything retained. An authorized CPL3 fault
   kills pid 1 (`[RT-INIT-KILL]`, `resumed=0`,
   `terminal=kill`), the kernel stays alive, no restart in
   v0; non-zero exit is `terminal=fail`. Kill/fail still
   record `[RT-RESULT]` and return to the one terminal
   path, but the checker rejects them: the v0 script must
   exit clean. Unauthorized events and kernel faults are
   classed `[RT-FAIL]` retained halts. No rollback, ever.

Records: `[RT-INIT-BASE]`, `[RT-INIT-LIVE]`,
`[RT-INIT-WRITE]`, `[RT-INIT-EXIT]` (or `[RT-INIT-KILL]`),
init fields in `[RT-RESULT]`; debugcon
`ZYROS_RUNTIME_INIT_BASE` / `ZYROS_RUNTIME_INIT_LIVE`.
Checker `check_runtime_gate.py` replays order, root joins
(init root != production root, RESULT root == INIT-BASE
root), banner checksum, tick/EOI/ISR identities,
classification sum, preemption floor, sleep >= 32, exact
syscall script counts and Buddy delta 95; isolated profiles
carry zero `[RT-` records, capacity-fallback exactly one
`[RT-SKIP]`. Host model `src/runtime.rs` gains the
WorkersDone -> InitLive phase, separate 1024-tick init
watchdog, and init evidence audit. Profile count stays 33.

## Deviations and honest limits

- Sequential worker-then-init phases, not concurrent
  unified scheduling: GATE-02b proves production ring 3
  under the live tick; merging the schedpol and process
  dispatchers is future Node v0 work, not claimed here.
- Solo quantum expiry preempts to the dispatcher (above)
  rather than counting `user_solo` ticks; `init_solo_ticks`
  is therefore 0 by construction and asserted so.
- `deferred_preemptions` remains 0 in observed boots
  (GATE-02a/KS-01b honesty carries over; not claimed).
- SMEP/SMAP advertised=0 on q35 default CPU: audited no-op,
  no new claim. PCID deferred, full flush per CR3 switch.
  Single BSP, IOAPIC masked, no external IRQ routing, no
  GlobalAlloc, no ELF loader (embedded blob only), no
  restart/supervision policy.

## Consequences

After acceptance, normal boot runs kernel workers and then
init pid 1 on its own root under live interrupts every boot,
and the defined terminal state is the v0 stop condition a
future Node v0 replaces with service supervision.
