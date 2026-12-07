# Historical Buddy runtime integration record

> **Historical reference only.** This document preserves the detailed design
> and implementation history of the global Buddy runtime integration. Current
> implementation and validation status are maintained in
> [STATUS](../STATUS.md); current architecture boundaries are in
> [ARCHITECTURE](../ARCHITECTURE.md).

## ZyrOS 0.0.81 — Global Buddy Runtime Integration

- **Status:** Proposed implementation plan; not implemented
- **Base:** accepted 0.0.80, GitHub Actions #114
- **Target:** x86-64, Limine, QEMU, freestanding Rust `no_std`
- **Scope:** single-BSP boot-time physical-frame allocator activation

## 1. Objective

Move from constructing and auditing Buddy zones as a reversible rehearsal to
constructing the complete source-derived zone set, validating it as one batch,
committing it once, and using the resulting `ClaimedBuddyZoneManager` as a live
`PhysicalFrameBackend` during the final boot phase.

The accepted 0.0.80 API already provides the required two-phase batch contract.
The 0.0.81 work is primarily the kernel adapter, bounded runtime storage,
quiescence gate, activation sequence, and runtime validation.

This milestone activates the physical-frame allocator only. It does not activate
a new CR3 root or claim production address-space readiness.

## 2. Evidence and current boundary

The accepted 0.0.80 commit is
`f39187f6e2de6143121f605f9431e2a164431b6c`. Maintainer-reported GitHub Actions
#114 passed and produced the 0.0.80 ISO and boot diagnostics.

The uploaded diagnostics show, in the normal QEMU profile:

- PMM inventory: 64,835 frames of 4 KiB.
- Source-derived Buddy inventory: 56 zones covering the same 64,835 frames.
- Buddy metadata preflight: 1,049 bitmap words and 64,835 free-block slots.
- Required metadata storage reported by the planner: 1,566,232 bytes.
- All 56 zones constructed and audited, but `committed=0 restored=1`.
- The separate Buddy page-table experiment allocated four frames and returned
  all four, restoring its dedicated 16-frame test zone.
- Activation readiness remained `NO-GO` with one blocker. The dedicated CR3
  rollback scenario later restored the old CR3 successfully; that does not
  change the independent readiness decision.

The current normal boot therefore still uses PMM for its general physical-frame
allocations. Buddy is not yet the allocator for the complete allocatable RAM
inventory.

## 3. Architectural decision

### 3.1 PMM remains the bootstrap allocator

Keep PMM active while boot-time subsystems that currently require the concrete
`PhysicalFrameAllocator` complete their work:

- boot and memory-map validation;
- reservation and HHDM audits;
- existing frame allocation/reuse/zero-fill tests;
- shared-frame registry tests;
- detached and registered address-space lifecycle tests;
- existing Buddy-backed detached page-table experiment.

Do not transfer the complete memory domain early in boot. This avoids forcing
the current PMM-specific consumers to operate against a different token type
before the backend-neutral migration is complete.

### 3.2 One late, irreversible handoff

After all PMM-backed boot consumers have released their tokens and their
registries/workspaces have been retired, run a final activation gate. The gate
must prove:

- PMM accounting is internally consistent and quiescent;
- no PMM-issued frame token remains allocated to a caller;
- maskable interrupts remain disabled;
- only the bootstrap processor is active; AP startup is not implemented;
- no DMA-capable device or other external frame client has been started;
- no shared-frame reference or registered address-space resource remains live;
- the active HHDM is the only intentionally retained physical access path;
- every HHDM access is serialized by the allocator owner;
- source-derived plan, reservation, and metadata inventories still match.

`PhysicalFrameAllocator::into_handoff_domain` checks allocator accounting and
outstanding tokens. It does not prove external CPU aliases, DMA quiescence,
device ownership, or SMP quiescence. Those remain explicit platform-side
preconditions and must be documented at the unsafe call site.

Do not require `issued_frames == 0`: a PMM can have issued and subsequently
reclaimed tokens in its internal bounded reuse workspace. The relevant gate is
that no token remains allocated to an external caller and the accounting is
consistent/quiescent.

### 3.3 Prepare every zone before commit

Re-plan from the exact handoff domain and reservation source. Require exact
parity with the earlier read-only PMM summary.

Partition the existing KernelImage-reserved metadata arrays into disjoint
per-zone slices:

- free-block slots;
- allocation bitmap words.

Prepare all source-derived zones simultaneously and place each prepared
allocator in its unique plan-index slot. Do not construct and immediately drop
zones sequentially: 0.0.81 must retain the complete prepared set so the
0.0.80 `PreparedClaimedBuddyZoneManager::new` can validate it as one batch.

The batch constructor must be the final fallible ownership gate. It validates
complete plan coverage, claim-set identity, unique indices, common frame size,
source geometry, per-zone metadata audits, disjoint physical ranges, aggregate
frame totals, and committed-output capacity.

### 3.4 Commit exactly once

Only after all preflight checks succeed:

1. Move every prepared allocator into its reserved `MaybeUninit` output slot.
2. Publish the domain-wide transferred flag once, after the complete output
   prefix is initialized.
3. Construct the already-validated `ClaimedBuddyZoneManager`.
4. Treat the manager as the sole owner of the complete allocatable inventory.

No recoverable operation may be inserted between the first per-zone commit and
the final domain transfer publication.

After successful commit, PMM rollback is forbidden. The owner claim is
intentionally permanent. If a post-commit invariant or runtime test fails, halt
fail-closed; do not reconstruct PMM over memory already committed to Buddy.

## 4. Bounded storage policy

The current boot profile uses these bounded capacities:

| Workspace | Current capacity | Current QEMU requirement |
|---|---:|---:|
| Buddy free-block slots | 65,536 | 64,835 |
| Buddy bitmap words | 2,048 | 1,049 |
| Zone plan/claim descriptors | 128 plans | 56 zones |
| Metadata bytes | derived from plan | 1,566,232 bytes |

These values are a bounded QEMU/bootstrap profile, not a claim that every
machine's complete RAM inventory fits.

Keep all allocator metadata and descriptor storage inside explicitly reserved
KernelImage BSS. Do not allocate Buddy metadata from the physical inventory
that Buddy is about to manage. Do not put the complete prepared/committed
descriptor arrays on the 64 KiB bootstrap stack without a measured stack-budget
proof. Prefer a dedicated, aligned KernelImage descriptor workspace with
checked size/alignment and one-owner initialization.

Before consuming PMM, verify every capacity, including zone count, free-block
slots, bitmap words, claim words, prepared descriptors, and committed output
slots. If any capacity is insufficient, skip the irreversible handoff and
continue with PMM active.

A dynamic metadata arena is explicitly deferred. It requires its own bootstrap
and ownership design; it must not be improvised as part of this activation.

## 5. Failure and recovery model

| Failure point | Required behavior |
|---|---|
| Read-only plan or capacity preflight | Keep PMM active |
| Handoff refusal | Retain the original PMM returned by the failure value |
| Plan/claim/preparation failure before commit | Drop prepared values, release uncommitted claims, recover the handoff domain, reconstruct PMM from the original map and reservations |
| Batch validation failure | Same reversible recovery; no domain transfer |
| Batch commit completed | Buddy owns the complete domain; no PMM rollback |
| Post-commit audit/allocation/release failure | Fail closed and halt; never create a second allocator over the same ranges |

Test the pre-commit recovery path independently. Do not simulate recovery after
the irreversible commit because that would violate the ownership contract.

## 6. Runtime backend exercise

`ClaimedBuddyZoneManager` already implements `PhysicalFrameBackend`, and
`KernelFrameProvider<B>` is already generic over that trait. Reuse these
interfaces; do not add a second allocator facade in 0.0.81.

After commit, use `KernelFrameProvider<ClaimedBuddyZoneManager>` to:

1. Audit the complete inventory and require `allocated=0`, `free=total`.
2. Allocate a bounded batch of unique order-zero frame tokens.
3. Validate alignment and membership in the source-derived zone inventory.
4. Zero selected frames through the validated HHDM using the provider's
   existing unsafe access contract.
5. Release tokens through the exact manager that issued them.
6. Exercise deterministic reuse and a fragmentation/coalescing sequence.
7. Audit again and require the complete frame inventory to be free with no
   outstanding tokens.

Also exercise the manager's class-filtered API for every class present in the
source-derived plan. Do not assume that a class exists on every machine.

Use a bounded token workspace in reserved KernelImage storage; do not put a
large token array on the bootstrap stack. Test both ordinary allocations and
the generic `PhysicalFrameBackend`/`KernelFrameProvider` path.

## 7. Scope boundaries

0.0.81 does not:

- enable production CR3 activation;
- enable PCID, INVPCID, global-page invalidation, or remote TLB shootdown;
- start APs or introduce SMP locking;
- add DMA mapping, IOMMU support, or device pinning;
- introduce a general heap or dynamic Buddy metadata arena;
- claim scheduler, process isolation, user mode, or general-purpose OS readiness.

The existing activation-readiness result remains authoritative. A successful
Buddy runtime activation must not change `decision=NO-GO` for CR3 unless the
independent address-space blockers are separately resolved and tested.

## 8. Acceptance criteria

### Hosted and freestanding

- Existing `zyros-memory-core` host tests pass.
- Add/retain tests for full batch commit, aggregate audit, allocation/release,
  incomplete batch rejection, insufficient output capacity, and pre-commit PMM
  reconstruction.
- `x86_64-unknown-none` freestanding check passes.
- Hosted platform contracts remain pinned to Linux and pass.
- Kernel build, ELF inspection, and ISO generation pass.

### QEMU

- Normal Boot: complete 56-zone inventory (or the exact runtime-derived count)
  is prepared and committed, then used through the generic frame provider.
- Runtime allocation/release test returns the entire inventory to quiescence.
- IST1, Exception, and CR3 Rollback variants continue to pass.
- Add a capacity-fallback test path proving PMM remains active when any bounded
  workspace is deliberately insufficient.
- Verify all four existing QEMU variants and the new fallback variant.

### Required diagnostics

Successful activation:

```text
[BUDDY-RUNTIME] decision=ACTIVE zones=<n> frames=<n> metadata_bytes=<n>
[BUDDY-RUNTIME-AUDIT] total=<n> allocated=0 free=<n>
[BUDDY-RUNTIME-TEST] allocated=<n> zeroed=<n> released=<n> reused=<n> final_allocated=0
[ OK ] Global Buddy runtime backend committed and audited
```

Safe capacity fallback:

```text
[BUDDY-RUNTIME] decision=SKIP reason=workspace-capacity pmm_active=1
```

Never print `decision=ACTIVE` before the irreversible commit and first complete
manager audit have succeeded.

## 9. Follow-on milestone

After 0.0.81 proves the complete global Buddy backend in the final boot phase,
0.0.82 should migrate the remaining PMM-specific Kernel consumers to the
backend-neutral `PhysicalFrameBackend`/`KernelFrameProvider` contracts. Only
after that migration should Buddy become the allocator used by ordinary
runtime Kernel services rather than a late-boot activated backend.

Address-space activation, TLB shootdown, SMP, DMA, and scheduler work remain
independent gates.


## 10. Phase A implementation foundation (0.0.81 candidate)

The first source change is intentionally preparatory and does not change boot
ownership behavior:

- Move the 128-entry zone-plan workspace into KernelImage BSS.
- Move the atomic zone-claim bitset into KernelImage BSS so it can be reused
  after the early reversible rehearsal has released every claim.
- Reserve two separate page-aligned 64 KiB raw descriptor arenas in KernelImage
  BSS: one for prepared-zone `Option<T>` slots and one for committed
  `MaybeUninit<T>` slots.
- Keep the existing free-block and bitmap metadata arrays in KernelImage BSS.
- Keep the existing early construction rehearsal and PMM restoration unchanged.

The descriptor arenas are raw storage because the prepared/committed concrete
allocator types contain boot-local lifetime parameters and cannot be declared
as ordinary statics. A future activation routine must cast these arenas only
after checking runtime `size_of`, `align_of`, zone count, and capacity, then
initialize every prepared `Option<T>` slot to `None` before creating a mutable
slice. The committed `MaybeUninit<T>` slots remain uninitialized until commit.

This Phase A change does **not** call `PreparedClaimedBuddyZoneManager::new`,
does not commit the physical-memory domain, and does not change the normal boot
allocator. It is a storage-layout foundation only. Exact-commit CI, linker
image reservation/mapping audits, BSS size review, and stack-watermark checks
are required before proceeding to the late-boot activation implementation.


## 11. Phase B accepted — simultaneous batch preparation

The Phase B candidate replaces the one-zone-at-a-time construction/drop loop
with `prepare_buddy_batch_preflight`. It uses the existing `BuddyZonePlanClaimSet`
and the 0.0.80 `PreparedClaimedBuddyZoneManager` API without changing the
memory-core contract.

The helper derives concrete prepared and committed slot sizes with `size_of`,
checks both descriptor arenas with `align_of`, validates aggregate free-block
and bitmap capacities, initializes every prepared Option slot to `None`, and
then prepares every zone in disjoint metadata slices. It calls
`PreparedClaimedBuddyZoneManager::new` once over the complete set. The
constructor checks plan coverage, claim-set identity/count, frame geometry,
per-zone metadata audits, non-overlapping ranges, and aggregate frame count.

After successful preflight, the manager is dropped and every prepared slot is
taken and dropped, releasing all reversible claim bits. The committed output
slots remain uninitialized and `commit()` is never called. The original PMM is
then reconstructed and its accounting compared with the pre-handoff snapshot.

The QEMU report is
`[BUDDY-BATCH-PREFLIGHT] ... manager_preflight=1 committed=0 restored=1`.
It includes per-slot and total descriptor byte requirements for both arenas.
The QEMU gate checks those products against the actual 64 KiB capacities and
cross-checks zone/frame/bitmap totals against the independent metadata preflight.

Insufficient metadata or descriptor capacity is a supported fallback: PMM
remains the active allocator. Claim, preparation, or manager-validation
failures are reported as hard boot-test failures after reversible cleanup and
PMM reconstruction.

This Phase B implementation passed exact-commit GitHub Actions #122 and all four configured QEMU profiles. It does not activate global Buddy ownership.


## 12. Phase B acceptance and Phase C0 candidate

GitHub Actions #122 passed on source commit
`d3802279f8286e72ac875e9a62cb53ab219656d9`. The QEMU diagnostics report 55
source-derived zones and 64,804 4 KiB frames. All 55 prepared allocators were
simultaneously constructed and audited, and the complete
`PreparedClaimedBuddyZoneManager::new` preflight passed. Each descriptor arena
uses 8,800 bytes of its 65,536-byte capacity. The normal boot then dropped all
prepared values, cleared all claims, and restored PMM without committing
ownership (`manager_preflight=1 committed=0 restored=1`).

The Phase C0 candidate adds a final PMM accounting checkpoint after all
PMM-backed tests and address-space consumers have completed. It checks
consistent accounting, zero outstanding PMM tokens, cleared Buddy claim bits,
and disabled interrupts. The earlier `[PMM-AUDIT]` is not a final handoff gate:
later boot tests allocate PMM frames after that checkpoint.

The late checkpoint still cannot prove external quiescence. Before the unsafe
handoff, the kernel must separately establish that no other CPU, shared-frame
reference, pin, mapping alias, DMA operation, device client, or other external
consumer can access the transferred ranges. The dedicated 16-page Buddy
page-table test also reports a writable+executable alias through Limine's
active HHDM. The detached candidate HHDM is RW/NX, but the active alias must be
hardened or removed from the access path before production Buddy use.

Phase C0 does not call `into_handoff_domain`, does not commit Buddy ownership,
and leaves PMM as the normal-boot allocator. Exact-commit CI and all QEMU
profiles must pass before proceeding to the irreversible commit design.


## 13. Phase C0.1 diagnostic candidate after #123

The #123 build reached normal QEMU and failed only at the final PMM token
quiescence gate. Source inspection shows that the detached critical candidate
page table remains live at that point. Its 512-frame workspace was allocated
from PMM and is retained for the later CR3 rollback test. The earlier
`reused_frames` and native detached paging fixtures also require explicit
release after their last use. Since `PhysicalFrameAccounting::is_quiescent()`
is defined as consistent accounting with zero allocated frame tokens, the
current gate cannot pass while these PMM-issued tokens remain live.

The C0.1 diagnostic candidate emits all gate inputs in `[PMM-LATE-CHECK]`,
including a failure bitmask and candidate table workspace counts. It preserves
the original fail-closed condition. It does not release the outstanding test
fixtures, change the gate's semantics, or commit Buddy ownership. The next
resource-lifecycle change must separately decide when the candidate root is
destroyed in normal boot and how the test-only CR3 rollback profile is kept
distinct from the production handoff checkpoint.


## 14. Phase C0.2 candidate — complete PMM test-token reclamation

Run `47672836317` on commit `5d55e55` reached the final normal-boot gate with
consistent accounting but 533 allocated tokens. The exact source inventory
accounts for these as 512 detached critical candidate page-table workspace
frames, 12 native detached page-table workspace frames, six native backing
frames, and three reused-frame smoke-test tokens.

The 21 non-candidate tokens now have explicit end-of-lifetime releases:
three reused smoke-test frames after their final HHDM inspection; the 12-frame
native detached table through its existing empty-root
`into_reclaimable_frames`/`release_all` contract after its last borrowed mapping
is removed; and six backing frames after both registered address spaces,
kernel-region mappings, and reservations have been destroyed.

For normal, IST1 and exception profiles, the critical candidate root is
rechecked as non-active, the builder is dropped, all 512 page-table frames are
zeroed through the active direct map, and every token is returned to PMM before
the strict final gate. The capacity remains 512; this change does not shrink
the design's bounded page-table workspace. It only returns its temporary
PMM-backed pages after the detached candidate has served its read-only audit.

The CR3 rollback-only profile is explicitly separate. It retains the candidate
root because the test must load it into CR3, verifies that exactly the 512
candidate tokens remain allocated after all other test fixtures are reclaimed,
and emits `quiescence=deferred`. It does not claim PMM quiescence and does not
authorize ownership transfer. Normal/IST/exception profiles must still pass
the unchanged zero-token PMM gate.

This is an unvalidated source candidate until exact-commit CI, ELF/ISO checks,
and every configured QEMU profile pass.


## 15. Phase C0.3 candidate — bounded free-frame workspace capacity

The first Phase C0.2 QEMU run on commit `47212d2` reached resource reclamation
and failed with `FreeStorageFull`. The allocator's caller-owned `free_storage`
and the distinct rollback `restored_free_storage` arrays each had only 64
slots. However, after returning the 21 native test-fixture tokens, normal boot
must also return all 512 frames in the detached candidate page-table pool.
At least 533 slots are therefore required for this known release batch.

The C0.3 candidate sizes both arrays to 640 `u64` entries: 512 candidate
frames + 21 earlier fixture frames + 107 bounded headroom. At 8 bytes per
entry, the two arrays occupy 10 KiB combined within the separately audited
64 KiB bootstrap stack. Their exact byte ranges continue to be registered as
permanent allocator-metadata reservations and included in the critical
mapping dependency audit. `free_storage_capacity` is still derived from
`free_storage.len()` rather than duplicated as an independent runtime value.

The allocator still rejects duplicate, foreign, unissued and already-free
frames. `FreeStorageFull` remains a hard error. This only corrects the
caller-provided bounded metadata capacity; it does not relax PMM accounting,
quiescence or ownership-transfer requirements.


## 16. Phase C1.0 accepted — final multi-zone ownership commit (CI #127)

The accepted C1.0 commit `2ab034e` (GitHub Actions #127) passes all four QEMU
profiles. Normal, IST and Exception consume PMM into a handoff domain, verify
that its accounting is unchanged and quiescent, revalidate the source-derived
zone plans and reservations, acquire a fresh zeroed claim set, and prepare all
57 zones in the statically reserved metadata arenas. The final preparation
occurs only after the last PMM consumer.

The prepared manager constructor validates the complete set before any
ownership state changes. Its infallible `commit()` moves every prepared zone
into the committed output prefix and publishes the domain `transferred` bit
once after the full prefix is initialized. There is no PMM restoration path
after this boundary. The kernel audits the committed manager, performs an
order-zero allocation, returns the move-only token through the same manager,
and verifies that all 64,790 frames are free again.

The manager is deliberately retained as a local value on the non-returning
bootstrap stack. This proves ownership and a bounded runtime allocation test,
but does not provide a synchronized system-wide allocator service. Publication,
synchronization, CPU-local access, interrupt safety and allocator lifetime
must be designed before other kernel subsystems use it.

Pre-commit errors in this first boot integration remain fail-stop: the handoff
is not committed and no second allocator is created, but the kernel does not
yet reconstruct a fallback PMM and continue. A later recovery phase must test
that path. After commit, all failures remain fail-stop under Buddy ownership;
PMM restoration is forbidden.

The dedicated CR3 rollback profile remains a test-only exception and does not
commit Buddy because its controlled transition must retain the PMM-owned
candidate root workspace. Normal, IST and Exception require the commit and
allocate/free markers; CR3 Rollback requires the separate rollback markers.


## 17. Phase C1.1 candidate — multi-order runtime validation and memory-map parity

The accepted C1.0 commit `2ab034e` (CI #127) transferred 57 source-derived
zones containing 64,790 frames in Normal, IST and Exception profiles. The
committed manager passed its audit and a real order-zero allocate/free probe.
The CR3 rollback profile remains a PMM-only test and intentionally does not
commit Buddy.

C1.1 extends the runtime probe to four simultaneous allocations of orders
0 through 3 (1 + 2 + 4 + 8 = 15 frames). Each token is checked against its
requested order and frame count; physical start addresses must align to the
allocation size; every live allocation range must be disjoint; aggregate live
accounting must equal 15 frames; and reverse-order release must restore the
complete free inventory and original largest free order. This verifies the
multi-order split/release/coalescing path without claiming long-running or
concurrent stress coverage.

The kernel now prints the complete source-derived zone plan (index, base,
frame count, order and class) for all profiles. The QEMU test verifies plan
count and frame sum against the existing Buddy batch preflight. After commit,
every zone's base, free frames, allocated frames and class are printed, and
the QEMU test verifies that the committed zone count and free-frame sum equal
the committed manager totals.

CI #127 reports 57 zones / 64,790 frames in Normal, IST and Exception, while
the CR3 rollback profile reports 56 zones / 64,805 frames. Kernel image pages
are 583 versus 567 respectively. The 16-page image-size difference and
15-frame inventory difference suggest a reservation/zone-boundary interaction,
but the exact cause is not asserted before the new per-zone inventory is
compared. No zone or frame count is hard-coded as a cross-profile invariant.

### W+X status

The active HHDM audit for the dedicated reserved Buddy test zone observes
16 writable, supervisor-only pages and 16 executable pages; the new report
counts the intersection explicitly as `wx`. These mappings are inherited from
the still-active Limine root. The candidate HHDM for the normal allocatable
ranges is separately audited RW/NX, but that does not remove the W+X alias in
the active root or prove whole-system W^X compliance. C1.1 reports the
provenance and scope honestly and does not patch active page tables in place.

The eventual W^X closure requires a complete candidate root covering all
required kernel, boot, reserved and allocatable ranges with role-derived
permissions; a verified activation sequence; correct local and remote TLB
invalidation; and proof that no writable executable alias remains. The current
single-BSP boot path has not yet completed that transition.

This C1.1 source candidate is not validated until exact-commit CI, ELF/ISO
checks, zone-inventory parity and all configured QEMU profiles pass.


## Phase C1.1.1 — explicit Buddy stress-token workspace type

The first C1.1 build (`30f2f70`) failed at kernel compilation with E0284
because `let mut stress_allocations = [None, None, None, None];` did not give
the compiler enough information to infer the `Option` payload. The corrected
candidate declares the array as
`[Option<memory::BuddyAllocation<'_>>; 4]`. This is the existing public
BuddyAllocation token type re-exported by `src/memory/mod.rs`; no allocator
semantics or runtime test expectations are changed.

The fix must still pass exact-commit CI before C1.1 can be accepted.


## Phase C1.1.2 — claimed-zone token type correction

The boot-time `boot_buddy_manager` is a multi-zone claimed Buddy manager.
Its `allocate(order, class)` API returns
`ClaimedBuddyZoneAllocation<'claim, 'workspace, 'set, 'source, S>`, and
`free` consumes that same token. The previous C1.1.1 annotation incorrectly
used the single-zone `BuddyAllocation` token.

The corrected kernel facade re-exports `ClaimedBuddyZoneAllocation` and the
stress array is annotated as
`[Option<memory::ClaimedBuddyZoneAllocation<'_, '_, '_, '_, _>>; 4]`.
The final source type parameter is inferred from the concrete manager's
underlying `BootloaderReclaimMap<S>`. No allocator behavior is changed.
Exact-commit CI is required to verify the compiler accepts the inferred
lifetime/type placeholders.


## Phase C1.2 — bounded-metadata failure semantics

C1.1.2 was accepted at commit `bad54aa67562af037646dcb9f75adb6343a89c5b`
(CI #130). Normal/IST/Exception profiles committed 58 zones and 64,792
frames. The four-order runtime stress test (Orders 0, 1, 2, 3; 15 frames)
passed alignment, disjointness, reverse release and full-coalescing checks.

The C1.2 candidate adds an integration test for a single 32-frame claimed
zone with three free-block metadata slots. It verifies invalid-order rejection,
missing-class exhaustion semantics, successful allocation of two Order-3
blocks, atomic `MetadataFull` rejection of a third block, unchanged accounting
on failure, and recovery to one fully coalesced Order-5 block after both live
tokens are released.

The `ClaimedBuddyZoneAllocation` API docs also contain a compile-fail example
showing that a token moved into `ClaimedBuddyZoneManager::free` cannot be
submitted a second time in safe Rust. This complements existing runtime tests
for stale duplicate tokens in the underlying Buddy allocator and foreign
claimed-token preservation.

No boot-time runtime behavior, active HHDM permissions, or CR3 activation
policy is changed in this phase. CI #130 still reports 16 RWX pages in a
reserved Limine-inherited active-HHDM test alias and `ACTIVATION-READINESS`
remains `NO-GO` because production rollback is not verified. Those remain
separate hardening gates.


## Phase C1.3 — HHDM W^X alias geometry (diagnostic-only candidate)

CI #131 (`cca1273e9999cc03382cd82a63c21f7227ce61e8`) passed the C1.2
metadata-exhaustion recovery test. Its boot diagnostics still report 16
writable+executable HHDM pages scoped to the reserved Buddy test zone. The
same static backing buffer is checked through the kernel-image virtual mapping
as RW/NX. The problem is an inherited HHDM physical alias, not a blanket
finding that all HHDM mappings are executable.

The C1.3 diagnostic candidate reports the exact physical and HHDM virtual
range, range length, distinct active leaf-entry count and minimum/maximum
leaf sizes. This distinguishes a single large-page leaf from a set of 4 KiB
leaves before any mutation is attempted.

No active page-table entry is changed in this stage. No CR3 transition is
added. A future remediation must separately prove active page-table-page
write ownership, large-leaf splitting, permission propagation, TLB/global/
PCID invalidation, SMP shootdown when applicable, and rollback. Until then,
W^X remains an open security item and production activation remains NO-GO.


## Phase C1.3.1 — NX transition preflight (diagnostic-only candidate)

CI #132 (`970bbff19832a6665185a816dd53c0ed88887172`) established that the
reserved 64 KiB HHDM test-zone alias is covered by 16 distinct 4 KiB leaves.
The physical range begins at `0xFE90000`; its HHDM virtual base is
`0xFFFF80000FE90000`.

The next candidate validates, without changing hardware state:
- NX capability and `EFER.NXE`;
- disabled maskable interrupts;
- unchanged physical identity and expected current permissions for all pages;
- a local invalidation plan covering each page, targeting the current PCID
  and including global translations.

No PTE is written and no TLB instruction is executed. This preflight is a
gate before the actual NX-only permission transaction is designed and tested.


## Phase C1.3.2 — complete active physical-alias inventory

The C1.3.2 candidate adds a read-only recursive walk of the active page-table
hierarchy. It collects every leaf mapping whose physical extent overlaps the
dedicated 16-frame Buddy test zone and records the leaf's virtual/physical
bases, page size, effective permissions, owning table-frame address, entry
index, and exact raw entry.

The boot audit proves that every target frame is covered by both its expected
kernel-image mapping and HHDM mapping, rejects user-accessible aliases, and
requires every executable alias to be a 4 KiB leaf. For each executable leaf,
it also verifies that the page-table page is reachable through a writable,
supervisor HHDM mapping that preserves physical identity. Executable large
leaves, duplicate executable leaf slots reached through multiple virtual
paths, malformed hierarchy entries, and insufficient inventory capacity are
rejected rather than partially processed.

The new `[BUDDY-PHYSICAL-ALIASES]` diagnostic reports the complete leaf-entry
count, HHDM and kernel-image coverage, executable/W+X counts, and distinct
writable leaf-table pages. This phase remains diagnostic-only: it does not
write active PTEs, execute TLB invalidation, switch CR3, or claim W^X has been
remediated. The next phase must implement and test an NX-only transaction with
exact-entry revalidation, all-alias invalidation, post-change verification,
and exact rollback.
