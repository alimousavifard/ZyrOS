# Architecture Decision Records

ADRs record durable architecture and engineering decisions. Status is explicit: **Proposed** is not accepted; **Accepted** requires the stated evidence. Historical ADRs remain available even when superseded.

| ADR | Decision | Status |
|---|---|---|
| [013](ADR-013-rhelma-zyros-boundary.md) | ADR-013: RHELMA and ZyrOS Product Boundary |  Proposed for approval |
| [014](ADR-014-device-identity-and-protocol.md) | ADR-014: Device Identity and Authenticated Fabric Protocol |  Proposed for approval |
| [015](ADR-015-dual-authority-agent-execution.md) | ADR-015: Dual-Authority Agent Execution |  Proposed for approval |
| [016](ADR-016-rhelma-code-reuse.md) | ADR-016: RHELMA Code Reuse and Shared Contracts |  Accepted; licensing clause superseded by ADR-030 |
| [017](ADR-017-buddy-prepare-commit-boundary.md) | ADR-017: Separate Buddy Construction from Physical-Domain Commit |  Proposed for review; implemented as an experimental 0.0.79 candidate |
| [018](ADR-018-atomic-buddy-zone-manager-commit.md) | ADR-018: Two-Phase Multi-Zone Buddy Manager Commit |  Proposed for review; implemented as an experimental 0.0.80 candidate |
| [019](ADR-019-late-boot-global-buddy-runtime-activation.md) | ADR-019: Late-Boot Global Buddy Runtime Activation |  Accepted for the bounded single-BSP boot integration; CI #127 passed on 6 December 2026 |
| [020](ADR-020-buddy-runtime-hardening-c1.1.md) | ADR-020: Buddy Runtime Hardening and Memory-Map Inventory (C1.1) |  Proposed; exact-commit CI pending |
| [021](ADR-021-buddy-c1.2-failure-semantics.md) | ADR-021: Buddy C1.2 bounded-metadata failure semantics | Proposed |
| [022](ADR-022-hhdm-alias-wx-remediation.md) | ADR-022: HHDM alias W^X remediation sequence | Proposed |
| [023](ADR-023-hhdm-nx-transition-preflight.md) | ADR-023: HHDM NX transition preflight | Proposed |
| [024](ADR-024-hhdm-physical-alias-inventory.md) | ADR-024: Complete active physical-alias inventory before HHDM NX mutation | Accepted |
| [025](ADR-025-hhdm-nx-active-transaction.md) | ADR-025: Transactional NX remediation for the reserved HHDM test zone | Implemented; rollback fault-injection validation pending |
| [026](ADR-026-hhdm-nx-rollback-fault-injection.md) | ADR-026: Fault-injection validation for HHDM NX transaction rollback | Accepted |
| [027](ADR-027-resumable-cr3-rollback-probe.md) | ADR-027: Resumable test-only CR3 rollback probe | Accepted |
| [028](ADR-028-post-resume-candidate-retention-audit.md) | ADR-028: Post-resume candidate page-table retention audit | Accepted after CI #143 |
| [029](ADR-029-post-resume-retention-diagnostics.md) | ADR-029: Per-condition diagnostics for post-resume candidate retention | Accepted after CI #143 |
| [030](ADR-030-project-dual-license.md) | Dual licensing for project-authored ZyrOS materials | Accepted |
| [031](ADR-031-hardware-accessed-bit-in-page-tables.md) | Accept the hardware-managed Accessed bit in intermediate page-table entries | Accepted after CI #143 |
| [032](ADR-032-commercial-use-and-contribution-rights.md) | Commercial use and future contribution rights | Accepted; CLA template remains inactive |

Current implementation status is maintained in [STATUS.md](../STATUS.md). Historical implementation notes are in [REFERENCE](../REFERENCE/PROJECT_HISTORY.md).

| [033](ADR-033-legacy-cargo-dual-license-review.md) | Exact, lockfile-bound review of two legacy Cargo dual-license declarations | Accepted after CI #152; applies to the exact locked dependency set |
| [034](ADR-034-x86-interrupt-controller-and-timer.md) | Staged x86-64 interrupt-controller and hardware-timer bring-up | Accepted for staged implementation; B2.0A accepted by CI #157; B2.0B.1 accepted by CI #176 |
| [035](ADR-035-ci-performance-and-qemu-shutdown.md) | Deterministic QEMU shutdown and CI Cargo cache policy | Accepted after exact-commit CI #176; QEMU summary-table layout follow-up pending |
| [036](ADR-036-device-and-node-resource-model.md) | Separate Node identity from Device resource identity and deployment dimensions | Proposed for review |
| [037](ADR-037-buddy-capacity-fallback.md) | Distinguish Buddy workspace-capacity fallback from fail-closed handoff errors | Proposed; implementation candidate pending exact-commit CI |
| [038](ADR-038-resource-efficiency-and-adaptive-budgets.md) | Make measured, adaptive resource efficiency a cross-cutting requirement without weakening security | Expanded proposal; Proposed for review |
| [039](ADR-039-compact-buddy-free-block-slots.md) | Compact Buddy free-block slots with explicit occupancy while preserving allocator invariants | Accepted after exact-commit CI #243 |
| [040](ADR-040-buddy-page-table-validation-build.md) | Keep one-shot Buddy page-table validation workspaces out of the default production kernel | Accepted after exact-commit CI #245 |
| [041](ADR-041-runtime-allocator-high-water-telemetry.md) | Add QEMU-only PMM/Buddy high-water telemetry without changing production allocator policy | Implemented candidate; exact-commit CI pending |
| [042](ADR-042-modular-acpi-table-snapshots.md) | Modular ACPI table parsing and immutable platform snapshots | Accepted after exact-commit CI Run `49159012712` |
| [043](ADR-043-pat-and-detached-mmio-mapping.md) | Read-only PAT discovery and audited detached UC MMIO mappings | Accepted for staged B2.0C boundary after CI #49213185875 |
| [044](ADR-044-apic-candidate-resource-registry.md) | Candidate-only APIC resource registry | Accepted after exact-commit CI #49253447815 |
| [045](ADR-045-apic-active-alias-audit.md) | Complete active-root alias audit for APIC resources | Accepted after exact-commit CI #49262902548 |
| [046](ADR-046-apic-base-mode-snapshot.md) | Read-only IA32_APIC_BASE mode snapshot | Proposed — WP03 exact-commit CI pending |

| [047](ADR-047-detached-apic-mmio-mapping.md) | ADR-047: Detached test-only APIC UC mapping transaction | Accepted after exact-commit CI Run `49309782137` |
| [048](ADR-048-xapic-ioapic-discovery-safe-initialization.md) | ADR-048: Staged xAPIC/IOAPIC discovery and fail-closed masking | Gate A.1 accepted by CI #300. Gate A.2 accepted on single-BSP q35 through Run 358. B.1 reviewed in ADR-057 |
| [049](ADR-049-wp05-active-root-apic-window-preflight.md) | WP05 active-root APIC window and transaction gates | A.2.1 accepted by CI #303; A.2.2.1 planning candidate |
| [050](ADR-050-active-page-table-hhdm-nx-precondition.md) | WP05 active page-table HHDM NX precondition | Proposed; CI #308 completed ten-frame topology; NX transaction is ADR-051 candidate |
| [051](ADR-051-active-table-hhdm-nx-transaction.md) | Transactional NX hardening for active page-table HHDM aliases | Accepted for QEMU-only single-BSP path by Run `49592809932` |
| [052](ADR-052-atomic-active-pte-updates.md) | Atomic compare-exchange updates for active x86-64 paging entries | Accepted for QEMU-only active NX publication/rollback by Run `49592809932` |
| [053](ADR-053-active-apic-mmio-pte-publication.md) | Transactional publication of active-root APIC UC mappings | Accepted for the q35 publication path in Run 354 |
| [054](ADR-054-active-apic-path-plan.md) | Read-only active APIC page-table path and CPU-state model | Accepted for read-only planning by exact-commit CI Run `49631331514` |
| [055](ADR-055-offline-apic-subtree-construction.md) | WP05 offline APIC page-table suffix construction and ownership | Accepted — exact-commit CI Run `49718908271` |
| [056](ADR-056-controlled-active-apic-subtree-publication.md) | Controlled active APIC subtree publication | Accepted for q35 publication and clean unmap in Run 354. Run 355 accepted resume. Run 356 accepted endpoint cancellation. Run 357 accepted post-install cuts. Run 358 accepted final invalidation on single-BSP q35 |
| [057](ADR-057-q35-local-apic-version-read.md) | One Local APIC Version read after verified publication | Accepted on q35 in Run 360 |
| [058](ADR-058-q35-ioapic-discovery.md) | IOAPIC identity and GSI discovery | Accepted on q35 in Run 361 |
| [059](ADR-059-q35-ioapic-masking.md) | IOAPIC masking and readback | Accepted on q35 in Run 362 |
| [060](ADR-060-q35-irq-entry.md) | WP05 acceptance and software spurious-vector entry | WP06-01 accepted in Run 363 |
| [061](ADR-061-q35-timer-accounting.md) | One software timer tick with a mock EOI | WP06-02 accepted in Run 364 |
| [062](ADR-062-lapic-isr-snapshot.md) | Read-only LAPIC in-service snapshot | WP06-03 accepted in Run 365 |
| [063](ADR-063-lapic-timer-state.md) | Masked LAPIC timer and pending requests | WP06-04 accepted in Run 366 |
| [064](ADR-064-timer-lifecycle.md) | Bounded timer lifecycle on the host | WP06-05 accepted in Run 367 |
| [065](ADR-065-timer-restore.md) | Verify masked rollback and final readback | WP06-06 accepted in Run 367 |
| [066](ADR-066-masked-lapic-restore.md) | Isolated masked LAPIC rollback | WP06-07 accepted in Run 368 |
| [067](ADR-067-masked-countdown.md) | Masked countdown and synthetic tick budget | WP06-08 accepted in Run 369 |
| [068](ADR-068-pm-clock.md) | Isolated ACPI PM reference clock | WP06-09 accepted in Run 370 |
| [069](ADR-069-lapic-calibration.md) | Bracket masked LAPIC counts against the PM clock | WP06-10 accepted in Run 371 |
| [070](ADR-070-masked-one-shot-prediction.md) | Check masked one-shot prediction and expiry against the calibrated rate | WP06-11 accepted in CI run 51276198068 (PR #5, merged 95c4b27) |
| [071](ADR-071-delivery-preparation.md) | Audit delivery registers and gate lifetime before live delivery | WP06-12 accepted in CI run 51282631768 (PR #6, merged a3fe51f) |
| [072](ADR-072-live-delivery.md) | One live unmasked one-shot delivery with a real EOI | WP06-13 accepted in CI run 51356611838 (PR #7, merged b18adc7) |
| [073](ADR-073-kernel-heap.md) | Bounded kernel heap core | KH-01 accepted in CI run 51364507606 (PR #8, merged c8a9c5a) |
| [074](ADR-074-cooperative-kernel-threads.md) | Cooperative kernel threads | KT-01 accepted in CI run 51377921106 (PR #9, merged 79485b7) |
| [075](ADR-075-periodic-lapic-tick.md) | Periodic LAPIC tick with exactly-N delivery and controlled stop | TM-01 accepted in CI run 51390568106 (PR #10, merged dab0fcc) |
| [076](ADR-076-preemptive-kernel-scheduling.md) | Preemptive kernel-thread scheduling mechanism | KS-01a accepted in CI run 51408585145 (PR #11, merged 10dafd2) |
| [077](ADR-077-scheduler-policy-kh02-locks.md) | Scheduler policy and KH-02 lock discipline | KS-01b accepted in CI run 51415155561 (PR #12, merged 87be57d) |
| [078](ADR-078-sustained-candidate-root.md) | Sustained candidate-root operation in isolation | CR3-01 accepted in CI run 51450276350 (PR #13, merged e6b4245) |
| [079](ADR-079-scheduler-under-candidate-root.md) | Scheduler under candidate root with guard pages | CR3-02 accepted in CI run 51457931590 (PR #14, merged cec4166) |
| [080](ADR-080-ring3-entry-exit.md) | Ring-3 entry/exit proof | UM-01 accepted in CI run 51467032414 (PR #15, merged 7b29480) |
| [081](ADR-081-process-syscall-abi.md) | Processes and syscall ABI v0 | UM-02a accepted in CI run 51517096910 (PR #16, merged d3d14e9) |
| [082](ADR-082-timer-preemption-sleep.md) | Timer preemption and sleep for processes | UM-02b accepted in CI run 51523387283 (PR #17, merged 1b533ac) |
| [083](ADR-083-production-cr3-activation.md) | Production CR3 activation after verified rollback | GATE-01 accepted in CI run 51638438635 (PR #18, merged efa5f47) |
| [084](ADR-084-production-runtime-tick-scheduler.md) | Live production runtime: tick and scheduler in normal boot | GATE-02a accepted in CI run 51652696895 (PR #19, merged c76f036) |
| [085](ADR-085-production-init-process.md) | Embedded init process in normal boot | GATE-02b accepted in CI Run #407 (51658720873, PR #20, merged 80df462) |
| [086](ADR-086-unified-kernel-user-dispatcher.md) | Unified kernel+user dispatcher (isolation + production flip) | NV-01a accepted Run #412 (PR #21, `6914536`); NV-01b accepted Run #429 (PR #23, `5677a34`, 34 profiles) |
| [087](ADR-087-spawn-wait-reap.md) | Spawn, wait and reap in normal boot (ABI v0.2) | NV-02 accepted Run #438 (PR #25, `b5310da`, 34 profiles) |
| [088](ADR-088-ipc-console-service.md) | IPC and console service in normal boot (ABI v0.3) | NV-03 accepted Run #442 (PR #26, `46297a7`, 34 profiles) |
| [089](ADR-089-elf-loader.md) | ELF loader in normal boot (static ELF64, W^X) | NV-04 accepted (PR #27, merged `8107443`, 34 profiles) |
| [090](ADR-090-service-supervision.md) | Service supervision in normal boot (static table, restart policies) | NV-05 accepted Run #446 (PR #28, `72033aa`, 34 profiles) |
| [091](ADR-091-operator-commands-shutdown.md) | Operator commands, shutdown/reboot in normal boot (ABI v0.5) | NV-06 accepted (PR #29, merged `9bc3353`, 34 profiles) |
| [092](ADR-092-persistent-storage.md) | Persistent storage in normal boot (virtio-blk, tiny CRC slot FS, ABI v0.6) | NV-07 accepted (PR #30, merged `f761b0c`, 34 profiles) |
| [093](ADR-093-node-identity-health-demo.md) | Node identity, health and Node v0 demo gate (ABI v0.7) | NV-08 accepted Run #455 (PR #31, merged `8f0c208`, 34 profiles, version 0.1.0) |
| [094](ADR-094-net-protocol-model.md) | Net protocol model, host-only (Ethernet/ARP/IPv4/ICMP/UDP) | NW-01 accepted Run #457 (PR #32, merged `488d217`, 34 profiles, version 0.1.0) |
| [095](ADR-095-virtio-net-frame-pipe.md) | virtio-net device and frame pipe in normal boot (ABI v0.8) | NW-02 accepted Run #459 (PR #33, merged `349136f`, 34 profiles, version 0.1.0) |
| [096](ADR-096-net-service-ping.md) | Supervised ring-3 net service and ping (ABI v0.9) | NW-03 accepted (PR #35, CI green, merged `25101b2`, 34 profiles, version 0.1.0) |
| [097](ADR-097-udp-echo-node-v01.md) | UDP echo and Node v0.1 demo gate (ABI v0.10) | NW-04 accepted (PR #36, CI green, merged `2a8cd1f`, 34 profiles, version 0.2.0) |
| [098](ADR-098-persistent-runtime-production-isolation.md) | Persistent runtime and production isolation | AD-05+06 accepted (PR #37, merged `a09df2d`, 34 profiles, version 0.2.0) |
| [099](ADR-099-userspace-rust-elf-quota.md) | Independent Rust userspace program, multi-page ELF loader and per-process quota | AD-07 accepted (exact commit `94b9e65`, CI Run #474, 34-profile baseline, version 0.2.0) |
| [100](ADR-100-perf-baseline-production-separation.md) | Performance baseline and full Production/Validation separation | PERF-01+02 accepted (merged `3c08cc5`, 34 profiles, version 0.2.0) |
| [101](ADR-101-perf-logging-levels-ring-buffer.md) | Leveled logging and bounded ring buffer | PERF-03 accepted (merged `f2f25ad`, 34 profiles, version 0.2.0) |
| [102](ADR-102-perf-io-deadlines-test-stabilization.md) | I/O deadlines, per-service progress, phase accounting | PERF-04+05 accepted (merged `84e8d6d`, 34 profiles, version 0.2.0) |
| [103](ADR-103-perf-console-ipc-scheduler.md) | Console/IPC batching and scheduler efficiency | PERF-06+07 accepted (merged `1266df5`, 34 profiles, version 0.2.0) |
| [104](ADR-104-perf-memory-elf-network-rx.md) | Memory/ELF efficiency and batch network RX | PERF-08+09 accepted (merged `3ff2c5f`, 34 profiles, version 0.2.0) |
| [105](ADR-105-perf-runtime-split-quotas-stability.md) | Runtime split, oksvc Rust migration, per-service quotas, stability | PERF-10+11 accepted (merged `4ac936f`, 34 profiles, version 0.2.0) |
| [106](ADR-106-service-lifecycle.md) | Service lifecycle: explicit states, operator control, dependencies, failure classes | AD-08 accepted (merged `c3e8767`, 34 profiles, version 0.2.0) |
| [107](ADR-107-abi-sdk.md) | ABI v0.11 freeze and typed userspace SDK | AD-09 accepted (merged `803516b`, 34 profiles, version 0.2.0) |
| [108](ADR-108-fix-stability-storage-spawn-health.md) | Stability verdict, storage mount states, transactional spawn, health width | FIX-01..04 accepted (merged `bc04e35`, 34 profiles, version 0.2.0) |
| [109](ADR-109-stability-suites-error-classification.md) | Stability suites (boot-loop/idle/mixed/churn) and error classification with contained blast radius | STB-01+02 accepted (merged `ac7f0bd`, 34 profiles, version 0.2.0) |
| [110](ADR-110-resource-quotas.md) | Complete resource quotas: CPU budget throttle, IPC service+generation accounting, storage/net/child/log quotas | RES-01 accepted (merged `36098f6`, 34 profiles, version 0.2.0) |
| [111](ADR-111-service-lifecycle-complete.md) | Complete service lifecycle: production heartbeat service, stop timeout + escalation, exponential backoff cap, dependency restart refusal, operator commands all services, shutdown order | SVC-01 accepted (merged `b688f8a`, 34 profiles, version 0.2.0) |
| [112](ADR-112-net-independent-rx-deadlines-link-rust-netsvc.md) | Independent RX ring with classed backpressure, overall ping/udp deadlines (ETIMEDOUT), virtio link state/reconnect, Rust netsvc, ABI v0.12 net_info | NET-01 accepted (merged `9d523b3`, 34 profiles, version 0.2.0) |

| [113](ADR-113-health-status-contract-quota-errno-signed-spawn.md) | Health/status 256-byte node-line contract, quota errno replies in init, signed spawn handling, dynamic supervisor status, stopped-service net requests, ABI v0.13 | FIX-05..08 accepted (merged `6eaf422`, 34 profiles, version 0.2.0) |

| [114](ADR-114-test-stability-quota-contracts.md) | Semantic stability verdict (health identity/uptime, ping 4/4, boot-loop sequence), guest storage-quota boundary proof, cross-layer contract tests | Accepted; TEST-01..03 merged as `656fe29` |

**WP06 next review** covers hardware evidence for delivery closure after the host model passes CI. Live routing remains blocked.
| [115](ADR-115-error-recovery-completion.md) | Error recovery completion: stall auto-restart, storage/device I/O degradation to read-only, contained console/net-recv/kill refusals, ABI v0.14 EIO | REC-01 accepted (merged `46e8e1a`, version 0.2.0) |
| [116](ADR-116-rust-init-userspace.md) | Rust init in userspace: pid 1 as image 13 loaded through the ELF quota path, ABI v0.15 boot-flags slot, typed SDK init-only wrappers, blob removed | USR-01 accepted (merged `e6ac6e8`, version 0.2.0) |
| [117](ADR-117-arch-split-perf-gate.md) | Module split (process/unified_guest submodules, behavior-preserving) and PERF-12 performance regression gate over calibrated [RT-PERF]/[RT-PHASE] counts | ARCH-01 + PERF-12 accepted (merged `f6c047a`, version 0.2.0) |
| [118](ADR-118-fs-named-objects.md) | General persistent storage service: named objects in v3 whole-state records, ABI v0.16 store ops + ENOSPC, operator fs put/get/ls/rm, quotas and recovery semantics preserved | FS-01 accepted (merged `c8884ab`, version 0.2.0) |
| [119](ADR-119-device-model.md) | Device model crate (Node/Device/Identity/Inventory/Health/Capability/Policy/Workload/Task/ExecutionResult/AuditEvent), native inventory from live devices/services, operator `device`, ABI v0.17 NODE_OP_DEVICE; policy/task/audit design only | D-01 accepted `ee9d121` |
| [120](ADR-120-first-agent.md) | First real agent: operational observe/diagnose/policy-gated restart/audit cycle, operator `agent`, ABI v0.18 NODE_OP_AGENT | AGT-01 accepted on main `238f04c` |
| [121](ADR-121-fabric-two-node-link.md) | Authenticated two-node fabric link: HMAC-SHA-256 frames, nonce replay guard, inventory summary, remote observe only | FAB-01 accepted on main `6eeaa58` |
| [122](ADR-122-fabric-on-native-node.md) | Fabric on the native node: operator `fabric` listen window in netsvc (UDP 7778), kernel-built summary via ABI v0.19 NODE_OP_FABRIC, build-time test key, TOFU peer, two-QEMU-node proof | FAB-02 accepted on main `49b98cb` |
| [123](ADR-123-memory-size-support.md) | RAM sizes 64 MiB to 4 GiB: Buddy metadata and coupled capacities sized beyond 256 MiB | MEM-01 accepted on main `77d8524` |
| [124](ADR-124-disk-recovery-format.md) | Disk recovery: confirmed `format confirm` for recovery mounts only, degraded no-disk boot (`mount=absent`), ABI v0.20 STORE_FORMAT | STO-01 accepted on main `5ebd780` |
| [125](ADR-125-agent-reliability-fixes.md) | Agent reliability: skip denied candidates and audit skipped denials, structured DiagnosisKey (cause/health/policy), Completed only after ack/heartbeat confirmation with timeout, evidence manifest sealed over real operation data | FIX-AGT-01..04 accepted on main `818bc3c` |
| [126](ADR-126-reliability-stage1-rest.md) | Reliability stage 1 rest: memory-core test temporary-borrow compat (FIX-MEM-01), checked storage seq/boot counters with classed exhaustion refusal (FIX-STO-01), ABI package/docs sync to v0.20, manual CI package for device-model + guest proofs (FIX-CI-01) | FIX-MEM-01/FIX-STO-01 accepted `082ef44`; FIX-CI-01 applied `72735e0`, exact-commit CI green; released 0.4.1 |
| [127](ADR-127-reliability-stage2.md) | Reliability stage 2: independent per-operation agent ack arms (REL-01), central service registry short_name/ack_tag (REL-02), memory boundary matrix (REL-03), fabric ephemeral port + readiness wait (REL-04), manual toolchain/release-gate package | accepted on main `52616f2` |
| [128](ADR-128-reliability-stage3-refactors.md) | Reliability stage 3 refactors: orchestrator phases split (REF-01), schedpol geometry split (REF-02), unified config/snapshot split (REF-03), central storage next-record builder (REF-04), behavioral state-transition test (REF-05), ABI version table (REF-06) | accepted on main `e41150c` |
| [129](ADR-129-tcp-netsvc.md) | Bounded TCP in ring-3 netsvc: operator `tcp` echo listen window (7779) and `tcp <ipv4>:<port>` verified-echo client, MSS 512/window 1024, tracked-segment retransmit, 3072-tick overall deadline, kernel TCP segment codec + classed drops | accepted on main `b496d6f` |
| [130](ADR-130-dhcp-dns-netsvc.md) | DHCP client + DNS A resolver in ring-3 netsvc: operator `dhcp` DORA lease applied to service config (mask-based next hop), `dns <name>` bounded resolve, kernel DHCP/DNS codecs + classed drops, ELF mem quota 32 -> 40 KiB | accepted on main `dec5443` |
| [131](ADR-131-intelligence-core.md) | Intelligence Core foundation: goal/planner, six-tool registry with atomic policy preflight, bounded episodic memory, failed-remedy escalation, operator plan/mem/tools visibility | accepted on main `0d513e3` |
| [132](ADR-132-fabric-network-security.md) | Fabric/network security: wire v2 recipient+session, challenge-response establishment, reflection/replay/reboot fixes, operator key provisioning (no compiled-in key), DRBG-randomized TCP ISN/DNS id+port/DHCP xid | accepted on main `5b51be8` |
| [133](ADR-133-kernel-clippy-quality.md) | Kernel Clippy quality: reversed-empty-range error fixed, mechanical warning classes fixed (436 -> 286 diagnostics, build warnings 285 -> 252 all dead_code), warning ratchet gate + baseline, manual CI wiring package | proposed |
| [134](ADR-134-uefi-disk-boot.md) | File-only GPT/ESP build, direct ACPI handoff, bounded zone plans and masked firmware timer takeover | Candidate |
| [135](ADR-135-gpt-partition-discovery.md) | Read-only GPT partition discovery before store mount; protective-MBR disks refuse the raw store, valid or invalid | Candidate |
| [136](ADR-136-esp-fat-inspection.md) | Read-only ESP/FAT32 inspection inside the partitioned mount; bounded root listing, writes stay refused | Candidate |
| [137](ADR-137-esp-boot-file.md) | Read-only EFI/BOOT/BOOTX64.EFI verification inside the partitioned mount; bounded stream, FNV-1a digest, PE check, writes stay refused | Candidate |
| [138](ADR-138-install-plan.md) | Target identity and dry-run install plan inside the partitioned mount; classed blockers, consent model, no execution | Candidate |
| [139](ADR-139-streamed-install-plan.md) | Streamed install-plan inputs over all 128 GPT entries, reserved partition class, identity v2, late-ESP tracking | Candidate |
| [143](ADR-143-backup-gpt-recovery.md) | Recover discovery from the backup GPT read-only; cross-checked, format refused on recovered layouts | Candidate |
| [144](ADR-144-ahci-readonly.md) | AHCI read-only data path: bounded discovery, IDENTIFY and sector classification, no writes | Candidate |
| [145](ADR-145-ahci-discovery.md) | GPT/ESP/install-plan discovery over read-only AHCI sector reads, never mounted or written | Candidate |
| [146](ADR-146-nvme-readonly.md) | NVMe read-only data path: bounded discovery, admin/I/O queues, Identify and sector classification, no writes | Candidate |
| [147](ADR-147-nvme-discovery.md) | GPT/ESP/install-plan discovery over read-only NVMe sector reads, never mounted or written | Candidate |
| [148](ADR-148-ahci-format.md) | AHCI consent-gated journal format and store mount behind a sink-enforced write window | Candidate |
| [149](ADR-149-nvme-format.md) | NVMe consent-gated journal format and store mount behind a sink-enforced write window | Candidate |
| [150](ADR-150-gpt-repair.md) | Consent-gated primary-GPT repair from backup, header last, ABI v0.22 | Candidate |
| [151](ADR-151-store-capacity.md) | Store capacity scaling: journal-recorded slots up to 1024, legacy 16 exact | Candidate |
| [152](ADR-152-big-objects.md) | Multi-sector named objects: v4 descriptor, chunk chain, header last, ABI v0.23 | Candidate |
| [153](ADR-153-guest-proof-verification.md) | Storage guest-proof verification: MMIO mapping, NVMe queue alignment, format-boot boot_count, accounting shapes, owner-applied CI bundle | Candidate |
| [154](ADR-154-vfs-directories.md) | Directories/paths over the named-object store: v5 table, bounded paths, ABI v0.24 | Candidate |
| [155](ADR-155-users-owner-mode.md) | Users and file owner/mode over the named-object store: v6 user/metadata tables, operator-selected identity, ABI v0.25 | Candidate |
| [156](ADR-156-interactive-shell.md) | Interactive shell over the VFS: session in init, relative paths, USR-02 enforcement, operator codes 59-73 | Candidate |
| [157](ADR-157-process-uid.md) | Process uid: descriptor identity, spawn-as, audited setuid, kernel caller-uid store enforcement, fabric.key root-only | Candidate |
| [158](ADR-158-password-login.md) | Password authentication: v7 salted iterated SHA-256 digests, shell login/logout/passwd, secret-line mode, lockout | Candidate |
| [159](ADR-159-service-units.md) | Persisted service units: v8 unit table, STORE_UNITS, shell service commands, init-inline supervision, autostart | Candidate |
| [160](ADR-160-system-log.md) | Persistent system log: v9 log ring, STORE_LOG, shell log command, boot/login/service/perm/install events | Candidate |
| [161](ADR-161-groups-group-permissions.md) | Groups and group permissions: v10 group table, primary/additional membership, group mode bits, shell/operator group commands | Candidate |
| [162](ADR-162-ipc-uid-authority.md) | IPC uid authority: endpoint owner/gid/mode over grants, delegation execute bit, kernel-stamped sender, audit drain to system log, ABI v0.31 | Candidate |
| [142](ADR-142-store-identity.md) | Provision the store identity from the install-plan identity; idempotent reuse, mismatch/duplicate fail closed | Candidate |
| [141](ADR-141-data-store-mount.md) | Mount the named-object store on the formatted data partition; checked slot-to-LBA region, slot erase inside the format journal | Candidate |
| [140](ADR-140-install-format.md) | Consent-gated journaled data-partition format inside the partitioned mount; exact consent line, two header sectors, power-loss classification, ABI v0.21 | Candidate |
