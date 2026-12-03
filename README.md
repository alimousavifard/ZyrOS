# ZyrOS

**A New Kind of Operating System**
Official project home: https://zyros.ir/

ZyrOS is an independent operating-system research and development project. Its
long-term direction is a small, modular system with an AI coordination service.
The AI service will remain outside the kernel; the kernel must boot and operate
without a network connection or AI model.

## Current status

**Development line:** 0.0.28 (in progress; CI validation pending)

**Last completed milestone:** 0.0.27 — GitHub Actions #36 passed on commit
`e30a456` on 2026-12-03.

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
backend also accesses allocated usable frames through a bounded view of the bootloader-provided HHDM.
The generic memory core now defines validated virtual-to-physical page-mapping
descriptions and logical page permissions. The x86-64 backend can construct
multiple mappings in one detached hardware page-table hierarchy, independently
walk it to translate byte addresses and inspect effective permissions, remove
individual mappings, and reclaim empty intermediate tables for reuse. It does
not activate that hierarchy or modify the active address space.

The kernel now also switches from Limine's temporary entry stack to a
64 KiB page-aligned ZyrOS-owned bootstrap stack in an assembly entry trampoline
before any Rust code executes. The linker exports the exact stack bounds, the
image audit treats it as a distinct writable segment, and the detached mapping
candidate assigns every stack page the supervisor RW/NX `KernelStack` policy.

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
- Uses only regions normalized as `MemoryRegionKind::Usable`.
- Excludes the union of all active physical-memory reservations, rounding partial-page claims outward to the allocator's frame size.
- Skips physical address zero and aligns ranges to the supplied frame size.
- Returns move-only physical-frame ownership tokens.
- Supports release and reuse through caller-provided bounded metadata storage.
- Does not create page tables or own virtual-memory mappings. The current x86-64 backend accesses allocated usable frames through the bootloader-provided HHDM; the generic memory core remains unaware of that mapping.
- Does not use bootloader-reclaimable, ACPI, reserved, kernel/module,
  framebuffer, or unknown memory regions.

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
contract failures, physical-memory reservation ordering and overlap handling,
allocator exclusion of reserved frames, physical-frame allocation,
release/reuse, bounded workspace exhaustion, bounded read/write access through
the boot-provided direct map,
portable virtual-memory mapping validation, read-only inspection of the active
x86-64 page tables, and construction plus hardware-style translation of five
detached native 4 KiB page-table mappings across shared and newly allocated
table branches. It also checks non-zero page offsets, mixed effective
permissions, unmapped pages, duplicate-map rejection, bounded-workspace
exhaustion, non-canonical address rejection, leaf unmapping, empty-table
reclamation, and subsequent table-frame reuse. The detached root is not activated. The address-space registry tests cover bounded creation, monotonic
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
install fails. The bounded kernel-region registry now reserves non-overlapping
contiguous virtual intervals, rejects conflicting physical aliases, and applies
multiple 4 KiB pages transactionally to both roots. Failed batches roll back
previous pages; a failed rollback poisons the region reservation. The QEMU
smoke test is configured to check region overlap rejection, physical-alias
permission policy, bounded registry capacity, two-page translation equality,
supervisor RX permissions, mapped-release rejection, fail-closed unmap
preflight on a missing page, pair unmapping, and reservation release. Each root retains
separate page-table structures; no CR3 switch or active mapping is performed.

The x86-64 activation-preflight module reads CR0, CR3, CR4, and EFER without
changing them, captures the current IDTR/GDTR, and checks explicitly selected
critical mappings against a detached candidate. The QEMU smoke test checks
kernel code, the stack page containing the byte immediately below the current RSP, IDT, GDT, and the HHDM page containing the
active page-table root. Candidate policy requires RX kernel code and RW/NX stack and HHDM. Descriptor
table pages retain their active writability for now (they may share pages with
other data) but are forced NX and remain supervisor-only. This deliberately
tightens data permissions rather than copying the bootloader's permissive mappings. The test now populates the detached candidate with the explicitly listed
critical sentinel pages and requires the read-only preflight to pass. This is
not a complete kernel address space: it omits the full kernel image, full stack,
boot responses, allocator metadata, device mappings, and per-CPU state. It is
not an activation test: ZyrOS still does not write CR3, change paging control
registers, or invalidate TLB entries.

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
- Do not reclaim bootloader or ACPI memory in this milestone.
- Do not modify active page tables or load a new CR3 in this milestone; mapping, unmapping, activation preflight, and table reclamation operate on detached candidates only.
- Keep address-space identity and lifecycle bookkeeping platform-neutral; the registry must not imply that an address space is active or own architecture-specific page tables.
- Do not assume arbitrary physical addresses are mapped.
- Keep virtual-memory descriptions architecture-neutral; only architecture backends may translate them into hardware page-table entries.
- Access only allocated usable frames through a validated platform mapping view.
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

## 0.0.28 — Physical memory ownership and reservations (in progress)

The memory core now defines reservation records with stable IDs, an owner, a
purpose, and descriptive lifetime metadata. A fixed-capacity registry keeps
records ordered by physical base and permits nested claims only when they have
the same owner. The registry rejects byte-overlapping claims from different
owners, and the PMM additionally rejects different-owner claims that touch the
same allocation frame after rounding. The PMM excludes the union of accepted
claims and rounds partial-page claims outward to complete allocation frames.
The allocator owns the non-Copy boot snapshot so that one snapshot cannot
initialize multiple independent PMMs.

Before allocator initialization, the x86-64 boot path records physical pages
for the complete linker-defined kernel image, the dedicated bootstrap stack,
the kernel-owned boot snapshot storage, the active page-table frames, the
current IDT/GDT descriptor tables, and the allocator reuse-metadata workspace.
Active page-table and descriptor-table owners are inferred from existing claims
and the normalized boot memory map. Every record is checked against that map.
The registry itself is kernel-owned BSS inside the already-reserved kernel image.

This milestone establishes ownership metadata only. It does not release any
reservation, reclaim bootloader memory, modify active page tables, write CR3,
invalidate TLBs, or activate a detached address space. The 0.0.28 build and
normal/controlled-exception QEMU checks remain pending GitHub Actions validation
on the exact commit.
