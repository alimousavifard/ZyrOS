# ADR-081 — Processes and syscall ABI v0

Status: Accepted for the UM-02a scope. Exact-commit CI run
51517096910 (#398) passed on 2026-12-24 for PR #16 head
`d6b09388978236c8a7667552f0043c50470e5c14` in 4m30s total (job
4m27s) with all 32 smoke profiles; squash-merged to `main` as
`d3d14e94e3f343b5693a00e4c02aed4f3177cd29`. WBS `ZYR.02.03`
(process, address-space and syscall architecture). Production CR3
activation remains NO-GO; this package does not change the
production boot or set `rollback_mechanism_verified`.

## Context

UM-01 (ADR-080) proved ring-3 entry/exit in isolation: one CPL3
blob under the candidate root, a DPL3 `int 0x80` exit gate with a
single exact-value-authorized number, and a classed isolation-probe
kill. It proved the mechanism, not a process abstraction or a
syscall ABI: there was one address space, entry was one-shot, and
the handler never resumed user code.

UM-01 acceptance is bundled with this package: exact-commit CI run
51467032414 (#396) passed on 2026-12-24 for PR #15 head
`9a97af6e31023bc7b4b43ae95690e5eb1fa84c4b` in 4m24s total (job
4m21s) with all 31 smoke profiles; squash-merged to `main` as
`7b2948065ae5815165ebbc07d39cd13092a69113`. Locally, user-mode
passed 12/12 QEMU boots with sum=500500 and the probe kill at
error=5, resumed=0.

UM-02 is split for diagnosability: UM-02a (this ADR) proves the
process abstraction, cooperative dispatch and syscall ABI v0 with
IF=0 and no timer; UM-02b adds preemptive user scheduling
(periodic tick, IF=1 in ring 3, IRQ dispatch) reusing this PCB and
ABI unchanged.

## Decision

Separate `user-process` image (32nd profile, feature
`qemu-user-process-test` implying `qemu-buddy-page-table-test`
only — no timer, no scheduler, no APIC transaction; IF=0
everywhere including user RFLAGS; records `[UPROC-`):

1. Three processes, each in its own root, all using the same user
   window VA (`0x400000`). Process A's root is the candidate
   itself, extended as in UM-01 plus one A-only data leaf at
   `0x408000`; processes B and C get cloned roots whose kernel
   half (PML4 entries 256..512) is copied from the candidate and
   readback-compared byte-exact, so kernel mappings are literally
   shared and owned by the candidate. Each root carries exactly
   its intended user leaves (code RX, data RW/NX, 4-page stack
   RW/NX, guard below the stack; A has the one extra leaf), audited
   by walking the root via HHDM. Same VA in different roots is the
   isolation statement: a VA mapped only in A faults in B.
2. A bounded process table (capacity 4) holds one PCB per process:
   pid, state (New/Ready/Running/Exited/Killed), exit code, root,
   saved user frame (GPRs + rip/rsp/rflags) and counters. The
   dispatcher runs in boot context, picks the next Ready process
   in pid order (a deterministic script, no policy claim), loads
   its CR3 with IF=0 and `iretq`s to CPL3. Syscall and fault
   handlers save the full frame into the PCB, transition state and
   return to the dispatcher; `yield` resumes later at the
   instruction after `int 0x80` with the return value in rax.
   Exited/Killed are terminal and never redispatched. No PCID:
   the full TLB flush per dispatch is counted in `cr3_switches`
   (dispatches + 1 for the final switch back to the old root).
3. Syscall ABI v0 over the DPL3 `int 0x80` gate: rax = number,
   rdi/rsi/rdx = arguments, rax = return value (negative =
   error). Numbers are append-only from this ADR; a number, once
   assigned, is never reused or renumbered.

   | # | Name | Args | Returns | Semantics |
   |---|---|---|---|---|
   | 0 | `exit` | rdi=code | never | record code, dispatch next |
   | 1 | `write` | rdi=ptr, rsi=len | bytes or `-EFAULT`/`-EINVAL` | bounded copyin, checksummed record |
   | 2 | `yield` | — | 0 | Ready, dispatch next |
   | 3 | `getpid` | — | pid | identity proof per process |

   An unknown number returns `-ENOSYS`, is counted, and the
   process continues; killing on unknown numbers would make ABI
   versioning hostile. `sleep` is deferred to UM-02b (it needs the
   tick). No pointer-returning or capability syscalls in v0.
4. `write` user-pointer validation: len ≤ 256 else `-EINVAL`; the
   range is checked for overflow and containment in the caller's
   user window; every spanned page is translated in the caller's
   root and required present, user-accessible and not the
   executable code page (the source must be data or stack); bytes
   are copied via HHDM into a kernel buffer — the kernel never
   dereferences a user VA at CPL0. Validation failure returns
   `-EFAULT`, is counted, emits no bytes and the process
   continues; there is no copyin `#PF` path by construction.
   Evidence is pid + length + FNV-1a64 checksum in a
   `[UPROC-WRITE]` record, recomputed by the checker from the
   known blob string, not raw user bytes on serial. Process A
   proves each error class (kernel VA, overflowing ptr+len, own
   code page → three `-EFAULT`s; syscall 99 → one `-ENOSYS`),
   then writes successfully and exits 42.
5. User `#PF` authorization is conjunctive against the running
   PCB (vector, user selectors, CR3 == PCB root, rip inside the
   caller's code page, state Running). Two scripted kills prove
   different boundaries: B reads the A-only VA `0x408000` (error
   `0x05`, cross-process isolation) and C writes its code page
   (error `0x07`, W^X). Any unauthorized user fault is a classed
   `[UPROC-FAIL]` with retained halt, never "kill anyway".
   Survivors continuing after each kill is asserted by the
   dispatch script and counter progression.
6. Teardown is exact and ordered: all processes terminal, cloned
   branch tables and root frames freed, A's candidate additions
   removed, gate/descriptors/rsp0 restored, switch back to the
   exact old root, then candidate frames reclaimed through the
   normal path (`root_was_active_process=1`) — clones never
   outlive the candidate tables they share. Frame accounting is
   27 claimed and 27 returned. SMEP/SMAP are enabled only when
   CPUID advertises them and CR4 is restored exactly; on the q35
   default CPU neither is advertised.

### As-built deviations

Two details of the implemented core differ from the decision text
above; the checker enforces the as-built records:

- Script counters: process B yields 10 times and process C yields
  12 times before their kills (12 and 14 dispatches respectively);
  process A is dispatched 11 times (4 yields) before exiting 42.
  Totals are 37 dispatches/entries, 35 syscalls, 26 yields, 8
  resumes and 38 CR3 switches.
- The A-only VA `0x408000` is not absent from the B/C roots: each
  carries a present-but-supervisor leaf there
  (`probe_supervisor=1` in their `[UPROC-LOAD]` records; A reports
  `probe_supervisor=0`). B's user read therefore still faults with
  error `0x05` (present supervisor page, user access), so the
  cross-process isolation evidence is unchanged, but the mechanism
  is a supervisor leaf rather than a missing mapping. The leaf is
  not a user leaf — B and C still report 6 user leaves each — and
  it costs no extra frame (B/C still claim 10 frames each, 27
  total claimed and returned).

## Consequences

Proves, in isolation: multiple address spaces with a shared kernel
half, CR3 switch on every dispatch, resume-after-syscall,
syscall ABI v0 with error returns instead of kills for ABI
misuse, copyin validation, cross-process and W^X isolation with
survivors continuing, and exact teardown/reclaim. Does not prove:
preemption of user code (UM-02b; IF=0 cooperative script, a blob
that never yields hangs to the CI timeout), `sleep`, ELF loading
(embedded blobs only), `syscall/sysret` MSRs, fork/exec, signals,
IPC, demand paging, SMEP/SMAP enforcement (advertised=0), or
production activation (still NO-GO, separate explicit approval at
the CR3 gate).

## Validation

Host model `src/process.rs` (standalone `rustc --test -D
warnings`, like every host-model CI step), independent replay
`scripts/check_user_process.py --require-user-process` recomputing
the accounting identities from the RESULT fields and joining the
reclaim record, contamination checked both ways against
`[UMODE-`, `[CR3S-`, `[CR3G-` and `[SCHEDPOL-`, and exact-commit
CI with all 32 smoke profiles as the acceptance gate.
