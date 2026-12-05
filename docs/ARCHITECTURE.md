# ZyrOS — Architecture Notes (0.0.73 candidate)

## Current milestone

0.0.34 added explicit physical-frame zeroing through the HHDM without
changing allocator ownership or active paging state. The accepted 0.0.35
milestone adds verified permission changes to detached 4 KiB page-table leaves.
The maintainer reports that 0.0.36 passed Build and QEMU boot-test CI; it adds
detached guard-page markers and reclamation without modifying active roots.
The accepted 0.0.37 milestone composes those markers with shared kernel-region
transactions across two detached address spaces. The accepted 0.0.38 milestone
extends the portable address-space lifecycle record to account for both present
mappings and non-present guard reservations. The accepted 0.0.39 milestone
adds an independently synchronized count of active intermediate page-table
frames below each detached root. The accepted 0.0.40 milestone adds a checked,
explicit reclamation handoff for a fully empty detached page-table frame
workspace. The accepted 0.0.41 milestone adds registered detached address-space
destruction with a retryable page-table-frame reclamation transaction. The
accepted 0.0.42 milestone adds a bounded shared-physical-frame reference
registry. The accepted 0.0.43 milestone connects that registry to registered detached
address spaces through explicit 4 KiB shared-map and shared-unmap operations.
Each successful mapping returns a non-copyable reference token that the caller
must retain until unmapping. These operations do not switch CR3, invalidate
TLBs, or provide SMP synchronization. The accepted 0.0.44 milestone adds a separate capability-gated local TLB
invalidation planner/executor; it does not wire invalidation into detached
mapping APIs or provide remote shootdown. The accepted 0.0.45 milestone adds
read-only CPUID identity, feature, and topology discovery without enabling
APIC/x2APIC. The accepted 0.0.46 milestone hardens physical-frame allocator
identity and adds an ELF load-segment W+X policy check in CI; GitHub Actions #62
passed on commit `b8da991`. The accepted 0.0.47 milestone introduces a
non-cloneable physical-memory domain claim consumed by one allocator; GitHub
Actions #63 passed on commit `db3d6dd`. The accepted 0.0.48 milestone adds bootstrap-stack watermark and canary-zone
diagnostics without modifying active page tables; GitHub Actions #64 passed on
commit `7183275` (maintainer-provided result). The accepted 0.0.49 milestone extracts
platform-neutral memory primitives into a separate `no_std` crate and adds
host-side unit tests; GitHub Actions #65 passed on commit `63ad8f2` (maintainer-provided result). The accepted 0.0.50 milestone adds an independent fixed-capacity buddy allocator primitive; GitHub Actions #66 passed on commit `7cbc801` (maintainer-provided result). The accepted 0.0.51 milestone composes multiple independent buddy zones; GitHub Actions #67 passed on commit `113b01c` (maintainer-provided result). The accepted 0.0.52 milestone adds a platform-neutral planner that decomposes validated memory-map ranges into aligned buddy-zone descriptors while excluding active reservations; GitHub Actions #68 passed on commit `c362b64` (maintainer-provided result). The accepted 0.0.53 milestone adds a plan-to-buddy constructor bridge, bounded metadata sizing, and sequential host-side parity tests between the reservation-aware PMM and Buddy zones; GitHub Actions #69 passed on commit `b37b6d9` (maintainer-provided result). The accepted 0.0.54 milestone binds the exact frame size into every zone plan and adds class-preserving BuddyZone construction; GitHub Actions #70 passed on commit `b0a5924` (maintainer-provided result). The accepted 0.0.55 milestone adds address-reachability band planning and allocation filters; GitHub Actions #71 passed on commit `03588c5` (maintainer-provided result). The accepted 0.0.56 milestone adds bounded DMA physical-allocation constraints; GitHub Actions #72 passed on commit `25d55ff` (maintainer-provided result). The accepted 0.0.57 milestone adds a platform-neutral DMA buffer ownership lifecycle contract; GitHub Actions #73 passed on commit `7f3218d` (maintainer-provided result). The accepted 0.0.58 milestone separates physical and bus-address domains and defines an unsafe platform DMA operations contract. The accepted 0.0.59 milestone hardens mapping and synchronization failure semantics; GitHub Actions #75 passed on commit `a3d2657` (maintainer-provided result). The accepted 0.0.60 milestone makes transfer-direction cache synchronization requirements explicit; GitHub Actions #76 passed on commit `c5bdfb5` (maintainer-provided result). The accepted 0.0.61 milestone introduces an explicit DMA mapping lifecycle state machine; GitHub Actions #78 passed on commit `95a4bd9` (maintainer-provided result). The accepted 0.0.62 milestone extracts boot contract tests and boot diagnostics into dedicated modules and adds an implementation-status matrix. GitHub Actions #81 passed on commit `522f022` (maintainer-provided result). This refactor does not change the active memory-management path.

The kernel currently boots through a Limine boot adapter on the x86-64 QEMU
development target. The adapter validates the memory-map and HHDM responses,
then copies their useful values into a ZyrOS-owned boot snapshot. The memory
core and physical frame allocator consume only that normalized snapshot and
retain no Limine response pointers.

## What exists now

- A freestanding `no_std`, `no_main` Rust kernel.
- Limine protocol markers and base revision 5, isolated in the boot layer.
- A linker script with separate page-aligned ELF load segments; the Limine
  request page is writable so the bootloader can populate response pointers
  without sharing a page with executable code.
- A minimal 16550-compatible COM1 serial writer in the x86-64 backend.
- A QEMU debug-console marker for early boot diagnostics.
- Read-only CPUID identity and feature discovery for the bootstrap logical processor, including APIC/x2APIC capability and topology leaves 0x1F/0x0B with a legacy fallback. This inventory does not enable an interrupt controller or start secondary processors.
- A private Limine-specific boot adapter that validates the memory-map and
  HHDM response revisions, pointer alignment/ranges, nested memory-map entry
  pointers, lengths, address overflow, ordering, overlap, and reclaimable-range
  alignment.
- ZyrOS-owned `MemoryRegion`, `MemoryRegionKind`, and `MemoryRegionSource`
  definitions in the platform-neutral memory core.
- Translation of Limine numeric region types into ZyrOS-owned region kinds.
  Unknown source-specific values are preserved as `Unknown(value)` and are
  never considered allocatable.
- A one-shot `BootInfoSnapshot` that copies up to 1024 normalized memory
  regions into kernel-owned BSS and retains the HHDM offset as a scalar. No
  Limine response or entry pointer escapes the boot capture function.
- A minimal IDT with 32 exception gates. Gate selectors use the active CS
  value; ZyrOS does not install a new GDT in this milestone.
- Assembly exception stubs normalize error-code and no-error-code stack layouts
  before calling a non-returning Rust diagnostic handler.
- A separate `qemu-exception-test` build that deliberately triggers `INT3`
  (vector 3); the normal kernel does not deliberately raise exceptions.
- A physical frame allocator that depends only on `MemoryRegionSource`, a
  supplied `FrameSize`, and caller-owned reuse metadata; it does not import
  boot-protocol or CPU-specific types.
- Move-only `PhysicalFrame` ownership tokens. `free_frame` consumes a token,
  verifies that it belongs to the allocator, and returns it to the bounded reuse
  workspace without mapping or touching the frame contents.
- A checked detached page-table reclamation handle. It consumes an empty
  detached builder only after verifying zero mappings, zero guards, no active
  intermediate branches, an empty root, allocator ownership for every token,
  and sufficient bounded reuse capacity. The handle explicitly returns the root
  and all workspace frame tokens to the PMM; mapped data frames remain caller-owned.
- A QEMU smoke test that allocates, releases, reuses, and reallocates three
  distinct physical frames, plus a synthetic test for a full reuse workspace.
- A copied HHDM offset in `BootInfoSnapshot` and an x86-64 direct-map view that
  performs bounded volatile reads/writes and explicit full-frame zero-fill on an
  allocated `Usable` frame. The QEMU test seeds and verifies every byte. This
  consumes the bootloader's existing mapping; it does not create or modify
  page tables. Allocator-issued frames are not automatically zeroed.
- Architecture-neutral virtual-memory descriptors: `VirtualAddress`,
  `PhysicalAddress`, `PageSize`, `PagePermissions`, and `PageMapping`.
- Validation of page-size shape, address alignment, address-range overflow,
  non-empty permissions, and the common writable-plus-executable prohibition.
- A read-only x86-64 active page-table inspector that reads CR3, detects four- or
  five-level paging, walks 4 KiB/2 MiB/1 GiB mappings, and reports effective
  writable/executable/user permissions.
- A detached x86-64 page-table builder that uses a caller-provided bounded pool
  of allocator-owned 4 KiB table frames. It creates supervisor-only 4 KiB leaves
  and borrowed 2 MiB leaves, shares existing intermediate tables, and allocates
  new table branches only when needed. A caller-owned activity bitmap tracks
  active table frames. `unmap_4k` and `unmap_2m` remove leaves, then reclaim empty
  intermediate tables toward—but never including—the root. Reclaimed slots can
  be reused by later mappings. The independent walker verifies byte-address
  translations, effective permissions, unmapped pages, duplicate-map rejection,
  workspace exhaustion, and non-canonical addresses. It does not activate the
  hierarchy or modify the current CR3.
- QEMU checks that the active HHDM maps an allocated frame to its expected
  physical address, the kernel entry is executable and supervisor-only, and
  detached multi-mapping translations preserve offsets and effective
  permissions. Duplicate mappings and insufficient table-frame workspace are
  rejected. QEMU also removes all test mappings, checks mapping counters and
  missing-page behavior, verifies all empty intermediate tables are reclaimed,
  and reuses the reclaimed frames for a fresh mapping. No active page-table
  entry is modified.

## Memory boundary

The memory core has one deliberately small input contract:

```rust
pub trait MemoryRegionSource {
    fn region_count(&self) -> usize;
    fn region_at(&self, index: usize) -> Option<MemoryRegion>;
}
```

A boot adapter or another future source can implement this contract. The
current Limine adapter is one implementation, not part of the memory core.

The architecture backend supplies the frame granularity. The current x86-64
backend uses 4 KiB base frames. A future architecture may select a different
supported granularity without changing the memory-region model or the allocator
algorithm.

`FrameSize` and `PageSize` are deliberately separate concepts. A physical
allocator issues allocation units; a mapping descriptor describes the granularity
of one virtual mapping. A backend must ensure that the physical range actually
covers the requested mapping size and that the hardware supports that page size.

The HHDM offset remains in the Limine boot adapter. The x86-64 backend turns
that offset into a bounded view over allocated usable frames. The generic memory
core does not know the HHDM ABI or page-table layout.

The virtual-memory contract uses ZyrOS-owned address and permission types. It
validates mapping descriptions but does not determine canonical-address rules,
physical address width, supported page sizes, cache attributes, or hardware page
table bits. Those checks belong to the architecture backend. Constructing a
`PageMapping` does not install a mapping or transfer ownership of physical memory.

The x86-64 inspector is deliberately read-only. It consumes the active CR3
hierarchy and the current Limine HHDM; it does not own the bootloader's page
tables, change CR3, or invalidate TLB entries.

The detached page-table builder is the first ZyrOS-owned page-table writer. It
writes only to allocator-owned table frames through the active HHDM. It constructs
4 KiB leaves and borrowed 2 MiB leaves in a separate hierarchy. Intermediate
tables are shared when mappings occupy the same virtual-address branch; new
branches consume frames from a caller-provided bounded pool. A parallel
caller-owned activity bitmap tracks which table-frame slots are currently
reachable. `unmap_4k` and `unmap_2m` clear their leaf entries and reclaim empty
intermediate tables from the leaf toward the root. The root is retained.
Reclaimed table frames remain owned by the builder's workspace and may be reused
for later mappings; backing physical memory remains owned by the caller and is
not freed by unmapping. The independent walker checks 4 KiB and 2 MiB
translations and effective permissions. A request that needs more table frames
than the pool contains is rejected before a new parent branch is published. It
does not activate the hierarchy, change CR3, invalidate TLBs, or alter any
active Limine mapping.

## Address-space lifecycle boundary

The platform-neutral memory core now includes an `AddressSpaceRegistry` backed
by caller-provided `AddressSpaceSlot` storage. It assigns monotonically
increasing IDs, tracks `Building`, `Ready`, and `Retired` states, records
mapping-count changes reported by a backend, refuses retirement while mappings
remain, and allows a retired record to be destroyed. Registry slots can be
reused, but IDs are not. The QEMU smoke test covers bounded capacity, ID
monotonicity, mapping-count underflow, state-transition validation, retirement
guards, destruction, and slot reuse.

This is lifecycle bookkeeping only. It does not create or own page tables,
switch CR3, invalidate TLBs, release backing frames, or prove that reported
mapping counts match hardware state. An architecture backend must report a
mapping change only after the corresponding mapping operation succeeds.

No universal page-table backend trait is introduced. A second architecture
implementation will justify a shared interface only when a concrete need exists.

This milestone does not introduce a generic plugin system, a universal HAL,
or a new boot framework.

## Physical frame allocator constraints

- Only regions normalized as `MemoryRegionKind::Usable` are eligible.
- Physical address zero is skipped.
- Region starts are rounded up and region ends down to the supplied frame size.
- Bootloader-reclaimable, ACPI-reclaimable, ACPI NVS, reserved, bad memory,
  executable/modules, framebuffer, reserved-mapped, and unknown regions remain
  unavailable.
- The allocator issues frames from usable regions and can reuse released
  frames from caller-provided metadata storage.
- The reuse workspace is bounded. If it is full, a failed release returns the
  still-owned frame token to the caller.
- `PhysicalFrame` is a move-only ownership token; its address is exposed for
  platform code, but it is not a dereferenceable virtual pointer.
- The caller must ensure all uses and mappings have ended before releasing a
  frame. The allocator does not map, clear, or dereference frame contents.
- The allocator takes ownership of its normalized memory-region source (the
  non-Copy boot snapshot cannot back a second PMM) and exclusively borrows the
  caller-owned reuse workspace and immutable reservation source. It does not
  reclaim or overwrite bootloader-owned structures.
- Ownership tokens carry the allocator's borrow lifetime and an allocator
  identity derived from the borrowed workspace, preventing tokens from being
  used with another live allocator instance.

The reuse workspace is supplied by the caller as a mutable slice of physical
address metadata. This avoids a heap dependency and avoids fixing the workspace
size in the memory core. The current kernel smoke test supplies a small stack buffer; a later
memory-management milestone may provide a larger workspace.

## What does not exist yet

- A ZyrOS-owned active virtual-memory mapping engine, CR3 switch, or TLB
  shootdown. The current mapping/unmapping writer still operates on detached
  test hierarchies only.
- A heap allocator.
- A scheduler, processes, threads, or system calls.
- External IRQ routing, APIC/PIC setup, interrupt-controller drivers, or a
  general-purpose interrupt subsystem.
- Device discovery or general-purpose drivers.
- A filesystem, networking, graphics, user interface, or application runtime.
- An AI service or agent runtime.
- An AArch64, RISC-V, or embedded architecture backend.

The bootloader still provides the initial execution environment, including
long mode, initial page tables, a bootstrap stack, the active GDT, and (for the
current Limine target) the HHDM used by the x86-64 direct-map view. ZyrOS
reads the active CS selector for IDT gates and does not replace the GDT yet.

## Design constraints

1. Keep the kernel small and the boot path deterministic.
2. Keep the kernel independent of UNIX/POSIX design assumptions.
3. Keep boot-protocol details inside boot adapters.
4. Keep CPU-specific details inside architecture backends.
5. Keep virtual-memory mapping descriptions platform-neutral and hardware
   page-table operations platform-specific.
6. Add abstractions only when they isolate a real dependency or enable a
   concrete second implementation.
7. Validate bootloader-provided structures before using them.
8. Never activate a newly built page-table hierarchy until the kernel can prove
   that required kernel, stack, direct-map, and device mappings are preserved.
9. Keep future services outside the kernel wherever practical.
10. Do not make boot or basic operation depend on the network, `zyros.ir`, or an
    AI model.

## Detached page-table frame reclamation (0.0.40 candidate)

A detached hierarchy can be consumed for reclamation only after all present
mappings and guard reservations are removed, all intermediate branches have
been reclaimed, the root is empty, every workspace slot still contains an
allocator-issued token, and the PMM reuse workspace can accept the complete
batch. The unsafe handoff requires the caller to prove that the candidate root
was never loaded into CR3 and that no CPU or external code retains a reference
to its table frames. `ReclaimedPageTableFrames` then explicitly returns the root
and workspace tokens to the allocator. Mapped backing frames are not included.
This does not provide active-root teardown, TLB invalidation, or production
address-space destruction.

## Portability strategy

The first target remains x86-64 in QEMU. Future ports will add separate
architecture backends (for example AArch64 or RISC-V) and boot adapters as
needed. Generic memory logic must not contain assumptions about a particular
boot protocol or CPU page size. A single binary is not expected to run on
incompatible CPU instruction sets.


## Registered native address-space boundary

The x86-64 backend now provides `RegisteredAddressSpace`, which composes one
portable `AddressSpaceRegistry` record with one detached native
`DetachedPageTable`. The adapter holds an exclusive handle to its individual
registry slot while attached, checks that the registry mapping count matches
the native hierarchy, and commits count changes only after successful native
map/unmap operations.
A failed map commit attempts to remove the just-created leaf before returning.

The adapter supports `Building` and `Ready` records for mapping operations,
allows transition to `Ready`, and permits retirement only when the registry
reports zero mappings. A retired record rejects new mappings. Missing-page
unmaps do not change accounting. The QEMU test covers successful mapping,
duplicate-map rejection without count drift, byte-offset translation,
read-only/supervisor permissions, missing-page unmap, retirement guard,
successful removal, retirement, and rejection of a post-retirement map.

This is a backend composition boundary, not an active process address space.
The page-table root remains detached. The adapter does not write CR3, switch
address spaces, invalidate TLBs, own mapped backing frames, or free physical
frames. After the adapter is dropped, the caller still explicitly returns
page-table frame tokens to the physical allocator. The portable registry
continues to contain no x86-64 or Limine types.


## Concurrent detached address spaces

The portable registry now supports exclusive mutable handles to individual
records. `lease_mut` borrows one record, while `lease_two_mut` safely borrows
two distinct records by splitting the caller-owned slot slice. Asking for the
same identifier twice is rejected. These handles permit two x86-64
`RegisteredAddressSpace` adapters to remain attached simultaneously without
requiring unsafe aliasing or a heap.

The QEMU test constructs two distinct detached page-table roots and attaches
them to two different registry records at the same time. It maps the same
virtual address in both roots, but uses different allocator-owned physical
backing frames. The independent walkers must return the corresponding
different physical addresses. The test then removes the mapping from the
first root and confirms that the second root's mapping and registry count
remain unchanged. Both records are independently transitioned through
`Building -> Ready -> Retired`, destroyed after their mappings reach zero, and
their page-table frame tokens are explicitly returned after the adapters drop.

This demonstrates independent detached translation structures and
bookkeeping. It is not yet active CPU-enforced process isolation: neither
root is loaded into CR3, no context switch occurs, and no TLB invalidation or
shootdown mechanism exists. The generic registry and record handles remain
platform-neutral; the native page-table roots remain owned by the x86-64
backend and caller-supplied frame workspaces.


## Read-only address-space activation preflight

The x86-64 backend now snapshots CR0, CR3, CR4, and EFER. It validates the
currently active long-mode paging prerequisites, including protected mode,
paging, supervisor write-protect, PAE, long-mode-active, NX-enable, the active
root address, and the CPU-reported physical-address width. It also records
paging depth and whether PCID, global pages, SMEP, and SMAP are enabled.

The activation preflight compares a detached candidate against a small explicit
set of critical addresses in the active root: kernel entry code, the exception
dispatcher, the stack page containing the byte below current RSP, the beginning and end of the IDT and GDT, and
the HHDM mapping of the active page-table root. It checks physical targets and
effective writable/executable/user permissions. The active Limine HHDM may
be RWX under the boot protocol, so the candidate policy is intentionally
stricter: kernel code RX and stack/HHDM RW/NX. Descriptor-table sentinel
pages retain their active writability (they may share a page with other data)
but are forced NX and remain supervisor-only. Descriptor-table register
values are read with SIDT and SGDT; none of these instructions changes CPU
state.

Through 0.0.20 the QEMU test deliberately supplied an empty detached candidate
and expected the preflight to reject it. In 0.0.21 the test instead populates
the explicitly listed sentinel pages and requires the preflight to pass. This
still does not claim that the candidate is a complete kernel address space or
that a CR3 transition is safe. The sentinel list is not an exhaustive inventory
of kernel globals, all stack pages, boot responses, allocator mappings, device
mappings, per-CPU data, or all other state needed after a switch.

No CR3 write, CR0/CR4/EFER update, INVLPG, INVPCID, TLB shootdown, or address-space
activation is implemented in this milestone.


## Shared kernel mapping contract (0.0.18)

The x86-64 backend defines `SharedKernelMapping` for one supervisor-only,
readable 4 KiB mapping in the canonical high half. Applying it to two distinct
`RegisteredAddressSpace` instances installs the same virtual-to-physical
mapping and logical permissions in both detached roots. The backing frame is
borrowed; the caller remains its owner until all participating mappings have
been removed.

The pair operation checks that both roots use the same paging depth and
physical-address width. The first mapping is rolled back if the second install
fails. Pair removal first verifies that both translations match the descriptor;
if the second removal fails, the adapter attempts to restore both mappings and
reports a rollback failure if it cannot re-establish the invariant.

This is shared mapping semantics and shared physical backing, not shared
intermediate page-table memory. Each address space owns its own page-table
frames and can be modified independently. Sharing mutable page-table branches
would require a separate ownership, synchronization, and invalidation design
and is intentionally out of scope. The roots remain detached: this module
does not write CR3, switch address spaces, or invalidate TLB entries.


## Shared kernel region management (0.0.19)

The x86-64 backend now provides a bounded `KernelMappingRegionRegistry` over
caller-owned slots. A `KernelMappingRegion` describes a contiguous interval of
4 KiB supervisor pages with one permission policy. Regions are validated for
four- or five-level canonical high-half placement, alignment, non-empty size,
and address-range overflow. Virtual intervals may not overlap. Physical
aliases may overlap only when their permission policies are identical, which
prevents a read-only or executable alias from silently changing the policy of
the same backing bytes.

A region record moves through `Reserved -> Mapped -> Reserved`. Mapping and
unmapping operate page-by-page across two distinct detached address spaces.
The caller supplies the physical-frame ownership tokens in page order; the
frames must be contiguous and remain caller-owned. The region manager rolls
back previously installed or removed pages when a later page operation fails.
If rollback cannot restore both roots, the record becomes `Inconsistent` and
cannot be released or reused. A mapped region cannot be released.

The region registry does not allocate frames, own page tables, activate roots,
write CR3, or invalidate TLB entries. The two address spaces still have
independent intermediate page-table structures. This is transactional mapping
metadata and detached page-table composition, not an active kernel address
space shared by running tasks.


## Borrowed active physical pages

The x86-64 backend provides `BorrowedPhysicalFrame`, a non-owning proof derived
from a 4 KiB sub-page of a supervisor-only mapping observed by the active
`PageTableInspector`. It records the source virtual page, physical page base,
and effective source permissions. The proof is lifetime-bound to the inspector
borrow but does not pin memory or prevent external page-table mutation.

`DetachedPageTable::map_borrowed_4k` installs a leaf using this proof without
requiring an allocator-issued `PhysicalFrame`. The requested writable and
executable permissions may not exceed the effective permissions of the active
source mapping. The normal W^X validation in `PageMapping` remains in force.
The page-table writer itself is shared with the owned-frame mapping path, so
both paths use the same bounded preflight, intermediate-table allocation,
commit ordering, and rollback behavior.

This is required to construct a realistic detached kernel candidate: kernel
text, the active stack, descriptor tables, and boot-provided direct-map pages
are existing physical memory and must not be falsely represented as newly
allocated frames. The caller remains responsible for keeping each source page
valid until all detached mappings have been removed. No page is activated and
no CR3 or TLB state is changed in this milestone.


## Bounded critical kernel mapping construction (0.0.21)

The x86-64 activation module can populate an empty detached candidate with the
explicit critical sentinel pages supplied by the caller. It first validates
all active source mappings, checks role-specific policy conflicts for aliases,
and checks that the caller-provided page-address workspace can hold every
unique page. Only after this read-only pass does it derive non-owning physical
page proofs and install 4 KiB leaves. A short-workspace QEMU case verifies that
capacity rejection happens before the candidate is modified.

Candidate policy is intentionally stricter than a permissive boot mapping:
kernel code is RX, the stack page containing the byte below current RSP and the HHDM sentinel are RW/NX, and IDT/GDT
sentinels are NX while retaining the source page's writability. This avoids
making unrelated objects read-only when a descriptor table shares a 4 KiB page
with other data. Duplicate virtual addresses are installed once, and physical aliases with
conflicting permissions are rejected to preserve W^X. A failure rolls back
every leaf installed by the current call; if rollback itself fails, the caller
must discard the detached candidate and retain its table-frame tokens.

This is not a complete kernel address-space image. It covers only the listed
sentinel pages: selected code entry points, the stack page containing the byte below current RSP, first/last
IDT and GDT pages, and the HHDM page containing the active root. It does not
cover all kernel text/data/BSS, the full stack extent, bootloader responses,
allocator metadata, device mappings, or per-CPU state. The candidate remains
detached and no CR3, control-register, or TLB state is modified.


## Native page-table workspace exhaustion regression (0.0.22)

The native multi-mapping QEMU fixture allocates a bounded pool of 12 page-table
frames. Its five initial mappings consume enough intermediate tables that
fewer than three frames remain. The next test mapping targets a new top-level
branch requiring three intermediate tables, so the builder must return
`TableWorkspaceExhausted` before writing any entry.

The 0.0.21 fixture accidentally allocated 20 frames while its comment and
assertion assumed a 12-frame pool. With 20 frames the requested branch could
be created, so the test's expected exhaustion result was invalid. Version
0.0.22 corrects the fixture and reports the available frame count before the
attempt. This change only repairs the detached page-table test; it does not
activate the candidate or write CR3.


## Linker-defined kernel image audit (0.0.23)

The linker exports four half-open virtual ranges:
- `.text`: executable kernel code.
- `.limine_requests`: writable boot-protocol request/response storage.
- `.rodata`: read-only data.
- `.data` through `.bss`: the writable data/BSS load segment.

`KernelImageLayout::from_linker_symbols` builds a fixed-capacity description
from those symbols. `from_segments` validates the expected order, non-empty
ranges, 4 KiB-aligned starts, checked page rounding, and non-overlapping
page-rounded intervals.

`audit_active` translates every 4 KiB virtual page through the existing
read-only `PageTableInspector`. It accepts a 2 MiB or 1 GiB active mapping
when the 4 KiB sub-page is covered, verifies that each page is supervisor-only,
and checks the minimum permission required by its ELF segment. It reports
writable, executable, and W+X page counts per segment. Extra active permissions
are reported rather than silently treated as a candidate policy; a later
detached mapping builder must apply the intended stricter RX/R/NX/RW-NX policy.

This audit does not enumerate the current boot stack, bootloader response
objects, allocator metadata, every HHDM range, device mappings, or per-CPU
state. It does not create mappings, activate a detached root, write CR3, or
invalidate TLB entries.


## Complete linker-defined image mappings (0.0.24)

`KernelImageLayout::pages()` is an allocation-free iterator over every 4 KiB
page in the four validated linker segments. The iterator preserves each
segment kind. The x86-64 activation adapter translates those kinds into
explicit critical mapping roles:

- text: supervisor RX;
- Limine request records: supervisor RO/NX after boot handoff;
- read-only data: supervisor RO/NX;
- writable data and BSS: supervisor RW/NX.

The runtime appends the current stack, IDT, GDT, kernel entry/exception entry
points, and one HHDM page for access to the active root, unless a virtual page
is already covered by the image. A separate bounded detached page-table pool
is used so the earlier 12-frame workspace-exhaustion regression fixture remains
unchanged. Candidate mappings are checked against the active source mappings
and are built transactionally with rollback on failure.

The candidate still is not activatable. It does not yet contain the complete
bootstrap stack extent, every bootloader response object, allocator metadata,
the full HHDM, device mappings, or per-CPU state. No CR3 write or TLB
invalidation is performed in this milestone.


## Owned bootstrap stack and entry handoff (0.0.25)

The linker defines a dedicated 64 KiB `.bootstrap_stack` output section as
NOLOAD memory inside the writable kernel PT_LOAD segment. Its start and end
are 4 KiB aligned, and linker assertions require its exact size. The section
is backed by a `#[used]` Rust static with 4 KiB alignment.

The ELF entry symbol `_start` is a small assembly trampoline rather than a
Rust function. It executes `cli` and `cld`, loads RSP from
`__zyros_bootstrap_stack_top`, aligns RSP to 16 bytes, clears RBP, and calls
`zyros_kernel_main`. Thus the Rust kernel does not depend on Limine's temporary
entry stack. The call establishes the normal System V AMD64 function-entry
alignment for the Rust function.

`KernelImageLayout` now contains five ordered ranges: text, Limine requests,
read-only data, writable data/BSS, and the dedicated bootstrap stack. The stack
is audited separately and each of its pages receives the `KernelStack` role
when the detached candidate is built. The runtime verifies that the current
RSP lies strictly inside the linker-exported stack bounds and that the range
is exactly 64 KiB and page-aligned.

This is a single bootstrap stack only. ZyrOS does not yet have per-CPU stacks,
an IST stack policy, task stacks, guard-page growth, or a general stack
allocator. The candidate remains detached; no CR3 write or TLB invalidation
occurs.


## Owned boot information snapshot (0.0.26)

A source inventory of the current kernel identifies exactly two Limine response
objects that are consumed after entry: the memory-map response and the HHDM
response. The memory-map response includes an array of entry pointers and the
individual entries. The Limine base-revision and request-boundary markers are
protocol requests/markers, not response objects. No framebuffer, module, RSDP,
SMP, or other Limine response is currently requested or consumed by ZyrOS code.

`BootInfoSnapshot::capture_from_limine` is the sole crate-level entry to this
protocol-specific capture path. The Limine module itself is private to the boot
module. Capture validates response revision zero, response pointer alignment
and range, memory-map array/entry pointers, count limits, non-empty ranges,
address overflow, sorted/non-overlapping ranges, and the HHDM offset's non-zero
4 KiB alignment. The x86-64 `DirectMapView` continues to validate canonicality
using the active CPU's linear-address width.

The memory map is normalized and copied into a fixed 1024-element
`MaybeUninit` buffer in the kernel image's BSS. The copy routine independently
checks capacity, missing entries, empty regions, overflow, and ordering/overlap.
Only after the complete copy succeeds is the storage published as an immutable
slice. The HHDM offset is copied by value. `BootInfoSnapshot` therefore holds
only a pointer to ZyrOS-owned static memory and a scalar. After the copy, both
response-pointer fields in the Limine request records are cleared and verified
null; no bootloader-owned response or nested entry pointer remains retained. The physical frame
allocator now consumes this snapshot through `MemoryRegionSource`.

The copy is one-shot and currently assumes the existing single-CPU early boot
phase. The two consumed request response-pointer slots are explicitly cleared
after the snapshot is complete, so the kernel image no longer stores those
bootloader addresses. This milestone does not reclaim, overwrite, or otherwise reuse the
bootloader response structures or their backing memory. It only removes the
need to dereference those structures after capture. The HHDM itself remains an
active mapping established by the bootloader. The detached candidate includes
the snapshot buffer as part of the linker-defined writable kernel image, but
remains inactive; no CR3 write or TLB invalidation occurs.


## Runtime physical-memory dependency inventory (0.0.27)

`PageTableInspector::inventory_table_frames` walks the active hierarchy from
its CR3 root without allocation. The caller supplies a fixed record array.
Records contain a physical frame address and its paging level. The traversal
handles four- and five-level paging, skips 2 MiB/1 GiB leaves, deduplicates
same-level shared table references, and rejects cross-level aliases, invalid
child frames, or insufficient storage.

`memory_inventory` then:

- classifies every active table frame against the normalized boot memory map;
- rejects a table frame classified as `Usable`, because the PMM can issue it;
- verifies exact supervisor HHDM translations for all table frames;
- audits every `Usable` and `BootloaderReclaimable` HHDM region by mapping span;
- checks the PMM object and free-frame workspace remain inside the owned
  bootstrap stack and are mapped supervisor RW/NX.

The physical-frame allocator's memory-map input is now an immutable shared
borrow. It does not mutate the source map; only its caller-provided reuse
workspace is mutable. This allows the boot snapshot to be inspected while the
allocator is alive without weakening ownership of the metadata workspace.

No memory is reclaimed in this milestone. In particular, bootloader-reclaimable
pages containing the currently active page tables remain protected. No CR3
write, TLB invalidation, or address-space activation is performed.


## Physical memory ownership and reservations (0.0.28)

The platform-neutral memory core now models physical reservations separately
from boot memory-map classifications. A reservation contains a stable ID, a
physical byte range, a purpose (`KernelImage`, `BootstrapStack`,
`BootInfoSnapshot`, `ActivePageTable`, `DescriptorTable`, `AllocatorMetadata`,
`BootloaderRuntime`, or another firmware/device-specific purpose), an owner,
and descriptive lifetime metadata. The lifetime field is
not a release permission: 0.0.28 has no reservation-release operation.

`MemoryReservationRegistry` uses caller-provided fixed-capacity storage and
keeps records in nondecreasing physical-base order. Nested claims are permitted
only when they have the same owner, such as the boot snapshot inside the kernel
image. The registry rejects byte-overlapping claims by different owners; the
allocator additionally rejects different-owner claims that touch the same
allocation frame after rounding. Same-owner claims are treated as a union, so
overlap does not double-subtract allocatable capacity. Any reservation touching
part of a frame excludes the complete frame.

The kernel builds the registry before initializing the physical frame
allocator. It translates every page in the linker-defined kernel image through
the active page tables, distinguishing the bootstrap stack; adds a specific
claim for the full boot snapshot backing store; reserves every active page-table
frame using its boot-map-derived owner until the old address space is retired;
reserves the current IDT and GDT pages with their existing owner; and reserves
the allocator's reuse-metadata workspace. The registry storage itself is in the
writable kernel image and is covered by the kernel-image claims. The PMM takes
the non-Copy boot snapshot by value, preventing the same boot snapshot from
being used to initialize multiple independent PMMs.

A read-only audit requires every reservation to be non-empty, non-overflowing,
ordered, and contained in the normalized boot memory map. The audit rejects
bad-memory ranges and byte-overlapping cross-owner claims; PMM construction also
rejects cross-owner claims that touch the same allocation frame after rounding.
Synthetic QEMU checks cover sorted insertion, stable IDs, same-owner nested
claims, byte-overlap and allocation-frame owner conflicts, partial-page
rounding, union accounting, allocator exclusion, frame reuse, capacity
exhaustion, and invalid ranges.

The reservation ledger is not a reclamation mechanism. Bootloader-reclaimable
memory remains unavailable, active page tables remain reserved, and no memory
is released or reused as a result of recording a claim. Active page tables are
not modified; CR3 and TLB state remain untouched.


## Bootloader memory lifecycle (0.0.29)

Limine marks its response structures and related boot-time data as
`BOOTLOADER_RECLAIMABLE`, but the same class can also contain the currently
active page tables and boot-time descriptor structures. The class is therefore
not treated as immediately free RAM. The boot path first captures the memory
map and HHDM offset into the ZyrOS-owned snapshot and clears the consumed
Limine response pointers. The assembly entry trampoline has already moved RSP
to the kernel-owned bootstrap stack before Rust code runs.

`audit_bootloader_reclaim_readiness` then requires: (1) a complete active
page-table frame inventory; (2) an exact reservation for every active table
frame; (3) supervisor HHDM translations for all active table frames; (4) mapped,
supervisor-only, writable HHDM coverage for all `Usable` and
`BootloaderReclaimable` regions; (5) exact physical-page reservations for the
current IDT and GDT; (6) a reservation for the active 64-bit TSS if TR is
non-null; (7) no active LDT, which is not yet supported by the reclaim audit;
and (8) the kernel image, bootstrap stack, boot snapshot, and allocator
metadata reservation categories. Unknown-owner reservations intersecting a
bootloader-reclaimable region also fail the audit. The current exception IDT
uses IST index zero, RFLAGS.IF is verified clear, and no user-mode transition
is implemented; therefore this milestone does not rely on the
active TSS RSP/IST stack pointers. The TSS structure itself remains reserved.
The address-space activation-readiness milestone must inventory or replace all
privilege-transition and IST stacks before enabling those paths.

Only after those checks does `BootloaderReclaimMap` produce a view that changes
`BootloaderReclaimable` to the distinct internal `ReclaimedBootloader` kind.
The PMM accepts `Usable` and `ReclaimedBootloader` regions, but continues to
exclude the union of all reservation ranges. This keeps active page-table
frames, descriptor tables, and optional TSS pages out of circulation while
allowing unrelated, unreserved bootloader pages to be allocated. The PMM
reports firmware-declared usable frames, reclaimed bootloader frames, and
bootloader reservation-excluded frames separately. Allocation does not scrub
contents; every consumer must initialize the full frame before relying on it
or exposing it to another protection domain. The detached page-table builder
already clears every supplied table frame before writing entries.

No reservation record is deleted in this milestone. No page-table entry is
modified, CR3 is not written, and no TLB invalidation or AP startup occurs.
`ExecutableAndModules`, ACPI, ACPI NVS, reserved, bad-memory, framebuffer, and
unknown memory classes remain non-allocatable. The bootloader-provided HHDM
may still be executable according to the boot protocol; W^X enforcement for
the kernel's eventual active direct map remains a later address-space milestone.
A future SMP implementation must use a ZyrOS-owned AP trampoline or explicitly
retain any bootloader/firmware memory required for AP startup.


## Complete detached kernel address space (accepted 0.0.30)

The 0.0.30 candidate extends the earlier critical-page prototype into a
complete detached supervisor root for the currently implemented kernel. The
linker-defined image is mapped page-by-page with segment-specific permissions:
text RX, immutable data and boot-request records RO/NX, and writable data plus
the bootstrap stack RW/NX. The dependency list additionally covers every page
touched by the active IDT/GDT, an optional real TSS, the boot snapshot backing
store, the allocator object, its reuse metadata, and any active page-table
frames that fall outside the allocatable HHDM ranges.

The candidate maps every `Usable` and `BootloaderReclaimable` physical range
through the HHDM. Aligned 2 MiB spans use Page Directory large-page leaves;
unaligned edges and spans containing a pre-existing critical mapping use 4 KiB
leaves. The source span is checked against the active page tables before a
large leaf is installed. The candidate is then audited at 4 KiB granularity
against the active root for physical identity, supervisor-only access, writable
data access, and NX. All page-table workspace frames, including unused reserve
frames, must also be reachable through the candidate HHDM.

Reserved, firmware, ACPI, framebuffer, MMIO/device, and unknown ranges are not
mapped merely because they appear in the physical memory map; they require an
explicit runtime dependency and cache-attribute policy. The current milestone
does not map ACPI or framebuffer memory because the kernel does not consume
them. The candidate is not activated: CR3, active page tables, TLB state,
interrupt state, and privilege level remain unchanged. One real 2 MiB mapping
is exercised through unmap, absence verification, remap, and first/middle/last
translation checks in QEMU.


## 0.0.31 — Read-only activation readiness evaluation

The `activation_readiness` module turns the final transition assumptions into
explicit evidence and a bounded Go/No-Go report. It is a reporting interface,
not an activation token. It cannot write CR3, modify active page tables, flush
TLBs, enable interrupts, or change privilege level.

The rehearsal verifies:

- CR0/CR3/CR4/EFER and paging depth are unchanged across the audit.
- The live RSP is inside the linker-defined 64 KiB bootstrap stack and retains
  at least 2 KiB of headroom for exception entry. The complete stack range is
  compared between active and candidate roots.
- IDTR/GDTR and CS/SS/TR/LDTR remain unchanged. The current ring-0 code
  descriptor is checked for present, S=1, executable, DPL=0, L=1, and D=0.
- All 32 installed architectural exception gates are present ring-0 64-bit
  interrupt gates, use the current CS selector, contain no reserved bits, and
  have IST=0. Every handler target must be supervisor RX in the candidate.
- At the 0.0.31 milestone, the Limine base-revision-5+ no-TSS entry contract,
  inactive LDTR, and disabled maskable interrupts remained in force. Version
  0.0.33 replaces the runtime no-TSS assumption with a kernel-owned TSS and an
  audited IST1 stack; LDTR remains inactive and maskable interrupts stay disabled.
- The candidate root and the old root remain reachable through the candidate
  HHDM. This preserves the physical objects needed for a future switch and
  possible return to the old root.
- The allocator object, snapshot storage, allocator metadata, descriptor tables,
  kernel image, stack, and candidate table-frame workspace remain mapped.
- The paging depth is unchanged. If PCID is enabled, the proposed CR3 retains
  the current PCID and clears bit 63 so a future CR3 reload invalidates
  non-global entries for that PCID. If PGE is enabled, the report selects
  INVPCID type 2 when PCID and INVPCID are available; otherwise it records a
  CR4.PGE-toggle strategy for invalidating global translations. No TLB
  instruction or CR4 update is executed.
- The QEMU environment has one active BSP; no AP startup, scheduler, or
  cross-processor TLB-shootdown mechanism exists yet.

The expected 0.0.31 decision is **NO-GO**, with exactly one blocker:
`RollbackMechanismNotImplemented`. The candidate and old roots are both
reachable, but no tested post-switch rollback stub exists. This is a deliberate
safety stop, not a failed build. A future milestone must implement and test a
controlled switch/rollback path before any CR3 write is permitted.


## 0.0.32 — Controlled CR3 rollback probe

The architecture backend now has a one-shot rollback guard for a controlled
address-space transition. Before a test switch, the caller stores the old CR3
and arms an atomic state machine. The candidate is already required to preserve
the complete kernel image, current stack, IDT, exception stubs, exception
handler, allocator metadata, and page-table roots.

If an architectural exception arrives while the guard is armed, the common
exception dispatcher restores the old CR3 before reading or printing further
diagnostics. The CR3 write clears bit 63 so non-global translations for the
current PCID are invalidated. If PGE is active, the backend uses INVPCID type 2
when PCID and INVPCID are supported; otherwise it toggles PGE off and restores
the original CR4 value to invalidate global translations. The dispatcher then
records the CR3 that was active immediately before rollback, reads CR3 back,
and compares the restored value with the saved root before reporting the
rollback result. The QEMU acceptance check requires proof that the candidate
was active before the controlled #UD, not merely that the old root was written
again while it was already active.

The `qemu-cr3-rollback-test` feature is deliberately separate from normal
boot. It arms rollback, loads the detached candidate CR3, and executes a
controlled `UD2`. The existing vector-6 gate and exception dispatcher must
restore the old CR3 and report an exact match. The test kernel then halts; it
does not continue normal operation under the restored root. Normal builds
still leave the candidate detached and keep activation readiness at NO-GO
until the dedicated rollback test has passed on the exact pushed commit.

This probe validates one controlled post-switch exception on the single QEMU
BSP. It does not establish recovery from double/triple faults, invalid stacks
or IDTs, SMP/TLB shootdown, enabled external interrupts, IST/TSS operation,
privilege transitions, or general process isolation. No production address
space activation is enabled by this milestone.


## 0.0.33 — kernel-owned GDT, TSS, and IST1 (accepted)

The Limine base-revision-5+ entry contract still supplies a no-TSS task-register
cache at handoff. An IST0-only bootstrap IDT is installed first, preserving
ordinary exception reporting throughout the descriptor-table handoff. ZyrOS
then copies the complete active GDT into a 16-byte-aligned kernel-owned table.
The copy preserves existing selector indices and active CS/SS descriptors, so
the current code/data selectors and any still-live IDT selector references
remain valid across LGDT. If the old TR selector addresses bytes inside the
copied table, that obsolete no-TSS slot is cleared before the new TSS is
appended, preventing a stale descriptor from surviving bootloader-memory
reclamation.

The kernel appends a 16-byte 64-bit available-TSS descriptor after the copied
entries, reloads CS through a far return, and executes LTR. The processor marks
the descriptor busy; the runtime audit expects type 0xB. After LTR succeeds,
the final IDT is reloaded with the Double Fault IST1 gate.

The 104-byte TSS sets RSP0 to the top of the linker-owned 64 KiB bootstrap
stack. IST1 points to a separate 16 KiB, 16-byte-aligned kernel BSS stack. The
I/O-map base is 104, one byte beyond the descriptor's inclusive limit of 103,
so no I/O bitmap is present. The architectural Double Fault IDT gate uses
IST1. No user-mode transition or external interrupt enable is performed.

Before enabling the final IST1 IDT, the active-root audit verifies that the
bootstrap IDT, GDT, TSS, and IST1 backing pages are supervisor RW/NX. The
detached-root exception audit then verifies that the active GDT/TSS contract is
live, the TSS IST1 pointer equals the dedicated stack top, and every 4 KiB page
touched by the stack is supervisor RW/NX in the candidate. The test-only
`qemu-ist-test` build also routes INT3 through IST1 and checks that the saved
exception frame is located within the stack range. This is a safe test of the
IST stack-switch mechanism; it does not intentionally cause a Double Fault and
does not prove recovery from a Double Fault or triple fault.

The normal boot path continues to leave the detached candidate CR3 inactive.
External interrupts remain disabled, LDTR remains null, and CPL3 is not entered.


## 0.0.34 — explicit physical-frame zeroing (accepted)

The x86-64 `FrameWindow` now provides `zero_fill`, which writes zero to every
byte through volatile stores while the caller holds the exclusive borrow of an
allocator-issued frame. The operation does not create a raw pointer API, mutate
page tables, or alter allocator ownership.

The physical-frame allocator intentionally remains non-zeroing: newly issued
and reused frames may contain prior data. Any future subsystem that exposes a
frame to less-trusted code must explicitly clear it first. The current QEMU
smoke test fills the entire frame with `0xA5`, calls `zero_fill`, verifies every
byte is zero, checks out-of-range access, and clears the test bytes again before
continuing.


## 0.0.35 accepted — detached 4 KiB page protection

`DetachedPageTable::protect_4k` changes the writable and NX bits of one mapped
4 KiB leaf in a detached page-table hierarchy. It first walks and validates the
existing mapping, records its prior translation, changes only those two leaf
permission bits, and walks the hierarchy again to verify the physical address,
page size, effective W/X permissions, and supervisor-only status. If that
verification fails, it writes back the original leaf and verifies restoration;
a failed restoration is reported distinctly.

The operation does not change the mapping count or physical-frame ownership. A
missing mapping returns `None`; non-canonical addresses, malformed table paths,
NX-disabled non-executable requests, and 2 MiB leaves are rejected. The
registered-address-space adapter exposes the same operation but rejects retired
spaces and keeps registry accounting unchanged.

This is intentionally a detached-table operation. It does not perform INVLPG,
INVPCID, a CR3 reload, a TLB shootdown, or a live protection transition. The
API does not scan every address-space root for physical aliases, so the caller
must run the existing alias/W^X policy audit before granting executable access.
The QEMU test verifies RW/NX -> RO/NX -> RX -> RW/NX by walking the detached
page table; it does not execute the test backing frame.


## 0.0.36 accepted — detached guard pages

A guard reservation occupies one aligned 4 KiB virtual page in a detached
x86-64 hierarchy without making that page present. The leaf contains only the
software-available bit 9 while PRESENT is clear. Hardware page walks therefore
continue to report a not-present page; the ZyrOS detached walker reports the
more specific `GuardPageEncountered` error so software cannot mistake a guard
for an ordinary empty slot.

Guard reservations are counted separately from present mappings. A mapping
request cannot replace a guard marker, and ordinary `protect_4k` or `unmap_4k`
operations cannot silently remove it. `release_guard_4k` is the explicit
release path: it clears the marker and prunes intermediate tables that become
empty, returning their owned frame slots to the bounded workspace.

`RegisteredAddressSpace` exposes guard reservation, release, and count
operations. Retirement is rejected until all guards have been released. Guard
reservations do not change the registry's present-mapping count.

The QEMU test reserves a guard in an existing page-table branch, checks
translation/protection/unmap/mapping rejection, releases it, and verifies
mapping-count stability. A second test creates a guard-only branch and proves
that releasing the guard returns every newly allocated intermediate table.
The registered-address-space test proves retirement is blocked while a guard
remains and succeeds after explicit release.

This is still a detached candidate-table feature. It does not install a guard
under the active bootstrap stack or IST stack, activate CR3, invalidate TLBs,
or deliberately dereference the guard to trigger a hardware page fault.


## 0.0.37 accepted — guarded shared kernel regions

`KernelMappingRegion` can now be extended with an optional leading and/or
trailing 4 KiB guard page. The mapped interval remains the source of physical
backing and page descriptors, while the registry's virtual-overlap policy
reserves the larger interval including guards. Guard addresses are checked for
overflow and for canonical supervisor-high-half membership.

When mapping a guarded region into two detached address spaces, the registry
first installs matching non-present guard markers in both roots. It then
applies the existing per-page shared mapping transaction. If a page mapping
fails and prior pages are successfully rolled back, the guard markers are
released. If either mapping rollback or guard cleanup fails, the region record
is retained as `Inconsistent` and cannot be reused.

Before unmapping, the registry verifies every requested mapping and verifies
that each declared guard is still present in both roots. A missing or replaced
guard returns `GuardMismatch` before any mapped leaf is removed. After all
mapped leaves are removed successfully, the registry releases guard markers
from both roots and returns the region to `Reserved`.

The QEMU test checks both guard boundaries, overlap rejection against a guard,
mapping rejection at a guard address, mismatch preflight with no partial
unmap, and successful paired cleanup. All operations remain detached. No
active page-table root is changed and no TLB invalidation is performed.


## 0.0.38 accepted — portable address-space guard accounting

The portable `AddressSpaceRecord` now tracks two independent leaf-resource
counts: present mappings and non-present guard reservations. `AddressSpaceInfo`
exposes both values without exposing mutable registry internals. Registry and
exclusive record-handle APIs provide checked guard-add and guard-remove
operations. Both reject changes after retirement and report overflow or
underflow distinctly.

Retirement now requires both counts to be zero, and record destruction also
checks both counts. This closes a lifecycle gap in which a caller using the
portable registry directly could previously retire a record while a detached
backend still held non-present guard markers.

`RegisteredAddressSpace` keeps the native page-table guard count synchronized
with the portable record. Guard installation is committed to the registry only
after the native leaf marker is installed; if registry commit fails, the native
marker is removed. Guard release follows the reverse sequence and attempts to
restore the marker if registry accounting fails. A failed rollback is reported
as `RegistryCommitFailed`; subsequent operations fail closed because the
portable/native counts no longer match.

Attachment and every registered operation verify both mapping and guard
counts. The QEMU guard lifecycle test checks that a reserved guard appears in
`AddressSpaceInfo`, blocks retirement, and disappears from the snapshot only
after successful native release. The portable lifecycle test independently
checks guard underflow, per-record accounting, retirement rejection, and
post-retirement immutability. Checked arithmetic also rejects guard-count
overflow, although reaching that bound is not part of the QEMU fixture.

This remains a detached-table lifecycle guarantee. It does not activate the
address space, invalidate TLB entries, prove CPU-level isolation, or install a
live guard around any running kernel stack.


## 0.0.38 accepted — portable address-space guard accounting

The portable address-space record tracks present mappings and non-present
software guard reservations independently. The x86-64 registered adapter
synchronizes both values with its detached native page-table hierarchy.
Retirement and record destruction reject outstanding mappings or guards.
The project maintainer confirmed that Build and QEMU boot-test CI passed on
the pushed 0.0.38 commit.

## 0.0.39 accepted — intermediate page-table branch accounting

The portable address-space record now includes a third independent resource
counter: active intermediate page-table frames below the root. The root frame
is deliberately excluded because it remains in the caller-owned table-frame
workspace until the registered adapter and its page-table borrow are dropped.
Mapped data frames are also excluded: `map_4k` borrows their ownership tokens
and does not transfer ownership to the address-space record.

`RegisteredAddressSpace` checks the portable branch count against
`DetachedPageTable::used_table_frames() - 1` at attachment and before every
registered operation. Successful map and guard installation commits branch
growth only after the native operation succeeds. Successful unmap and guard
release commit branch reclamation after the native hierarchy has pruned empty
tables. Failed map/guard registry commits attempt to roll back the native leaf
operation; rollback failures are reported as `RegistryCommitFailed`.

Retirement is rejected while any intermediate branch remains. The portable
registry also rejects direct retirement and destruction while its branch count
is non-zero. QEMU exercises branch growth on mapping and guard installation,
branch reclamation on unmap and guard release, count synchronization for two
independent roots, and the portable overflow/underflow/lifecycle rules.

This is explicit lifecycle accounting, not a transfer of all physical-frame
ownership into the address-space registry. The roots remain detached; no CR3
switch, TLB invalidation, active mapping change, or CPU-level process isolation
is introduced.


## Registered detached address-space destruction (0.0.41 candidate)

The x86-64 `RegisteredAddressSpace::begin_destruction` API coordinates three
steps for a detached root: audit registry counts, preflight the empty page-table
workspace against the physical allocator, and retire the logical record. It
returns a `ReclaimedRegisteredAddressSpace` transaction. The registry slot
remains occupied until `release_all` has returned every page-table frame token
to the allocator; only then is the retired record removed.

If the page-table preflight fails, the original adapter is returned and the
record remains in its prior state. If frame release fails, the failed ownership
token remains in the caller-owned workspace and the transaction can be retried.
Mapped data frames are not owned by this operation.

This is only for detached roots. The unsafe caller contract requires proof that
the root has never been loaded into CR3 on any CPU and that no CPU or external
code retains references to its table frames. Active-root teardown, TLB
shootdown, SMP quiescence, and production process isolation are not included.


## 0.0.44 accepted — local TLB invalidation planning

The x86-64 TLB module captures CR3/CR4 and CPU feature state, then plans
page-, PCID-, or all-context invalidation. The planner distinguishes INVLPG,
INVPCID types 0–3, same-CR3 CR3 reload, and a CR4.PGE-toggle fallback. It
rejects non-canonical addresses, invalid PCIDs, stale feature assumptions, and
requests for which the current CPU has no safe local strategy.

The unsafe executor is local to one logical processor. It requires maskable
interrupts to be disabled, recaptures the CPU state before execution, and
rejects a plan if CR3/CR4 changed. It does not send IPIs, wait for other CPUs,
or establish a safe point for shared-frame reclamation. The normal QEMU boot test runs the pure planner contract and a local
code-page invalidation smoke test (INVLPG, plus INVPCID type 0 when supported).
It does not write CR3/CR4 or perform remote shootdown.

This milestone is a policy and local primitive foundation, not an active
address-space update, TLB shootdown, scheduler, or process-isolation feature.


## 0.0.45 accepted — CPU feature and topology discovery

The x86-64 CPU module captures CPUID leaves for the bootstrap logical processor.
It decodes vendor identity, family/model/stepping, architectural feature bits,
physical/linear address widths, and package/core/thread topology. The reported
logical-processor count is explicitly tied to the highest enumerated topology
level; it is not mislabeled as a package-wide count when a die/module level exists. It prefers
CPUID topology leaf 0x1F, falls back to 0x0B, and then uses the legacy leaf-1
initial APIC ID and logical-processor count with leaf-4 core count.

This is an inventory only. It does not enable APIC or x2APIC, access APIC MMIO
or MSRs, enable external interrupts, send IPIs, or start application processors.
The current QEMU job remains `-smp 1`; the reported topology is not a scheduler
CPU registry and does not imply that secondary processors are online.


## 0.0.46 accepted — allocator identity and ELF segment hardening

Physical-frame allocator identities are allocated from a kernel-wide atomic
counter rather than being inferred from the address of the caller-owned reuse
workspace. This matters for empty slices, whose data pointers may be the same
well-aligned dangling pointer. Identity allocation fails closed on counter
exhaustion instead of wrapping. A boot-time regression test verifies that one
allocator rejects another allocator's frame token while the issuing allocator
still accepts it.

CI additionally inspects ELF program headers and rejects any PT_LOAD segment
that is both writable and executable. This complements the kernel's runtime
page-permission audits; it does not replace them. GitHub Actions #62 passed on
commit `b8da991` (maintainer-provided result).

## 0.0.47 accepted — exclusive physical-memory domain ownership

The memory core now defines `PhysicalMemoryDomain<S>`, a non-cloneable value
that owns the normalized memory-map source, and `PhysicalMemoryDomainOwner`,
a one-shot claim authority. The unsafe `claim_exclusive` operation atomically
rejects a second claim through the same owner. Safe physical-frame allocator
constructors consume the domain value instead of accepting a raw memory-map
source. The allocator and every issued frame token retain the owner borrow, so
the owner cannot be dropped while the allocator or tokens remain alive. If
allocator construction fails before ownership transfer, the domain releases
the one-shot claim so the caller can retry.

This makes one claim linear in safe Rust: after a domain is consumed by one
allocator, that same value cannot be reused, and the same owner cannot issue a
second claim. It does not provide dynamic global range arbitration; creating
another owner for overlapping physical ranges and claiming it remains an unsafe
contract violation. The current boot path uses one static owner, creates one
domain from the verified Limine reclaim map, and consumes it into the single
boot-time PMM. Synthetic tests use separate owners for disjoint fake ranges
when testing cross-allocator token rejection.

No active page-table root is switched, no APIC is enabled, and no SMP or remote
TLB shootdown behavior is introduced. GitHub Actions #63 passed on commit
`db3d6dd` (maintainer-provided result).

## 0.0.48 accepted — bootstrap-stack watermark and canary-zone diagnostics

The assembly entry trampoline paints the complete 64 KiB bootstrap stack with a
fixed 64-bit pattern before switching RSP. The x86-64 stack audit scans the
pattern with volatile reads, combines the first modified word with the current
RSP to produce a conservative high-water estimate, verifies a 256-byte bottom
canary zone, and requires at least 2 KiB of headroom. The audit runs before
bootloader-memory reclaim and again during activation preflight. A synthetic
contract test covers normal watermark calculation, canary-zone corruption, and an
RSP inside the reserved canary zone. QEMU requires explicit success markers.

This is a canary and watermark, not an unmapped hardware guard page. The current
Limine active page tables are not modified; a real guard page requires a verified
ELF segment mapping contract and a separately tested page-table transition.
The CI ISO artifact name is now generated from `Cargo.toml` so it follows the
actual kernel package version.


## Platform-neutral memory-core crate (0.0.49 accepted)

The first extraction moves five implementation modules into
`crates/zyros-memory-core`: physical-frame ownership/allocation (`frame`),
normalized memory-map descriptions (`map`), physical reservations
(`reservation`), shared-frame reference bookkeeping (`shared_frame`), and
virtual-memory mapping descriptions (`virtual_memory`). The crate is `no_std`,
uses no external dependencies, and performs no page-table, direct-map, TLB, or
platform I/O operations.

The kernel facade at `src/memory` re-exports these modules so existing paths
remain stable. The address-space lifecycle registry remains in the kernel crate
for now because the x86-64 adapter currently uses crate-private lifecycle
rollback operations. Bootloader-reclaim admission also remains kernel-side
because its evidence constructor is intentionally restricted to the verified
architecture audit path.

The CI workflow runs host unit tests for the extracted crate before building
the freestanding x86-64 kernel. Tests cover mapping invariants, W^X rejection,
reservation ordering and conflicting ownership, and one-shot memory-domain
claim behavior.

This extraction is organizational and testability-focused: it does not alter
allocator algorithms or ownership semantics, and it does not introduce heap
allocation, active page-table changes, CR3 switching, TLB invalidation, APIC,
SMP, external interrupts, or user-mode execution. GitHub Actions #65 passed on
commit `63ad8f2` (maintainer-provided result).


## Fixed-capacity buddy allocator primitive (0.0.50 accepted)

The memory-core crate now contains an additive binary buddy allocator for a
single contiguous zone whose frame count is a power of two and whose physical
base is aligned to the full zone size. It uses caller-owned free-block slots
and a bitmap of minimum-frame allocation state. Larger blocks are split on
allocation; on release, available buddies are coalesced up to the zone's maximum
order. Allocation tokens are move-only and carry an allocator identity. Free-block
lookup is a bounded linear scan, favoring auditability over large-zone lookup
performance at this experimental stage. Split/merge planning uses bounded stack
scratch for at most 64 order levels.

The implementation reserves one free-block metadata slot per live allocation
token so every outstanding block can be returned. If the caller supplies too little
metadata to split a requested block while preserving that reserve, allocation
fails before changing allocator state. The constructor is unsafe because the
caller must prove exclusive ownership of the complete physical range.

This is not yet the production boot allocator. The existing PMM remains in use
while the buddy primitive receives exact-commit host tests, freestanding-target
checks, fuzz/property-style coverage, and a future adapter for decomposing
arbitrary memory-map ranges into multiple zones. It does not access physical
memory, perform page-table operations, or introduce SMP synchronization.

## Multi-zone buddy composition (0.0.51 accepted)

`BuddyZoneManager` composes a caller-owned slice of independently constructed
`BuddyZone` entries. Construction validates that every zone uses the same
`FrameSize`, that each computed end address is representable, and that no two
physical ranges overlap. A zone carries an opaque `BuddyZoneClass(u16)` value;
its meaning belongs to the platform adapter, so the portable core does not
hard-code x86 DMA32 or other architecture-specific memory classes.

Allocation performs a global best-fit search among matching zones. The
smallest available free-block order wins; equal-order candidates are resolved
by ascending physical base address. If one zone has a free block but lacks
metadata capacity for a safe split, the manager may select another matching
zone with sufficient metadata. A returned `BuddyAllocation` retains the
underlying allocator identity, and `free` routes it to the issuing zone.

The manager reports zone classes, base addresses, per-zone free/allocated
frames, and checked aggregate frame counts. It does not construct zones from
arbitrary memory-map ranges: the platform adapter must decompose each usable
range into naturally aligned power-of-two regions, provide independent
caller-owned workspaces, and establish exclusive ownership before calling the
unsafe underlying constructors. The manager is not yet wired into the boot PMM.


## Memory-map-to-zone planning (0.0.52 accepted)

`MemoryMapZonePlanner` converts normalized memory-map ranges into caller-owned
`MemoryZonePlan` descriptors. It validates non-empty, ordered, non-overlapping
memory-map entries and validates the reservation source, including frame-level
conflicts between different reservation owners. Only `Usable` and
`ReclaimedBootloader` ranges are admitted; frame zero is excluded. Region
boundaries are rounded inward to complete frames, while reservation byte ranges
are rounded outward so every touched frame remains unavailable.

Free segments are greedily decomposed into the largest naturally aligned
power-of-two frame counts up to a caller-selected maximum order. The caller
supplies separate opaque classes for usable and reclaimed-bootloader memory.
Planning uses a count pass followed by a write pass, so validation failures and
insufficient output capacity leave the caller's output slice unchanged.

The planner does not create `BuddyAllocator` instances, claim a physical-memory
domain, allocate metadata workspaces, or dereference physical addresses. Its
descriptors are not ownership tokens. The platform adapter must establish
exclusive physical-range ownership and provide dedicated workspaces before
constructing each buddy allocator through its unsafe constructor. The existing
physical-frame allocator remains the production boot allocator; no boot path,
page-table, CR3, TLB, APIC, SMP, interrupt, or user-mode behavior is changed.


## Buddy/PMM integration validation (0.0.53 accepted)

`MemoryZonePlan` reports the bitmap word count and a conservative full-capacity
free-block workspace bound. Its unsafe `into_buddy_allocator` method validates
the plan's order/frame-count relationship and forwards the planned range to
`BuddyAllocator::new`. A plan remains descriptive metadata, not a physical
ownership capability; callers must still establish exclusive ownership.

Host integration tests compare the exact set of allocatable frames produced by
the reservation-aware PMM and the multi-zone Buddy manager for the same
synthetic map and reservation ledger. The two allocators are exercised
sequentially, not concurrently, over the same fake addresses. The tests also
verify complete Buddy allocation/release round-trips and that no reserved frame
is ever issued.

No production PMM replacement or boot-path integration is performed in this
candidate. The existing physical-frame allocator remains the sole production
boot allocator. No CR3, page-table activation, TLB, APIC, SMP, interrupt, or
user-mode behavior changes.


## Buddy plan geometry hardening (0.0.54 accepted)

`MemoryZonePlan` records the exact minimum frame size used during planning.
Its byte-length and end-address helpers return `None` for a different frame
size. `into_buddy_allocator` rejects a mismatched size with
`BuddyAllocatorError::FrameSizeMismatch` before invoking the unsafe Buddy
constructor or mutating its caller-owned metadata.

`into_buddy_zone` constructs a `BuddyZone` and carries the opaque class from
the plan into the manager-facing object. This makes the safe class association
harder to accidentally lose between planning and zone registration.

The bridge remains unsafe because the plan is descriptive, not an ownership
token. The platform adapter must still establish exclusive ownership of the
complete physical range and provide dedicated metadata workspaces. Buddy
remains outside the production boot PMM path.


## Physical-address reachability zones (0.0.55 accepted)

`MemoryZoneAddressClassPolicy` defines two exclusive, frame-aligned address
limits and three caller-assigned `BuddyZoneClass` values for each admitted
memory provenance (`Usable` and `ReclaimedBootloader`). The new
`plan_with_address_classes` entry point splits each free segment at the limits
before applying the existing naturally aligned buddy decomposition. The
original `MemoryZoneClassPolicy` and `plan` API remain available unchanged.

`BuddyZoneManager::allocate_below_address_limit` selects only zones whose
complete physical end address is less than or equal to the supplied exclusive
ceiling. `allocate_with_constraints` combines this bound with an optional
exact zone class. This conservative whole-zone rule means a zone crossing a
device mask boundary is not eligible; platform code should plan zones at the
relevant address limits.

The feature expresses physical-address reachability, not complete DMA
suitability. Cache-coherency attributes, IOMMU/bus-address translation,
pinning, memory barriers, device ownership, and descriptor-ring lifecycle
remain platform/driver responsibilities. The production PMM and boot path
remain unchanged.


## DMA physical-allocation constraints (0.0.56 accepted)

`DmaAllocationConstraints` describes physical placement requirements for one
contiguous power-of-two Buddy allocation: start alignment, an exclusive
physical-address ceiling checked against the allocation end, a non-crossing
power-of-two boundary, and a maximum contiguous allocation size. The manager
can combine these requirements with an optional exact `BuddyZoneClass`.

Candidate selection is performed before any free-list or bitmap mutation. A
free block is eligible only if its leftmost requested child satisfies every
physical constraint and the metadata reserve can commit the split. The manager
compares eligible candidates globally by best-fit order and then physical
address. The per-allocation address check can use the low portion of a zone
whose complete end lies above the device's address mask.

This remains a physical placement primitive, not a complete DMA API. It does
not configure cache coherency, IOMMU, bus-address translation, pinning,
scatter/gather, device ownership, or device programming. The production PMM
and boot path are unchanged.


## DMA buffer ownership lifecycle (0.0.57 accepted)

The `zyros-memory-core` crate adds a move-only `DmaBuffer` wrapper around an
existing `BuddyAllocation`. Construction recomputes the complete physical
range from the allocation frame count and supplied `FrameSize`, then validates
that range against the caller's `DmaAllocationConstraints`. A failed
construction returns the original Buddy token.

The type-state transition is CPU-owned -> device-owned -> CPU-owned. Handoff
records a platform-defined device identifier and an explicit transfer
direction. A borrowed, non-copyable `DmaDeviceBufferView` exposes only physical
range metadata; it is not a bus address and does not map or dereference memory.
The device-owned token can return to CPU ownership only through an unsafe
completion operation. Its caller must prove that the device has stopped
accessing the range and that required completion checks, memory ordering,
cache maintenance, and relevant IOMMU/bus mapping teardown have occurred.

No cache maintenance, IOMMU setup, bus-address translation, pinning, hardware
programming, or production PMM integration is implemented. The existing boot
allocator and kernel boot path remain unchanged.


## DMA platform mapping contracts (0.0.58 accepted)

The portable memory core now distinguishes `DmaBusAddress` from CPU physical
addresses. `DmaBusConstraints` independently describes device-visible
alignment, exclusive address ceiling, non-crossing boundary, and maximum
transfer size. These constraints do not replace the physical placement
constraints used by Buddy.

A `DmaDeviceBufferView` creates a lifetime-bound `DmaMapRequest` containing
the device ID, transfer direction, physical range, byte length, and bus
constraints. `DmaPlatformMapping` records the corresponding bus address,
exclusive bus end, mapping kind, and opaque platform handle. Its constructor
checks bus-range overflow, device-visible constraints, and identity semantics
for `Direct` mappings. A failed constructor returns the platform handle so
the adapter can clean up any resource it already created.

`DmaPlatformOps` is an unsafe platform contract for map, sync-for-device,
sync-for-CPU, and unmap operations. Implementations must guarantee exact
device/range association, direction-aware cache maintenance and ordering, and
that successful unmap removes device access. A failed unmap must return a
still-live mapping token so teardown can be retried. The sync and unmap calls
are themselves unsafe: callers must prove the device is in the required
pre-transfer or quiescent state.

This is an interface and host-side contract test only. There is no x86 DMA
backend, IOMMU driver, cache-maintenance implementation, bus-controller
integration, device driver, or hardware transfer. The existing PMM and boot
path remain unchanged.


## DMA mapping failure and recovery contracts (0.0.59 accepted)

`DmaPlatformOps` now has explicit failure guarantees. A failed map operation
must leave no partial mapping or platform resource active. If validation in
`DmaPlatformMapping::new` fails after a platform resource has been created,
the adapter must recover the handle from `DmaMappingBuildError` and release
the resource before returning an error.

A failed pre-transfer synchronization leaves the mapping active and the
device must not be started. A failed post-transfer CPU synchronization also
leaves the mapping active; the device must remain quiescent while the caller
retries synchronization or performs safe teardown. Failed unmap preserves the
live mapping token for retry.

The mock platform tracks active mapping resources and injects failures in map,
constraint validation, sync-for-device, sync-for-CPU, and unmap paths. These
tests verify contract behavior only; they do not model real cache hardware or
a physical DMA engine.


## Direction-aware DMA synchronization semantics (0.0.60 accepted)

`DmaTransferDirection` exposes whether the device reads the buffer, writes the
buffer, and whether post-transfer CPU synchronization is required. `ToDevice`
requires device-side visibility of CPU-produced bytes but no post-transfer
CPU synchronization. `FromDevice` requires preparation for device writes and
post-transfer CPU synchronization. `Bidirectional` requires both device
access capabilities and post-transfer CPU synchronization.

Pre-transfer `sync_for_device` is required for every direction. Platform
adapters must apply direction-appropriate cache maintenance and ordering.
Post-transfer `sync_for_cpu` is required only for `FromDevice` and
`Bidirectional`; callers must skip it for `ToDevice`. The mapping exposes its
direction and this requirement so drivers do not need to duplicate policy.

These are portable semantic requirements. The memory core does not prescribe
one universal cache instruction sequence and does not provide hardware cache
maintenance or a DMA engine implementation.


## DMA mapping lifecycle state machine (0.0.61 accepted)

A validated mapping begins in `Mapped`. Successful pre-transfer
synchronization advances it to `DeviceReady`; confirmed device start advances
it to `InFlight`; observed completion and device quiescence advance it to
`DeviceComplete`. Device-write directions then require successful CPU
synchronization to reach `CpuVisible`.

Unmapping is forbidden in `InFlight`. After `DeviceComplete`, `FromDevice` and
`Bidirectional` mappings remain unmap-ineligible until CPU synchronization
succeeds. `ToDevice` mappings may be unmapped after completion without CPU
synchronization. A mapping may also be cancelled from `Mapped` or `DeviceReady`
provided the device has not been started.

The state machine is an explicit software contract. The driver remains
responsible for truthfully recording device start, completion, and quiescence;
the portable memory core cannot observe hardware state.


## Boot contract-test modularization and implementation traceability (0.0.62 accepted)

The portable contract tests previously defined in `src/main.rs` now reside in
`src/boot/contract_tests.rs`. The kernel entry point calls the same seven test
functions in the same order and retains their existing serial/debug-console
markers. They still execute during the current QEMU boot smoke test; this change
does not convert them into host-only tests or change their hardware coverage.

The normalized boot memory-map report is now implemented in
`src/boot/diagnostics.rs`. It consumes the ZyrOS-owned `MemoryRegionSource`
interface and writes through the x86-64 serial backend. Limine ABI parsing stays
inside `src/boot/limine.rs`, while snapshot ownership remains in
`src/boot/info.rs`.

`docs/IMPLEMENTATION_MATRIX.md` is the status reference for the distinction
between active boot-path behavior, detached page-table construction, portable
host-tested contracts, test-only probes, and unimplemented operating-system
services. In particular, Buddy zones and the DMA lifecycle remain portable
contracts and are not represented as production PMM or hardware-driver paths.


## Live Buddy zone-planning audit (0.0.63 accepted)

The active boot path now invokes `MemoryMapZonePlanner::summarize` with the
normalized map exposed by the active `PhysicalFrameAllocator` and the same
reservation registry used during PMM construction. The summary is allocation-free
and materializes no zone descriptors. It verifies that the planner and PMM
independently derive the same allocatable frame count and frame size.

The audit deliberately stops before `MemoryZonePlan::into_buddy_allocator`:
while the PMM owns the physical memory domain, constructing Buddy allocators
over those same ranges would create overlapping ownership. A future handoff must
first define a transactional transfer that accounts for outstanding PMM frame
tokens, reused frames, reservations, metadata backing, rollback, and allocator
identity. The accepted 0.0.63 milestone does not claim that handoff is implemented.


## PMM accounting and token quiescence (0.0.64 accepted)

`PhysicalFrameAllocator::accounting_snapshot` returns a read-only
`PhysicalFrameAccounting` value. It checks that the PMM counters account for
the issued-frame count as live `PhysicalFrame` tokens plus entries in the
bounded reuse workspace:

`issued_frames == allocated_frames + reusable_frames`.

The snapshot also reports never-issued frames and whether its counters agree
with the reuse workspace capacity. `is_quiescent` means only that the snapshot
is consistent and no PMM-issued frame token remains with a caller. It does not
prove that page-table mappings, direct-map aliases, shared references, DMA
operations, or device accesses have been removed. It is diagnostic evidence,
not an ownership token or permission to construct a Buddy allocator over the
same ranges. The active PMM remains the sole allocator in normal boot.


## Checked PMM-to-domain handoff (0.0.65 accepted)

`PhysicalFrameAllocator::into_handoff_domain` consumes the PMM only after its
read-only accounting snapshot is consistent and reports zero outstanding
`PhysicalFrame` tokens. If either condition fails, the operation returns a
`PhysicalFrameHandoffFailure` containing the unchanged allocator, so callers can
return outstanding tokens and retry. On success, the allocator's one-shot
`PhysicalMemoryDomainOwner` claim is moved into a
`PhysicalMemoryHandoffDomain` together with the original normalized memory map,
reservation source, frame size, and accounting snapshot.

The handoff domain can regenerate zone plans from the exact transferred sources
and can return the domain parts for a controlled PMM reconstruction. The host
integration test verifies that the regenerated plans match the pre-handoff plans
and that Buddy allocations cover the same synthetic frame set after the PMM has
been consumed. The domain claim is retained until after the Buddy test allocators
are dropped.

This remains a deliberately narrow handoff. The method is `unsafe`: token
quiescence does not prove that CPU mappings, HHDM aliases, shared-frame
references, DMA mappings/transfers, or device accesses have ended. The caller
must prove those external uses are quiescent and keep the returned domain alive
for every allocator using its ranges. The current Buddy plan is still descriptive
and copyable; preventing duplicate plan consumption and binding Buddy allocator
lifetimes directly to the domain are separate requirements for a later milestone.
The normal boot path continues to use `PhysicalFrameAllocator`.


## Exact source-derived Buddy zone-plan validation (0.0.66 accepted)

`MemoryMapZonePlanner::validate_plans` replays the deterministic planner over a
normalized memory map and optional reservation source, then compares the
resulting descriptors in order with a caller-supplied slice. It reports a
separate error for plan-count mismatch and identifies the first descriptor
mismatch when counts agree. The returned summary includes the exact zone count,
frame inventory, largest zone, maximum order, and frame size.

`PhysicalMemoryHandoffDomain::validate_zone_plans` applies this validation to
the exact sources retained during PMM handoff and additionally requires the
planned frame count to equal the PMM accounting total. This prevents a stale,
truncated, reordered, or differently classified plan slice from passing the
inventory gate.

The operation is read-only and allocation-free. It is not a zone ownership
claim: `MemoryZonePlan` remains copyable, a caller can validate the same plan
more than once, and the validator cannot prove that mappings, aliases, shared
references, DMA operations, or device accesses are quiescent. The existing
unsafe Buddy constructor and its single-use/exclusive-range contract remain in
force. No Buddy allocator is activated in the normal boot path.

## Exclusive Buddy zone claims (0.0.67 accepted)

`PhysicalMemoryHandoffDomain::claim_zone_plans` first revalidates the complete
ordered plan slice against the retained memory map, reservation source, frame
size, order limit, class policy, and PMM accounting inventory. It then acquires
one per-domain claim-set gate and exclusively borrows a caller-provided
`AtomicUsize` bitset. The workspace must be large enough for every plan and
must be zero-initialized.

`BuddyZonePlanClaimSet::claim(index)` atomically sets one plan bit. A second
claim for the same index is rejected while its claim bit is set, while distinct
indices can be claimed without aliasing. Dropping an uncommitted claim clears
its bit; successful construction leaves the bit permanently committed. A
move-only `BuddyZonePlanClaim` is required to construct a
`ClaimedBuddyAllocator`. Construction failure drops the uncommitted claim bit,
allowing retry. Successful construction marks the underlying one-shot physical
domain as transferred and leaves the claim bit committed. The claim-set drop
path reopens the domain only when every claim bit is clear; otherwise it fails
closed and keeps the owner claim committed.

`PhysicalMemoryHandoffDomain::into_domain_parts` now returns an error if a claim
set remains active or Buddy ownership has been committed. This prevents safe
PMM reconstruction after a successful Buddy construction. A committed
`ClaimedBuddyAllocator` deliberately does not expose a way to detach the
allocator from its claim or return an unwrapped allocation token. Its
`ClaimedBuddyAllocation` tokens independently retain the claim-set/domain
borrow, even if the allocator wrapper is dropped first. Dropping a committed
allocator cannot release the domain owner; this conservative policy may leak
capacity after an accidental drop, but cannot silently authorize a second
allocator over the same physical range.

The API is still a candidate and is not wired into normal boot. Its safety
relies on the caller's unsafe `into_handoff_domain` precondition: all external
CPU mappings, aliases, shared references, DMA operations, and device accesses
must already be quiescent. The claim bitset proves uniqueness only within this
one handoff domain; independently created overlapping domain owners remain an
unsafe caller violation. The next milestone must integrate multiple claimed
allocators into one manager and exercise full-domain allocation and release.


## Domain-bound multi-zone Buddy manager (0.0.68 accepted)

`ClaimedBuddyZoneManager` composes a caller-owned slice of
`ClaimedBuddyAllocator` values. Construction verifies that every zone comes
from the same `BuddyZonePlanClaimSet`, uses the same minimum frame size, and
has a physical interval disjoint from every other zone in the manager. These
checks provide defense in depth over the source-derived plan and per-plan claim
contracts.

Allocation searches all matching zones before mutating any allocator. It uses
the smallest eligible source free-block order as the primary best-fit key and
physical start address as the deterministic tie-breaker. Optional zone-class
filtering and `DmaAllocationConstraints` are forwarded without changing the
underlying physical-placement semantics. If a matching zone reports metadata
exhaustion but another zone has a valid candidate, the manager can still
allocate from the latter.

`ClaimedBuddyZoneAllocation` wraps the domain-bound allocation token. Release
locates the containing zone by its checked physical interval and then delegates
to that zone's allocator identity check. A foreign or rejected release returns
the original move-only token in `ClaimedBuddyZoneFreeError`, allowing the
caller to retry through the correct manager. Aggregate and per-zone accounting
remain read-only.

This is a portable memory-core contract candidate, not normal-boot integration.
The manager does not establish external CPU/device quiescence, DMA cache
coherency, bus-address translation, or IOMMU mappings.


## 0.0.69 accepted — Buddy metadata and multi-zone accounting audit

`BuddyAllocator::audit` provides a bounded, read-only consistency check over
the allocator's caller-owned bitmap and free-block metadata. It validates zone
geometry, bitmap padding, the recorded allocated-frame count, each free block's
order/alignment/range, pairwise free-block disjointness, absence of allocated
bitmap bits inside free blocks, complete free-frame coverage, and the reserved
metadata slots required to return outstanding allocations.

`ClaimedBuddyZoneManager::audit` composes those per-zone results. It rechecks
claim-set identity, source-derived plan geometry, frame-size agreement, and
non-overlapping physical ranges, then computes overflow-checked aggregate frame,
block, and metadata counts. The result is a diagnostic snapshot, not a lock or
proof of safety under concurrent mutation; callers must retain exclusive access
for the duration of the audit.

The candidate adds a host stress test that audits a two-zone synthetic domain
after each one-frame allocation and reverse-order release. It also adds a normal
QEMU boot contract test for PMM handoff and the claimed multi-zone manager using
synthetic ranges only. GitHub Actions #90 passed on commit `57e06e0` and produced the 0.0.69
ISO (1.42 MB) plus boot diagnostics (23.3 KB), per maintainer-provided result.
The test does not map or dereference those addresses. The normal kernel boot
path still uses the existing PMM, and no production Buddy allocation path is
activated.


## 0.0.70 accepted — Frame-granular claimed Buddy allocation API

`ClaimedBuddyZoneManager::allocate_frame` is a typed convenience path for
order-zero allocations across the manager's already-claimed zones. It returns a
move-only `ClaimedBuddyPhysicalFrame` token that retains the source domain
claim and exposes the physical start address, frame size, order, and frame
count. `free_frame` routes the token through the existing manager release path.
If release fails or the token belongs to a different manager,
`ClaimedBuddyPhysicalFrameFreeError` preserves the original token for retry.

The API is exported through both the portable memory-core crate and the
kernel-facing memory facade. Host integration tests cover class-filtered
allocation, one-frame geometry, accounting changes, and foreign-token recovery.
The QEMU contract test uses synthetic addresses only. This does not activate
Buddy in normal boot: the active allocator remains PMM. The token is a physical
allocation description, not a CPU mapping or pointer; zeroing, mapping,
pinning, TLB maintenance, DMA coherency, and external device quiescence remain
separate platform responsibilities.


## 0.0.71 candidate — common physical-frame backend contract

`PhysicalFrameBackend` defines a static, frame-granular interface shared by
the PMM and the detached claimed multi-zone Buddy manager. The associated
`FrameToken` type preserves each backend's distinct lifetime and ownership
model; `PhysicalFrameToken` exposes only the physical start address. A
`PhysicalFrameReleaseFailure` returns the original token after a rejected
release so a caller can retry through the same backend.

The normalized accounting snapshot contains frame size, total frames,
allocated frames, and immediately available frames. PMM availability includes
never-issued and reusable inventory, whereas Buddy availability is its free
frame count. Both implementations validate their native accounting before
returning the normalized snapshot.

This contract requires exclusive mutable access and is not a lock, scheduler
primitive, or concurrency guarantee. It does not unify page mapping, zeroing,
DMA pinning, bus translation, cache maintenance, IOMMU programming, or TLB
shootdown. The QEMU contract exercises PMM and Buddy against synthetic ranges
only. The normal boot allocator remains PMM; no production Buddy activation
or page-table allocation through this interface is implied. The common
allocation method is unconstrained; zone-class and DMA-placement requests remain
backend-specific rather than being silently flattened into the shared contract.


## 0.0.72 accepted — generic kernel frame provider

`KernelFrameProvider<B>` is a kernel-side adapter over the portable
`PhysicalFrameBackend` contract. It retains the associated backend token and
error types, checks that normalized accounting is internally consistent,
rejects invalid frame addresses without discarding the token, and routes
release through the same backend that issued the token. A rejected release
continues to preserve the original token through
`PhysicalFrameReleaseFailure`.

The x86-64 `DirectMapView::view_frame` operation is generalized over
`PhysicalFrameToken`. Its returned `FrameWindow` carries an exclusive mutable
borrow of the concrete token, so the token cannot be released while the window
is live. The provider's zero-fill operation remains unsafe: the caller must
prove the token came from the exact backend instance, the active HHDM covers
the complete physical frame, the backend and view refer to the same validated
physical-memory domain, and no CPU alias or DMA/device reference can access
the frame concurrently.

The QEMU boot contract uses the provider with the normal PMM and active Limine
HHDM, verifies zero-fill at the beginning and end of one allocated frame, then
checks that release restores the normalized accounting snapshot. This does not
prove Buddy's physical ranges are HHDM-mapped. Buddy remains detached; the
normal boot allocator remains PMM. `DetachedPageTable` and
`RegisteredAddressSpace` still own PMM-specific `PhysicalFrame` tokens, so this
candidate does not yet provide backend-generic page-table construction or
reclamation, CR3 activation, TLB shootdown, or SMP synchronization.


## 0.0.73 candidate — generic detached page-table workspace

`DetachedPageTable` now has a backend-token type parameter constrained by
`PhysicalFrameToken`. The default remains the PMM `PhysicalFrame` type, so the
existing x86-64 boot and address-space adapters continue to use their current
PMM-specific paths. The page-table constructor, owned 4 KiB map operation, and
mapping verifier accept the generic token type and access its bytes only
through the existing validated HHDM `DirectMapView`.

The builder can validate that a detached hierarchy is empty and transfer its
workspace borrow back to the caller without releasing the tokens. This generic
handoff deliberately does not decide which backend owns a token or free it.
`KernelFrameProvider::free_frame_workspace` is the matching release adapter;
it returns the failing token and slot index on a rejected release, leaving
previously released and not-yet-processed slots distinguishable.

The compile-time contract probe instantiates the builder API over the
associated token of any `PhysicalFrameBackend`. The QEMU runtime contract still
uses PMM tokens covered by the active HHDM. Buddy-backed table construction is
not executed until the Buddy domain has an independently verified HHDM
coverage proof. The `RegisteredAddressSpace` adapter and current page-table
reclamation transaction remain PMM-specific. No normal-boot allocator switch,
CR3 activation, TLB shootdown, or SMP synchronization is added.
