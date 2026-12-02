# ZyrOS 0.0.22 — Native paging workspace exhaustion fix

## Root cause

The native detached page-table test expected an attempted mapping to fail with
`TableWorkspaceExhausted`, because the new virtual-address branch requires
three intermediate page-table frames. However, the test allocated
`TABLE_FRAME_CAPACITY = 20`, while its comment and expected behavior assumed a
12-frame pool. The workspace therefore had enough spare frames and the expected
failure could not occur.

## Changes

- Reduce the native detached page-table test workspace from 20 to 12 frames.
- Keep the existing five initial mappings and their multi-level coverage.
- Before the exhaustion attempt, report the remaining frame count.
- Assert that fewer than three frames remain before requesting the new branch.
- Retain the atomicity checks for used table frames, mapping count, and
  translation after the expected failure.
- Update the kernel banner, package metadata, workflow artifact name, README,
  roadmap, and architecture notes to 0.0.22.

## Safety boundary

This is a test-fixture correction only. The detached hierarchy remains
inactive. No CR3 write, TLB invalidation, or active address-space transition is
introduced.

## Validation status

ZIP integrity, Cargo metadata, workflow YAML, required source markers, and
shell syntax are checked during packaging. Rust compilation and QEMU execution
must be confirmed by GitHub Actions.
