# ZyrOS product vision

- **Status:** Proposed product baseline; this document defines direction, not implementation status.
- **Product name:** ZyrOS
- **Tagline:** Your World. One Intelligence.

## 1. Product definition

ZyrOS is an independent, AI-native computing and device-orchestration ecosystem. It combines an independently bootable operating system, a model-independent intelligence platform, and a secure fabric for managing heterogeneous computing nodes and devices.

ZyrOS has two complementary product outcomes:

1. **A native operating system:** a small, secure, independently useful operating environment that runs directly on supported hardware or virtual hardware.
2. **A device-management and intelligence platform:** a way to enroll, observe, manage and coordinate devices even when those devices run another operating system.

The system must remain useful when models, cloud services, external control planes or network connectivity are unavailable. AI can improve understanding, planning and automation, but it is not a prerequisite for boot, local operation, authorization or recovery.

## 2. Product pillars

### 2.1 ZyrOS OS

The native computing environment. It owns the kernel, hardware mechanisms, local system API, process and workload isolation, drivers, services and native application execution.

### 2.2 ZyrOS Fabric

The authenticated management and coordination fabric. It provides Node enrollment, device inventory, capability exchange, health and lifecycle observations, secure communication, policy-bounded remote operations and cross-Node audit.

### 2.3 ZyrOS Intelligence

The model-independent intelligence layer. It provides provider routing, memory and context, planning, bounded Agents, policy evaluation, operation brokering, verification and recovery. It may use local, remote or hybrid models, but models never grant themselves authority.

### 2.4 ZyrOS Experience

The user-facing interaction surface: shell, dashboard, desktop, APIs, notifications and future voice or multimodal interaction. Experience surfaces consume versioned system and fabric APIs; they do not bypass authorization boundaries.

## 3. Product architecture principles

1. The native kernel remains small, deterministic and independently bootable.
2. The kernel does not depend on AI, networking, cloud services, RHELMA or a remote control plane.
3. System-critical functions have a useful local/offline baseline.
4. Models and Agents may propose actions but cannot authorize or directly execute privileged side effects.
5. Every state-changing operation is checked by the destination Node's local policy and execution boundary.
6. Identity, capability, authorization, health and availability are distinct concepts.
7. Device and protocol contracts are versioned and provider-independent.
8. The product must manage supported non-ZyrOS hosts through a constrained Managed Agent path.
9. Native, Managed and Virtual deployments share concepts and policy vocabulary without receiving identical privileges.
10. A capability is not claimed as implemented until code, tests and exact-commit validation demonstrate it.
11. Resource efficiency is a cross-cutting product requirement: every plane
    should adapt RAM, CPU, storage, network and energy use to the device and
    workload while preserving security, reliability and useful performance.
12. The system must meet users with a calm, immediately understandable entry
    experience. Users should not need to learn commands, application layouts or
    Agent prompting before they can begin; assistance is available when useful,
    never imposed as the only interaction path. The environment should adapt
    progressively to the user's needs while preserving user choice and control.

The product must scale across constrained and high-performance devices without
requiring optional services, desktop components, network access or local AI
models to be resident on every system. Resource budgets and support thresholds
must be measured rather than guessed; see [RESOURCE_EFFICIENCY.md](RESOURCE_EFFICIENCY.md).

## 4. Node deployment dimensions

A **Node** is an independently identified ZyrOS management principal and execution endpoint. Its actual security authority depends on whether it is Native ZyrOS or a constrained Managed Agent; these modes must not be treated as providing equivalent host-level control. The implementation mode and deployment environment are separate dimensions.

### 4.1 Execution and management mode

- **Native ZyrOS:** ZyrOS owns the local operating environment and its privileged mechanisms.
- **Managed Agent:** a constrained ZyrOS Agent runs on an existing operating system and exposes only explicitly granted host capabilities.

### 4.2 Deployment environment

- **Bare metal:** a physical machine running a Node implementation.
- **Virtual machine:** a virtualized machine. It may run Native ZyrOS or a Managed Agent.
- **Container or hosted workload:** a constrained execution environment, where the required identity and isolation guarantees are available.
- **Edge appliance:** a deployment profile for resource-constrained or intermittently connected environments.

“Virtual” is not a mutually exclusive execution mode: a VM can be a Native ZyrOS Node or a Managed Node. This distinction is intentional and must be preserved in product APIs and documentation.

## 5. Product scope and sequencing

### 5.1 Near-term engineering scope

- Stabilize the existing x86-64 kernel foundation.
- Build a usable single-node runtime before expanding privileged functionality.
- Define the Device and Node model in the hosted platform boundary.
- Validate the model with Hosted tests and a small multi-Node prototype.
- Build a constrained Managed Agent before requiring ZyrOS to boot on every target device.

### 5.2 Proposed first product wedge

The recommended first external management prototype is a **Linux Managed Node**, initially on a Linux server or VM. This is an engineering recommendation, not a final market commitment. It minimizes the number of host-specific adapters while validating enrollment, inventory, health, policy and audited operations.

Windows support, broader Edge support and industrial integrations should follow only after the cross-platform Agent contract and security model are proven. Native ZyrOS integration follows the availability of the local System API and networking runtime.

### 5.3 Explicit non-goals for the current kernel milestone

- A production desktop environment or polished graphical shell.
- A production mobile operating system.
- General-purpose robotics or industrial control.
- Production distributed workload scheduling.
- Autonomous high-risk self-healing.
- Production multi-architecture support before x86-64 is stable.

These remain possible product directions, not current implementation claims.

## 6. Product success outcomes

The first Device Management MVP should demonstrate an end-to-end, auditable loop:

1. Enroll at least two independently identified Nodes.
2. Record their execution mode and deployment environment.
3. Collect versioned hardware/software inventory and capability descriptors.
4. Report health and availability with freshness information.
5. Authenticate and authorize a read-only remote query.
6. Execute one low-risk operation through a destination-side policy boundary.
7. Record a verifiable audit result.
8. Continue safe local operation when the management connection is lost.

Quantitative service-level targets should be set only after a repeatable baseline is measured on representative hosts.

## 7. Relationship to the technical architecture

This document owns product intent, scope and sequencing principles. [ARCHITECTURE.md](ARCHITECTURE.md) owns technical subsystem boundaries. [DEVICE_MODEL.md](DEVICE_MODEL.md) defines the proposed Device and Node contract. [ROADMAP.md](ROADMAP.md) owns engineering milestones and acceptance gates. [STATUS.md](STATUS.md) reports only implemented and validated behavior.
