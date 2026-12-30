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

These gates describe product outcomes. Several mechanisms already run in QEMU. Use the evidence below to select the next increment in each phase.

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
3. Require independent acceptance for each new production activation. A test-only rollback or QEMU-only proof does not authorize production hardware access.
4. Prefer observable end-to-end capabilities over speculative feature breadth.
5. Every work package states dependencies, failure behavior, resource impact, tests and rollback/recovery.
6. Never label a feature complete from source inspection alone. Update `docs/STATUS.md` only after exact-commit acceptance.
7. Maintain a bootable serial/QEMU recovery path throughout graphical-shell development.
8. Hardware support is a declared matrix, not an assumption that every PC will work.

## 4. Baseline and execution order

Baseline `5b51be8` on main. Use the accepted records in [STATUS](STATUS.md)
and the [WBS](WORK_BREAKDOWN_STRUCTURE.md) when a historical roadmap
candidate names work that already passed.

- WP05 A.2.2.2-02b passed [run 49718908271](https://github.com/alimousavifard/ZyrOS/actions/runs/49718908271).
  Preserve the detached-subtree checks and the later publication gates.
- WP06, TM-01 and GATE-01/02 already cover interrupt delivery, a periodic
  timer, production CR3, scheduling and init on the tested virtual machine.
  NV-01 through NV-08 add user processes, IPC, supervised services, operator
  commands and a small persistent store. Preserve these as regressions.
- INT-01 provides a deterministic planner with bounded memory and policy
  checks. Keep its authority limited as optional model support evolves.
- Treat kernel Clippy quality work (QUAL-01, ADR-133) as separate from
  boot-media changes; its warning ratchet must pass on the combined tree
  before either is accepted.

## 5. First increments toward physical boot

1. **UEFI disk image (ZYR.02.01).** Package the normal kernel, Limine
   configuration and x64 fallback loader into a GPT disk image with a
   FAT32 EFI System Partition. Verify both partition tables and read back
   every boot file. Build only a new regular file. Failure must leave
   existing targets untouched. Rollback consists of discarding the image.
2. **Firmware proof (ZYR.02.01).** Boot the image as the only boot medium
   under q35 + OVMF with disposable firmware state and no network. Require
   a live serial health reply, graceful handling of missing data storage,
   and clean shutdown. Retain the ISO recovery route. Record exact source,
   firmware, memory size and logs. This proves only the tested VM.
3. **Hardware readiness.** Inventory controllers without enabling DMA.
   Add bounded early diagnostics for machines lacking COM1, framebuffer
   output and local input. Test absence, timeout and recovery in QEMU
   before a supervised, non-destructive physical boot trial.
4. **Persistent storage.** Separate the boot medium from writable data.
   Begin with read-only controller and partition discovery, then test
   writes on disposable media, power loss, recovery and access policy.
   Gate installation on verified target identity and explicit consent.
5. **System and Intelligence.** Build account isolation and local service
   recovery before the desktop and approval UI. Demonstrate offline use
   with model providers unavailable and reject unauthorized tool actions.
6. **Installation and release.** Rehearse install, upgrade, interrupted
   upgrade, rollback and rescue on disposable VMs, then on named physical
   test systems. Publish the passing hardware matrix and known limitations.

## 6. Release naming

Use `0.x` while the kernel ABI, hardware support and installation lifecycle remain experimental. A stable `1.0.0` requires the Phase 8 release gate; reaching a calendar date or adding a desktop screenshot is not sufficient evidence.
