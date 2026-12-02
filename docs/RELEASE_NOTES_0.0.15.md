# ZyrOS 0.0.15 — Registered native address spaces

## Scope

Connect the portable address-space lifecycle registry to the existing detached
x86-64 page-table builder without putting architecture-specific details in the
generic memory core.

## Changes

- Add `arch::x86_64::address_space::RegisteredAddressSpace`.
- Attach only a fresh native page-table hierarchy to a `Building` registry entry.
- Verify registry and native mapping counts remain synchronized.
- Commit mapping additions only after `map_4k` succeeds.
- Roll back the new leaf if a registry addition unexpectedly fails.
- Commit mapping removals only after `unmap_4k` returns a removed mapping.
- Preserve backing-frame ownership with the caller.
- Support `Building -> Ready -> Retired` lifecycle transitions.
- Reject mapping additions after retirement.
- Explicitly return page-table frame ownership tokens after the adapter is dropped.
- Add normal and controlled-exception QEMU acceptance markers.

## Architecture boundary

The x86-64 adapter composes the generic registry with the native detached
page-table implementation. The generic memory core remains platform-neutral.
The hierarchy is still detached: this release does not write CR3, switch
address spaces, invalidate TLBs, or create processes.

## Validation status

GitHub Actions CI #19 completed successfully for the pushed 0.0.15 commit,
including the kernel build and QEMU boot-test job. The successful result was
reported by the project owner on 2026-12-02.
