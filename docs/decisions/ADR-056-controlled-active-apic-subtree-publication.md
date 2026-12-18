# ADR-056: Controlled active APIC subtree publication

- **Status:** Accepted for q35 publication and clean unmap in Run `50238124140`. Run 355 accepted controlled resume. Run 356 accepted cancellation at both endpoints. Run 357 accepted post-install cuts. Run 358 accepted final invalidation on single-BSP q35.
- **Date:** 2026-12-16
- **Scope:** QEMU-only, single-BSP, IF=0 publication of the already-audited APIC page-table suffix.
- **Related:** ADR-031, ADR-049, ADR-050, ADR-051, ADR-052, ADR-053, ADR-054, ADR-055.

## Context

ADR-054 accepted the exact read-only target/guard path model. ADR-055 accepted
construction and audit of the private APIC page-table suffix while it remains
unreachable from the active root. Neither phase authorizes an active-root
mutation. This ADR defines the smallest next increment: publish the already
constructed and audited suffix, invalidate the complete local target/guard
window, and prove the resulting translations and permissions.

The offline subtree report is evidence about a particular prior observation.
It is not a reusable mutation token. Every CPU, paging, PAT, APIC-base,
active-table, alias and target/guard fact must be reacquired immediately
before the first active PTE mutation.

## Decision

1. Keep the publisher behind the existing `qemu-buddy-page-table-test`
   validation feature. Require one BSP, no online APs, IF=0, unchanged active
   CR3/CR4, paging mode, CR0.WP, EFER.NXE and physical-address width. Do not
   add a production mapping API or enable interrupts.
2. Immediately before publication, recapture and validate `PagingCpuState`,
   `TlbCpuState`, IF, PAT, IA32_APIC_BASE and the MADT/registry candidate.
   Rebuild the complete active page-table inventory and HHDM permission audit.
   Re-audit all physical aliases of each APIC target page and every new table
   frame. Reject stale evidence, duplicate table frames, duplicate PTE slots,
   large-page paths, unexpected nonzero slots, non-identity HHDM aliases,
   writable/executable aliases, or any target page with a pre-existing alias.
3. Rewalk the exact target and both guard paths from ADR-054. The first missing
   parent slot must still be exactly zero and match the recorded level/index.
   If the path now differs from the accepted offline plan, fail closed before
   mutation. Confirm that each offline frame still has its retained Buddy
   ownership token, remains identity-mapped RW/Supervisor/NX through HHDM and
   contains the exact audited table contents.
4. Rebuild fresh local TLB invalidation plans from the new `TlbCpuState` for
   every target page plus both guards. Require `include_global=true` and
   `InvlpgCurrentPage` for every address. Execute the complete invalidation set
   before publication and again after publication. Do not reuse the 02a/02b
   plan objects. No remote shootdown is claimed or needed in this single-BSP,
   no-AP validation scope.
5. Publish only the first missing active parent slot when the entire APIC
   suffix is private and complete. Use an aligned `AtomicU64` strong
   compare-exchange from exactly zero to the fully initialized child-table
   pointer, with release ordering on success and acquire ordering on failure.
   The child tables and target leaves must be completely initialized and
   audited before this parent becomes reachable. If the accepted path instead
   ends in an existing leaf PT, publish each target leaf with the same exact
   zero-to-value CAS contract. Never overwrite nonzero or unexpected state.
6. Apply ADR-052's active-PTE CAS contract: bounded strong-CAS retries; preserve
   hardware-managed Accessed/Dirty bits if they can legitimately change; compare
   all software-controlled bits exactly; reject any unexpected software state.
   Do not use volatile read/modify/write or non-atomic access that races an
   active atomic PTE reference. Do not silently fall back to a plain store.
7. Parent entries must be Present, Writable and Supervisor. Newly created
   private parents are NX. Do not change permissions on pre-existing shared
   parents. Every APIC target leaf must be exactly 4 KiB, Present, Writable,
   Supervisor, NX, non-global and use the UC PAT selector derived from the
   freshly captured PAT snapshot. Do not hardcode a PAT index, use large pages,
   or write PAT/MTRR MSRs.
8. After the post-publication local invalidations, recapture CPU/paging state
   and PAT/APIC-base evidence. Walk every target translation and prove the
   exact registry physical page, 4 KiB leaf size, effective RW/Supervisor/NX
   permissions and exact UC selector. Prove both guard pages remain unmapped.
   Re-inventory the active hierarchy and physical aliases; require the newly
   linked table frames to have no executable aliases and no unexpected aliases.
9. Emit a dedicated marker that distinguishes `published` from `verified`.
   Include target/guard counts, number and level of published entries, CAS
   retry counts, pre/post invalidation counts, UC selector, post-map alias
   counts, CPU-state invariance, and Stack headroom. Normal Boot must not emit
   this marker. A marker is not proof of APIC device readiness.
10. On any failure before the first active PTE publication, clear and release
    the offline frames and prove Buddy accounting is restored. Once a parent
    or leaf PTE is published, do not return any possibly reachable table frame.
    If a post-publication audit fails, fail-stop and retain all possibly
    reachable frames. Deterministic partial-publication rollback, unmap,
    post-unmap alias proof and reclamation remain a separate A.2.2.3 gate.
11. Do not dereference APIC/IOAPIC virtual addresses, access device registers,
    enable interrupts, program a timer, route an IRQ, send an IPI, start an AP,
    activate a new CR3 or claim SMP safety.

## Implementation sequence

The implementation is split into independently reviewable increments. A
passing CI run for an earlier increment does not authorize a later one.

- **02c-1 — publication preflight only:** introduce a fixed-capacity,
  non-mutating publication plan derived from fresh evidence and the retained
  offline-frame ownership tokens. Rewalk target and guard paths, verify exact
  zero source slots, verify offline table contents and HHDM aliases, and
  construct fresh pre/post local INVLPG plans. Emit no `published` marker and
  perform no active PTE write.
- **02c-2 — atomic publication:** add the narrowly scoped aligned atomic PTE
  publication primitive and connect it to the validated plan. Keep it behind
  the QEMU-only feature. Add deterministic contention/A-D tests before the
  primitive is reachable from the boot experiment.
- **02c-3 — post-publication proof:** execute pre/post invalidations, verify
  target translations and guards, re-inventory active tables and aliases, and
  emit separate `published` and `verified` diagnostics.
- **02c-4 — exact-commit acceptance:** run the complete CI matrix and review
  the exact source commit and artifacts before changing this ADR's status.

Do not combine these increments into one large patch. In particular, do not
write an active PTE as part of 02c-1. If the implementation cannot prove
alignment and exclusive atomic access to the parent slot, stop before
publication rather than substituting a volatile or plain store.

## Run327 source audit — retained-frame lifecycle prerequisite

The Run327 source confirms that the current 02b experiment in
`src/arch/x86_64/buddy_page_table.rs` performs this sequence:

1. allocate the bounded APIC table-frame tokens;
2. zero them through their audited HHDM aliases;
3. call `build_offline_apic_subtree`;
4. clear every offline table frame;
5. return every token through `free_frame_workspace`;
6. require the Buddy test zone to be fully quiescent.

This lifecycle is correct for the accepted 02b offline-build-and-reclaim experiment.
It is **not** sufficient for 02c publication: the page-table frames must remain
owned and their contents must remain intact across publication preflight,
publication, and post-publication verification. A future active mapping must
never point to a frame whose Buddy token has already been returned.

Accordingly, the implementation sequence has an explicit prerequisite before
02c-1 can be considered complete:

- introduce a separate QEMU-only retained-frame transaction scope;
- keep all frame tokens alive from successful offline construction through
  preflight and the later publication/verification gates;
- make the pre-publication abort path clear and release all retained frames;
- make any post-publication failure fail-stop and retain every possibly
  reachable table frame;
- audit Buddy accounting for both the pre-publication abort and successful
  retained ownership paths;
- preserve the existing 02b cleanup experiment as a separate regression, or
  split the QEMU experiments so 02b reclamation and 02c retention are tested
  independently.

Do not weaken the current 02b quiescence assertion to make 02c pass. Do not
reuse a freed token, reconstruct ownership from a physical address, or allow
the active mapping to outlive its owning frame token. The fixed-capacity
workspace and the 16-frame test-zone accounting must be redesigned together
before code is added.

**Run327 implementation status:** 02c-1 is not implemented. The existing
`build_offline_apic_subtree` performs an after-build revalidation, but the
caller then clears and releases all frames before any publication preflight
could consume them. The next coding change must solve this lifetime boundary
first; a standalone plan struct without retained ownership would be misleading.

## Resource and security constraints

- No heap allocation, `Vec`, new permanent BSS, production allocator dependency,
  or change to Normal Boot.
- Use the existing bounded QEMU Buddy test zone and fixed-capacity stack-local
  records only.
- Do not reduce Buddy free-block capacity or its measured margin.
- Every new checkpoint must retain at least 32 KiB Bootstrap Stack headroom.
- Production ELF, Production BSS and Normal Boot behavior must remain unchanged.
- Keep the publisher, fault injection and diagnostic path out of the Production
  ELF through feature gating.

## Acceptance

The exact pushed commit must pass the complete CI pipeline, including all
repository regressions, metadata, both Rustfmt workspaces, dependency
governance, Memory Core host/freestanding/telemetry, Hosted Platform, both
Clippy jobs, Production Kernel Release, ELF/W^X, both ISO builds, resource
reports and all nine QEMU profiles.

The publication marker must appear in all eight specialized profiles and be
absent from Normal Boot. QEMU parsing must require:

- exact fresh CPU/PAT/APIC-base evidence and IF=0;
- complete active-table and physical-alias audit immediately before mutation;
- exact-zero source PTE and correct target path before CAS;
- one successful parent CAS for the missing suffix, or the exact target-leaf
  CAS count when the leaf table already exists;
- bounded CAS retry behavior and preservation of hardware A/D changes;
- complete pre- and post-publication local invalidations for every target and
  both guards;
- exact UC, 4 KiB, RW/Supervisor/NX, non-global target translations;
- both guard pages unmapped and all unrelated entries unchanged;
- post-publication table-frame alias audit with no executable aliases;
- no MMIO dereference, no APIC register access, no IF enablement and no
  remote TLB operation;
- at least 32 KiB Bootstrap Stack headroom;
- unchanged Production ELF and permanent BSS.

A.2.2.2-02c does not close deterministic partial-publication rollback or
reclamation. Those remain blocked on A.2.2.3. Gate B, first volatile APIC
access, IRQ routing, timer/IPI and SMP remain blocked.

## Consequences

This ADR authorizes implementation and QEMU validation of a narrowly scoped
active-root APIC mapping publication transaction only after ADR-054 and
ADR-055 have been accepted. It does not authorize APIC MMIO access or any
production mapping API. The first publication implementation must be reviewed
against ADR-052's atomicity contract before it is enabled in QEMU.


## 02c-0 implementation candidate — explicit retained-token borrow

The current implementation candidate introduces
`RetainedOfflineApicSubtree<'frames, T>` as a typed guard around the mutable
slice of Buddy-owned `Option<T>` frame tokens. A successful
`build_offline_apic_subtree` now returns this guard together with the audited
report. The caller must explicitly consume it with `into_frame_slots` before
it can clear or release those tokens. This makes the ownership hand-off
visible in the Rust type/lifetime boundary instead of returning a detached
report while leaving the token slice independently accessible.

The current QEMU 02b experiment consumes the guard immediately after the
successful offline audit and deliberately follows the existing clear/release
abort path. The failed-build path still clears and releases any partially
constructed, unreachable frames. The existing 16-frame Buddy-zone quiescence
assertion is preserved. This is a first ownership-boundary refactor, **not**
a retained-across-publication implementation: no token is yet transferred to
02c-1 preflight, no active PTE is written, and no TLB invalidation is executed.

Local validation on the packaged source: 452 Python repository regressions
passed, including 10 focused APIC transaction tests. Rustfmt, Cargo build,
Clippy, ELF/W^X, ISO and QEMU were not available in this environment; the
candidate is not accepted until exact-commit CI verifies borrow checking,
formatting and all runtime profiles.


## 02c-0b retained-token integrity rehearsal

The first retained-ownership runtime increment is intentionally limited to a
read-only proof while `RetainedOfflineApicSubtree` still holds its exclusive
borrow. `frame_tokens_complete()` verifies that the borrowed slice length
matches the audited report's frame count and that every token slot remains
populated. The QEMU-only caller records this proof before explicitly consuming
the guard into the existing pre-publication abort/reclaim path.

This proves the ownership guard's live token-slot invariant and exercises
cleanup after the guard is consumed. It does not yet transfer ownership into a
longer-lived transaction object or retain frames across a separate preflight
call. The next increment must introduce that transaction lifetime without
weakening the 02b Buddy quiescence regression.


## CI evidence — Run 49785238059

The Run335 exception-profile log reports three missing tables and three
retained frame tokens, with `token_slots_verified=1`, zero active-root PTE
writes and zero TLB invalidations. The existing offline-subtree experiment
then clears and releases all three frames. The QEMU harness still exits 1
while reconciling the retained-ownership marker. The next harness revision
normalizes CRLF fields before comparing `status=passed`.

This does not establish a retained transaction spanning preflight/publication.
The current caller still consumes the guard into frame slots and executes the
existing cleanup/reclaim path. 02c-0b therefore remains unaccepted.

## CI evidence — Run 49788707765 and parser correction

Run `49788707765` reached QEMU normal boot successfully, but stopped at
retained ownership reconciliation in the exception profile. The earlier
whitespace blocker belonged to Run 49786928536. The correctly escaped CRLF
parser subsequently passed Run `49791045271` on commit
`657d1400fa3b8c63488b959272accd75bbb39e3f` in all nine QEMU profiles.

02c-0b is accepted only for the live token-slot invariant and existing 02b
cleanup. There is still no retained ownership spanning publication.

## 02c-0c candidate — physical identity and live Buddy reconciliation

Extend the existing exclusive retention guard with the exact bounded
physical frame addresses audited by the offline builder. Compare every
live slot's address against that recorded sequence, then audit the issuing
Buddy manager before consuming the guard. The dedicated zone must be
quiescent before allocation, and live allocated frames/blocks must match
the required count with at least one free frame. An accounting failure
halts before release. After abort/cleanup, require the complete Buddy
accounting report to equal the pre-allocation baseline.

Extend the retained-ownership marker with the observed live allocated and
free frame counts. The host parser rejects missing/duplicate/malformed
fields, CRLF is normalized, and the 16-frame budget is reconciled against
the existing missing-table count. No additional frame allocation, static
workspace, active-root write, TLB instruction or device access is added.
Require all nine QEMU profiles, unchanged Production ELF/BSS and at least
32 KiB Bootstrap Stack headroom on the next exact-commit CI run.

This is still a pre-publication abort/reclaim rehearsal, not the complete
02c-1 fresh publication preflight. Partial allocation and cleanup recovery,
handoff to preflight and post-publication fail-stop are later increments.

## 02c-0d candidate — rollback of incomplete allocation batches

For a request of N offline frames (1 to 4), simulate exhaustion before
each allocation index from 0 through N-1. Real Buddy tokens populate the
prefix. No table contents are accessed during these probes. Audit the live
prefix, check release capacity, release exactly the occupied slots and
require the full accounting snapshot and empty workspace to match the
baseline. If a release is rejected, restore its token to the slot and
stop boot. An actual allocation error or early exhaustion cannot satisfy
a probe. The last iteration has no injected cutoff and continues into
the existing zero, build, audit and clear/release path.

The host gate requires exactly one ownership record and one dedicated
Buddy summary. The prefix release count is N(N-1)/2. The total event
count for each direction includes that many prefix frames, N final
frames, and one detached table per paging level plus one backing frame.
The peak remains bounded by the detached phase. No extra slots, heap
allocations or permanent buffers are required. On the four-level fixture,
expect 3 probes, 3 prefix releases, 11 allocations, 11 releases and a
5-frame peak in the 16-frame test zone.

These probes simulate a cutoff without exhausting the physical pool.
They do not inject corrupt allocator metadata, failed zeroing or rejected
releases. The corresponding unsafe-to-continue paths still stop boot.
No active publication or device access is authorized by this evidence.

## 02c-1a candidate — retained offline state

Run `49881028082` accepts live Buddy accounting and the incomplete
allocation probes on `706f05e`. The next validation-only pass keeps
the exclusive frame borrow until after a fresh audit. Retain the exact
parent paths, window, plan summary, CPU snapshots and raw PAT in a
bounded baseline. Reuse the alias and active table workspaces. The zone
audit checks coverage and permissions against the post-NX summary. It
does not establish byte-for-byte identity of individual alias records.

The fresh walk must still find an empty window and the same zero parent.
Exclude each ordered token from the refreshed active inventory, check its
exact HHDM translation and read every private entry again. Both builder
and auditor require NX on intermediate private links. Repeat the CPU,
PAT and APIC-base checks after the reads. A failed retained audit stops
boot before clearing frames whose safety is uncertain. Success still
exercises full 02b cleanup and baseline restoration.

The diagnostic counts one fresh set of local plans for the targets and
guards. The plans are discarded without execution. Completion of 02c-1
still requires separate pre/post plans, a transaction lifetime beyond
the cleanup experiment, and tests for safe abort versus fail-stop.
Keep publication disabled. Review stack high-water and both ELF reports
on the exact candidate commit before accepting this increment.

## 02c-1b candidate — two independent local plan sets

Run `49886954154` accepts the retained revalidation step on `7d2ee27`.
The paired check keeps only the fresh preflight plans and independently
builds the post set from the same validated CPU snapshot. Earlier
planning and construction discard their plans. The two arrays are local
to the retained check, each bounded by MAX_APIC_MMIO_PAGES plus two.
The builder requests the current PCID with global coverage. A separate
walk uses 4 KiB strides from the leading guard to the exclusive end,
matching the actual operation, strategy and complete TLB CPU snapshot.
Unused slots must remain empty.

Before cleanup, remove the first target from the pre set and require
rejection. Restore that target, swap the post set's two guards without
changing its count, and require rejection again. Restore their positions.
Both sets must pass the full walk and the final CPU checks must pass.
These changes affect local plan objects only. The host checks
`tlb_plans` and `post_tlb_plans` against the original target-plus-guard
count and requires `gap_rejected=1` and `swap_rejected=1`.

This step discards the plans before the existing reclaim regression.
It grants no publication authority. The remaining lifetime work must
bind both sets and the frame tokens to one owner, exercise safe abort
and preserve fail-stop behavior whenever reachability is uncertain.

## 02c-1c candidate — cancel before publication

Run `49891050203` accepts paired planning on `604630f`. The next check
moves both bounded local plan sets and the original frame guard into one
unpublished transaction. Only its diagnostics can be borrowed. Explicit
abort consumes the transaction and checks both plan sets against the
original window and TLB snapshot. Recheck CPU, PAT and APIC state around
a new active inventory and path walk. Require the same target and guard
paths, including the original zero parent. Set Present on a local copy
of that parent and require the same predicate to reject it. This probes
the decision without mutating a live PTE or inducing a hardware race.

Both successful cancellation and failed construction require a fresh
inventory before cleanup. Reject missing, duplicate or active frames
and require exact supervisor, writable, NX HHDM aliases. A rejected check
stops boot. No destructor automatically frees tokens on an error. After
capacity validation, clear each frame and read back every 64-bit word
through the exclusive direct-map view. Return tokens only after all
readbacks pass. A release failure retains the rejected token and stops
boot. No all-or-nothing guarantee is made for backend release errors.

The abort marker follows exact Buddy baseline restoration. Its counters
are independent of the earlier incomplete-allocation probes. Reuse the
existing inventory and allocator workspaces. No additional Buddy frame,
heap allocation or global plan buffer is required. Stack cost remains
subject to the next CI measurement. This is a pre-publication exercise.
Post-publication ownership, the aligned atomic access contract, contention
tests and the fail-stop path for reachable tables remain separate work.

## 02c-2a candidate — exact-zero CAS on private storage

Run `49895734792` accepts the checked abort on `18c5c8b`. Before any
active mutation, derive the proposed parent value from the first retained
frame and Present, Writable and NX flags. Check its physical width and
alignment, and match the recorded missing parent to the window index,
table level and calculated aligned HHDM address. Do not convert the
address into an atomic reference.

Use an owned local AtomicU64. One strong compare-exchange from exact
zero must succeed. Require the observed conflicting word and unchanged
readback on each of seven failures. Exercise a duplicate installation,
Accessed alone, Dirty alone, both bits, a software bit, a present child
without NX and a present child with both A/D bits. An absent parent has
no legitimate nonzero state to merge or retry. The existing ADR-052
probe still covers preserving A/D during edits to present entries.
These deterministic observations do not exercise concurrent CPUs.

Keep the two fixed-capacity arrays in the retained preflight function.
The private transaction holds exclusive borrows until it consumes the
guard on cancellation. Return only the slots and diagnostics. If the
local probe fails, still attempt the checked abort and propagate the
error after the release and Buddy baseline audit. If reachability is
uncertain, stop before touching the private frames.

The next review must settle exclusive atomic access and the lifetime of
reachable tables before connecting a live slot. In particular the current
path walker uses volatile reads. The probe grants no authority to overlap
those accesses with a live atomic reference. The new preflight, CAS and
abort records are diagnostic evidence, never a publication marker.

## 02c-2b candidate — scoped reads of live APIC path slots

Run `49900386636` accepts the local CAS probe. For the single BSP with IF
clear, finish the generic inventory and HHDM permission audit before the
APIC walk. Check the physical frame and its exact table level against that
inventory on every access. Verify the 4 KiB frame size, index below 512,
canonical direct-map range and natural atomic alignment. Read one word
with Acquire and return its value. No pointer or atomic reference escapes.
This scope relies on the absence of concurrent software writers before AP
startup. It does not provide a lock for a later SMP kernel.

After checking both paths and CPU state, abort rejects a level-one lookup
of the non-leaf parent and index 512. An independent load of the same
parent must then observe zero. Any mismatch stops before the first clear.
The abort marker appears only after checked readback, release and the
complete Buddy baseline audit. The generic inventory still uses volatile
reads outside these atomic borrows. The shared production inspector has
not changed.

Before publication, establish ownership of frames that become reachable,
including fail-stop handling after a successful CAS and a separate
rollback path. A prior zero load cannot authorize a store. An eventual
publisher must compare-exchange from exactly zero after fresh validation.
No TLB instruction or device access is introduced by this step.

## 02c-2c candidate — hold tokens through a local link and detach

Run `50063575970` accepts the atomic read path. The original retained
borrow alone ends when its guard goes out of scope. To keep the caller
from regaining populated slots on an error, move the actual move-only
Buddy tokens from those slots into the unpublished transaction. Use one
fixed array with four slots, populated only in the final preflight phase.
Earlier builder failures retain the existing checked cleanup path.

Only the local atomic receives the proposed child pointer. Require the
original count and ordered token identities, empty caller slots and an
empty unused tail. The token return check must specifically reject the
linked state. Attempt an unlink with an expected word missing NX. Require
the original word on failure and unchanged readback, then reject token
return again. One exact local unlink must restore zero. This rehearsal
does not account for hardware A/D changes on a live mapping.

The existing abort consumes the transaction. It checks the held tokens
against a fresh inventory, rewalks both paths and observes the live parent
at zero. Only then may the same return check authorize moving the tokens
back for clearing, readback and explicit Buddy release. No destructor
releases frames. A stuck link leaves the release slots empty and the
experiment reports failure to the boot orchestrator, which halts.

The CAS record must reconcile `held_tokens` with the actual suffix length,
`blocked_returns=2` and `local_unlinks=1` in all specialized profiles.
The local atomic never links a real table to CR3. Before implementing
live publication, ensure the owner of the zone and its metadata cannot
be dropped or reused on a post-CAS error. A live link requires a separate
non-returning failure path and fresh TLB and alias proofs. This local
unlink is not authorization to reclaim any hardware-reachable table.

## 02c-2d candidate — stop with the issuing Buddy manager in scope

The experiment previously returned an error to the outer boot phase
before halting. That return ended the lifetime of the zone manager and
its stack-owned metadata. Keep an exclusive borrow of the same manager
that issued the held tokens until a checked handoff or an in-scope halt.
Use the backend's associated token type. The concrete call site supplies
the manager and fixed zone capacity. A token type alone cannot establish
allocator identity.

After the stale local unlink, audit the manager while the child is still
linked. Require consistent accounting, 4 KiB frames, the dedicated zone
capacity and exactly one allocated frame per ordered token. Recheck the
zone after local detach, before the path walk and live atomic zero check.
The CAS record includes the independently observed allocated and free
counts. The serial gate ties both to the planned suffix and 16-frame pool.

Uncertain ownership or reachability after token transfer must not return
through Buddy. Report the error, held count and populated return slots,
emit the failure marker and halt in the transaction. The QEMU harness
can quit on this marker and must report failure. An ordinary local probe
error with fully verified detachment still follows checked cleanup.

The only successful exit continues to restore all tokens and all 16
frames. This establishes failure handling for a private experiment.
A future live mapping still needs an owner for its success path, fresh
pre/post invalidations and translation checks. A mapping cannot survive
return from this stack-owned experiment without a separate lifetime
design. No successful live publication or rollback is claimed here.

## 02c-2e candidate — carry the private link across a successful call

Run `50070179764` accepted the 02c-2d failure path. On the successful
path, make the link a value that borrows the transaction exclusively.
It carries the exact installed word and probe counts. The owner retains
the actual tokens, both plan buffers and access to the issuing manager.
The link cannot be used after its consuming check. Dropping a link
performs no cleanup. A separate abort still requires a zero local word,
a verified inventory and a fresh live-parent check.

After the stale unlink attempt, check that the local word still names
the intended child. Audit the issuing zone and read the full ordered
suffix again using the held tokens and the same prepared evidence.
Check intermediate links, PAT-bound leaves, guard slots and unused
entries. Only an exact compare-exchange may detach the link. Halt on
a missing or changed word, inconsistent ownership or a bad entry.
Require the serial field `linked_entries` to equal the independent
preflight count of 512 entries per frame. Reuse the existing walker
and frame storage. This adds one bounded scan to specialized boots.

This scoped ownership lasts until explicit private detach. The reader
uses exclusive frame views, valid here because the local atomic is
inaccessible to the CPU page walker. Never use this reader on live
tables. Before the first live CAS, specify whether the successful
mapping is temporary or persistent. A temporary mapping requires
verified unlink, invalidation and absence before reclaim. A persistent
mapping requires ownership beyond the stack experiment. Either choice
requires hardware-safe observation, including a policy for A/D changes.

## 02c-3a candidate — shared atomic reads before publication

Run `50073564205` accepted the scoped private link. The first part of
02c-3 prepares a reader for the later proof. It does not authorize an
active write or count as post-publication evidence.

Keep the lifetime of each atomic reference to a single Acquire load.
Check the 512-word bound before pointer arithmetic and the alignment
before constructing the reference. The active reader must first match
the physical frame and level against the audited inventory. The private
reader must match every ordered token address, descending level and
frame size after HHDM validation. No exclusive window may overlap these
loads. The writer remains confined to offline construction.

Require a window starting at leaf index zero, a nonempty target prefix
and the trailing guard immediately after the last target in the same PT.
Check each computed target index against its ordinal before writing.
The reader can then resolve each target with one evidence lookup.
Every intermediate, leaf, guard and unused slot is still compared.
The leading guard remains on its own active walk. Require the logged
atomic target count to match the plan count minus two guards.

Require bit-exact private words, even for Accessed and Dirty bits. There
is no hardware page walk through a private parent. A future live reader
must distinguish hardware updates from software changes and reject
unexpected accesses. Atomic loads alone cannot establish that policy.

For the first live experiment, prefer a temporary BSP-only lifetime
within the borrowed transaction. Keep the manager, metadata, held frames
and plans alive until verified removal and invalidation. If removal is
unproven, halt in scope. Review the rollback and reclamation gate before
enabling that path. Persistent mappings need a longer-lived owner.

## 02c-3b candidate — one simulated Accessed transition on detach

Run `50078692658` accepted the atomic reader. Keep installation from
exact zero and full private table readback unchanged. Only the local
non-leaf parent participates in this new test. Neither the actual live
parent nor any leaf receives a simulated update.

Start from the validated child pointer with Present, Writable and NX.
After the linked scan, inject Accessed with a strong CAS on the exact
private word. Confirm that the return gate still rejects the link.
Try an exact unlink against the original installed word. Only a failure
that returns exactly that word plus Accessed authorizes one more strong
CAS against the value returned by the first attempt. A second mismatch
is terminal. Record the removed word, including Accessed, and require
the previously empty slot to be zero before ownership can move.

For this non-leaf model reject Dirty even when Accessed is set. A Dirty
change is outside the simulated contract. Also reject changes to NX,
software state and child identity. Check all four changes with and
without Accessed on private copies and require unchanged readback.
Independently test the uncontended path. Require the serial gate to
observe one simulated retry, eight rejected conflicts and three blocked
returns. Keep simulated counts separate from active hardware telemetry.

A successful local detach provides no evidence that a hardware walker
has stopped using a table. Before enabling a temporary live mapping,
specify the complete invalidation sequence and verify a fresh inventory
and absent translations after unlink. Reclaim only after that proof.
Post-publication failures must retain the owner in scope. The live
publication and reclamation gates remain open.

### 02c-3c — exercise local invalidation before live publication

The retained private experiment executes a complete local batch before
installing the private parent, a second after the successful install
and a third after the exact detach. Validate all slots against the
current window and the recorded CPU state before starting a batch.
Only count completed INVLPG operations. Rebuild the final plans using
the first array. Keep the owner in scope if any step fails, including
partial execution. Never return a subset of the frames on this path.

The parent probe reports twelve operations. Planning, offline building
and the separate cleanup steps still report zero operations of their
own. After the last batch walk the active window again and require all
targets and guards absent, then repeat the inventory and exact parent
checks before returning tokens.

The private slot is never reachable from CR3. This test cannot establish
live eviction, safe reclamation of a formerly reachable subtree or a
remote shootdown. Before opening publication, specify a recovery path
that retains ownership on an uncertain CAS, failed invalidation or
ambiguous readback. Require independent evidence for a live rollback.

### 02c-3d — distinguish attempted installation from an untouched slot

A failed operation followed by a zero parent does not establish how
the slot became zero. Arm the retained owner before the private CAS.
Keep the phase separate from the atomic word and from the probe result.

| Phase | Evidence required | Permitted action |
|---|---|---|
| Unattempted | Probe rejected before arming | Audit cleanup |
| InstallArmed | Exact unlink with expected retry and removed word | Record detach |
| Detached | Final window invalidation completed in full | Record invalidation |
| Invalidated | Successful probe result | Audit cleanup |
| Verified | Fresh audit passed, parent still zero and tokens intact | Transfer all tokens once |

Reject all other phase/result combinations on entry to the audit.
Recheck the owner at handoff. On ambiguity stop with the zone borrowed
and return slots empty. Three negative checks on a zero parent exercise
the actual handoff predicate before CAS, after detach and after the last
invalidation. Report them separately from the three linked rejections.

An error before arming can propagate through the Buddy cleanup path
after a successful audit. The orchestrator halts after reporting it.
Treat both terminal failure markers as reasons to request QMP shutdown
and always fail the boot check.

This rehearsal does not authorize recycling formerly live frames.
A live publication requires separate evidence for exclusive access,
hardware-visible translations, aliases and post-publication ownership.
The exact-commit acceptance step remains open.

### 02c-3e — distinguish a unique frame from a unique path

The active inventory deduplicates references to a table at the same
level. A second path through a shared ancestor could expose a new
mapping at another virtual address even if the physical table itself
appears only once in the inventory.

For each level above the first missing slot, scan all audited tables
at that level. Every incoming non-leaf reference to the child on the
target path must be the recorded source table, index and exact word.
Require one match per level. The root has no incoming edge. A bit mask
records the matched levels without allocating a second inventory.

Independently collect aliases of the parent frame into a single record.
An overflow rejects the observation. Require an exact 4 KiB HHDM leaf,
effective writable supervisor NX permissions and the WB PAT selector.
The APIC device leaves separately retain their UC requirement. Finish
the volatile walk before performing the scoped Acquire loads of the
alias leaf and zero parent. No live pointer escapes. Compare the leaf
coordinates and software-controlled bits across the private probe.
Report parent_aliases separately from APIC device aliases and require
parent_edges to equal the paging depth minus the parent level.

These observations rely on an unchanged CPU context, IF clear and no
other software writer. They do not provide a lock or prove exclusion
under SMP. Future live publication needs a reviewed owner that spans
the atomic operation and the full lifetime of any reachable frames.
Neither active APIC PTE publication nor register access is enabled here.

### 02c-3f — bound the first live write to an absent parent

Exercise the exact physical slot after the initial invalidation batch
and before linking a private parent. The retained owner borrows both
the issuing zone and all frame tokens. Take exclusive Rust borrows of
the owner and inventory workspace during the operation. Check the
unlinked state, token integrity and accounting. Finish the alias walk
and CPU checks before forming an atomic reference. These borrows do
not exclude other CPUs or raw pointers. The absence of other software
writers, one BSP, IF clear and pre-AP execution remain prerequisites.

The private primitive accepts only an audited absent parent at levels
two through five. Bound the index and verify alignment before borrowing
one mapped word. Use a strong AcqRel compare-exchange with expected and
desired values both fixed at zero. A mismatch uses Acquire ordering and
stops without retry. Require an independent Acquire readback of zero.
End the atomic borrow before any generic walk resumes. Recheck CPU,
PAT and APIC-base state before recording success. Require that evidence
for the subsequent private probe and audited token handoff.

The CAS marker counts one successful active-table RMW in
`active_root_pte_writes`, one `live_zero_cas` and zero
`active_publications`. Other stage counters retain their own scopes.
The parent stays non-present. The three invalidation batches still
exercise the private link. No TLB eviction of a live mapping is claimed.

A future nonzero publisher must own its frames across hardware
reachability. It cannot inherit the private probe's cleanup transition.
Post-publication uncertainty must retain the owner in scope until a
separately validated rollback and reclamation path exists. This step
does not open Gate B, enable interrupts or grant device access.

### 02c-3g — verify a live mapping in a terminal image

Only `qemu-apic-publication-test` selects the nonzero CAS. It depends
on the Buddy validation feature. Build this image separately and use
the CI step “Verify live APIC tables on a halted QEMU BSP” to reproduce
the experiment. The release image and the nine prior profiles exclude
the publisher. Keep the terminal logs out of the runtime-ready matrix.

The supported case is one BSP before AP startup, four paging levels,
an absent root slot and three complete, private child tables. Require
the exact preflight, capacity for the expanded inventory, the two
known writable supervisor NX write-back aliases of each frame, and
the unique parent path. Publish only the first retained frame with
Present, Writable and NX set. The strong CAS uses AcqRel on success
and Acquire on failure. Never retry a nonzero observation.

The experiment consumes the owner. Once the tokens transfer to this
terminal path, even a pre-CAS audit failure stops with them held. This
is a conservative exception to the pre-publication cleanup target in
decision 10. It provides no general abort or reclamation API. A failed
CAS cannot establish who owns a competing mapping.

After publication invalidate both targets and guards locally, recheck
the parent, inventory, table aliases, translations, unique target
aliases, raw leaf permissions, PAT, accounting and CPU state. Only
Accessed may vary on present entries. Dereferencing a target is out of
scope. Emit separate publication and verification records with a stack
checkpoint in between. The final halt keeps the owner and allocator in
scope. On any uncertainty fail-stop without returning a frame.

The external check reads the halted BSP's CR3 and four pages of table
RAM. It validates root slots 507 and 508, all three suffix pages and
the exact q35 LAPIC and IOAPIC leaves. It must never follow a leaf into
device memory. No instruction reads an APIC device register through
this window. This evidence covers page tables only. Exact CI review,
unmap and reclamation, interrupt delivery and AP startup remain open.

### 02c-3h and A.2.2.3-01 — prove unmap before handoff

Run 353 established publication in the terminal image. Keep that
independent test and require a live cycle in every specialized Buddy
profile. The private zero-CAS probe retains its own counters. Its
`active_publications=0` applies only to that probe. The separate
`APIC-LIVE` records account for the actual mapping and removal.

Move the entire owner into the cycle. After the private probe, recheck
the absent path and reconstruct both plan sets in their original
buffers. Refresh the offline entries and the registry, CPU, PAT and
alias evidence. Use the same publisher as the terminal test. The
reclaiming profile requires exactly two leaves and three private frames.

Recheck the writable root alias and count actual incoming links, since
the inventory deduplicates physical frames. Require a unique path at
each level. With IF clear on the BSP, use a strong CAS to clear each
leaf. A single Accessed transition permits one retry. Reject Dirty,
lost Accessed, changed addresses or any other mismatch during CAS.
Read all 512 entries of each child as zero before clearing its parent.
Only after removing the root entry execute a fresh four-page INVLPG
batch. Retain all tokens across the entire operation.

Rebuild the original plan and require no active physical alias of
either target. Verify both guards, the original CPU state, table
inventory, token exclusion and expected table-frame aliases. Require
an independent final zero readback before the existing scrub, release
and Buddy accounting checks. On any live-cycle error halt with the
tokens held, even if the root entry already reads zero.

This is a controlled unmap of a completely verified installation.
Automatic recovery after a partial failure is still open. No MMIO
access, AP startup, interrupt enable or remote shootdown is authorized.

### 02c-4 and A.2.2.3-01 — accepted in Run 354

Run `50238124140` at `71e34a909441667237748885f605b2ce093867f2`
verified the same 288 source files as the 02c-3h candidate. Eight
specialized boots each published one subtree, verified both UC pages
and guards, then returned from 14 active tables to 11 with zero target
aliases. All three tokens returned to the original 16-frame zone.
Normal boot had no live markers. The halted terminal image preserved
its mapping for an independent four-table QMP walk. This acceptance
covers four-level q35, one BSP with IF clear and no MMIO access.

### A.2.2.3-02 — resume one controlled pause during teardown

Exercise a single pause after each possible successful prefix without
adding a boot. The exception and IST tests pause after leaf 1 and leaf
2. The CR3 and HHDM NX rollback tests pause after unlinking the PT and
PD. The free-block capacity test pauses after clearing the root slot,
before the required final invalidation. The other three capacity tests
run uninterrupted. The host requires the assigned profile and position.

Keep the cursor on the owning stack. Advance it only after a successful
atomic clear and zero readback. Before resuming, check ownership, CPU
state, the exact root slot, the remaining links and all 1,536 words,
including detached pages. Independently count target aliases, verify
the guards and rebuild the four local invalidations. Apply only the
remaining clears and require the same post-unmap checks in both paths.
A second pause, failed CAS or any uncertain audit retains all tokens
and halts. The pause never enables interrupts or leaves the call stack.

The next separate review covers failure between publication and full
verification. A resume after a verified clear gives no authority to
release frames when publication itself is uncertain.

### A.2.2.3-02 — accepted in Run 355

Run `50241336853` on `aeff67057b15766733fe842e5a374bd62148b455`
verified one resume at each of the five completed clear boundaries.
Three uninterrupted controls also reclaimed their frames. The terminal
boot retained its mapping for independent inspection.

### A.2.2.3-03 — cancel before publication verification

A successful root CAS makes the suffix reachable immediately. The BSP
must keep ownership if the caller cancels before verification. Exercise
two explicit cancellation points in existing capacity profiles.

| Profile | Boundary | Post-install invalidations already done | Still owed |
|---|---|---:|---:|
| Bitmap | CAS completed | 0 | 4 |
| Prepared descriptors | Full invalidation batch completed | 4 | 0 |

A consumed cut records which boundary the owner reached. Recheck its
tokens, zone and CPU state. Complete the batch once and verify its
count. Re-read the root, re-inventory the active tree, verify the WB
table aliases and compare all 1,536 retained entries with the intended
subtree, including zero slots. Check the UC leaves and guards. Report
`APIC-LIVE-ROLLBACK-ONLY` instead of granting a verified mapping.
The common teardown still requires the unique incoming edges, clears
all five entries bottom up and invalidates every target and guard
before the independent absence and release checks.

The host binds the expected branch to the profile. It rejects a
success record after cancellation, swapped boundaries, incomplete
flush counts and missing or reordered reclaim evidence. The committed
descriptor profile remains uninterrupted. The five pause profiles
and the independent terminal inspection keep their original roles.

This decision covers controlled cancellation on a single q35 BSP
with IF clear. A failed CAS, failed walk, partial invalidation or
ambiguous ownership still halts with the tokens held. Gate B remains
blocked. Test interruption inside the batch separately before extending
the recovery contract.

### A.2.2.3-03 — accepted in Run 356

Run `50243779380` on `65432d0b723bc1555a915a69609472085fd0e966`
confirmed rollback after root installation and after the full local
batch. Both paths audited 1,536 words, returned to 11 active tables
and restored the 16-frame zone. The five teardown pauses, uninterrupted
control, normal boot and terminal inspection all passed.

### A.2.2.3-04 — cancel between completed local invalidations

The BSP executes a fixed plan in this order. It invalidates the leading
guard, both target pages and the trailing guard. A private batch owns the
completed count and borrows the original plans and baseline. It starts
at zero. Only a successful current-page INVLPG advances the count. The
executor consumes the batch on every call, including failure. It rejects
a backward or out-of-bounds endpoint and validates the entire plan and
CPU state on each leg.

Cancellation after zero through four successful instructions keeps all
tokens. Before consuming the remaining suffix, recheck ownership, the
zone, CPU state, root alias and exact root entry allowing only Accessed.
Once all four instructions complete, use the rollback-only path from
A.2.2.3-03. Never retry a failed instruction or infer progress from
telemetry. If a check fails, the owner halts before handing back frames.

| Existing profile | Completed | Remaining | Later pause after clears |
|---|---:|---:|---:|
| Bitmap capacity | 0 | 4 | None |
| IST | 1 | 3 | 2 |
| CR3 rollback | 2 | 2 | 3 |
| HHDM NX rollback | 3 | 1 | 4 |
| Prepared descriptors | 4 | 0 | None |

The host requires cancellation, exact prefix and suffix, rollback-only
evidence and the assigned teardown pause in that order. Exception and
free-block capacity retain their single pauses. Committed descriptors
remain the uninterrupted control. No new image or table is required.

This scope excludes asynchronous interruption, uncertain instruction
completion, SMP, MMIO and production mappings. The next review covers
the distinct invalidation batch after unlinking the root, before frame
handoff. Gate B stays blocked.

### Run 357 accepted A.2.2.3-04

Run `50246611325` covered all five post-install boundaries. Three
profiles also paused during teardown. All eight reclaiming profiles
restored the original inventory and free count.

### A.2.2.3-05 — validate the final flush before releasing frames

A zero parent slot prevents a fresh software walk from reaching the
subtree. Cached translations may still exist. Start a new batch after
the fifth clear, using the teardown plan. Never access the window to
test for absence. At the pause, recheck the execution state, zone,
owner, parent slot, active inventory, WB table aliases, target aliases,
guards and all 1,536 retained entries through RAM.

Use all five existing cancellation profiles. Offset the final cut by two
modulo five relative to the post-install cut. The host independently
requires the assigned prefix and suffix for each profile, in order.
The zero-prefix case must execute the full batch. The four-prefix case
still performs the checks and issues no additional invalidations.
Keep the two teardown-only profiles and the uninterrupted control.

Consume the batch to finish the suffix. Repeat the final absence audit
before scrubbing and handing back any frame. A failed check stops the
BSP with the owner retained. These controlled pauses assume completed
instructions, stable CPU state and a single BSP. They do not establish
recovery from asynchronous faults, remote TLB invalidation or MMIO
safety. Gate A.2 review follows exact-commit CI.

### Run 358 — final invalidation accepted

Run `50282049498` passed all five final cuts, including the empty prefix
and empty suffix. The five cuts after clearing entries still passed.
See ADR-048 for the scope of Gate A acceptance. The follow-up host
checker reuses the same walk for live and recorded QMP output and adds
no guest code or extra boot to the workflow.
