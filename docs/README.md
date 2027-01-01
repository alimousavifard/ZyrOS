# ZyrOS documentation

This directory contains the maintained documentation set. The root [README](../README.md) is the project landing page; this page is the documentation index.

## Maintained documents

The root [CHANGELOG](../CHANGELOG.md) records unreleased source changes and validation boundaries.

| Document | Purpose |
|---|---|
| [PRODUCT_VISION.md](PRODUCT_VISION.md) | Product definition, pillars, scope, deployment dimensions and non-goals |
| [DEVICE_MODEL.md](DEVICE_MODEL.md) | Proposed Node/Device identity, inventory, capability and state contract |
| [STATUS.md](STATUS.md) | Exact current implementation and validation status |
| [PROJECT_COMPLETION.md](PROJECT_COMPLETION.md) | Workstream-based completion assessment and remaining release gates |
| [INDEPENDENT_OS_DELIVERY_PLAN.md](INDEPENDENT_OS_DELIVERY_PLAN.md) | Product-delivery phases and definition of done for an independent x86-64 OS |
| [PCI_CONTROLLER_INVENTORY.md](PCI_CONTROLLER_INVENTORY.md) | Bus-zero AHCI/NVMe/xHCI inventory contract and limits |
| [EARLY_BOOT_PANEL.md](EARLY_BOOT_PANEL.md) | Early framebuffer memory-map/ACPI diagnostic panel |
| [LOCAL_KEYBOARD.md](LOCAL_KEYBOARD.md) | Opt-in q35 PS/2 operator keyboard contract and test |
| [GPT_PARTITION_DISCOVERY.md](GPT_PARTITION_DISCOVERY.md) | Read-only GPT discovery and partitioned-disk store refusal |
| [BACKUP_GPT_RECOVERY.md](BACKUP_GPT_RECOVERY.md) | Read-only backup GPT recovery when the primary does not validate; format refused on recovered layouts |
| [GPT_REPAIR.md](GPT_REPAIR.md) | Consent-gated primary-GPT repair from a validated backup; entries first, header last, readback |
| [AHCI_READONLY.md](AHCI_READONLY.md) | AHCI GPT/ESP/install-plan discovery and consent-gated format/store mount |
| [NVME_READONLY.md](NVME_READONLY.md) | NVMe GPT/ESP/install-plan discovery and consent-gated format/store mount behind a sink-enforced write window |
| [ESP_FAT_INSPECTION.md](ESP_FAT_INSPECTION.md) | Read-only FAT32 ESP inspection and bounded root listing |
| [ESP_BOOT_FILE.md](ESP_BOOT_FILE.md) | Read-only EFI/BOOT/BOOTX64.EFI verification: bounded stream, FNV-1a digest, PE check |
| [INSTALL_PLAN.md](INSTALL_PLAN.md) | Target-disk identity and install plan: classed blockers, consent suffix |
| [STORE_CAPACITY.md](STORE_CAPACITY.md) | Journal-recorded store slot capacity up to 1024; legacy 16-slot headers exact |
| [BIG_OBJECT.md](BIG_OBJECT.md) | Multi-sector named object: v4 descriptor, chunk chain written before the header, CRC-validated get |
| [VFS.md](VFS.md) | Directories/paths over the named-object store: v5 table, bounded absolute paths, paginated list |
| [USERS.md](USERS.md) | Users and file owner/mode: v6 user/metadata tables, operator-selected identity, mode-bit enforcement |
| [STORE_IDENTITY.md](STORE_IDENTITY.md) | Store identity provisioning on the formatted data partition; reuse, mismatch and duplicate classes |
| [DATA_STORE_MOUNT.md](DATA_STORE_MOUNT.md) | Named-object store mounted on the formatted data partition at a checked offset |
| [INSTALL_FORMAT.md](INSTALL_FORMAT.md) | Consent-gated journaled data-partition format: two header sectors, power-loss states |
| [ARCHITECTURE.md](ARCHITECTURE.md) | Product planes, subsystem boundaries, RHELMA relationship |
| [ARCHITECTURE_DEBT.md](ARCHITECTURE_DEBT.md) | Kernel debt register, migration order and regression gates |
| [RESOURCE_EFFICIENCY.md](RESOURCE_EFFICIENCY.md) | Cross-cutting resource-budget contracts, pressure/recovery, fairness, adaptive control, measurement and security guardrails |
| [RESOURCE_WORKSPACE_INVENTORY.md](RESOURCE_WORKSPACE_INVENTORY.md) | Static Kernel workspace inventory, capacity accounting and optimization review candidates |
| [RESOURCE_CROSS_PROFILE_WORKSPACES.md](RESOURCE_CROSS_PROFILE_WORKSPACES.md) | Cross-profile runtime workspace observations with explicit snapshot/requirement semantics |
| [RESOURCE_PHYSICAL_MEMORY_ACCOUNTING.md](RESOURCE_PHYSICAL_MEMORY_ACCOUNTING.md) | Physical memory-map, reservation, PMM, HHDM, page-table and Buddy accounting baseline |
| [DEVELOPMENT_EFFICIENCY.md](DEVELOPMENT_EFFICIENCY.md) | CI timing baseline, warning debt and developer-feedback improvement backlog |
| [ENGINEERING_STANDARDS.md](ENGINEERING_STANDARDS.md) | WBS numbering, modularity, architecture, lifecycle, acceptance and package-version policy |
| [REPOSITORY_GOVERNANCE.md](REPOSITORY_GOVERNANCE.md) | Branches, commits, pull requests, labels, milestones, tags, metadata and repository controls |
| [RELEASE_POLICY.md](RELEASE_POLICY.md) | Authoritative product release versioning, gates, exact-commit validation, artifacts, checksums and publication procedure |
| [WORK_BREAKDOWN_STRUCTURE.md](WORK_BREAKDOWN_STRUCTURE.md) | Product-oriented WBS dictionary and active work-package definitions |
| [RESOURCE_BUDGET_CONTRACT_TEMPLATE.md](RESOURCE_BUDGET_CONTRACT_TEMPLATE.md) | Review template for subsystem/workload budgets; not runtime configuration |
| [ROADMAP.md](ROADMAP.md) | Milestones, dependencies and acceptance gates |
| [IMPLEMENTATION_COMMIT_PLAN.md](IMPLEMENTATION_COMMIT_PLAN.md) | Proposed commit subjects, scopes, dependencies and acceptance evidence |
| [DEVELOPMENT.md](DEVELOPMENT.md) | Toolchain, build, test, CI and contribution workflow |
| [SECURITY_MODEL.md](SECURITY_MODEL.md) | Trust boundaries, memory safety, execution policy and non-claims |
| [LICENSING.md](LICENSING.md) | License expression, scope, provenance and third-party rules |
| [DEPENDENCY_LICENSE_REVIEW.md](DEPENDENCY_LICENSE_REVIEW.md) | Exact-version evidence and checksum-bound legacy Cargo license reviews |
| [COMMERCIAL_USE.md](COMMERCIAL_USE.md) | Commercial-use permissions, non-exclusivity, trademark and future relicensing boundaries |
| [decisions/](decisions/README.md) | Architecture Decision Records, including ADR-038 resource efficiency, ADR-047 detached APIC mapping and proposed ADR-048 staged APIC discovery |
| [REFERENCE/PROJECT_HISTORY.md](REFERENCE/PROJECT_HISTORY.md) | Historical implementation and release notes |
| [REFERENCE/BUDDY_RUNTIME_HISTORY.md](REFERENCE/BUDDY_RUNTIME_HISTORY.md) | Detailed history of the global Buddy runtime work |
| [RESOURCE_RUNTIME_ALLOCATOR_TELEMETRY.md](RESOURCE_RUNTIME_ALLOCATOR_TELEMETRY.md) | Runtime allocator high-water telemetry contract |
| [RESOURCE_STACK_HIGH_WATER.md](RESOURCE_STACK_HIGH_WATER.md) | Bootstrap stack high-water reporting contract |
| [PERFORMANCE_BASELINE.md](PERFORMANCE_BASELINE.md) | PERF-01 count-based performance baseline and targets |

## Documentation authority

- `PRODUCT_VISION.md` is the source of truth for product intent, scope and non-goals.
- `ARCHITECTURE.md` is the source of truth for technical planes, subsystem boundaries and dependency rules.
- `RESOURCE_EFFICIENCY.md` is the source of truth for resource-budget contracts, pressure/recovery, fairness, adaptive-control and measurement guardrails; proposed policy does not imply implementation.
- `RESOURCE_WORKSPACE_INVENTORY.md` documents static Kernel storage accounting; static capacity does not imply live occupancy.
- `RESOURCE_CROSS_PROFILE_WORKSPACES.md` documents the observed nine-profile workspace matrix; maxima across profile checkpoints are not temporal high-water marks.
- `RESOURCE_PHYSICAL_MEMORY_ACCOUNTING.md` documents physical-memory reconciliation and the limits of existing runtime observations.
- `DEVELOPMENT_EFFICIENCY.md` records measured CI timings and the backlog for improving developer feedback without removing acceptance gates.
- `DEVICE_MODEL.md` defines the proposed Node/Device vocabulary; it does not claim implementation.
- `STATUS.md` is the source of truth for current implementation and validation.
- `ROADMAP.md` is a plan, not a claim that planned capabilities exist.
- `ENGINEERING_STANDARDS.md` is the source of truth for stable WBS identifiers, modularity rules and package-version policy.
- `RELEASE_POLICY.md` is the source of truth for product releases, release gates, artifact integrity and publication.
- `REPOSITORY_GOVERNANCE.md` is the source of truth for repository workflow, branch/commit/PR conventions and metadata.
- `WORK_BREAKDOWN_STRUCTURE.md` is the current product-oriented WBS dictionary; legacy milestone names remain aliases.
- `IMPLEMENTATION_COMMIT_PLAN.md` proposes reviewable commit boundaries; it does not mean the listed work has been completed.
- ADRs record decisions and their status. A proposed ADR is not an accepted implementation.
- Files under `REFERENCE/` are historical records. They do not override current status or architecture documents.

Per-run ZIP guides, patches, generated manifests, CI logs, and build outputs are not repository documentation and must not be committed.


The staged interrupt/timer design is documented in [ADR-034](decisions/ADR-034-x86-interrupt-controller-and-timer.md); modular ACPI parsing is specified by [ADR-042](decisions/ADR-042-modular-acpi-table-snapshots.md); PAT discovery and detached UC MMIO mapping are specified by the proposed [ADR-043](decisions/ADR-043-pat-and-detached-mmio-mapping.md).
