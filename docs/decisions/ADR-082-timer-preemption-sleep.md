# ADR-082 — Timer preemption and sleep for processes

Status: Accepted for the UM-02b scope. Exact-commit CI run
51523387283 (#400) passed on 2026-12-24 for PR #17 head
`645ef32d85efbe821c3bd854b0fc28c32f895e95` in 5m5s total (job
5m1s) with all 33 smoke profiles; squash-merged to `main` as
`1b533acceb4e6fde56f02d5b47def0c2ea476363`. WBS `ZYR.02.03`
(process, address-space and syscall architecture). This package
did not change the production boot or set
`rollback_mechanism_verified`; production CR3 activation is the
separate GATE-01 candidate (ADR-083), pending CI.

## Context

UM-02a (ADR-081) proved the process abstraction and syscall ABI v0
cooperatively: three processes in separate roots sharing the kernel
half, dispatched with IF=0 and a CR3 switch per dispatch, resuming
after syscalls. It did not prove that user code can be interrupted:
a blob that never yields would hang to the CI timeout, and `sleep`
was deferred because it needs the tick.

UM-02a acceptance is bundled with this package: exact-commit CI run
51517096910 (#398) passed on 2026-12-24 for PR #16 head
`d6b09388978236c8a7667552f0043c50470e5c14` in 4m30s total (job
4m27s) with all 32 smoke profiles; squash-merged to `main` as
`d3d14e94e3f343b5693a00e4c02aed4f3177cd29`.

UM-02b adds preemptive user scheduling reusing the UM-02a PCB, roots
and ABI unchanged, plus one append-only syscall. It is the user-mode
analogue of KS-01a/KS-01b (ADR-076/077) and CR3-02 (ADR-079): the
same calibrated one-millisecond periodic LAPIC tick, the same
count-based, stall-immune timing acceptance, and the same exact
baseline restoration at closure.

## Decision

Separate `user-preempt` image (33rd profile, feature
`qemu-user-preempt-test` implying `qemu-lapic-isr-test`; records
`[UPRE-`):

1. The three UM-02a processes run with IF=1 in ring 3 (user RFLAGS
   `0x202`) under the periodic timer (vector `0x40`, DPL0 interrupt
   gate, one-millisecond calibrated count, quantum 4 ticks reset on
   dispatch). The dispatcher picks the next Ready process in pid
   order after the last dispatched pid — the UM-02a rotation, no
   policy claim. Every tick is classified exactly once, after
   exactly one EOI and before any CR3 switch: user quantum, user
   preempt (quantum expired with another process Ready; the frame
   is saved bit-exact in the PCB and the dispatcher runs), user
   solo (quantum expired with nobody else Ready), idle, or kernel.
   Kernel code is never preempted: a CPL0 non-idle tick only counts
   and `kernel_ticks=0` is asserted at RESULT. Tick authorization
   is conjunctive against the running PCB, as for syscalls and
   faults; an unauthorized tick is a classed `[UPRE-FAIL]` with
   retained halt.
2. `sleep` is appended to the ABI as number 4 (ABI v0.1;
   ADR-081 numbers are never reused or renumbered):
   `sleep(rdi = ticks)` blocks the caller until the tick count has
   elapsed and returns 0 on wake. Durations outside `1..=4096`
   return `-EINVAL`, are counted, and the process continues.
   Sleepers are woken in pid order, exactly once, before the tick
   classification decision, so a process never sleeps past a tick
   that could have woken it. Observed sleep is at least the
   requested duration; the slack is recorded, not bounded above.
3. The script is compute, sleep, then the UM-02a terminal phases:
   A and B each compute 24M iterations and C 6M (register canary
   and data-page magic verified per chunk, so a corrupted resume
   is caught), then sleep 32, 64 and 96 ticks respectively
   (requested total 192). A then writes its checksummed record,
   proves the `-EFAULT` write, `-ENOSYS` and `sleep(0)` `-EINVAL`
   error returns, and exits 42; B probes the A-only VA and C writes
   its code page, and both are killed by exactly authorized `#PF`s
   under the live timer, never resumed. Kill order between B and C
   is timing-dependent and is not asserted; each kill is validated
   against its own pid's expected fault. A and B must each be
   preempted at least 4 times (`PREEMPT_MIN`, a floor, not an
   exact count — preemption totals are timing-dependent and are
   checked by identity, not by value).
4. When no process is Ready but sleepers remain, the dispatcher
   idles: `sti; hlt; cli` on the current root (the kernel half and
   the APIC alias are shared by every root), the tick handler runs
   IF-clear and returns to the idle loop, and the next dispatch
   after an idle window is counted. At least one idle tick, idle
   entry and idle dispatch are required evidence.
5. The candidate is extended exactly as UM-02a plus the published
   APIC alias mirrored in before the B/C roots are cloned, so every
   root inherits it through the byte-exact kernel half and the
   timer handler can EOI under any process root: mappings grow by
   exactly 8 (seven user leaves plus the alias) and guards by
   exactly 1, both restored to baseline at teardown. Frame
   accounting is 27 claimed and 27 returned; CR3 switches are
   dispatches + 1 for the final switch back. Teardown is the
   UM-02a order — all processes terminal, timer stopped/masked and
   restored with exact baseline equality except the one named
   latched closure IRR bit, gate/descriptors/rsp0 restored,
   additions removed, switch back to the exact old root — then
   candidate frames are reclaimed through the normal path
   (`root_was_active_preempt=1`). SMEP/SMAP are enabled only when
   CPUID advertises them and CR4 is restored exactly; on the q35
   default CPU neither is advertised. The blocker mask must be
   exactly the one production NO-GO bit (524288).

## Consequences

Proves, in isolation: timer preemption of CPL3 code with bit-exact
frame save/resume across CR3 switches, EOI-before-switch tick
handling with every tick classified exactly once and no kernel
tick, `sleep` with wake-before-decision and observed duration at
least requested, an idle window with `hlt`, fault kills and clean
exit under a live timer, and exact teardown/reclaim. Does not
prove: a scheduling policy (pid rotation only), priorities,
production activation (the separate GATE-01 candidate,
ADR-083, pending CI), SMP, signals, IPC, ELF loading, demand paging,
SMEP/SMAP enforcement (advertised=0), or sleep precision beyond
the observed-at-least-requested identity.

## Validation

Host model `src/process.rs` (standalone `rustc --test -D
warnings`, like every host-model CI step), independent replay
`scripts/check_user_preempt.py --require-user-preempt` recomputing
the tick/dispatch/sleep accounting identities from the RESULT
fields, the calibration interval and the elapsed-time early bound
(no late bound: host stalls coalesce timer periods during the
fixed-iteration compute, so elapsed time can stretch without
adding ticks; the count identities are the stall-immune
evidence), and
joining the reclaim record; contamination checked both ways
against `[UMODE-`, `[UPROC-`, `[CR3S-`, `[CR3G-` and `[SCHEDPOL-`;
and exact-commit CI with all 33 smoke profiles as the acceptance
gate, which passed as run 51523387283 (#400).
