# ADR-080 — Ring-3 entry/exit proof

Status: Accepted for the UM-01 scope. Exact-commit CI run
51467032414 (#396) passed on 2026-12-24 for PR #15 head
`9a97af6e31023bc7b4b43ae95690e5eb1fa84c4b` in 4m24s total (job
4m21s) with all 31 smoke profiles; squash-merged to `main` as
`7b2948065ae5815165ebbc07d39cd13092a69113`. WBS `ZYR.02.03`
(process, address-space and syscall architecture). Production CR3
activation remains NO-GO; this package does not change the
production boot or set `rollback_mechanism_verified`.

## Context

CR3-01 (ADR-078) proved sustained operation on the candidate root
and CR3-02 (ADR-079) proved the preemptive scheduler under it with
guard pages. No CPL3 code has ever run: there was no user
descriptor, no user mapping (the builder's intermediate validator
explicitly rejected U/S), and no DPL3 gate. UM-01 is the smallest
diagnosable ring-3 proof before the UM-02 process/syscall ABI.

CR3-02 acceptance is bundled with this package: exact-commit CI run
51457931590 (#394) passed on 2026-12-24 for PR #14 head
`0895faa2ad5aa187e120c3a25a5806afdfff041e` in 3m18s total (job
3m14s) with all 30 smoke profiles; squash-merged to `main` as
`cec416652112a7a1bc609056fec68c345429324e`. The first run #393
(51457123335) failed the host timer test on an incomplete
`Snapshot` initializer; fixed in `0895faa` before the green run.
Locally, cr3-scheduler passed 12/12 QEMU boots with the guard kill
at tick 16 in every boot.

## Decision

Separate `user-mode` image (31st profile, feature
`qemu-user-mode-test` implying `qemu-buddy-page-table-test` only —
no timer, no scheduler, no APIC transaction; IF=0 everywhere
including user RFLAGS; records `[UMODE-`):

1. The candidate is extended with exactly six user leaves in a
   fixed lower-half window (`0x400000`): blob code RX, data RW/NX,
   4-page stack RW/NX, plus one non-present guard below the stack.
   A narrow builder API `map_user_4k` installs them: ordinary RAM
   only, cache flags always zero, W^X by `PagePermissions`
   construction, branch-consistent intermediates (exact user shape;
   a supervisor intermediate above a user leaf is rejected at map
   time, a supervisor leaf under a user intermediate likewise;
   guards may join either branch). `count_user_mappings()` walks
   the whole candidate and proves exactly the six intended
   user-accessible leaves exist — the isolation invariant.
2. User code/data descriptors (DPL3) are appended after the TSS
   descriptor with GDTR limit growth only (selector indices
   preserved, readback-verified), TSS `rsp0` points at a dedicated
   16 KiB entry stack (the bootstrap stack stays live underneath),
   and IDT slot `0x80` is borrowed as a DPL3 interrupt gate
   (IST=0). Teardown zeroes the slots, restores limit and `rsp0`,
   and removes the gate, all readback-verified; the descriptor
   contract validates both baseline and window states.
3. One embedded position-independent blob is copied to the code
   frame (byte-compared, never writable through its user VA, never
   executed in place by the kernel) and entered via `iretq` with
   sanitized RFLAGS (`0x2`), zeroed non-argument GPRs, DS/ES user
   data, FS/GS null. Phase A verifies the data-page magic, sums
   1..=1000 through a call/ret subroutine, records CS/sum/stack
   pattern evidence, and exits via `int 0x80` with the single exit
   number 0; the following `ud2` makes any resume a classed fault.
   Phase B reads a kernel-half page and is killed by the resulting
   `#PF` (error `0x05`), never resumed — the isolation proof.
4. Exit and kill authorization is exact and conjunctive (vector,
   error, RIP — for `int`, the pushed return RIP — CS/SS, user RSP
   in window, IF clear, number/result or CR2, candidate CR3
   observed, frame inside the entry stack, one-shot model state).
   Any mismatch falls through to the retained diagnostic halt;
   kernel CPL0 faults never enter the branch. The handler switches
   back to the saved boot context (callee-saved, rsp, DS/ES/FS/GS
   and SS restored — CPL transition nulls SS) and never `iretq`s
   into user again.
5. Window frames are allocator-claimed and returned with exact
   accounting; additions are removed with mapping/guard/used counts
   restored exactly and zero user leaves remaining; candidate
   frames are reclaimed by the normal path
   (`root_was_active_user=1`). SMEP/SMAP are enabled only when
   advertised and CR4 is restored exactly; the q35 default CPU
   advertises neither, so only the audited no-op is proven. The
   kernel never dereferences the user window VA at CPL0; evidence
   is read via HHDM. Honest caveat: via HHDM the same frames are
   supervisor RW/NX in the same root — frame-level aliasing
   inherent to HHDM, not a user-reachable path (HHDM leaves are
   supervisor-only, audited). The W^X claim is per-VA in the user
   window, not per-frame.

## Consequences

Proves, in isolation: ring-3 entry/exit, descriptor/TSS stack
transition, user mappings with W^X in the window, kernel memory
unreadable from CPL3 with a classed, contained, survivable kill,
and exact teardown. Does not prove: a syscall ABI (one exit number
is a mechanism proof; ABI v0 and the `syscall/sysret` decision are
UM-02), preemption of user code (IF=0, bounded blob; a blob hang
would run to the CI timeout — accepted for UM-01), multiple
processes, ELF loading, SMEP/SMAP enforcement (advertised=0), or
production activation (still NO-GO, separate explicit approval at
the CR3 gate after UM-02).

## Validation

Host transition model `src/usermode.rs` (standalone
`rustc --test -D warnings`, like every host-model CI step),
independent replay `scripts/check_user_mode.py --require-user-mode`
joining the reclaim record, contamination checked both ways
against `[CR3S-`, `[CR3G-` and `[SCHEDPOL-`, and exact-commit CI
with all 31 smoke profiles as the acceptance gate.
