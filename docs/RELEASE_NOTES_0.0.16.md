# ZyrOS 0.0.16 — Concurrent isolated detached address spaces

## Scope

Allow multiple logical address spaces to remain attached to separate native
x86-64 detached page-table hierarchies at the same time, without adding unsafe
aliasing, heap allocation, or architecture details to the portable memory
registry.

## Changes

- Add `AddressSpaceRecordHandle`, an exclusive handle to one registry slot.
- Add `AddressSpaceRegistry::lease_mut` for one record.
- Add `AddressSpaceRegistry::lease_two_mut` for two distinct records using
  safe disjoint slice borrowing.
- Reject a request to lease the same identifier twice.
- Refactor `RegisteredAddressSpace` to own a record handle rather than an
  exclusive borrow of the entire registry.
- Keep the previous single-space `attach` convenience constructor.
- Add `attach_record` for pre-leased records.
- Construct two distinct detached x86-64 page-table roots in QEMU.
- Map the same virtual address to two different physical backing frames.
- Verify that each detached root returns its own physical translation.
- Verify that unmapping one address space does not alter the other.
- Independently retire and destroy both records.
- Explicitly return each page-table workspace after both adapters are dropped.

## Architectural boundary

The memory registry and record handles remain platform-neutral. The
`RegisteredAddressSpace` adapter and page-table roots remain x86-64-specific.
Both roots remain detached. This milestone does not load CR3, switch address
spaces, invalidate TLBs, create tasks/processes, or provide active CPU-enforced
isolation.

## Validation status

The source package was prepared from the successful 0.0.15 source tree.
Static source, TOML, YAML, shell, and archive checks are performed during
packaging. Rust compilation and QEMU execution must be confirmed by GitHub
Actions on the pushed 0.0.16 commit.
