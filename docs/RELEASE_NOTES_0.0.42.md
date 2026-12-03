# ZyrOS 0.0.42 — Shared physical-frame reference management

## Scope

- Add a bounded, platform-neutral registry that owns physical-frame tokens
  while one or more address-space mappings or external users reference them.
- Issue non-copyable reference tokens and require an explicit retain operation
  to create each additional reference.
- Return a frame to the physical-frame allocator only when its final reference
  is released.
- Preserve the registry record, frame token, and reference token if the PMM
  rejects final release, allowing an exact retry.
- Reject foreign/stale references and return failed-release tokens unchanged.
- Keep storage caller-owned and fixed-capacity; no heap allocation is introduced.

## Safety and integration boundaries

- Callers must acquire one reference for every additional live mapping or
  external use, and release it only after that mapping/use has been removed.
- The registry provides frame ownership/reference accounting; it does not
  automatically modify page tables or couple reference tokens to
  `RegisteredAddressSpace::map_4k`/`unmap_4k` yet.
- No active-root teardown, TLB shootdown, SMP synchronization, or context
  switching is implemented by this milestone.
- The QEMU contract test exercises reference counts, foreign-registry
  rejection, PMM-full rollback/retry, final release, and physical-frame reuse.

## Validation status

The source change and patch are prepared against the maintainer-confirmed
0.0.41 source. Rust Build and QEMU must pass on the pushed commit before this
milestone is accepted.
