# ZyrOS 0.0.46 — allocator identity and ELF segment hardening

## Changes

- Physical-frame allocator identities now come from a monotonically unique
  atomic counter instead of the caller-owned `free_storage` pointer.
- Allocator identity allocation fails closed if the counter is exhausted; it
  never wraps and reuses an existing identity.
- Added a boot-time regression test using two zero-length workspaces with the
  same aligned dangling pointer. A frame token issued by one allocator must
  be rejected by the other and remain valid for its issuing allocator. The
  QEMU test script now requires both the serial success line and debug marker.
- Clarified that unique allocator identities protect token ownership checks but
  do not globally prevent overlapping physical-memory allocator domains.
- Added a CI ELF program-header check that rejects writable+executable
  `PT_LOAD` segments.
- The boot banner now reads the package version from `CARGO_PKG_VERSION`,
  avoiding stale hard-coded version text; QEMU verifies it against Cargo.toml.

## Safety boundaries

- This change does not add global physical-range arbitration. Callers must still
  ensure that no two live allocators manage overlapping allocatable ranges.
- No active page-table root is switched, no APIC is enabled, and no SMP or
  remote TLB shootdown behavior is introduced.
- The ELF check supplements, but does not replace, runtime mapping audits.

## Validation

- Shell syntax checks passed for the new ELF-check script and existing build/test
  scripts.
- The ELF-check script passed against a normal system ELF and correctly rejected
  a synthetic writable+executable load segment.
- The CI YAML parsed successfully.
- Rust compilation and QEMU execution remain pending because the current editing
  environment does not have the Rust toolchain or QEMU installed.
