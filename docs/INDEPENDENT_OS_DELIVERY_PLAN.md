# ZyrOS Independent Operating System Delivery Plan

**Status:** Proposed execution baseline  
**Product outcome:** An independently bootable, installable, secure and useful x86-64 operating system with an optional model-independent Intelligence layer.  
**Authority:** This document translates the Product Vision into a product-delivery sequence. `docs/ROADMAP.md` remains authoritative for engineering milestones, dependencies and exact acceptance evidence; `docs/STATUS.md` remains authoritative for implemented behavior.

## 1. Definition of done

ZyrOS is not considered a complete independent operating system merely because a kernel boots in QEMU. A generally usable release must:

- Boot independently on a documented set of physical x86-64 UEFI systems without a host operating system.
- Install to a physical disk through a guided installer, verify the target disk before destructive changes, and recover from an interrupted or failed installation.
- Provide a stable kernel/user boundary, process and memory isolation, scheduling, system calls and IPC.
- Discover and operate a declared baseline of storage, input, display and network hardware; unsupported devices must fail safely and be documented.
- Provide persistent files, users, permissions, a service manager, a usable shell and a graphical session.
- Support safe shutdown, reboot, boot recovery, system update and rollback.
- Remain useful offline. Networking, cloud services and AI providers must not be prerequisites for boot, login, local files or recovery.
- Keep privileged operations behind kernel-enforced capabilities and destination-side policy. An AI model or Agent may propose an operation but cannot grant itself authority.
- Pass reproducible build, test, security, hardware-matrix and release gates on the exact tagged source revision.

The initial product target is x86-64. Other CPU architectures are explicitly out of scope until the x86-64 release gates are stable.

## 2. Delivery phases

| Phase | Workstream | Deliverable | Exit gate |
|---|---|---|---|
| 0 | Baseline and engineering control | Clean exact-commit CI, dependency/license governance, warning policy, reproducible build artifacts and traceable WBS/ADR decisions | No unexplained required-check failures; every accepted claim tied to exact evidence |
| 1 | Hardware and interrupt foundation | Complete ACPI/APIC discovery, safe MMIO activation, interrupt entry/dispatch, calibrated hardware timer and bounded external IRQ routing | Exact-commit QEMU profiles; no unreviewed volatile access; timer/IRQ fault and timeout tests |
| 2 | Kernel execution model | Kernel threads, context switching, preemptive scheduler, process address spaces, User Mode, syscall ABI, IPC and deterministic teardown | Isolation, privilege-escalation, cancellation, race, resource-reclamation and multi-process tests |
| 3 | Device and storage foundation | PCI/PCIe enumeration, block-device framework, initial AHCI/NVMe support, VFS, persistent filesystem, input and framebuffer/display drivers | Read/write/reboot persistence, corruption recovery, device absence and fault-injection tests |
| 4 | Native system platform | Init/service manager, users and groups, permissions, system configuration, logging, networking services, shell, terminal and package/application format | A user can boot, sign in, manage files, configure networking, run and stop applications, and recover offline |
| 5 | Graphical experience | Display server/compositor, window management, keyboard/mouse input, terminal, file manager, settings and accessible first-run experience | End-to-end GUI tests on declared display/input hardware; shell remains available as recovery path |
| 6 | Intelligence Core | Provider-neutral model gateway, local/offline baseline, memory/context controls, planner, sandboxed Agent runtime, permission broker, approval and audit UI | Model/provider failure leaves OS usable; all side effects are policy checked, bounded, auditable and reversible where applicable |
| 7 | Installer and lifecycle | Signed bootable installation media, partition/format workflow, boot entry setup, upgrade, rollback, rescue environment and backup/restore | Fresh install, upgrade, failed-upgrade rollback and recovery demonstrated on physical test machines |
| 8 | Hardening and stable release | Threat model, fuzzing, security review, hardware compatibility matrix, performance/thermal/power baselines, documentation and support policy | Release checklist passes on exact tag; known limitations and supported hardware are published |

## 3. Execution rules

1. Preserve the kernel's independence from hosted Platform, Intelligence, Fabric and cloud components.
2. Deliver one coherent work package per PR. Do not combine kernel behavior changes with broad product UI or hosted-platform changes.
3. Keep production activation NO-GO until its separate safety gate is accepted. A test-only rollback or QEMU-only proof does not authorize production hardware access.
4. Prefer observable end-to-end capabilities over speculative feature breadth.
5. Every work package states dependencies, failure behavior, resource impact, tests and rollback/recovery.
6. Never label a feature complete from source inspection alone. Update `docs/STATUS.md` only after exact-commit acceptance.
7. Maintain a bootable serial/QEMU recovery path throughout graphical-shell development.
8. Hardware support is a declared matrix, not an assumption that every PC will work.

## 4. First execution queue

The following order respects the current technical roadmap:

1. **Close the existing quality gate:** finish review and merge PR #78 only after its exact-commit CI and Governance checks are green. Do not bypass required checks.
2. **Resume the active native hardware path:** continue `ZYR.02.01.02.001` / B2.1-WP05 Gate A.2.2.2-02b (offline APIC page-table subtree construction and audit). Keep active publication, rollback/reclamation and first volatile access as separate gates.
3. **Complete interrupt delivery:** finish APIC/IOAPIC discovery and fail-closed masking, normalized IRQ entry/dispatch, spurious-vector handling and EOI rules.
4. **Complete the hardware timer:** calibration, one-shot interrupt, deadline behavior and deterministic QEMU proofs.
5. **Start kernel threads and scheduler only after the interrupt/timer contracts are accepted.**
6. In parallel, advance hosted Intelligence and Device Model work only behind the documented privilege boundary; do not add Kernel dependencies.

## 5. Immediate work package: HW-APIC-02B

**Stable WBS:** `ZYR.02.01.02.001`  
**Legacy alias:** B2.1-WP05 Gate A.2.2.2-02b  
**Purpose:** Construct and validate the missing APIC page-table subtree while it is detached from the active root.

**In scope**
- Derive the exact missing subtree from the previously accepted active-root path model.
- Allocate only the required Buddy frames and retain typed ownership tokens throughout construction.
- Build the private subtree offline; verify exact UC leaf attributes, zero guard leaves, expected parent/child topology and no unexpected mappings.
- Revalidate CR3, paging/NXE state, APIC base and the active-root path before the candidate can be considered publishable.
- Clear the candidate and release every retained frame on every refusal or failed audit path.
- Add source-derived tests and QEMU validation profiles for success, mismatch, capacity failure and cleanup.

**Out of scope**
- Publishing any candidate PTE into the active root.
- Executing INVLPG or dereferencing APIC/IOAPIC MMIO.
- Reading or writing volatile APIC registers.
- Enabling interrupts or unmasking any external route.
- Production CR3 activation.

**Acceptance**
- Exact-commit CI passes all required Rustfmt, host/model, freestanding, kernel, ELF/W^X, ISO, metadata/dependency and relevant QEMU checks.
- All specialized profiles prove the same path and mapping invariants; Normal Boot remains free of APIC activation markers.
- Candidate ownership is balanced: every allocated frame is either retained by an explicitly documented owner or released; all refusal paths leave the active root and device state unchanged.
- No status or release document claims hardware activation from this work package.

## 6. Release naming

Use `0.x` while the kernel ABI, hardware support and installation lifecycle remain experimental. A stable `1.0.0` requires the Phase 8 release gate; reaching a calendar date or adding a desktop screenshot is not sufficient evidence.
