# ZyrOS

**Your World. One Intelligence.**
**Independent AI-native computing platform**

Official project home: <https://zyros.ir/>
Source repository: <https://github.com/alimousavifard/ZyrOS>

ZyrOS is an independent computing-platform research project. Its long-term design combines a small Rust kernel, a local system platform, a model-independent Intelligence Core, policy-controlled execution, and an authenticated Device Fabric.

The kernel is deliberately independent of AI, networking, cloud services, RHELMA, and external control planes. ZyrOS is not based on UNIX or POSIX as an architectural requirement.

## Current engineering status

- **Kernel package version:** `0.0.80` (experimental development version; not a stable release).
- [Run 371](https://github.com/alimousavifard/ZyrOS/actions/runs/50653516581) passed at `37415ea`; its `Build kernel and boot-test in QEMU` job completed successfully. See [current evidence](docs/STATUS.md) for pending changes.

### Earlier engineering checkpoints

- **K-03 / K-03A:** accepted by CI #199 and retained by #203. All four Buddy capacity-only fault injections prove PMM restoration and a real allocation/release probe. The bounded ACPI root-table catalog is stored in the reserved BootInfo BSS object; `BootInfoSnapshot` has a compile-time 32-byte size guard.
- **K-03B:** accepted by CI #201 and retained by #203. The output `.bss` is 64 KiB aligned; ELF audit found `BUDDY_PAGE_TABLE_TEST_MEMORY` at `0xffffffff80230000`; all four PT_LOAD segments passed W^X validation. The pool remains in the #243 default ELF; ADR-040 now gates it to specialized QEMU validation builds pending CI #244.
- **Bootstrap Stack boundary:** CI Run `49147003699` reports a 16,248-byte maximum observed high-water and 49,032-byte minimum headroom across all nine profiles. The 16 KiB engineering target and 2 KiB hard minimum are met; the 64 KiB Stack and 256-byte canary are unchanged.
- **K-04F3:** accepted by exact-commit CI Run `49147003699`. The read-only post-resume CR3 retention audit is modularized; all nine QEMU profiles passed, with `failure_mask=0` and 49,032-byte minimum Bootstrap Stack headroom. Production CR3 activation remains NO-GO.
- **K-04A:** accepted by exact-commit CI #203. The typed `CapturedBootState` handoff is in place; the non-inlined boundary and both BootInfo Stack checkpoints remain unchanged.
- **K-04B1:** accepted by exact-commit CI #205. Read-only machine inventory returns compact typed evidence and borrows the existing BSS page-table workspace.
- **K-04B2A:** accepted by exact-commit CI #207. Descriptor-state capture is isolated in `descriptor_state.rs`; descriptor-register, selector and active-TSS evidence remains read-only and fail-closed.
- **K-04B2B1/B2:** typed reservation/reclaim evidence and reservation construction are accepted in the cumulative source validated by exact-commit CI #216. `reservation_build.rs` retains the existing BSS-backed registry, reservation order, owner/kind/lifetime semantics and snapshot dependency evidence.
- **K-04C1:** accepted by exact-commit CI #218. `pmm_preparation.rs` owns reclaim-map preparation, exclusive physical-domain claim and initial reservation-aware PMM construction. The original diagnostic order, error markers, accounting and restoration paths are preserved.
- **K-04C2:** accepted in the integrated source validated by exact-commit CI #223. `buddy_planning.rs` owns the read-only PMM-derived Buddy zone summary, inventory parity checks and complete metadata-capacity preflight.
- **K-04C3:** accepted in the integrated source validated by exact-commit CI #223. `buddy_rehearsal.rs` isolates the reversible PMM-to-Buddy handoff, source-derived plan validation, exclusive claims, all-zone prepared-batch cleanup and exact PMM reconstruction. The final one-way ownership commit remains in the orchestrator.
- **K-04D1:** accepted by exact-commit CI #226. `candidate_page_table.rs` owns the BSS-backed candidate page-table frame-pool initialization and detached-root constructor; the explicit unsafe workspace-return API preserves the existing non-rollback reclamation path in the orchestrator.
- **K-04D2:** accepted by exact-commit CI #228 (`ddf774b`). `critical_mapping_inventory.rs` builds the existing bounded mapping inventory from validated linker-image, active-page-table, descriptor, BootInfo snapshot and allocator-workspace evidence. Mapping population, HHDM audits, permissions, CR3 and TLB operations remain outside this phase.
- **K-04D3:** accepted by exact-commit CI #231 (`ff6d7d1`). `candidate_hhdm.rs` owns detached allocatable-HHDM population, the 2 MiB leaf lifecycle probe, Buddy HHDM admission and candidate-table reachability audit. It does not activate CR3, commit Buddy ownership or change the active page table.
- **K-04D4:** accepted by exact-commit CI #242. `activation_readiness.rs` extracts read-only CPU, Stack, descriptor, exception/IST, HHDM and candidate-root readiness evidence, retaining the exact expected NO-GO blocker. CR3 rollback and all nine QEMU profiles pass; production CR3 activation remains NO-GO.
- **CI #224/#225 history:** CI #224 exposed two stale Python source assertions; CI #225 exposed two stale `critical_table_frames` references during Kernel compilation. Both integration gaps were corrected and fully accepted by CI #226; they are no longer open blockers.
- **Clippy debt:** both Clippy jobs pass, but warnings remain (53 Kernel build warnings across feature profiles, 31 memory-core library Clippy warnings, 58 memory-core test-target Clippy warnings, and 2 warnings each in the hosted capabilities and device-protocol crates). Review them incrementally; do not blindly apply automated fixes.
- **Dependency governance:** CI #243 inspected 86 resolved packages with zero policy failures; the hosted platform lockfile and `--locked` checks remain enforced.
- **Resource efficiency:** the expanded cross-cutting policy is proposed in [Resource Efficiency](docs/RESOURCE_EFFICIENCY.md) and ADR-038. R-01A/B/C and R-01D1/D2A measurement baselines are accepted and the cross-profile report was revalidated by CI #243. R-01D3 ([ADR-039](docs/decisions/ADR-039-compact-buddy-free-block-slots.md)) was accepted by CI #243: the Buddy free-block array shrank by 512 KiB without reducing its 65,536-slot capacity. R-01D4 ([ADR-040](docs/decisions/ADR-040-buddy-page-table-validation-build.md)) isolates 136 KiB of one-shot page-table test workspaces behind an explicit QEMU validation feature; accepted by exact-commit CI #245 and revalidated by Run `49147003699`. Constrained-RAM validation remains pending and no minimum-RAM claim is made.
- **Production address-space activation:** GATE-01 accepted in exact-commit CI run 51638438635 (Run #403, PR #18, squash-merged to `main` as `efa5f47`; Run #402 failed pre-boot on a stale resource-workspace manifest, fixed in `6e6f5c8`). The normal boot re-verifies rollback with the production mechanism on every boot, re-evaluates readiness to Go (blocker mask 0), and commits permanently to the candidate root with IF=0, retaining the old root and the 9 live table frames (of 512 capacity; 503 unused returned) excluded from Buddy and fallback-PMM allocation; there is no post-commit rollback.
- **Live production runtime:** GATE-02a accepted in CI run 51652696895 (PR #19, squash-merged to main as c76f036, ADR-084): permanent APIC publication into the production root, live periodic tick and schedpol scheduler with kernel workers in normal boot, controlled stop `terminal=clean`. GATE-02b accepted in CI Run #407 (51658720873, 12m44s, PR #20, squash-merged to main as 80df462, ADR-085): embedded init process (pid 1) on its own cloned root after the worker phase — getpid/write/compute/sleep/yield/`-EFAULT`/`-ENOSYS`/exit(0) under the live tick, fault kill `terminal=kill` with the kernel staying alive, no restart. Capacity-fallback boots record `[RT-SKIP]`; isolated profiles carry zero `[RT-` records. NV-01a accepted in CI Run #412 (51743834001, 4m24s, all 34 profiles; PR #21, squash-merged as 6914536, ADR-086) after Run #409 failed the final unified replay on the designed `[RT-SKIP]` in capacity logs (fixed) and Runs #410/#411 hit a `lapic-expiry` host flake: unified kernel+user dispatcher proven in isolation. NV-01b candidate pending CI (ADR-086): production flip — normal boot runs 4 kernel workers + init pid 1 concurrent in one FIFO queue, Q=4, one arming, `terminal=clean`, profile count 34.
- **Release status:** experimental kernel and hosted contracts; not a generally usable desktop, mobile, or server operating system.

The authoritative current state and validation boundary are in [docs/STATUS.md](docs/STATUS.md).

### Historical validation

- **Historical repository regression:** run [47821744693](https://github.com/alimousavifard/ZyrOS/actions/runs/47821744693), commit `54d60dedadef0e2914e695bb0d32fccbeb7132ff`, stopped because the metadata checker traversed `.git`; GitHub Actions #147 (`905044332dfa15ea3229cb32557a98ed7707a985`) validated the Git-index inventory correction.
- **Historical kernel regression:** GitHub Actions #142 (`7dbbc59905425c8023a5eddeacb41aae2714578e`) exposed candidate translation failures with `failure_mask=0x14`; GitHub Actions #143 (`ac547545deb0b1fef24d89cb12c3f9948b89c112`) accepted the hardware-managed Accessed bit policy and passed with a zero failure mask.
- **Historical governance:** C1.3.14 was accepted by GitHub Actions #152 (`28d1daf118f310ebd8a9751f6d7e1582cdd02d20`) and C1.3.15 by GitHub Actions #153 (`f92488b53e6ae694016f3d5a63d529f8b6240402`); dependency review remains tied to exact lockfile checksums.
- **CI maintenance:** CI #176 upgrades `actions/cache` to v6 and adds cache/QEMU performance telemetry.
- **C1.3.14:** accepted by CI #152; the physical-frame allocator Clippy failure is fixed, both Clippy jobs pass, all five QEMU profiles pass, and the CR3 post-resume retention audit has a zero failure mask.
- **C1.3.15:** documentation and IRQ architecture plan accepted by CI #153.

## Architecture at a glance

| Plane | Responsibility | Current state |
|---|---|---|
| Kernel & hardware | Boot, CPU, memory, page tables, interrupts, scheduling, drivers | Early x86-64 foundation; APIC WP01–WP04 accepted; WP05 Gate A accepted on single-BSP q35. B.1 accepted in Run 360. B.2–B.3 accepted in Run 361. B.4 accepted on q35 in Run 362. WP06-01 software INT accepted in Run 363. WP06-02 mock EOI accepted in Run 364. WP06-03 idle ISR accepted in Run 365. WP06-04 timer and IRR accepted in Run 366. WP06-05 and WP06-06 accepted on the host in Run 367. WP06-07 masked LAPIC restoration accepted in Run 368. WP06-08 masked countdown and host tick budget accepted in Run 369. WP06-09 PM clock accepted in Run 370. WP06-10 masked calibration accepted in Run 371. WP06-11 masked one-shot prediction and expiry accepted in CI run 51276198068 (PR #5, squash-merged to main as 95c4b27). WP06-12 delivery preparation accepted in CI run 51282631768 (PR #6, squash-merged to main as a3fe51f). WP06-13 live delivery accepted in CI run 51356611838 (PR #7, squash-merged to main as b18adc7); WP06 closed. KH-01 bounded kernel heap core accepted in CI run 51364507606 (PR #8, squash-merged to main as c8a9c5a). KT-01 cooperative kernel threads accepted in CI run 51377921106 (PR #9, squash-merged to main as 79485b7). TM-01 periodic LAPIC tick accepted in CI run 51390568106 (PR #10, squash-merged to main as dab0fcc). KS-01a preemptive kernel-thread scheduling accepted in CI run 51408585145 (PR #11, squash-merged to main as 10dafd2). KS-01b scheduler policy and KH-02 locks accepted in CI run 51415155561 (PR #12, squash-merged to main as 87be57d). CR3-01 sustained candidate-root operation accepted in CI run 51450276350 (PR #13, squash-merged to main as e6b4245). CR3-02 scheduler under candidate root with guard pages accepted in CI run 51457931590 (PR #14, squash-merged to main as cec4166). UM-01 ring-3 entry/exit accepted in CI run 51467032414 (PR #15, squash-merged to main as 7b29480). UM-02a processes and syscall ABI v0 accepted in CI run 51517096910 (PR #16, squash-merged to main as d3d14e9). UM-02b timer preemption and sleep for processes accepted in CI run 51523387283 (PR #17, squash-merged to main as 1b533ac). GATE-01 production CR3 activation accepted in CI run 51638438635 (PR #18, squash-merged to main as efa5f47). GATE-02a live production tick and scheduler accepted in CI run 51652696895 (PR #19, squash-merged to main as c76f036). GATE-02b embedded init process accepted in CI Run #407 (51658720873, PR #20, squash-merged to main as 80df462, ADR-085). NV-01a unified kernel+user dispatcher accepted in CI Run #412 (51743834001, PR #21, merged 6914536, ADR-086, 34th profile); NV-01b production flip candidate pending CI |
| System platform | System API, services, storage, networking, security, observability | Architecture and contracts |
| Intelligence Core | Model routing, context, planning, agents, policy, execution and verification | Hosted contracts; runtime not yet implemented |
| Device Fabric | Node identity, device inventory, capability exchange and controlled cross-device work | Protocol contracts and proposed Device Model; Registry, transport and runtime not yet implemented |
| Experience | Shell, desktop, voice and application interaction | Design direction; not implemented |

See [Product Vision](docs/PRODUCT_VISION.md) for product scope, [Architecture](docs/ARCHITECTURE.md) for technical boundaries, [Resource Efficiency](docs/RESOURCE_EFFICIENCY.md) for cross-cutting resource policy, the [Physical Memory Accounting](docs/RESOURCE_PHYSICAL_MEMORY_ACCOUNTING.md) baseline, its [Budget Contract Template](docs/RESOURCE_BUDGET_CONTRACT_TEMPLATE.md), and [Device Model](docs/DEVICE_MODEL.md) for the proposed Node/Device contract.

## Build and test

The supported development path is Linux, WSL2, or the GitHub Actions Ubuntu runner.

```bash
rustup toolchain install stable --profile minimal --target x86_64-unknown-none
bash scripts/build.sh
bash scripts/make-iso.sh
bash scripts/test-qemu.sh
```

Host-side memory-core tests:

```bash
cargo test --locked -p zyros-memory-core --target x86_64-unknown-linux-gnu
cargo check --locked -p zyros-memory-core --target x86_64-unknown-none
```

Hosted platform contract tests and dependency audit:

```bash
bash scripts/generate-platform-lock.sh
cargo test --manifest-path platform/Cargo.toml --workspace --locked --target x86_64-unknown-linux-gnu
python3 scripts/check_cargo_licenses.py
```

Full prerequisites, profile-specific QEMU tests, and contribution workflow are documented in [Development](docs/DEVELOPMENT.md).

## Documentation

- [Changelog](CHANGELOG.md)
- [Documentation index](docs/README.md)
- [Current status and implementation matrix](docs/STATUS.md)
- [Project completion assessment](docs/PROJECT_COMPLETION.md)
- [Product vision and scope](docs/PRODUCT_VISION.md)
- [System architecture](docs/ARCHITECTURE.md)
- [Resource efficiency and adaptive budgets](docs/RESOURCE_EFFICIENCY.md)
- [Physical memory accounting](docs/RESOURCE_PHYSICAL_MEMORY_ACCOUNTING.md)
- [Resource Budget Contract Template](docs/RESOURCE_BUDGET_CONTRACT_TEMPLATE.md)
- [Device and Node model](docs/DEVICE_MODEL.md)
- [Roadmap and acceptance gates](docs/ROADMAP.md)
- [Engineering standards and WBS numbering](docs/ENGINEERING_STANDARDS.md)
- [Work Breakdown Structure](docs/WORK_BREAKDOWN_STRUCTURE.md)
- [Engineering standards and WBS numbering](docs/ENGINEERING_STANDARDS.md)
- [Work Breakdown Structure](docs/WORK_BREAKDOWN_STRUCTURE.md)
- [Implementation and commit plan](docs/IMPLEMENTATION_COMMIT_PLAN.md)
- [Development and CI workflow](docs/DEVELOPMENT.md)
- [Security model and current limits](docs/SECURITY_MODEL.md)
- [Licensing and provenance](docs/LICENSING.md)
- [Commercial use and licensing strategy](docs/COMMERCIAL_USE.md)
- [Architecture Decision Records](docs/decisions/README.md)
- [Historical implementation archive](docs/REFERENCE/PROJECT_HISTORY.md)
- [Buddy runtime design history](docs/REFERENCE/BUDDY_RUNTIME_HISTORY.md)

## License and commercial use

Project-authored ZyrOS code and documentation are dual-licensed under **MIT OR Apache-2.0**. Both options permit commercial use, modification, redistribution and sale, subject to their notice conditions. This is a non-exclusive permissive license: other recipients may also commercialize covered code. See [Commercial Use](docs/COMMERCIAL_USE.md), [Licensing](docs/LICENSING.md), [LICENSE](LICENSE), [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE), and [NOTICE](NOTICE). Third-party dependencies and trademarks remain under their own terms.

- **C1.3.14:** accepted by CI #152; the physical-frame allocator Clippy failure is fixed, both Clippy jobs pass, all five QEMU profiles pass, and the CR3 post-resume retention audit has a zero failure mask.
- **C1.3.15:** documentation and IRQ architecture plan accepted by CI #153.
- **C1.3.16/C1.3.17:** B2.0A ACPI RSDP discovery and unaligned root-header correction accepted by CI #157.
- **C1.3.18:** B2.0B.1 RSDT/XSDT root-table catalog accepted; read-only, bounded and fail-closed. B2.0B.2 MADT/FADT snapshots are the next ACPI work package; APIC, MMIO and interrupts remain disabled.
- **Next kernel milestones:** verify the masked one-shot prediction and expiry windows in CI and define the hardware proof required to rule out late delivery. Normal boot keeps interrupts disabled. See [current status](docs/STATUS.md) and [ADR-070](docs/decisions/ADR-070-masked-one-shot-prediction.md).
