# ZyrOS

<p align="center">
  <strong>An Operating System Built Around Intelligence.</strong>
</p>

<p align="center">
  <em>Exploring a new foundation for computing—where intelligent agents are part of the system, not just another application.</em>
</p>

<p align="center">
  <a href="https://zyros.ir/">Website</a> ·
  <a href="https://github.com/alimousavifard/ZyrOS">Source</a> ·
  <a href="docs/PRODUCT_VISION.md">Vision</a> ·
  <a href="docs/ARCHITECTURE.md">Architecture</a> ·
  <a href="docs/STATUS.md">Engineering status</a> ·
  <a href="docs/RELEASE_POLICY.md">Release policy</a> ·
  <a href="docs/REPOSITORY_GOVERNANCE.md">Repository standards</a> ·
  <a href="CONTRIBUTING.md">Contribute</a>
</p>

---

**ZyrOS is an independent, experimental operating-system project exploring an agent-native computing platform.** Its long-term goal is to make intelligent, policy-governed agents a first-class part of the computing environment—with clear identities, bounded capabilities, system-level context, and the ability to coordinate work across devices.

We are building the foundations in the open and welcome people who want to help shape what an agent-native operating system should become.

> **Project stage:** Active experimental development. ZyrOS is not yet a production-ready desktop, mobile, or server operating system. The implementation status and validation boundaries are documented below.
>
> **Kernel package version:** `0.4.1`
>
> **Releases:** [v0.4.1 — Reliability and correctness](https://github.com/alimousavifard/ZyrOS/releases/tag/v0.4.1) · [v0.4.0 — First agent, first Fabric link, memory ceiling fixed](https://github.com/alimousavifard/ZyrOS/releases/tag/v0.4.0) · [v0.3.0 — Stabilization and device model](https://github.com/alimousavifard/ZyrOS/releases/tag/v0.3.0) · [v0.2.0 — Networking](https://github.com/alimousavifard/ZyrOS/releases/tag/v0.2.0) · [v0.1.0 — Node v0](https://github.com/alimousavifard/ZyrOS/releases/tag/v0.1.0)

## Why ZyrOS?

Most operating systems are organized around applications, processes, and interfaces. AI is usually added later as an application or assistant.

ZyrOS explores a different direction: **the operating system itself should provide the foundations that let intelligent agents work safely with system resources, services, and devices.**

The ambition is not to put a chatbot on top of an existing desktop. It is to develop a coherent system architecture in which:

- **Agents are first-class system entities** with identity, lifecycle, resource boundaries, and explicit permissions.
- **People stay in control.** The experience should be calm, understandable, and user-led; assistance should be available without becoming intrusive.
- **Intelligence is provider-independent.** Local, remote, and hybrid models should be replaceable behind stable interfaces.
- **Security is foundational.** Capabilities, isolation, policy enforcement, audit trails, human approval, and recovery are part of the design.
- **Devices can work as a coordinated fabric.** The long-term scope includes servers, edge systems, and other capable devices.

These are architectural goals, not claims that every capability is already implemented.

## What we are building

ZyrOS is organized into five cooperating areas:

| Area | What it is responsible for | Current state |
|---|---|---|
| **Kernel & hardware** | Boot, memory, address spaces, interrupts, scheduling, and execution foundations | Active x86-64 kernel development; key runtime milestones validated in QEMU |
| **System Platform** | Versioned APIs, services, storage, networking, security, and observability | Architecture and hosted contracts exist; substantial runtime work remains |
| **Intelligence Core** | Model gateway, context, planning, agents, policy, execution, and verification | First bounded native agent accepted (observe/diagnose/policy-gated restart/audit, ADR-120, merged `238f04c`, released 0.4.0); deterministic planner, tool registry and episodic memory proposed (INT-01, ADR-131); model gateway not yet implemented |
| **Device Fabric** | Device identity, enrollment, capabilities, and controlled cross-device operations | Device model crate and native-node inventory implemented (D-01, operator `device`); authenticated two-node link on the native node (FAB-01/FAB-02, ADR-121/122: operator `fabric` window, remote observe only, two-QEMU-node proof; SEC-01 wire v2 + provisioned key accepted `5b51be8`, ADR-132); enrollment/always-on Fabric runtime not yet implemented |
| **Experience** | Human-facing interaction, including agent-led and complementary visual surfaces | Product principles defined; production experience environment not yet implemented |

The kernel is deliberately kept independent from hosted platform crates, AI runtimes, networking, and external control planes. Intelligence must not become a prerequisite for the machine to boot or for essential local system functions to remain available.

## Engineering progress

The current implementation effort is concentrated on the x86-64 kernel and its execution foundations.

Validated milestones include:

- x86-64 boot and QEMU-based boot diagnostics.
- Physical memory management and Buddy allocator mechanisms.
- Page-table construction, address-space isolation, and production CR3 activation.
- Kernel threads, periodic timer operation, and preemptive kernel scheduling.
- Ring 3 entry and exit, process isolation, and syscall ABI v0.
- User-process timer preemption and sleep.
- A live production runtime with kernel workers and an embedded init process (PID 1).
- A unified kernel-and-user dispatcher in normal boot: kernel workers and init concurrent in one queue (NV-01, ADR-086, CI Runs #412/#429, 34 profiles).

NV-02 (ADR-087) is accepted (PR #25, CI Run #438, merged `b5310da`): init spawns child processes from embedded images (syscall ABI v0.2 `spawn`/`wait`), reaps exit and fault-kill statuses, and frame reclaim is proven by exact Buddy accounting across repeated cycles.

NV-03 (ADR-088) is accepted (PR #26, CI Run #442, merged `46297a7`): bounded capability-checked IPC between init-spawned services (ABI v0.3 `send`/`recv`, channel grants at spawn) and a console service process owning serial output, with COM1-polled console input proven by a labelled deterministic injected script.

NV-04 (ADR-089) is accepted (PR #27, CI green, merged `8107443`): a static, non-PIE ELF64 loader (PT_LOAD only, W^X enforced, classed malformed-image rejection) over the embedded image table; init spawns an ELF workload that writes through the console and exits 42, and a malformed RWX twin is rejected at spawn without killing init.

NV-05 (ADR-090) is accepted (PR #28, CI Run #446, merged `72033aa`): init supervises services from a static table (restart policies never/on-failure/always, restart budgets, tick backoff, heartbeat IPC and exit-watch health, `svc_status` data source); a fault-injected service restarts within bounded ticks, is marked failed at its budget, and the node stays up.

NV-06 (ADR-091) is accepted (PR #29, merged `9bc3353`): operator console commands (`help`/`status`/`spawn`/`kill`/`reboot`/`shutdown`, ABI v0.5 `opcmd`/`kill`/`power`) parsed from console lines and executed by init, reverse-order service stop, and clean shutdown exiting QEMU via the labelled debug-exit device. Normal boot is non-terminating until the scripted `shutdown` command; the tick-cap watchdog records `terminal=watchdog` as a checker failure.

NV-07 (ADR-092) is accepted (PR #30, exact-commit CI green, merged `f761b0c`): persistent storage over legacy virtio-blk (PCI config ports, Buddy-accounted DMA frames, tiny 16-slot append filesystem with CRC records and torn-write last-good recovery), a boot counter appended every boot, and operator `write note`/`read note` (ABI v0.6 `store`). The harness boots twice on one fresh disk; the second boot reads the stored note back before writing. STO-01 (ADR-124) adds disk recovery: a corrupt disk can be reinitialised from the operator console (`format` prompts, exact `format confirm` erases a recovery mount only; healthy disks refuse), and booting without a disk is a degraded boot (`mount=absent`) with classed storage refusals instead of a halt.

NV-08 (ADR-093) is accepted (PR #31, exact-commit CI Run #455 green, merged `8f0c208`): persistent node identity generated on first boot and stored in the CRC record (stable across reboot, reported on console and in `[RT-NODE-ID]`), a `health` command (ABI v0.7 `node`) reporting identity, boot count, uptime ticks, service states/restarts and discovered inventory with tick-stamped freshness, a supervised `killsvc` kill/restart cycle, and an end-to-end two-boot demo checker (`scripts/check_node_v0.py`, wired through the existing runtime replay step; no `ci.yml` change) replaying identity/health, `status`, `spawn`, kill/restart, `write note`, reboot with the same identity and note and `boot_count + 1`, and clean `shutdown`. The kernel package version is `0.1.0` at this gate. Node v0 is complete exactly as: a single native node in QEMU with supervised services, console input, preemptive ring-3 workloads, survival of service death, small persistent state across reboot and clean shutdown — not a usable server OS, and with no networking.

NW-01 (ADR-094) is accepted (PR #32, exact-commit CI Run #457 green, merged `488d217`): a pure, host-only net protocol model (`src/net.rs`: Ethernet II, ARP with a 4-entry tick-timeout cache, IPv4, ICMP echo, UDP, checksums, classed fixed-order drops and the packet-buffer ownership state machine) opening the approved v0.1 networking track (ring-3 net service, kernel-owned virtio-net device, ICMP+UDP with no TCP, static addressing, polling, version `0.2.0` at the NW-04 demo gate).

NW-02 (ADR-095) is accepted (PR #33, exact-commit CI Run #459 green, merged `349136f`): the legacy virtio-net device in normal boot (PCI discovery, polling, MAC from config space, 16, 20 or 24 Buddy DMA frames according to queue geometry) with the ABI v0.8 grant-gated raw frame pipe, proven in the explicit demo by one kernel ARP request/reply exchange against the QEMU slirp gateway, with the Node v0 demo still passing when the NIC is absent.

AD-01 through AD-04 are accepted (PR #34, merged `9b7e299`): the runtime is separated from the demo scenario (`ZYROS_SCENARIO=serial|demo|shutdown|reboot`, serial is the default real runtime), PCI/VirtIO drivers are separated from boot, process/syscall/ABI/user-memory are split with the ABI in the `zyros-abi` crate, and storage I/O parks init while the dispatcher polls.

NW-03 (ADR-096) is accepted (PR #35, exact-commit CI green, merged `25101b2`): the supervised ring-3 `netsvc` runs ARP/ICMP over the frame pipe (ABI v0.9 `net_mac`, blocking `net_recv`), with `net status`, `ping 10.0.2.2` 4/4, `kill net` supervisor restart and ping 4/4 again in the scripted demo and over live serial input, and classed `present=0` / `0/4` behaviour with the Node v0 demo intact when the NIC is absent.

NW-04 (ADR-097) is accepted (PR #36, exact-commit CI green, merged `2a8cd1f`), at kernel package version `0.2.0`: UDP echo on guest port 7777 against a deterministic loopback host peer through QEMU `hostfwd` (byte-exact 32-byte proof payload, one malformed datagram classed as a drop before each valid one), the operator `udp` command proven before and after a `kill net` supervisor restart in both demo boots, ABI v0.10 versioned 64-bit `net_status` counters and a bounded `net_recv` deadline, a TX reap budget per poll, and the Node v0.1 two-boot demo gate (`scripts/check_node_v01.py`). There is no TCP, DHCP, DNS, IPv6 or socket API.

AD-05+06 (ADR-098) is accepted (PR #37, exact-commit CI green, merged `a09df2d`): production isolation and a persistent runtime. The default `serial` boot runs no kernel test workers (init is entity 1), has no 1024-tick or dispatch cap, idles indefinitely in `sti; hlt` and answers a late operator command, guarded by a progress-based watchdog that bounds wedges rather than uptime; `shutdown`/`reboot` are diagnostic controls with the same operational geometry, and the `demo` scenario remains the bounded validation script (four kernel test workers, init entity 5, exact counters, 1024-tick watchdog) that the two-boot replay pins. Operational retained memory drops the 16 worker-stack frames (Buddy delta 84 no-NIC / 100 with NIC, against 100 / 116 validation).

AD-07 (ADR-099) is accepted at exact commit `94b9e65` by CI Run [#474](https://github.com/alimousavifard/ZyrOS/actions/runs/51980094239): an independent Rust `no_std` userspace workspace, a multi-page W^X ELF loaded as a normal-boot workload, per-process memory quota enforcement (`-ENOMEM`) and proportional frame allocation. The hello program verifies its memory and process identity, writes `rust-ok`, and exits with code 43. At that point init and the existing services remained embedded blobs; they have since migrated to Rust userspace (oksvc, netsvc, and init itself in USR-01).

Unreleased since 0.4.1: QUAL-01 kernel Clippy
quality (ADR-133, diagnostics 436 -> 286, warning
ratchet gate, CI step as manual package), SEC-01
Fabric/network
security (ADR-132, wire-v2 challenge-response
sessions, operator key provisioning, randomized
network identifiers), INT-01 Intelligence Core
foundation (ADR-131, accepted `0d513e3`,
deterministic planner, tool
registry, episodic memory, failed-remedy
escalation), reliability stage 2/3
(ADR-127/128), NET-02 bounded TCP in netsvc
(ADR-129, accepted `b496d6f`, operator `tcp`
echo window and `tcp <ipv4>:<port>`
verified-echo client) and NET-03 DHCP + DNS
(ADR-130, operator `dhcp` lease applied to the
netsvc configuration and `dns <name>` A-record
resolution; no socket API/IPv6, no DHCP renewal
or DNS caching).

Since 0.4.0 (release 0.4.1): disk recovery (STO-01, operator `format confirm` for recovery mounts only, degraded no-disk boot, ABI v0.20) and the reliability stage-1 fixes from external review of 0.4.0 — agent denied candidates no longer block recovery of other services, restart completion requires ack/heartbeat confirmation, evidence manifests seal real operation data (FIX-AGT-01..04, ADR-125), memory-core test compatibility and checked storage counters (FIX-MEM-01/FIX-STO-01, ADR-126), and device-model plus guest-proof tests wired into CI (FIX-CI-01).

Since 0.3.0 (release 0.4.0): the first real policy-gated node agent (AGT-01, operator `agent`: observe, diagnose, restart only inside policy bounds, audited denials; FIX-AGT-01..04, ADR-125: denied candidates no longer block recovery of other services, completion requires ack/heartbeat confirmation, evidence manifests seal the real operation), the first authenticated two-node Fabric link (FAB-01) running on the native QEMU node (FAB-02, operator `fabric`, remote Observe only, two-QEMU-node proof; authentication and replay guard only, public test key, no encryption yet), and RAM support from 64 MiB to 4 GiB fixing the boot failure above 256 MiB found by external review (MEM-01).

Since 0.2.0 (release 0.3.0): persistent production runtime and isolation, Rust userspace foundation with a frozen, append-only ABI and typed SDK (v0.17), complete service lifecycle with heartbeat/backoff/graceful-stop escalation, per-service resource quotas (CPU/IPC/storage/network/children/logging), strict stability suites and cross-layer contract tests, error classification with contained recovery (stall auto-restart, storage degradation), independent network RX with overall deadlines and link state, named-object persistent storage (`fs put/get/ls/rm`), and the D-01 device model with live native inventory (operator `device`).

**What this does not mean:** ZyrOS is not yet a generally usable OS. A general filesystem beyond named objects, general networking beyond the QEMU ARP/ICMP/UDP and bounded single-connection TCP proofs, drivers beyond the legacy virtio-blk node disk and virtio-net interface, essential platform services, the Intelligence Core runtime, Device Fabric runtime, and the production user experience remain significant work. QEMU validation is not broad physical-hardware compatibility.

For exact accepted milestones, pending work, and evidence, see **[Current Engineering Status](docs/STATUS.md)**. For intended sequencing, see the **[Roadmap](docs/ROADMAP.md)**.

## Get involved

ZyrOS is an open engineering effort. You do not need to be an operating-system expert to start contributing. We welcome practical contributions, careful criticism, independent testing, and people who want to help define the next generation of computing systems.

Areas where collaboration can make a difference:

| Area | Useful experience |
|---|---|
| **Kernel and low-level systems** | Rust, x86-64, memory management, scheduling, interrupts, QEMU |
| **Platform engineering** | Rust services, API design, storage, networking, observability |
| **AI and agent systems** | Model integration, agent runtimes, policy engines, tool execution, evaluation |
| **Security and reliability** | Capability security, isolation, threat modeling, testing, recovery |
| **Device and infrastructure** | Linux administration, cloud/VPS, datacenters, edge devices, hardware |
| **Product and developer experience** | UX research, technical writing, documentation, developer onboarding |

**Good ways to help:**

1. Review the [architecture](docs/ARCHITECTURE.md) and tell us what is unclear, risky, or missing.
2. Explore the [roadmap](docs/ROADMAP.md) and propose a focused, testable work package.
3. Build and run the current kernel/QEMU workflow; report reproducible results and hardware observations.
4. Improve tests, documentation, developer tooling, or one clearly scoped subsystem.
5. Discuss potential use cases, integration opportunities, and pilot environments.

Start with **[CONTRIBUTING.md](CONTRIBUTING.md)** for contribution requirements and **[Development Guide](docs/DEVELOPMENT.md)** for setup and validation. If you are unsure where your skills fit, open a discussion before starting a large change.

## Build and test

The supported development path is Ubuntu 24.04, including WSL2 and the repository Dev Container.

Install the Rust toolchain and target:

```bash
rustup toolchain install stable --profile minimal --target x86_64-unknown-none
rustup target add --toolchain stable x86_64-unknown-linux-gnu
rustup component add --toolchain stable rustfmt clippy
```

Build the kernel, create a bootable ISO, and run the QEMU test suite:

```bash
ZYROS_SCENARIO=demo bash scripts/build.sh
bash scripts/make-iso.sh
bash scripts/test-qemu.sh
```

The default build reads only serial input and skips the gateway probe.
It is the operational production runtime: no kernel test workers, no
tick/dispatch cap, indefinite idle and late operator commands under a
progress watchdog (ADR-098); only the `demo` validation scenario keeps
the 1,024-tick watchdog. Use the [serial smoke test](docs/DEVELOPMENT.md#kernel-and-qemu).
See the [architecture migration](docs/ARCHITECTURE_DEBT.md).

For a disk-only UEFI boot with QEMU and OVMF, see the
[UEFI image and firmware test](docs/decisions/ADR-134-uefi-disk-boot.md).
The image is experimental and has no installer.

Run the host-side memory-core tests:

```bash
cargo test --locked -p zyros-memory-core --target x86_64-unknown-linux-gnu
cargo check --locked -p zyros-memory-core --target x86_64-unknown-none
```

See the **[Development Guide](docs/DEVELOPMENT.md)** for required packages, platform contract tests, focused validation modes, and the full workflow.

## Project documentation

| Document | Purpose |
|---|---|
| [Product Vision](docs/PRODUCT_VISION.md) | Product goals, principles, and scope |
| [Architecture](docs/ARCHITECTURE.md) | System areas, interfaces, and technical boundaries |
| [Current Status](docs/STATUS.md) | Accepted milestones, pending work, and validation evidence |
| [Roadmap](docs/ROADMAP.md) | Development tracks and acceptance gates |
| [Development Guide](docs/DEVELOPMENT.md) | Environment, build, tests, and workflow |
| [Contributing](CONTRIBUTING.md) | How to participate and submit changes |
| [Security Model](docs/SECURITY_MODEL.md) | Security architecture and current limitations |
| [Device Model](docs/DEVICE_MODEL.md) | Device and node model; native inventory implemented in D-01 |
| [Engineering Standards](docs/ENGINEERING_STANDARDS.md) | Engineering rules and work-package conventions |
| [Release Policy](docs/RELEASE_POLICY.md) | Versioning, release gates, exact-commit validation, artifacts, checksums, and publication procedure |
| [Repository Governance](docs/REPOSITORY_GOVERNANCE.md) | Branch, commit, PR, label, milestone, tag, metadata, and repository standards |
| [Architecture Decision Records](docs/decisions/README.md) | Recorded architecture decisions |
| [Changelog](CHANGELOG.md) | Project change history |
| [Documentation index](docs/README.md) | Full documentation map |

## License

Project-authored ZyrOS code and documentation are dual-licensed under **MIT OR Apache-2.0**, at the recipient's choice, subject to the terms and notice requirements of those licenses. This is a permissive, non-exclusive licensing model; it does not grant exclusive commercial rights. Third-party components remain subject to their own licenses.

See [Commercial Use](docs/COMMERCIAL_USE.md), [Licensing](docs/LICENSING.md), [LICENSE](LICENSE), [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE), and [NOTICE](NOTICE).

---

**Interested in building this with us?** Explore the code, open an issue or discussion, or start with the [contribution guide](CONTRIBUTING.md).

ZyrOS is an ongoing research and engineering project. We believe the next generation of computing deserves to be explored in the open—and we welcome thoughtful people who want to help build it.
