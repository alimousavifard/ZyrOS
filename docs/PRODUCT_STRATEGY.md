# ZyrOS Product Strategy: General Core, Infrastructure-First Products

**Status:** Product direction / planning document  
**Scope:** Long-term product strategy; not an implementation commitment or release promise.

## 1. Strategic direction

ZyrOS will pursue a **general-purpose, modular operating-system core with an initial focus on infrastructure products**.

The kernel should remain small, deterministic, secure, and independent of the network, cloud control plane, and AI services. Infrastructure capabilities belong in system services and product layers, not in the kernel.

The first product target is **ZyrOS Node**: a managed node built on ZyrOS, intended to turn a supported physical or virtual machine into a reliable, remotely manageable infrastructure unit.

Hosting is one possible workload or commercial service built on the Node foundation. It is not the definition of ZyrOS and does not need to be the first native product.

## 2. Product boundaries

Keep these layers separate:

1. **ZyrOS Core** — boot, architecture backends, memory safety and management, interrupt/exception foundations, and the minimum kernel primitives.
2. **System Services** — device management, networking, storage, identity, service lifecycle, observability, updates, and resource accounting as these capabilities are implemented.
3. **Product Runtime** — isolated execution and workload management, with explicit resource and security boundaries.
4. **Control Plane** — remote inventory, provisioning, policy, monitoring, licensing, and administration. It must not be required for local boot or basic operation.
5. **Products** — Node, Gateway, Edge, Cloud, Vault, AI Node, and Hosting, composed from the capabilities above.

Do not move billing, customer accounts, web panels, orchestration, or AI agents into the kernel.

## 3. Product portfolio

The following are candidate product directions, not promises that these capabilities exist today.

| Product | Purpose | Dependency / readiness gate |
|---|---|---|
| **ZyrOS Node** | A single managed infrastructure machine: installation, health, local administration, updates, and workload lifecycle | First product target; requires a reliable boot/update story, hardware inventory, service manager, networking, storage, security model, and supported workload runtime |
| **ZyrOS Gateway** | Network edge, firewall, VPN, DNS, and policy appliance | Requires stable network drivers, packet/network stack, configuration persistence, and security/update model |
| **ZyrOS Edge** | Remotely managed nodes at branches, sites, and industrial locations | Requires Node plus resilient offline operation, remote fleet management, and secure enrollment |
| **ZyrOS Vault** | Private storage, backup, restore, and replication | Requires storage drivers, filesystem or storage layer, integrity checks, encryption, and tested recovery |
| **ZyrOS Runtime** | A standard, isolated application/service execution environment | Requires process/task model, isolation, resource controls, IPC, and lifecycle supervision |
| **ZyrOS Cloud** | Multi-node infrastructure and private-cloud orchestration | Requires stable Node APIs, networking, storage, identity, scheduling, and failure handling |
| **ZyrOS AI Node** | Local model serving and managed AI workloads | Requires Runtime, hardware acceleration support, model lifecycle, resource isolation, and secure APIs |
| **ZyrOS Hosting** | Hosting workloads and managed hosting services | Requires Runtime, tenant isolation, networking, storage, quotas, metering, and operational automation |

Products may be delivered at different times and may have separate editions or commercial models. A product name does not imply that the corresponding feature is implemented.

## 4. Why Node comes first

Node is the most useful first product boundary because it creates a concrete unit that later products can compose:

- one machine can be installed, enrolled, monitored, updated, and recovered;
- Gateway and Vault can become specialized Node profiles;
- Edge can add fleet operations and intermittent-connectivity behavior;
- Cloud can coordinate multiple Nodes;
- Hosting and AI workloads can run on a Node only after the runtime and isolation requirements are met.

The first Node milestone should be deliberately narrow. It should not attempt to be a cloud platform, hypervisor, container platform, or hosting control panel all at once.

## 5. Phased delivery strategy

These are capability gates, not calendar promises.

### Phase A — Kernel integrity

- Complete and keep reproducible the current boot and memory-management validation.
- Establish safe address-space activation only after the full dependency inventory and transition tests are complete.
- Define interrupt, exception, stack, and physical-memory ownership contracts.
- Preserve deterministic boot without network or AI dependencies.

### Phase B — Minimum usable system

- Add a carefully scoped heap only when a concrete subsystem requires it.
- Define task/process and privilege boundaries.
- Add a minimal device model and selected drivers.
- Implement persistent storage and a filesystem only after ownership, crash behavior, and recovery are designed.
- Add networking with explicit security and test coverage.

### Phase C — Node foundation

- Define a local service manager and declarative node configuration.
- Add local health reporting, logs, metrics, and resource accounting.
- Implement signed, recoverable system updates and rollback.
- Define secure remote enrollment and a local-first management API.
- Validate on a documented hardware compatibility set.

### Phase D — First product release

Release ZyrOS Node only when installation, upgrade, rollback, recovery, security updates, supported hardware, and workload isolation have repeatable tests and documentation.

### Phase E — Product expansion

Build Gateway, Edge, Vault, Runtime, Cloud, AI Node, and Hosting as compositions of proven shared capabilities. Avoid separate, duplicated foundations for each product.

## 6. Commercial approach

Potential revenue streams include managed-node subscriptions, enterprise fleet management, support and maintenance, managed infrastructure services, and optional product modules.

The open-source/core and commercial boundaries should be decided separately from kernel architecture. Do not make the core depend on a paid account, license server, website, or remote control plane.

## 7. Current reality and non-claims

At the time this strategy is written, ZyrOS is an experimental Rust `no_std` kernel tested on x86-64 in QEMU. The current development line is 0.0.26.

It is **not yet a usable server operating system**. In particular, a production-ready scheduler/process model, filesystem, networking stack, general driver set, service manager, application runtime, secure update system, and multi-node control plane must not be assumed to exist.

Therefore:

- ZyrOS Node is the first product target, not a currently shippable product.
- Existing Zyros hosting services must not be described as running on the ZyrOS kernel.
- Early Node control-plane prototypes may run on existing infrastructure, but must be labelled as prototypes and kept separate from claims about native kernel execution.
- No production workload should be moved onto ZyrOS until the relevant security, isolation, reliability, and recovery gates pass.

## 8. Decision rule

Prefer the smallest kernel capability that enables a clearly specified, testable system service. Prefer shared services over product-specific duplication. Keep product strategy ambitious, but make public implementation and release claims match verified repository state and reproducible tests.
