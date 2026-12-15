# ADR-052: Atomic compare-exchange updates for active x86-64 paging entries

- **Status:** Accepted for the QEMU-only active-table NX publication/rollback path after exact-commit CI Run `49592809932`; this is not an SMP or production-CR3 safety claim.
- **Date:** 2026-12-15
- **Scope:** WP05 Gate A.2.2.1 active-table HHDM NX transaction and its rollback path.
- **Related:** ADR-031, ADR-049, ADR-050, ADR-051.

## Exact-commit validation status

Run `49587521964` tested commit
`7d75fa7f76e5da69e6eb50dfd3d0c9a3514d402f`. The 448 Python regressions and
Project Metadata passed. Kernel Rustfmt failed on four formatter-only changes
in this file's implementation module; Hosted Platform Rustfmt passed. The
workflow did not reach Rust compilation, Clippy, ELF/W^X, ISO generation or
QEMU. This is a formatting blocker, not evidence of a Rust compile/runtime
failure. The CAS candidate remains Proposed and unaccepted.

## Exact-commit acceptance evidence — Run 49592809932

Run `49592809932` tested source commit
`1d5c093728f9d477a01f740ad494dfa809b77d2b`. Both Rustfmt workspaces, the
complete Rust/Clippy/ELF/ISO pipeline and all nine QEMU profiles passed. The
deterministic probe ran in all eight specialized profiles and reported
`publish_retries=2`, `restore_retries=2`, `preserved_ad=1`,
`unexpected_state_rejected=1`. The actual active NX transaction reported
`pte_cas_retries=0`; no naturally occurring hardware A/D race was observed in
these QEMU executions. The deterministic probe is the evidence that the
retry path behaves correctly when A/D changes between load and compare-exchange.

The active NX transaction committed 11/11 PTEs and completed 11 invalidations.
The dedicated rollback profile injected failure after five invalidations,
restored 11/11 PTEs, completed 11 rollback invalidations and verified the
original alias audit. Minimum Bootstrap Stack headroom was 41,544 B. The
Production ELF remained bit-identical to the CI #313 baseline; validation
`.bss` remained unchanged.

The accepted scope remains one BSP, IF=0, no online APs and QEMU-only
validation. The ADR does not establish SMP safety, remote TLB shootdown,
production HHDM mutation, APIC PTE publication or Production CR3 activation.

## Context

The active-table NX transaction changes a leaf PTE that is itself used by the
currently active paging hierarchy. x86 hardware may set Accessed (A) when a
paging-structure entry is used and Dirty (D) for a write to the mapped page.
These bits are hardware-managed and sticky. The current transaction previously
used a volatile read followed by a volatile write (`current | NX`) and a
similar read/modify/write during rollback. A hardware A/D update between those
operations could be overwritten by the software store.

ADR-051 already required either an atomic compare-exchange/retry protocol or a
sufficient architecture-specific proof. This ADR selects the compare-exchange
protocol and makes its failure semantics explicit.

## Decision

1. Use an aligned `AtomicU64` view of each PTE slot only after the active-table
   collector has proved the slot's physical identity, 4 KiB mapping, writable
   supervisor HHDM access, alignment and active level-one table ownership.
2. Read active PTE slots with atomic loads. Do not use volatile read/modify/write
   for active PTE publication or rollback.
3. Publish an update with strong compare-exchange (`AcqRel` success,
   `Acquire` failure). Construct the desired value from the desired
   software-controlled bits plus the A/D bits observed in the same CAS attempt.
4. Compare all software-controlled bits exactly while masking only A/D. If the
   CAS fails because hardware changed A/D, use the newly observed value and
   retry. If any other bit differs, fail closed.
5. Bound the retry loop to eight strong-CAS attempts. Strong CAS has no
   spurious failure; A/D bits are sticky and each can transition from zero to
   one once. Exhaustion is an error, not permission to fall back to a volatile
   store.
6. Rollback accepts only the original software state or the original state
   with NX published. It restores the original software-controlled bits with
   the same CAS loop while preserving the current A/D bits.
7. Before touching the active root, run a stack-local deterministic contract
   probe. It injects separate A and D updates between load and CAS for both
   publication and rollback, requires two retries in each case, verifies both
   bits survive, and rejects an unexpected software-available bit.
8. Keep this implementation in the existing QEMU-only page-table validation
   module. It adds no production code path, permanent BSS, heap or PMM
   allocation. Keep IF=0, one BSP, no APs and local INVLPG only.
9. Record actual CAS retries in the active NX diagnostic. The deterministic
   probe's retries are reported separately and are not counted as hardware
   races observed on the active PTEs.

## Non-goals and safety boundary

- This does not establish SMP safety or a remote TLB-shootdown protocol.
- This does not authorize APIC/IOAPIC PTE publication, MMIO dereference,
  interrupt enablement, production CR3 activation or Production HHDM mutation.
- This does not permit clearing A/D bits, changing cache attributes, changing
  physical addresses or changing any other PTE permission in this transaction.
- The compare-exchange protocol is for normal cacheable page-table memory, not
  MMIO register access.

## Acceptance

The exact pushed commit must pass both Rustfmt workspaces, all repository
regressions, dependency governance, Memory Core host/freestanding/telemetry,
Hosted Platform tests, Clippy, Production Kernel Release, ELF/W^X, both ISO
builds, Normal QEMU and all eight specialized QEMU profiles. Every applicable
profile must pass the deterministic A/D race probe. The dedicated HHDM NX
rollback profile must still inject failure after five invalidations and prove
restoration of every PTE, translation, TLB entry and alias audit. All active
NX checkpoints must retain at least 32 KiB stack headroom. Production ELF,
Production BSS and production behavior must remain unchanged.

## References

- Intel, *64 and IA-32 Architectures Software Developer's Manual*, Vol. 3A,
  §5.8 (Accessed and Dirty Flags) and §10.3 (Automatic Locking):
  https://cdrdv2-public.intel.com/843856/253668-sdm-vol-3a-dec-24.pdf
- Rust `core::sync::atomic::AtomicU64::from_ptr` (stable since 1.75; alignment
  and atomic-access requirements):
  https://doc.rust-lang.org/core/sync/atomic/struct.AtomicU64.html
- AMD, *AMD64 Architecture Programmer's Manual*, Vol. 2, §5.4.2 (Notes on
  Accessed and Dirty Bits):
  https://www.scs.stanford.edu/~zyedidia/docs/x86/amd-manual.pdf
- Linux x86 page-table implementation: `ptep_set_wrprotect` uses `cmpxchg` to
  avoid losing a hardware Dirty-bit update:
  https://linux.googlesource.com/linux/kernel/git/torvalds/linux.git/+/a74306e2e676f9775457366fc047a660fbf02f26/arch/x86/include/asm/pgtable.h

## Consequences

The active NX transition no longer relies on a volatile software read/modify/write
for the PTE slots it changes. The deterministic probe verifies the retry and
preservation algorithm without modifying the active root. This is a stronger
candidate design, not an acceptance claim: ADR-051 remains Proposed until the
exact-commit CI evidence above passes.
