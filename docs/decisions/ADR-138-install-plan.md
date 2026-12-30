# ADR-138 — Target identity and dry-run install plan

Candidate for WBS 02.01 and delivery-plan phase 3 (persistent
storage, fifth increment). Acceptance requires exact-commit CI;
the guest proof's CI wiring rides the pending manual workflow
package.

## Decision

Inside the STO-02 partitioned mount, after STO-03/04 ESP and
bootloader verification, evaluate a dry-run install plan from
read-only facts only and report one bounded
`[INFO] install-plan ...` record before the store base record:

1. Expose the GPT disk GUID (required non-zero, classed
   `disk-guid`) and per-partition type/unique GUIDs from the
   STO-02 model.
2. Compute a target identity: FNV-1a 64-bit over canonical
   capacity, disk GUID, partition count and tuples, and
   bootloader facts. Non-cryptographic by design; it binds
   operator consent to the observed layout.
3. Ready only with the full partition list, sane
   non-overlapping ranges, exactly one ESP with verified
   FAT32 and bootloader, exactly one data partition of at
   least 64 MiB, and no unknown partitions. Every other
   outcome is a classed blocker list with `confirm=none`.
4. Enumerate future steps (`verify-identity`, `preserve-esp`,
   `format-data`, `write-store-identity`, `verify-readback`)
   without executing any of them. The consent model (exact
   phrase plus identity suffix, non-early-exit compare,
   ready plans only) is host-tested; no guest command accepts
   it, and acceptance still yields
   `execution=unavailable-dry-run`.
5. Writes stay refused and the disk stays byte-identical in
   every outcome. Legacy and fresh disks are untouched.

## Rationale

The delivery plan gates installation on verified target
identity and explicit consent before any destructive
operation. STO-02/03/04 proved what the disk is; this
increment proves the kernel can name that exact target,
decide whether its layout is installable, and refuse every
ambiguous layout classed — before any code path exists that
could format the wrong partition. Keeping evaluation in a
pure model (`src/install.rs`) makes every blocker and the
consent gate host-testable without a guest.

## Limits and follow-ups

- Dry-run only: no format/write/installer execution, no
  consent command, identity digest is not authenticity.
- Partition-level separation on one virtio-blk disk; separate
  devices, AHCI/NVMe data path, >4-partition plans and
  physical-hardware claims are future work.
- Next increments: widen the partition report or stream plan
  inputs, then a consent-gated format of the data partition
  on disposable media with power-loss/readback proof.
