# ZyrOS 0.0.45 — CPU feature and topology discovery

## Scope

- Add a read-only x86-64 CPUID inventory for the bootstrap logical processor.
- Decode the CPU vendor string, maximum CPUID leaves, family, model, and stepping.
- Detect APIC and x2APIC capability without enabling or mapping either controller.
- Detect PCID, INVPCID, TSC, TSC-deadline, invariant TSC, NX, 1 GiB pages,
  RDTSCP, long mode, FSGSBASE, SMEP, SMAP, LA57, RDRAND, RDSEED, and SSE2.
- Read physical and linear address widths when the extended CPUID leaf exists.
- Prefer deterministic topology leaf 0x1F, then 0x0B, with the legacy leaf-1
  initial-APIC-ID/logical-count fallback.
- Report package, core, thread, APIC ID, logical processors at the highest enumerated topology level, and logical processors per core.
- Add synthetic contract tests for vendor ordering, family/model decoding,
  feature bits, CPUID.1F and CPUID.0B topology, legacy fallback, and x2APIC dependency.
- Add QEMU serial/debugcon assertions for successful CPU discovery.
- Keep the QEMU machine at `-smp 1`; this release does not claim multi-CPU operation.

## Safety boundaries

- CPUID discovery is read-only. It does not write CR0/CR3/CR4, MSRs, or APIC
  registers; it does not map MMIO, enable interrupts, send IPIs, or start APs.
- Topology values are hardware-reported descriptors, not scheduler CPU IDs.
- The QEMU job still uses one virtual CPU. No SMP behavior is claimed.
- APIC interrupt routing, Limine SMP handoff, per-CPU stacks/GDT/TSS/IDT,
  remote TLB shootdown, and CPU hotplug remain future work.

## Validation

The 0.0.45 candidate is prepared against the maintainer-confirmed 0.0.44 source.
Patch application, whitespace, shell syntax, Cargo metadata, and CI YAML checks
are performed during preparation. Rust compilation and QEMU execution must
pass on the exact pushed commit before this milestone is accepted.
