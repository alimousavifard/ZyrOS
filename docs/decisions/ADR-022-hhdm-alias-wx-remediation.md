# ADR-022: HHDM alias W^X remediation sequence

- Status: Proposed
- Date: 2026-12-06
- Baseline: CI #131, commit `cca1273e9999cc03382cd82a63c21f7227ce61e8`
- Related: ADR-021 Buddy C1.2 failure semantics

## Evidence

CI #131 reports:

```text
[BUDDY-HHDM-ACTIVE]
pages=16 writable=16 user=0 executable=16 wx=16
source=limine-inherited scope=reserved-test-zone
```

The same 64 KiB backing storage is verified through its kernel-image virtual
mapping as writable, supervisor-only and non-executable. The observed issue
is therefore an executable HHDM alias for physical frames whose kernel-image
alias is RW/NX. It is not evidence that every HHDM mapping is RWX.

The current experiment obtains its reserved 16-frame Buddy zone from
`BUDDY_PAGE_TABLE_TEST_MEMORY` in `.bss.zyros_buddy_page_table_test`. The
active HHDM alias is inspected by `PageTableInspector`; the experiment uses
the active direct map as its frame/table access path. The existing detached
page-table builder never activates its root and does not mutate active page
tables.

## Decision for C1.3 diagnostic stage

Before attempting any permission mutation, emit:
- exact physical base and length of the audited zone;
- exact HHDM virtual base and length;
- number of distinct active page-table leaf entries covering the zone;
- minimum and maximum leaf sizes observed;
- existing effective permission counts.

This reveals whether the 16 pages are covered by one large leaf or multiple
4 KiB leaves, and supplies exact addresses for a later reviewed transition.

## Explicit non-goals

- Do not write to active page-table entries in C1.3 diagnostic stage.
- Do not split a 2 MiB or 1 GiB leaf yet.
- Do not remove or alter the kernel-image mapping.
- Do not switch CR3 or enable the candidate root.
- Do not assume `invlpg` alone is sufficient before checking aliases, page
  size, global mappings, PCID state and all CPUs that may cache translations.
- Do not report W^X as remediated while any active physical alias remains
  writable and executable.

## Required design before remediation

A later mutation phase must specify and test:
1. ownership and writable access to every active page-table page being edited;
2. correct handling of large-leaf splitting, including parent/child permissions;
3. atomic publication ordering for new page-table entries;
4. local invalidation and, when SMP exists, cross-CPU TLB shootdown;
5. global-page and PCID semantics based on discovered CPU state;
6. rollback if any mapping or verification step fails;
7. post-change page-table walk over every alias of each physical frame.

## Acceptance for this diagnostic candidate

- exact-commit host tests and freestanding checks pass;
- kernel build and ELF validation pass;
- all four QEMU profiles pass;
- diagnostics contain a nonzero page count, exact physical/virtual range,
  leaf-entry count, and valid power-of-two leaf sizes;
- the original W+X count remains explicitly reported and remediation remains
  deferred until the mutation phase is accepted.


## Build-profile boundary — ADR-040

The R-01D4 candidate in ADR-040 treats the reserved test zone and its
alias/NX experiment as QEMU-validation-only workspaces. In that candidate, the
default non-validation kernel does not compile `BUDDY_PAGE_TABLE_TEST_MEMORY`
or the associated alias inventory; the eight specialized QEMU profiles
continue to compile and test the complete experiment. This separation remains
pending exact-commit CI #244. It does not remediate HHDM aliases for the rest of
the Kernel image and does not establish a global production HHDM W^X policy.
The original W+X observation remains scoped to the reserved test zone and
remediation remains a separate reviewed transaction.
