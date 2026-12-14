# ZyrOS Engineering Standards

**Status:** Project engineering policy, effective for new work packages from 2026-12-13.

This document defines how ZyrOS decomposes work, assigns stable identifiers,
organizes modules, versions releases, and accepts changes. It adopts relevant
international standards as reference frameworks; it does not claim that an ISO
standard prescribes ZyrOS-specific identifier syntax or Rust module layout.

## 1. Normative and reference baseline

| Reference | ZyrOS application |
|---|---|
| ISO 21511:2026 | Hierarchical Work Breakdown Structure (WBS), unique element identifiers, progressive elaboration and scope completeness |
| ISO/IEC/IEEE 42010:2022 | Architecture descriptions, viewpoints, concerns, decisions and traceability |
| ISO/IEC/IEEE 12207:2026 | Software life-cycle processes and incremental development, verification, operation and maintenance |
| ISO/IEC 25010:2023 | Product-quality characteristics and measurable acceptance criteria |
| Semantic Versioning 2.0.0 | Public package/API release versioning |
| ACPI Specification 6.6 or the revision identified by platform firmware | Firmware-table layout, checksums, reserved fields and hardware-discovery semantics |

The WBS code format below is a ZyrOS project convention aligned with the
hierarchical and unique-identifier guidance of ISO 21511:2026. The ISO standard
does not mandate this literal code format. The project applies the 100% rule:
children collectively represent the complete scope of their parent; shared
cross-cutting acceptance criteria are linked, not counted twice as separate
implementation work.

## 2. Identifier system

Identifiers are immutable. Reordering work, changing a module name, or moving a
work package does not change its identifier. Retired identifiers are never
reused. Legacy milestone labels (for example `K-05` and `B2.0B.2`) remain as
aliases in documentation so historical CI and ADR references continue to work.

### 2.1 WBS element identifiers

```text
ZYR                       Project
ZYR.02                    Product workstream
ZYR.02.01                 Sub-workstream
ZYR.02.01.01              Subsystem
ZYR.02.01.01.003          Work package / milestone
ZYR.02.01.01.003-WP02     Work-package deliverable
ZYR.02.01.01.003-T004     Test case
```

Rules:

- Use dot-separated numeric levels, with a stable `ZYR` project prefix.
- Do not encode priority, owner, current status, date, or commit hash in an ID.
- Decompose only as far as needed to assign ownership, estimate, implement and
  verify the work. Do not create a new level for every function or file.
- A work package must have one accountable parent and a clear deliverable.
- A test ID belongs to the work package whose requirement it verifies.
- Dependencies are explicit links; identifiers do not imply execution order.

### 2.2 Workstream registry

| WBS | Workstream |
|---|---|
| `ZYR.01` | Product, requirements and architecture |
| `ZYR.02` | Native Kernel, boot and hardware |
| `ZYR.03` | Memory and resource management |
| `ZYR.04` | Native system platform and services |
| `ZYR.05` | Intelligence Core |
| `ZYR.06` | Device Fabric and Managed Nodes |
| `ZYR.07` | Experience, shell and applications |
| `ZYR.08` | Quality, security, verification and release engineering |
| `ZYR.09` | Resource efficiency, performance and observability |

`ZYR.09` owns distinct resource-measurement and budget deliverables. Resource
constraints also appear as acceptance attributes on affected work packages;
those references do not duplicate the implementation scope.

### 2.3 Current platform-discovery WBS mapping

| Stable WBS ID | Existing milestone alias | Deliverable | State at baseline |
|---|---|---|---|
| `ZYR.02.01.01.001` | B2.0A | RSDP handoff and validation | Accepted |
| `ZYR.02.01.01.002` | B2.0B.1 | RSDT/XSDT root catalog | Accepted |
| `ZYR.02.01.01.003` | B2.0B.2 / K-05 first increment | Bounded MADT/FADT snapshots | Accepted by exact-commit CI Run `49159012712` |
| `ZYR.02.01.01.004` | B2.0C | PAT discovery and detached audited UC 4 KiB MMIO mapping | Accepted by exact-commit CI Run `49213185875` |
| `ZYR.02.01.02.001` | B2.1 | APIC resources, xAPIC/IOAPIC and IRQ dispatch | In Progress — WP01/WP02 Accepted; WP03 APIC-base snapshot candidate |
| `ZYR.02.01.02.002` | B2.2 | Hardware timer calibration and one-shot interrupt | Planned |

## 3. Architecture and modularity rules

### 3.1 Module boundary

Each subsystem owns its domain types, validation rules, errors, and focused
contract tests. The public boundary exposes immutable, validated data or a
narrow service interface. Internal representation remains private unless a
real consumer needs it.

### 3.2 Dependency direction

- Hardware-independent policy must not depend on x86 register access.
- Firmware parsers produce validated snapshots; they do not activate hardware.
- Drivers consume platform snapshots through explicit interfaces.
- Kernel mechanisms do not depend on Intelligence, network, cloud, RHELMA or
  Device Fabric services.
- `platform/` hosted crates remain independent of the freestanding Kernel.
- No cyclic module or crate dependencies.

### 3.3 Avoid both monoliths and over-fragmentation

Create a module when it has a distinct domain responsibility, lifecycle,
validation contract, or likely independent evolution. Do not create a module
solely to move a short helper or to reduce a file's line count. A small number
of cohesive modules is preferred over one large file or dozens of trivial
wrappers.

### 3.4 Early-boot constraints

Early-boot code must be bounded, deterministic and allocation-free unless a
specific stage has explicitly established a safe allocator. Firmware pointers
must not escape the capture boundary. Snapshots use checked lengths, fixed
capacity, explicit overflow errors and documented lifetimes. Parsing must not
perform MMIO, port I/O, interrupt enablement or ownership transitions.

## 4. Change and acceptance policy

Every work package records:

1. stable WBS ID and legacy milestone alias, if any;
2. purpose, scope, non-goals and dependencies;
3. module/API boundary and ownership model;
4. resource impact (RAM, stack, CPU, storage or network as applicable);
5. normal-path and failure-path tests;
6. exact acceptance evidence and rollback/recovery behavior;
7. status: Proposed, In Progress, Candidate, Accepted, Deferred or Rejected.

A work package is **Accepted** only after the exact pushed commit passes its
required CI, tests and runtime evidence. Local static tests or successful ZIP
creation do not establish Rust compilation or QEMU acceptance.

Use one coherent behavior/architecture change per commit. Kernel behavior
changes must not be bundled with hosted Device Fabric or Intelligence runtime
changes. Conventional Commit subjects are the repository convention; they are
not represented as an ISO requirement.

## 5. Release versioning

Cargo packages use Semantic Versioning `MAJOR.MINOR.PATCH`:

- `PATCH`: backward-compatible bug fix;
- `MINOR`: backward-compatible feature/API addition;
- `MAJOR`: incompatible public API change.

The Kernel is currently `0.0.80`, an experimental pre-1.0 package. Under
SemVer 2.0.0, the public API is not yet stable while `MAJOR` is zero. Package
versions, product release versions, WBS IDs, ADR IDs, and CI run numbers are
separate namespaces and must not be conflated. Do not bump a package version
just because a WBS milestone or CI run changes.

## 6. Quality and delivery balance

The quality model is informed by ISO/IEC 25010:2023, including functional
suitability, reliability, performance efficiency, interaction capability,
security, compatibility, maintainability, flexibility and safety. ZyrOS uses
risk-based evidence rather than demanding identical ceremony for every change.

- Memory safety, privilege boundaries, boot integrity and data-loss risks are
  blocking acceptance criteria.
- Low-risk refactors require focused tests and exact CI but do not require
  unrelated full-system redesign.
- Performance optimization requires measurements and a declared workload.
- Warning cleanup and cosmetic refactors must not block delivery of useful
  capabilities unless they reveal a correctness or security defect.
- Every milestone should deliver an observable capability or retire a named
  risk; avoid milestones whose only output is more decomposition.

## 7. Change control

This policy is the source of truth for WBS numbering and module-boundary rules.
The WBS dictionary is maintained in [WORK_BREAKDOWN_STRUCTURE.md](WORK_BREAKDOWN_STRUCTURE.md).
Architecture decisions are recorded in numbered ADRs. A change to a stable
module contract, trust boundary, ownership model, or release policy requires
an ADR update or a new ADR. Historical identifiers and accepted CI evidence
remain unchanged.

## 8. External references

- [ISO 21511:2026 — Work breakdown structures](https://www.iso.org/standard/87898.html)
- [ISO/IEC/IEEE 42010:2022 — Architecture description](https://www.iso.org/standard/74393.html)
- [ISO/IEC/IEEE 12207:2026 — Software life-cycle processes](https://www.iso.org/standard/90219.html)
- [ISO/IEC 25010:2023 — Product quality model](https://www.iso.org/standard/78176.html)
- [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html)
- [UEFI Forum — ACPI Specification 6.5](https://uefi.org/specs/ACPI/6.5/)
