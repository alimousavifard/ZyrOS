# ZyrOS

**A New Kind of Operating System**
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system research and development project. Its
long-term direction is a small, modular system with an AI coordination service.
The AI service will remain outside the kernel; the kernel must boot and operate
without a network connection or AI model.

## Current status

**Development candidate:** 0.0.73 (generic detached page-table workspace candidate; PMM remains the normal-boot allocator; Buddy is not activated for normal boot; exact-commit CI pending; not a stable operating-system release)

**Last accepted milestone:** 0.0.72 — generic kernel frame provider; GitHub Actions #95 passed on commit `5ac8b3a` and produced the 0.0.72 ISO (1.43 MB) plus boot diagnostics (23.4 KB), per maintainer-provided result.

**Current test target:** x86-64 in QEMU

**Kernel language:** Rust (`no_std`)

**Current boot adapter:** Limine

ZyrOS is not based on UNIX, POSIX, Linux, or another existing operating-system
architecture. The current x86-64 and Limine setup is only the first development
platform. It is not a commitment to one CPU family or boot protocol.

This is an experimental kernel, not a usable desktop or mobile operating system.

## Current milestone

The kernel boots through the Limine adapter, validates the memory-map and HHDM
responses, and copies the normalized regions plus HHDM offset into a one-shot
ZyrOS-owned boot information snapshot. The memory allocator and later boot code
consume that snapshot rather than retaining Limine response pointers. The kernel
installs an IDT for CPU exception vectors 0-31 and runs a small physical frame
allocator with explicit frame ownership and bounded release/reuse. The x86-64
backend also accesses allocated frames through a bounded view of the bootloader-provided HHDM.
The generic memory core now defines validated virtual-to-physical page-mapping
descriptions and logical page permissions. The x86-64 backend can construct
multiple mappings in one detached hardware page-table hierarchy, independently
walk it to translate byte addresses and inspect effective permissions, remove
individual mappings, and reclaim empty intermediate tables for reuse. Normal
boot does not activate that hierarchy or modify the active address space.

The accepted 0.0.38 milestone synchronizes present-mapping and non-present
guard counts between the portable address-space registry and each detached
x86-64 page-table hierarchy. The accepted 0.0.39 milestone adds a third,
separate count for active intermediate page-table frames below each root. This
count is checked against the native hierarchy on attachment and before
registered operations; retirement is rejected until all intermediate branches
have been reclaimed. Mapped data frames remain caller-owned tokens and are not
transferred to the address-space registry.

The accepted 0.0.40 milestone adds an explicit reclamation handoff for a detached
page-table workspace. It requires zero mappings, zero guards, no active
intermediate branches, an empty root, allocator-owned frame tokens, and enough
bounded PMM reuse capacity before the workspace can be released. The handoff
consumes the detached builder and returns a handle that explicitly returns
every root and workspace frame token to the physical allocator. It does not
activate CR3, free mapped data frames, or establish active address-space
teardown.

At the 0.0.29 milestone, bootloader-reclaimable memory was admitted only after
the kernel proved that consumed Limine response pointers were cleared, the
kernel-owned bootstrap stack was active, every active page-table frame and
descriptor-table page was reserved, no LDT was active, RFLAGS.IF was clear, and
all reclaimable HHDM ranges were supervisor-writable. That milestone used the
Limine no-TSS entry state and IST=0; this is historical, not the current runtime
configuration. Version 0.0.33 replaces it with a kernel-owned GDT/TSS and a
dedicated Double Fault IST1 stack while keeping external interrupts and user
mode disabled.

For 0.0.30, the detached candidate now covers the complete currently required
kernel runtime: all linker-defined image pages, full descriptor-table and
runtime-object ranges, active page-table frames outside allocatable RAM, every
allocatable HHDM range, and every candidate page-table workspace frame. HHDM
mappings are RW/NX and supervisor-only; 2 MiB leaves are used when aligned,
with 4 KiB edge mappings. A physical-alias audit rejects writable HHDM aliases
of executable or intentionally read-only critical pages. Firmware, ACPI,
framebuffer, MMIO/device, reserved, and unknown ranges remain excluded unless
a later subsystem explicitly requires them. The candidate remains detached and
CR3 is not changed.

The kernel now also switches from Limine's temporary entry stack to a
64 KiB page-aligned ZyrOS-owned bootstrap stack in an assembly entry trampoline
before any Rust code executes. The linker exports the exact stack bounds, the
image audit treats it as a distinct writable segment, and the detached mapping
candidate assigns every stack page the supervisor RW/NX `KernelStack` policy.



For 0.0.31, ZyrOS performed a read-only activation rehearsal and recorded a
candidate CR3 value without writing it. At that milestone it verified the
Limine no-TSS/IST=0 entry state and inactive-LDT contract. Version 0.0.33
supersedes that runtime assumption by installing a kernel-owned GDT/TSS and
using IST1 for Double Fault entry.

The accepted 0.0.32 milestone adds a guarded post-switch rollback path. A separate
`qemu-cr3-rollback-test` build arms the old CR3, loads the detached candidate,
and deliberately raises #UD. The common exception dispatcher restores the old
CR3 before serial diagnostics, applies the required non-global and global TLB
invalidation, and verifies that the observed CR3 matches the saved value. The
maintainer confirmed the Build and QEMU workflow passed. The normal kernel build
still does not activate the candidate; the readiness report remains NO-GO because
production switching still requires broader exception, SMP, interrupt, and
process-isolation guarantees.

The accepted 0.0.33 milestone copies the active Limine GDT into kernel-owned storage,
preserves active CS/SS descriptors and selector indices, clears an obsolete
in-table TR slot when present, appends and loads a 64-bit TSS, configures RSP0
and a dedicated 16 KiB IST1 stack, and assigns IST1 to the Double Fault
IDT gate. A separate QEMU build routes INT3 through IST1 and verifies that the
exception frame resides inside the dedicated stack. The maintainer confirmed that the Build, normal boot, exception, IST1, and CR3 rollback CI workflow passed. It does not enable external interrupts or CPL3.

The accepted 0.0.34 milestone adds an explicit volatile zero-fill operation to an
exclusively borrowed HHDM frame window. The physical-frame allocator still
does not clear allocations automatically: callers must explicitly clear a
frame before exposing its contents to a less-trusted consumer. QEMU now seeds
and verifies every byte of one allocated frame, then leaves that test frame
clean for subsequent paging tests.

The accepted 0.0.35 milestone adds a detached-only `protect_4k` operation for changing
the writable and NX bits of an existing 4 KiB leaf. It preserves the physical
translation and mapping count, verifies the resulting effective permissions,
and attempts to restore the original leaf if verification fails. It returns
`None` for missing mappings, rejects non-canonical addresses, and refuses to
reinterpret a 2 MiB leaf as a 4 KiB page. The QEMU smoke test exercises RW/NX -> RO/NX -> RX -> RW/NX on a
detached test mapping. This is page-table construction testing, not a live
protection transition: no active root is modified and no TLB invalidation is
performed. Callers remain responsible for auditing physical aliases before
allowing executable permissions.

The accepted 0.0.36 milestone adds detached 4 KiB guard reservations. A guard
leaf uses a software marker while remaining non-present to hardware; mapping,
translation, permission changes, and ordinary unmapping cannot silently cross
or replace it. Explicit release reclaims empty intermediate tables, and a
registered address space cannot be retired while guards remain. The maintainer
reported a successful Build and QEMU boot-test workflow; these remain detached
software lifecycle checks, not live stack guards.

The accepted 0.0.37 milestone extends the existing shared kernel-region
transaction with optional leading and trailing guard pages. The region registry
reserves the entire guarded interval, installs matching non-present guard
markers in both detached roots before mapping, verifies both markers during
unmap preflight, and releases them only after all mapped pages have been
removed. Failures that cannot restore both roots retain an Inconsistent region
record. The maintainer reported successful Build and QEMU boot-test CI. No
active root or TLB state is modified.

The accepted 0.0.38 milestone makes guard reservations part of the portable
address-space lifecycle record rather than relying only on the x86-64 adapter.
The registry now accounts for present mappings and non-present guards
independently, rejects retirement while either count is non-zero, and exposes
both counts in its read-only snapshot. The registered x86-64 adapter commits
guard reservations only after native page-table success and rolls back the
native marker if the registry commit fails. Guard release follows the reverse
transaction and restores the marker if registry accounting cannot be committed.
The adapter verifies both counts on attach and before every operation. These
changes remain limited to detached page tables; they do not switch CR3, perform
TLB invalidation, or establish production process isolation.

The memory core consumes only the `MemoryRegionSource` interface. It does not
depend on Limine's ABI or numeric memory-map type values. The active architecture
backend supplies the physical frame granularity.

The virtual-memory module defines architecture-neutral address types, page sizes,
logical permissions, and one-page mapping descriptions. The x86-64 backend
inspects the active CR3 hierarchy read-only, translates addresses, handles 4 KiB,
2 MiB and 1 GiB pages, and reports effective permissions. It also constructs
multiple detached 4 KiB mappings in a caller-provided bounded pool of
allocator-owned page-table frames. Intermediate tables are shared across
mappings where possible. An independent walker validates byte offsets,
effective permissions, unmapped pages, duplicate-map rejection, workspace
exhaustion, and non-canonical addresses. The builder can unmap individual 4 KiB
pages, reclaim empty intermediate tables, and reuse their bounded workspace
slots. The detached root is not loaded into CR3 and active page tables are not
modified.

The allocator:
- Uses Limine `Usable` regions plus `ReclaimedBootloader` regions admitted only after the complete 0.0.29 readiness audit.
- Excludes the union of all active physical-memory reservations, rounding partial-page claims outward to the allocator's frame size.
- Reports original usable frames, unreserved reclaimed-bootloader frames, and bootloader frames retained by reservations separately.
- Skips physical address zero and aligns ranges to the supplied frame size.
- Returns move-only physical-frame ownership tokens and supports bounded release/reuse. Frames are not automatically zeroed; each consumer must initialize them before use or cross-domain exposure.
- Does not create page tables or own virtual-memory mappings. The current x86-64 backend accesses allocated frames through the bootloader-provided HHDM; the generic memory core remains unaware of that mapping.
- Does not use `ExecutableAndModules`, ACPI, ACPI NVS, reserved, bad-memory, framebuffer, or unknown regions. `BootloaderReclaimable` stays unavailable until the audited map transition.

## Build the kernel

```bash
bash scripts/build.sh
```

The ELF kernel is written to:

```text
target/x86_64-unknown-none/release/zyros-kernel
```

## Build and test an ISO (Linux/WSL)

```bash
bash scripts/make-iso.sh
bash scripts/test-qemu.sh
```

The normal QEMU smoke test checks Limine memory-map/HHDM response revision and
pointer validation, capture into a ZyrOS-owned boot snapshot, snapshot-copy
contract failures, physical-memory reservation ordering and overlap handling, selective
bootloader-reclaim map conversion, handoff-readiness checks, retained active
page-table/descriptor/TSS reservations, allocator exclusion of reserved frames,
physical-frame allocation,
release/reuse, bounded workspace exhaustion, bounded read/write access through
the boot-provided direct map,
portable virtual-memory mapping validation, read-only inspection of the active
x86-64 page tables, and construction plus hardware-style translation of five
detached native 4 KiB page-table mappings across shared and newly allocated
table branches. It also checks non-zero page offsets, mixed effective
permissions, detached 4 KiB permission transitions and their rollback/error
contracts, guarded shared kernel-region lifecycle checks, unmapped pages, duplicate-map rejection, bounded-workspace
exhaustion, non-canonical address rejection, leaf unmapping, empty-table
reclamation, and subsequent table-frame reuse. The 0.0.30 path additionally
constructs borrowed 2 MiB HHDM leaves, verifies 2 MiB unmap/remap and
first/middle/last translations, audits all allocatable HHDM pages at 4 KiB
granularity, and checks every candidate page-table workspace frame through the
candidate HHDM. The detached root is not activated. Version 0.0.31 adds a read-only activation rehearsal; version 0.0.32 adds a QEMU-only post-switch exception rollback probe; the accepted 0.0.33 milestone adds kernel-owned descriptor tables and IST1 testing while keeping normal boot address-space activation disabled. The address-space registry tests cover bounded creation, monotonic
identifiers, mapping accounting, ready/retired transitions, retirement guards,
destruction, registry-slot reuse, exclusive single-record leases, and safe
simultaneous leases of two distinct records. The
x86-64 `RegisteredAddressSpace` adapter now synchronizes that portable record
with detached native page tables. A QEMU test maps the same virtual address
to different physical frames in two independent roots, verifies that the
translations differ, and confirms that unmapping one space does not affect the
other. These roots remain detached; no CR3 switch or active CPU isolation is
claimed. The x86-64 kernel-mapping adapter can install one supervisor-only
high-half 4 KiB mapping into two distinct detached address spaces using the
same physical backing frame and permissions, with rollback if the second
install fails. The bounded kernel-region registry reserves non-overlapping
contiguous virtual intervals, rejects conflicting physical aliases, and applies
multiple 4 KiB pages transactionally to both roots. The accepted 0.0.37 milestone also
allows a region to declare a leading and/or trailing guard page; overlap checks
include those pages, paired guard markers are installed before mapping, and
unmap preflight verifies both roots before changing either. A failed rollback
poisons the region reservation. Each root retains separate page-table
structures; no CR3 switch or active mapping is performed.

The x86-64 activation-preflight module reads CR0, CR3, CR4, and EFER without
changing them, captures the current IDTR/GDTR, and checks the complete linker-
defined image plus explicit runtime dependency pages against a detached
candidate. The candidate includes the full IDT/GDT ranges, an optional real TSS,
the boot snapshot, allocator object and metadata workspace, and all allocatable
HHDM ranges. The HHDM uses 2 MiB leaves where alignment permits and 4 KiB leaves
for edges or pre-existing critical pages. QEMU audits every 4 KiB sub-page for
physical identity, supervisor-only access, writable data access, and NX, then
checks that every candidate page-table workspace frame is reachable through
the candidate HHDM. A real 2 MiB mapping is also unmapped and remapped before
its first/middle/last translations are checked. The candidate remains detached:
ZyrOS still does not write CR3, change paging control registers, or invalidate
TLB entries, and this milestone does not claim process isolation.

CI also builds a separate
`qemu-exception-test` kernel, triggers `INT3`, and verifies that vector 3 is
reported. Diagnostic logs are written under `build/`.

## Project rules

- Keep the kernel small and the boot path deterministic.
- Do not adopt UNIX/POSIX semantics as an architectural requirement.
- Keep boot-protocol details inside boot adapters.
- Keep architecture-specific details inside architecture backends.
- Do not add a universal abstraction layer before a second implementation
  or a concrete requirement exists.
- Do not reclaim active bootloader dependencies, `ExecutableAndModules`, ACPI, NVS, device, or unknown memory; only unreserved `BootloaderReclaimable` pages may enter PMM after the complete handoff audit.
- Do not modify active page tables or load a new CR3 in this milestone; mapping, unmapping, activation preflight, and table reclamation operate on detached candidates only.
- Keep address-space identity and lifecycle bookkeeping platform-neutral; the registry must not imply that an address space is active or own architecture-specific page tables.
- Do not assume arbitrary physical addresses are mapped.
- Keep virtual-memory descriptions architecture-neutral; only architecture backends may translate them into hardware page-table entries.
- Access only PMM-allocated `Usable` or verified `ReclaimedBootloader` frames through a validated platform mapping view.
- Release a frame only after all uses and mappings to it have ended.
- Do not put AI in the kernel.
- Do not make boot depend on the internet or the project website.
- Every milestone must have a reproducible test.

See `docs/ARCHITECTURE.md` and `docs/ROADMAP.md`.


## 0.0.21 milestone

The x86-64 backend can build a bounded set of critical kernel sentinel pages
inside an empty detached root, using borrowed active physical pages and
role-specific supervisor permissions. The read-only preflight verifies every
supplied sentinel. This is not a complete kernel mapping and is not activation
permission: full kernel image/stack/boot/allocator/device/per-CPU coverage is
still required.


## 0.0.22 regression fix

The native detached page-table smoke test now uses the intended 12-frame
workspace. In 0.0.21 the test comment and expected result assumed that only
two table frames remained before requesting a new branch requiring three
frames, but the actual workspace capacity was 20. That made the expected
`TableWorkspaceExhausted` result impossible on the QEMU paging layout.

The test now verifies before the attempted mapping that fewer than three
table frames remain, prints the available count, and then checks that the
failed mapping leaves the page-table hierarchy and mapping count unchanged.
This is a test-fixture correction; it does not activate the detached root or
change CR3.


## 0.0.23 — Kernel image mapping audit

The linker now exports the page-aligned boundaries of the kernel's four
loadable permission regions: executable text, writable Limine requests,
read-only data, and writable data/BSS. The x86-64 backend validates the
segment order and page-rounded ranges, then walks every 4 KiB page through the
active page-table inspector. It requires supervisor-only mappings and the
minimum access required by each ELF segment, while reporting the actual
writable, executable, and W+X page counts.

This makes the complete kernel image visible to the memory subsystem without
changing the active page tables. It is an inventory step, not proof that a
replacement address space is ready: the full boot stack, bootloader response
objects, allocator metadata, all required HHDM ranges, device mappings, and
per-CPU state still need separate treatment. No CR3 switch or TLB operation
is introduced.


## 0.0.24 — Complete linker-defined kernel image mapping set

The kernel now iterates without allocation over every 4 KiB page covered by
the validated linker-defined text, Limine request, read-only data, and writable
data/BSS segments. Each page is assigned an explicit mapping role and added to
a bounded list of required mappings. The detached x86-64 candidate reproduces
the complete linker-defined image with RX text, RO/NX boot-request and
read-only pages, and RW/NX writable data. Runtime stack, IDT, GDT, and one
HHDM page-table-access page are added when they are not already covered by an
image page. The candidate is checked against the active mappings page by page.

This is still not a complete replacement address space. The full bootstrap
stack extent, Limine response objects, allocator metadata, complete HHDM,
device mappings, and per-CPU state remain outside this milestone. The
candidate remains detached; ZyrOS does not write CR3 or invalidate TLBs.


## 0.0.25 — Owned bootstrap stack

The x86-64 entry point is now a small assembly trampoline. It disables maskable
interrupts, clears the direction flag, switches RSP to a dedicated 64 KiB
page-aligned stack, aligns the stack for the System V AMD64 call boundary, and
only then calls the Rust kernel entry. The previous reliance on the stack
provided by Limine ends before Rust code starts.

The linker exports the stack start/end/top symbols and asserts its exact size
and page alignment. The kernel image inventory now treats the bootstrap stack
as a fifth, distinct segment; all of its pages are audited and included in the
detached candidate with supervisor RW/NX permissions. QEMU verifies that the
active RSP lies inside the exported stack bounds in both normal and controlled
exception boot runs.

This is still only a bootstrap stack for the current single-CPU kernel. It is
not a per-CPU stack system, interrupt stack table, task stack allocator, or
proof that every future address-space dependency is present. The detached root
remains inactive and CR3 is not changed.


## 0.0.26 — Copy boot responses into a ZyrOS-owned snapshot

The current boot protocol inventory contains two response objects consumed by
the kernel: Limine's memory-map response (including its entry-pointer array and
individual entries) and its HHDM response. The boot adapter validates response
revisions, pointer alignment and ranges, memory-map entry count, null pointers,
region lengths, address overflow, ordering, overlap, and the HHDM offset's
non-zero 4 KiB alignment.

A one-shot boot capture copies the normalized memory regions into a fixed
1024-entry ZyrOS-owned BSS buffer and copies the HHDM offset as a scalar. The
copy path independently checks capacity, non-empty ranges, overflow, ordering,
and overlap. `BootInfoSnapshot` retains only an immutable slice into kernel-owned
storage and the scalar HHDM offset. The snapshot is deliberately non-Copy and
is moved into the single physical-memory allocator. After the copy, both
response-pointer fields in the Limine request records are cleared and verified
null; no Limine response or entry pointer remains retained by the kernel. The
Limine adapter is private to the boot module.

The normal and controlled-exception QEMU tests require snapshot-capture and
copy-contract markers. Synthetic checks cover successful copying, undersized
workspace rejection without writes, empty regions, address overflow, and
overlapping regions. Bootloader response memory is not reclaimed or reused;
this milestone only removes ZyrOS's runtime dependency on those response
pointers after capture. The detached candidate remains inactive and no CR3 or
TLB operation is introduced.


## 0.0.27 — Inventory active paging and runtime memory dependencies

The kernel now performs a bounded, read-only walk of the complete active x86-64
page-table hierarchy rooted at CR3. Every distinct page-table frame is recorded
with its paging level; repeated references at the same level are deduplicated,
while cross-level aliases and insufficient caller storage are rejected.

The inventory is checked against the normalized boot memory map. A page-table
frame marked `Usable` is rejected because the physical frame allocator could
otherwise issue it. Bootloader-reclaimable and other protected frames are
reported separately. Every table frame must also have an exact supervisor HHDM
translation.

The kernel additionally audits HHDM coverage for every `Usable` and
`BootloaderReclaimable` memory region, using the active mapping size to avoid
needlessly walking every 4 KiB page inside large mappings. The physical frame
allocator object and its free-frame metadata workspace are verified to reside
inside the ZyrOS-owned bootstrap stack with supervisor RW/NX permissions.

This is a read-only dependency inventory. It does not reclaim bootloader memory,
modify active page tables, write CR3, invalidate TLBs, or activate a detached
address space. Rust compilation and normal/controlled-exception QEMU execution
must pass in GitHub Actions before this milestone is considered complete.

## 0.0.28 — Physical memory ownership and reservations (completed)

The memory core defines stable physical reservation records with owner,
purpose, and descriptive lifetime metadata. The fixed-capacity registry allows
nested claims by the same owner, rejects conflicting owners, and makes the PMM
exclude every frame touched by a reservation. The kernel records the complete
image, bootstrap stack, boot snapshot, active page-table frames, IDT/GDT, and
allocator metadata before PMM initialization. This milestone passed CI, as
confirmed by the project maintainer.

## 0.0.29 — Bootloader memory lifecycle (completed)

The kernel now audits the dependencies that may still reside in Limine's
`BootloaderReclaimable` regions before admitting any such memory to the PMM.
The audit requires reservations for all active page-table frames, IDT/GDT, and
an optional active TSS; it rejects active LDT state and unknown-owner claims
inside reclaimable memory. It also verifies HHDM coverage is supervisor-only
and writable.

After the audit succeeds, a separate `ReclaimedBootloader` map classification
allows only unreserved pages from `BootloaderReclaimable` regions to enter the
PMM. Active dependencies remain excluded by the existing reservation ledger.
The PMM reports original usable frames, reclaimed bootloader frames, and
reservation-excluded frames separately. `ExecutableAndModules`, ACPI, NVS,
reserved, bad-memory, framebuffer, and unknown memory classes remain
non-allocatable.

This milestone does not modify active page tables, change CR3, invalidate
TLBs, start APs, or activate a detached address space. The project maintainer
confirmed that Build and QEMU GitHub Actions succeeded on the corrected 0.0.29
commit.


## 0.0.30 — Complete detached kernel address space (accepted)

The 0.0.30 candidate builds a separate supervisor-only kernel root from the
linker-defined image, full descriptor/runtime-object ranges, and every
allocatable HHDM region. It uses 2 MiB HHDM leaves where alignment permits and
4 KiB leaves for edges or pre-existing critical pages. It audits every 4 KiB
sub-page against the active root and verifies that every candidate page-table
workspace frame is reachable through the candidate HHDM.

This remains a detached candidate: CR3 is not written, TLBs are not invalidated,
and no privilege-level or interrupt transition is attempted. The project
maintainer confirmed successful Build and QEMU boot-test CI on the exact pushed
0.0.30 commit.


The 0.0.41 candidate adds a read-only reclaimability audit and an integrated
registered-address-space destruction transaction. The registry record remains
occupied until all page-table frame tokens are accepted by the PMM. A failed
live-mapping preflight returns the original adapter unchanged. Mapped data
frames remain caller-owned. This remains detached-root reclamation only; it
does not tear down an active CR3 root or provide TLB shootdown/SMP guarantees.

The 0.0.41 milestone adds a destruction transaction for a fully detached,
registered address space. It rejects destruction while mappings, guards, or
intermediate branches remain; preserves the registry record during table-frame
reclamation; and removes the record only after all page-table frame tokens have
been returned to the PMM. This does not implement active-root teardown.

The accepted 0.0.42 milestone adds a bounded, platform-neutral shared
physical-frame registry. The registry owns each physical-frame token, issues
non-copyable references, and returns the frame to the PMM only after the final
reference is released. A failed final release preserves both the frame token
and reference for retry. The accepted 0.0.43 milestone adds registered-address-space
`map_shared_4k` and `unmap_shared_4k` operations: each successful mapping owns
one explicit reference token, mismatched tokens cannot remove another frame,
and the final mapping release returns the frame to the PMM. Callers must retain
the returned token until unmapping. Failed map operations preserve a token
when the page-table state cannot prove the leaf absent. These operations still
apply only to detached roots; active-root TLB shootdown, SMP synchronization,
and context switching remain future work.

The accepted 0.0.44 milestone adds a capability-gated x86-64 TLB invalidation
planner and local executor for page, PCID, and all-context scopes. Normal boot
runs pure policy tests and a local code-page invalidation smoke test (INVLPG,
and INVPCID type 0 when supported). The executor is local-CPU only and does
not provide SMP shootdown.

The accepted 0.0.45 milestone adds read-only CPUID identity, feature, and logical
processor topology discovery. It reports APIC/x2APIC support but does not
enable either controller or start secondary processors. The QEMU CI target
continues to use one virtual CPU.

The accepted 0.0.46 milestone assigns monotonically unique identities to
physical-frame allocators instead of deriving identity from caller-owned
workspace addresses. It adds a regression test for zero-length workspaces and a
CI check that rejects ELF load segments marked both writable and executable.
GitHub Actions #62 passed on commit `b8da991`.

The accepted 0.0.47 milestone introduces `PhysicalMemoryDomain`, a non-cloneable claim
that owns the normalized memory-map source and is consumed by exactly one
physical-frame allocator. A `PhysicalMemoryDomainOwner` permits only one claim,
and its borrow is retained by the allocator and its frame tokens. Creating the
claim is an explicit unsafe operation: the platform/boot layer must prove that
no independently-created owner manages overlapping allocatable physical ranges.
This prevents accidental duplication through safe constructors; it is not a
runtime global range-arbitration registry.


The accepted 0.0.48 milestone initializes the 64 KiB bootstrap stack with a known pattern
in the assembly entry trampoline, measures conservative stack high-water usage,
and checks a 256-byte bottom canary-zone canary plus a 2 KiB minimum headroom before
bootloader-memory reclaim and activation preflight. The QEMU script requires the
new stack-audit markers. CI artifact naming is derived from Cargo package version
instead of a stale hard-coded release number. This is diagnostic hardening, not
a hardware-unmapped guard page; the live bootloader page tables are not modified.


## Memory-core extraction (0.0.49 accepted)

The first extraction moves the platform-neutral physical-frame allocator,
normalized memory-map types, reservation registry, shared-frame registry, and
virtual-memory mapping descriptions into the standalone `zyros-memory-core`
`no_std` crate. The kernel keeps compatibility module paths under
`crate::memory`. The address-space lifecycle registry and bootloader-reclaim
admission adapter remain kernel-side for now because their current internal
state transitions and verified-audit handoff are coupled to architecture
code. Host unit tests exercise the extracted crate independently of QEMU.


## Buddy allocator primitive (0.0.50 accepted)

The memory-core crate adds an allocation-free, fixed-capacity binary buddy
allocator for one contiguous, naturally aligned, power-of-two-sized zone. It
uses caller-provided free-block slots and an allocation bitmap, returns
move-only block tokens, splits larger blocks, and coalesces free buddies. It is
additive: the boot path continues to use the existing physical-frame allocator
until the new primitive has broader tests and a zone-management adapter.

The constructor is unsafe because the caller must ensure exclusive ownership
of the represented physical range. The allocator does not map, clear, or
dereference physical addresses.

## Multi-zone buddy composition (0.0.51 accepted)

The memory-core crate now adds `BuddyZoneManager`, which composes multiple
independently constructed buddy allocators. All zones must use the same minimum
frame size and cover disjoint physical ranges. Each zone carries an opaque,
caller-defined `BuddyZoneClass`; the portable core does not assign
architecture-specific meaning to those classes.

Allocation searches matching zones globally and selects the smallest available
free-block order, using the lowest physical base as a deterministic tie-breaker.
A metadata-exhausted zone is skipped when another matching zone can satisfy the
request. Release routes a move-only allocation token back to the allocator that
issued it. The manager also reports per-zone and aggregate frame counts.

The manager is still an additive primitive: callers must split arbitrary usable
memory-map ranges into naturally aligned power-of-two zones, supply independent
metadata workspaces, and establish exclusive ownership before constructing each
underlying allocator. It does not replace the production PMM or change the boot
path.


## Memory-map-to-zone planning (0.0.52 accepted)

The platform-neutral memory core now contains `MemoryMapZonePlanner`. It
validates an ordered, non-overlapping normalized memory map and an ordered
reservation source, admits only `Usable` and already-audited
`ReclaimedBootloader` ranges, excludes physical frame zero, rounds region
boundaries inward, and rounds reservation ranges outward to complete frames.
Different reservation owners that touch the same allocation frame are rejected,
even when their byte ranges do not overlap.

Each remaining free segment is decomposed greedily into naturally aligned,
power-of-two-sized `MemoryZonePlan` descriptors, bounded by a caller-selected
maximum buddy order. `MemoryZoneClassPolicy` lets the platform adapter assign
opaque classes to usable and reclaimed-bootloader memory without hard-coding
architecture-specific DMA semantics in the portable core.

Planning is two-pass and does not partially modify the caller's output when
validation fails or its fixed-capacity output slice is too small. It does not
claim physical ownership, create buddy metadata workspaces, instantiate
`BuddyAllocator`, or change the production PMM or boot path. The platform
adapter must still establish exclusive ownership before using any plan with
the unsafe buddy constructor.


## Buddy/PMM integration validation (0.0.53 accepted)

The memory core now exposes a checked metadata-sizing interface on each
`MemoryZonePlan` and an explicit unsafe `into_buddy_allocator` bridge. The
bridge verifies that the plan's frame count agrees with its order, then forwards
the range to the existing buddy constructor. It does not convert a descriptive
plan into an ownership token: the caller must still independently prove
exclusive ownership and dedicate the supplied workspaces.

Cross-component host tests compare the exact set of frames admitted by the
reservation-aware physical-frame allocator with the frames admitted by a
multi-zone Buddy manager built from the same planner output. The test runs the
PMM and Buddy phases sequentially over synthetic addresses, never concurrently,
and verifies that the reserved frame is absent, all remaining frames are
allocated exactly once, and all Buddy allocations can be returned. The existing
PMM remains the production boot allocator; the boot path and active address
space are unchanged.


## Buddy plan geometry hardening (0.0.54 accepted)

Each `MemoryZonePlan` now retains the exact frame size used by the planner.
`byte_length` and `end_address_exclusive` reject a different frame size, and
the plan-to-buddy bridge returns `BuddyAllocatorError::FrameSizeMismatch`
before touching allocator metadata if the caller supplies a mismatched size.

A new unsafe `into_buddy_zone` bridge preserves the plan's opaque
`BuddyZoneClass` automatically while constructing the allocator. This reduces
the chance that platform code accidentally registers a zone under the wrong
class. The caller remains responsible for exclusive physical-range ownership
and dedicated workspaces; this candidate does not replace the production PMM
or activate Buddy in the boot path.


## Physical-address reachability zones (0.0.55 accepted)

The memory core adds `MemoryZoneAddressClassPolicy` and
`MemoryMapZonePlanner::plan_with_address_classes`. The policy defines two
exclusive, frame-aligned physical-address limits and caller-selected classes
for the three resulting address bands, separately for usable and verified
reclaimed-bootloader memory. The planner splits allocatable segments at those
boundaries before emitting naturally aligned buddy-zone plans.

`BuddyZoneManager::allocate_below_address_limit` and
`allocate_with_constraints` can then select only zones whose complete physical
range ends at or below a device's exclusive address ceiling. A wider-address
device may use all lower-address zones; the manager does not require a single
exact class for that case.

For example, a platform could choose exclusive limits of `1 << 24`
(16 MiB) and `1 << 32` (4 GiB), then assign three classes to each admitted
memory kind:

```rust
let policy = MemoryZoneAddressClassPolicy::new(
    1u64 << 24,
    1u64 << 32,
    [dma24, dma32, normal],
    [reclaimed_dma24, reclaimed_dma32, reclaimed_normal],
);
```

A device with a 24-bit address mask requests allocations below the first
limit; a 32-bit device requests allocations below the second limit and can use
both lower bands.

These APIs classify physical reachability only. They do not prove DMA cache
coherency, IOMMU configuration, memory pinning, bus-address translation, or
device ownership. No DMA buffer API, device driver, boot-path switch, or
production PMM replacement is introduced in this candidate.


## DMA physical-allocation constraints (0.0.56 accepted)

The memory core adds `DmaAllocationConstraints` for bounded contiguous Buddy
allocations. Callers can request a power-of-two physical start alignment, an
exclusive physical-address ceiling checked against the allocation end, a
power-of-two non-crossing boundary, and a maximum contiguous allocation size.
The `BuddyZoneManager::allocate_with_dma_constraints` API combines these
requirements with an optional exact zone class. Unlike the earlier whole-zone
address filter, this API can allocate a low-address block from a zone whose
complete range extends above the device's address ceiling.

The constraints apply to the actual power-of-two block returned by Buddy. The
allocator checks each candidate free block before mutating metadata and keeps
its existing fixed-capacity return-slot invariant. Invalid builder inputs are
rejected before allocation. This is still only a physical-placement contract:
it does not configure cache coherency, IOMMU, bus-address translation, pinning,
scatter/gather, device ownership, or hardware DMA engines. The production PMM
and boot path remain unchanged.


## DMA buffer ownership lifecycle (0.0.57 accepted)

The platform-neutral memory core now provides a move-only `DmaBuffer` token
with CPU-owned and device-owned states. Wrapping an existing Buddy allocation
revalidates its physical range against the requested DMA placement constraints
and returns the original allocation token if validation fails.

A CPU-owned buffer can be handed to a specific device with an explicit
transfer direction (`ToDevice`, `FromDevice`, or `Bidirectional`). A borrowed,
non-copyable device view exposes the physical range and transfer metadata.
Returning to CPU ownership is an unsafe operation whose contract requires
verified device completion, appropriate memory ordering and cache maintenance,
and teardown of any platform-specific mappings that still permit device access.

This is an ownership state machine only. It does not perform cache operations,
IOMMU setup, bus-address translation, pinning, mapping, or device programming.
The production PMM and kernel boot path are unchanged.


## DMA platform mapping contracts (0.0.58 accepted)

The portable memory core now distinguishes CPU physical addresses from
device-visible bus addresses with `DmaBusAddress`. `DmaBusConstraints` applies
alignment, exclusive address ceiling, non-crossing boundary, and maximum
transfer-size rules in the bus-address domain, independently of the existing
physical `DmaAllocationConstraints`.

A `DmaDeviceBufferView` can produce a lifetime-bound `DmaMapRequest`.
`DmaPlatformMapping` records the physical request, device-visible bus range,
mapping kind (`Direct`, `BusTranslated`, or `Iommu`), and an opaque platform
handle. Mapping construction validates bus-range overflow and the requested
bus constraints; identity mappings must preserve the physical start address.
A failed construction returns the platform handle for cleanup.

The unsafe `DmaPlatformOps` contract defines map, direction-aware sync for
device, sync for CPU, and unmap operations. Implementations must guarantee
that the device sees exactly the requested physical range, perform the
architecture-specific cache and ordering work, and preserve a live mapping
token if unmap fails. The sync and unmap calls are themselves unsafe: callers
must prove the device is in the required pre-transfer or quiescent state. The
portable core provides no hardware implementation.
The production PMM, kernel boot path, and actual device DMA remain unchanged.


## DMA mapping failure and recovery contracts (0.0.59 accepted)

The DMA platform contract now specifies resource behavior on every failure
path. A failed `map_for_device` must leave no partially-created device mapping
or platform resource active. If `DmaPlatformMapping::new` rejects a mapping
after the adapter has created a platform resource, the adapter must recover
the resource token from `DmaMappingBuildError` and release it before returning
an error.

A failed `sync_for_device` or `sync_for_cpu` must preserve the active mapping.
The caller must not start the device after a failed pre-transfer sync, and
must keep the device quiescent after a failed CPU synchronization while
retrying or arranging safe teardown. Failed unmap continues to return the
still-live mapping token for retry.

Host tests inject map, bus-constraint validation, device-sync, CPU-sync, and
unmap failures and assert that mapping resources are either retained for a
safe retry or fully released. No hardware DMA backend is included.


## Direction-aware DMA synchronization semantics (0.0.60 accepted)

`DmaTransferDirection` now exposes `device_reads_buffer`,
`device_writes_buffer`, and `requires_sync_for_cpu`. The portable API makes
the access pattern explicit: `ToDevice` means the device reads but does not
write the buffer; `FromDevice` means the device writes but does not read the
buffer; `Bidirectional` means both.

Pre-transfer `sync_for_device` remains required for all directions, but the
platform adapter must apply direction-appropriate cache maintenance and
ordering. Post-transfer `sync_for_cpu` is required only for `FromDevice` and
`Bidirectional`; it must not be called for `ToDevice`. `DmaPlatformMapping`
exposes its direction and the post-transfer CPU-sync requirement directly.

The mock platform and tests now follow these rules, including a direction
matrix and a negative test for CPU synchronization on a `ToDevice` mapping.
This remains a portable contract: no architecture-specific cache operation
or real DMA hardware backend is implemented.


## DMA mapping lifecycle state machine (0.0.61 accepted)

Each validated DMA mapping now carries an explicit lifecycle state:
`Mapped`, `DeviceReady`, `InFlight`, `DeviceComplete`, or `CpuVisible`.
Checked transitions record successful pre-transfer synchronization, device
start, confirmed device completion, and post-transfer CPU synchronization.

A mapping cannot be unmapped while `InFlight`. `FromDevice` and
`Bidirectional` mappings cannot be unmapped after device completion until
CPU synchronization succeeds. `ToDevice` mappings do not require post-transfer
CPU synchronization. Failed synchronization and failed unmap preserve the
prior state so callers can retry safely.

The platform trait contract requires implementations to update state only
after successful operations and to reject unmap when `can_unmap()` is false.
The state machine records caller/driver assertions; it does not independently
observe hardware completion or prove that a device is quiescent.


## Boot contract-test modularization and implementation traceability (0.0.62 accepted)

The QEMU-executed portable contract tests have been moved from the kernel entry
source into `src/boot/contract_tests.rs`. Their call order, success/failure
diagnostics, and execution during the existing boot smoke test are unchanged.
The normalized boot memory-map report now lives in
`src/boot/diagnostics.rs`, keeping boot diagnostics beside the boot adapter.

A new implementation matrix distinguishes code that is active in the normal
boot path from detached page-table facilities, host-tested portable contracts,
and capabilities that are not implemented. A CI metadata check now verifies
that package versions, candidate status, roadmap, and release notes stay
consistent. GitHub Actions #81 passed on commit `522f022` (maintainer-provided
result). This refactor does not activate a detached page-table root, replace
the boot PMM with Buddy, or add a scheduler, drivers, or hardware DMA backend.


## Live Buddy zone-planning audit (0.0.63 accepted)

The boot path now runs the platform-neutral Buddy zone planner against the
active PMM's normalized memory map and the same reservation registry used by
the PMM. A no-workspace summary reports the number of planned zones, total
planned frames, largest zone, and maximum order. Boot continues only when the
planner's total frame inventory exactly matches the active PMM and the frame
size agrees.

This is an integration audit, not a Buddy allocator activation: it does not
construct Buddy allocators, transfer physical-range ownership, or replace the
active `PhysicalFrameAllocator`. The purpose is to prove live map/reservation
parity before any ownership handoff is attempted. GitHub Actions #83 passed on
commit `6455fb6` and produced the 0.0.63 ISO plus boot diagnostics.

## PMM frame-accounting and token-quiescence audit (0.0.64 accepted)

The PMM exposes a read-only `PhysicalFrameAccounting` snapshot. It checks the
invariant that every distinct frame ever issued is either represented by a
live frame token or held in the bounded reuse workspace. The QEMU boot smoke
test checks both a quiescent state after returning tokens and a non-quiescent
state while tokens are live. This is token accounting only: it does not prove
that mappings, aliases, DMA references, or other external uses have been
removed, and it does not by itself transfer physical-memory ownership to Buddy.
GitHub Actions #84 passed on commit `b856677` and produced the 0.0.64 ISO (1.42 MB)
and boot diagnostics (23.2 KB).

## Checked PMM-to-domain handoff (0.0.65 accepted)

The portable PMM can now be consumed into a `PhysicalMemoryHandoffDomain` only
when its accounting snapshot is consistent and no PMM-issued frame tokens remain
outstanding. A refused handoff returns the original allocator in
`PhysicalFrameHandoffFailure`, allowing recovery and retry. A successful handoff
preserves the original one-shot domain claim, memory-map source, reservation
source, frame size, and accounting snapshot. The handoff domain can regenerate
zone plans from those exact sources, and it can return its domain parts to rebuild
a PMM during a controlled rollback.

The transition is explicitly unsafe because PMM token accounting cannot prove
that page-table mappings, direct-map aliases, shared-frame references, DMA
operations, or device accesses have ended. The host integration test uses a
synthetic, never-mapped range and checks PMM-to-domain transfer, plan parity,
Buddy allocation parity, and release ordering. The normal boot path still uses
the original PMM; no Buddy allocator is activated in normal boot.


## Exact source-derived Buddy zone-plan validation (0.0.66 accepted)

The handoff domain can now validate a complete caller-supplied zone-plan slice
against the exact normalized memory map, reservation source, frame size,
maximum order, and zone-class policy retained from the PMM. Validation checks
that every descriptor matches the deterministic source-derived sequence, that
the plan count is exact, and that the aggregate planned frame count equals the
PMM accounting inventory. The operation is allocation-free and read-only.

This is an inventory-integrity gate, not an ownership token. It does not by
itself prevent duplicate plan consumption or prove external mappings or device
activity are quiescent. GitHub Actions #86 passed on commit `5e86916` and
produced the 0.0.66 ISO (1.42 MB) and boot diagnostics (23.2 KB), per
maintainer-provided result. The normal boot path continues to use the PMM.

## Exclusive Buddy zone claims (0.0.67 accepted)

The handoff domain can now create one validated `BuddyZonePlanClaimSet` over a
complete source-derived plan slice and caller-owned atomic claim bitmap. The
claim set is exclusive per domain, and each plan index can have only one live
claim. A successful Buddy construction consumes that claim permanently. A
`ClaimedBuddyAllocator` retains the claim-set borrow and commits the domain's
one-shot owner. Its allocation tokens also retain that borrow, so dropping the
allocator wrapper while a token remains cannot release the domain owner. Failed
Buddy construction releases its uncommitted plan bit so the caller can retry or
return the domain to a PMM before any successful construction.

The accepted 0.0.67 milestone adds host integration tests for duplicate and
distinct claims, workspace validation, failed-construction retry, cross-zone
free rejection, allocation-token lifetime, and rollback refusal after commit.
GitHub Actions #87 passed on commit `519fbf4` and produced the 0.0.67 ISO
(1.42 MB) and boot diagnostics (23.2 KB), per maintainer-provided result. It is
not normal-boot Buddy activation. The unsafe PMM-to-domain handoff still
requires the platform to prove that page mappings, aliases, shared references,
DMA operations, and device accesses are quiescent. The caller must retain the
validated claim set while constructing all planned zones. A committed zone
claim is deliberately fail-closed: dropping the allocator does not reopen the
physical range, so an accidental drop may leak capacity rather than permit a
second owner.

## Domain-bound multi-zone Buddy manager (0.0.68 accepted)

The accepted 0.0.68 milestone adds `ClaimedBuddyZoneManager`, which composes
multiple `ClaimedBuddyAllocator` values only when they originate from the same
validated handoff-domain claim set, use the same frame size, and cover disjoint
physical ranges. Allocation uses global best fit across matching zone classes
and preserves physical DMA placement constraints. Move-only manager allocation
tokens retain the underlying domain claim and are routed back to their
originating zone; failed or foreign releases return the original token.

GitHub Actions #88 passed on commit `d62348d` and produced the 0.0.68 ISO
(1.42 MB) and boot diagnostics (23.2 KB), per maintainer-provided result. The
manager is not connected to the normal boot allocator path and does not provide
an IOMMU/cache-coherency backend or prove external CPU/device quiescence.

## Buddy metadata and multi-zone accounting audit (0.0.69 accepted)

The candidate adds a read-only `BuddyAllocator::audit` operation. It checks
zone geometry, bitmap padding, allocated-frame counters, free-block alignment
and bounds, free-block overlap, coverage of every unallocated frame, and the
reserved metadata capacity needed to return all live allocation tokens.
`ClaimedBuddyZoneManager::new` rejects a zone whose initial audit fails;
`ClaimedBuddyZoneManager::audit` revalidates source-derived zone geometry,
claim-set identity, disjoint ranges, each zone's internal audit, and checked
aggregate accounting.

Host integration tests are added for a two-zone, 16-frame domain through
complete allocation and reverse-order release cycles, with an audit after every
operation. A QEMU normal-boot contract test is added for the same portable
PMM-handoff, claim, manager, allocate, audit, and release path against synthetic
physical ranges only. GitHub Actions #90 passed on commit `57e06e0` and produced the 0.0.69 ISO
(1.42 MB) plus boot diagnostics (23.3 KB), per maintainer-provided result. No
synthetic physical address is mapped or dereferenced, and the normal boot
allocator remains PMM.

This audit is diagnostic, not a lock or synchronization mechanism. It requires
exclusive access to the manager and does not establish hardware DMA completion,
cache coherency, IOMMU mappings, or production Buddy activation. The accepted
0.0.69 milestone also exposes `ClaimedBuddyZoneManager` through the kernel
memory facade so the QEMU contract can compile against the public kernel API.


## Frame-granular claimed Buddy allocation API (0.0.70 accepted)

The candidate adds `ClaimedBuddyZoneManager::allocate_frame` and
`free_frame` as a frame-granular adapter over the existing order-zero
multi-zone allocation path. `ClaimedBuddyPhysicalFrame` is a move-only token
that retains the underlying domain claim and reports the physical start
address, frame size, and one-frame extent. A failed or foreign release returns
the original frame token in `ClaimedBuddyPhysicalFrameFreeError`, allowing it
to be retried through the originating manager.

The kernel memory facade re-exports the frame token and release-error types.
Host integration tests cover class filtering, exact order-zero geometry,
accounting before and after release, and preservation of foreign tokens. The
QEMU contract test exercises the same API using synthetic addresses only; it
never maps, clears, or dereferences them. This is a kernel-facing allocation
contract, not activation of Buddy in the normal boot allocator. PMM remains the
active boot allocator, and zeroing, mapping, pinning, TLB maintenance, DMA
coherency, and device quiescence remain separate responsibilities.


## Common physical-frame backend contract (0.0.71 candidate)

The candidate introduces `PhysicalFrameBackend` as a static, frame-granular
contract implemented by both the existing `PhysicalFrameAllocator` (PMM) and
the detached `ClaimedBuddyZoneManager`. Each implementation retains its own
concrete move-only frame token and error types. `PhysicalFrameToken` exposes a
physical start address, while `PhysicalFrameReleaseFailure` guarantees that a
failed release returns the original token for retry or recovery.

`PhysicalFrameBackendAccounting` normalizes frame size, total inventory, live
allocations, and immediately available frames. For PMM, availability includes
never-issued and reusable frames; for Buddy, it is the free-frame count. The
contract is exercised through one generic host test and one QEMU boot contract
against synthetic physical ranges. This is an abstraction and parity milestone,
not a switch of the normal boot allocator: PMM remains active, Buddy remains
detached, and mapping, zeroing, pinning, TLB maintenance, DMA coherency, and
external device quiescence remain separate responsibilities. The common
allocation method is intentionally unconstrained; zone-class and DMA-placement
requests remain backend-specific until a separate capability contract is needed.


## Generic kernel frame provider (0.0.72 accepted)

The accepted 0.0.72 milestone adds a kernel-side `KernelFrameProvider` adapter over the
shared `PhysicalFrameBackend` contract. It preserves backend-specific move-only
tokens and release errors, validates frame geometry and normalized accounting,
and provides an explicit unsafe zero-fill operation through the active HHDM.
`DirectMapView::view_frame` now accepts any `PhysicalFrameToken`, while its
exclusive borrow still prevents release of the token during the frame window.

The normal QEMU boot contract exercises the provider against a real PMM frame,
checks the zeroed first and last bytes, and verifies that allocation accounting
is restored after release. GitHub Actions #95 passed on commit `5ac8b3a` and
produced the 0.0.72 ISO (1.43 MB) plus boot diagnostics (23.4 KB), per the
maintainer-provided result. This is an adapter milestone, not a page-table
allocator switch: PMM remains the normal boot allocator, Buddy remains detached,
and no CR3 activation or SMP/TLB guarantee is introduced.


## Generic detached page-table backend (0.0.73 candidate)

The 0.0.73 candidate parameterizes `DetachedPageTable` over any
`PhysicalFrameToken`, while preserving the existing PMM token as its default
type so current callers and the PMM-specific `RegisteredAddressSpace` remain
source-compatible. Mapping and verification now accept the backend token type.
The builder exposes a backend-neutral empty-workspace preflight and an unsafe
consuming handoff that returns the still-owned tokens to the caller; it does
not free them or infer backend provenance.

`KernelFrameProvider::free_frame_workspace` releases a returned workspace
through the exact backend instance and preserves the rejected token plus slot
index on failure. A compile-time generic contract probe checks page-table
construction, map, verify, unmap, and workspace handoff for an arbitrary
`PhysicalFrameBackend`. The real QEMU smoke test exercises workspace release
against the active PMM/HHDM. Buddy-backed page-table construction remains
compile-time only because no Buddy frame range has yet been admitted and
audited in the active HHDM.

PMM remains the normal boot allocator. `RegisteredAddressSpace`, activation,
CR3/TLB lifecycle, and the existing reclamation handle remain PMM-specific.
This milestone does not activate Buddy, does not switch page-table allocation
in normal boot, and does not claim SMP safety or production address-space
activation.
