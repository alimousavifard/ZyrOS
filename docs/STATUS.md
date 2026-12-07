# ZyrOS engineering status

**Snapshot date:** 2026-12-07
**Kernel package version:** `0.0.80`
**Status:** experimental development; no stable release

## 1. Validation snapshot

| Evidence | Commit / run | Result |
|---|---|---|
| Latest exact-commit CI | [GitHub Actions #143](https://github.com/alimousavifard/ZyrOS/actions/runs/47812394499) · `ac547545deb0b1fef24d89cb12c3f9948b89c112` | **Passed** · 4m 36s |
| Kernel build and ELF validation | `ac54754` | Passed |
| Host memory-core tests and freestanding target check | `ac54754` | Passed |
| Hosted platform contract tests | `ac54754` | Passed |
| ISO generation | `ac54754` | Passed · `zyros-0.0.80-iso`, 1.46 MB |
| Normal, Exception, IST1, CR3 Rollback and HHDM NX Rollback QEMU profiles | `ac54754` | All passed |
| Boot diagnostics artifact | CI #143 | Produced · 40.5 KB ZIP |
| Production CR3 activation | Current | **NO-GO** |

The exact-commit workflow passed all jobs. The exception profile deliberately raises a controlled CPU exception and verifies its handler; its expected halt is not a Normal Boot failure.

## 2. Resolution of CI #142

CI #142 (`7dbbc59905425c8023a5eddeacb41aae2714578e`) built the kernel and passed Normal, Exception and IST1, but failed the dedicated post-`IRETQ` retention audit:

```text
failure_mask=0x0000000000000014
kernel_translation=0
stack_translation=0
```

Root identity, workspace integrity, stack range, PMM accounting, Buddy claims and interrupt-state checks passed. The candidate walker rejected the hardware-managed Accessed bit on intermediate page-table entries after the candidate root had been loaded into CR3.

CI #143 validates the narrow correction: the walker ignores only the architectural Accessed bit when validating intermediate entries. It continues to reject unrelated flags, including User, NX, Huge, cache-control, Dirty, Global and software-available bits. The boot contract test for this policy passed, and the full exact-commit CI passed.

## 3. Post-IRETQ retention audit — CI #143

The dedicated CR3 rollback profile now reports:

```text
[CR3-POST-RESUME-CHECKS]
root=1
workspace=1
kernel_translation=1
stack_in_range=1
stack_translation=1
pmm=1
failure_mask=0x0000000000000000
```

### Root and workspace

- Candidate root: `0x0000000000012000`.
- Restored active/old root: `0x000000000ff7e000`.
- Candidate root remains distinct; root slot and raw CR3 checks passed.
- Workspace capacity: 512 frame slots; 10 used; 502 available.
- Mapping count: 1516; all 512 frame addresses were unique and aligned.

### Kernel mapping

- Kernel VA: `0xffffffff80000000`.
- Candidate and active physical address: `0x000000000fc80000`.
- Page size: 4096 bytes.
- Effective permissions: read-only, executable, supervisor.
- Candidate and active translation checks passed.

### Resumed stack mapping

- Post-resume RSP: `0xffffffff8023e220`.
- Bootstrap stack range: `0xffffffff80239000..0xffffffff80249000`.
- Candidate and active physical address for RSP: `0x000000000febe220`.
- Page size: 4096 bytes.
- Effective permissions: writable, NX, supervisor.
- Range, translation and permission checks passed.

### PMM retention

```text
[CR3-POST-RESUME-PMM]
consistent=1
allocated=512
expected_allocated=512
total=64795
expected_total=64795
issued=517
reusable=5
never_issued=64278
claims_clear=1
interrupts_disabled=1
verified=1
```

The 512 candidate page-table frames remain retained. `quiescence=deferred` is intentional: this test does not authorize candidate-frame reclamation.

## 4. HHDM NX transaction evidence

The dedicated rollback profile injected a failure after five local TLB invalidations, restored all 16 PTEs, executed 16 rollback invalidations, and verified the original alias inventory. It then repeated the NX transaction successfully.

The post-commit audit reported zero executable aliases and zero W+X aliases in the reserved 16-page test zone. This is bounded test-zone evidence, not a claim of whole-system W^X compliance.

## 5. Production activation boundary

The boot-time readiness record continues to report:

```text
[ACTIVATION-READINESS]
decision=NO-GO
blockers=1
passed_checks=20
rollback_mechanism_verified=0
```

This is deliberately separate from the later test-only CR3 rollback probe. The probe demonstrates a controlled rollback and `IRETQ` continuation in its dedicated QEMU profile; it does not set production activation evidence or prove SMP TLB shootdown, interrupt-controller integration, scheduler safety, device quiescence, or safe reclamation.

Production CR3 activation must remain disabled until those requirements have independent designs, implementation and exact-commit acceptance tests.

## 6. Implemented foundations

| Area | Current state |
|---|---|
| Boot | Limine-based x86-64 entry, validated boot responses, owned boot snapshot and bootstrap stack |
| CPU | CPUID identity, feature and topology discovery |
| Exceptions | CPU exception IDT, serial diagnostics and controlled exception tests |
| Descriptor tables | Kernel-owned GDT, TSS and dedicated Double Fault IST1 |
| Physical memory | Reservation-aware PMM, ownership tokens, explicit zeroing and reuse |
| Buddy allocator | Multi-zone planning, ownership transfer, bounded allocation/free and stress tests |
| Virtual memory | Active page-table inspection and detached construction, mapping, protection, guard and teardown contracts |
| HHDM hardening | Reserved-zone physical alias inventory, transactional NX update and injected rollback test |
| CR3 | Test-only candidate-root switch, controlled `#UD`, old-root restoration, `IRETQ` continuation and post-resume retention audit |
| Hosted platform | Capability, device-protocol, intelligence-profile and model-routing contracts |

These are bounded implementations and test results, not evidence of a complete general-purpose operating system.

## 7. Not implemented or not production-ready

- Production Address Space activation and teardown
- SMP, AP startup, remote TLB shootdown and per-CPU state
- Hardware interrupt controller and production timer subsystem
- General kernel heap service
- Kernel threads, scheduler and process lifecycle
- User mode, privilege separation and system-call ABI
- Production IPC
- PCI/device discovery and a general driver framework
- Persistent filesystem, block storage and networking stack
- Graphics, desktop shell and native application runtime
- Intelligence Core runtime, durable memory/context, planner and Agent execution
- Device Fabric discovery, transport, persistent replay protection and distributed execution

## 8. Repository and platform hygiene

The C1.3.8 baseline establishes a canonical documentation set, dual MIT OR Apache-2.0 licensing for project-authored materials, RHELMA provenance notice, SPDX identifiers, consistent Cargo license metadata, editor/line-ending rules, and removal of generated per-run guides and duplicate notices.

The following repository-level items remain open and must be closed before calling the repository fully release-ready:

1. Generate and commit `platform/Cargo.lock` using the pinned stable toolchain; then change the platform CI test to `--locked`.
2. Generate and review a transitive third-party dependency license inventory and vulnerability/advisory report before distribution.
3. Promote `cargo fmt --check` and an agreed Clippy policy to CI acceptance gates after formatting and warning baselines are reviewed.
4. Define a supported hardware matrix, release-tag policy, artifact-signing process and reproducible release procedure.

The root Kernel workspace already has a committed `Cargo.lock` and its build scripts use `--locked`. The hosted `platform/` workspace remains separate from the freestanding Kernel and is not a Kernel dependency.

## 9. Repository metadata-checker regression — run 47821744693

The latest attempted validation on commit `54d60dedadef0e2914e695bb0d32fccbeb7132ff` stopped in `scripts/check-project-metadata.py` with:

```text
metadata check: generated/local directory must not be committed: .git
```

The checker used `ROOT.rglob("*")`, so it traversed Git's private administrative directory even though `.git` is not a tracked project path. The workflow stopped before host tests, freestanding compilation, ELF validation, ISO generation or QEMU. No Kernel or CR3 regression can be inferred from this run.

The C1.3.10 correction obtains the source inventory from `git ls-files --cached -z` when running in the repository root. This checks staged/tracked paths only, excludes Git's internal metadata by construction, and still detects tracked generated paths such as `build/` or `target/`. Source-only ZIPs use a filesystem fallback that prunes known local/generated directories. Dedicated regression tests cover both behaviors and run before the metadata checker in CI.

The latest passing Kernel evidence remains CI #143 on `ac54754`. The metadata-checker correction is not accepted until its own exact-commit CI completes the full build and QEMU matrix.

## 10. Release status

- Package version `0.0.80` is experimental; no stable release is declared.
- No desktop, mobile, server or production device-fabric readiness claim is made.
- AI/Agent components do not receive privileged Kernel authority.
- Production CR3 activation remains `NO-GO`.
