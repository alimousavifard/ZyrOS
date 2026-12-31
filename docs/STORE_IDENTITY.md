# Store identity and first-boot provisioning (STO-09)

Candidate for WBS 02.01 / delivery-plan phase 3 (persistent
storage, ninth increment). Builds on STO-08 (ADR-141): the
mounted data store now carries a provisioned identity bound
to the install target instead of a random first-boot node
identity.

## Contract

- The store identity is the install-plan target identity
  itself. That digest already binds disk capacity, GPT disk
  and partition GUIDs/ranges, and the verified bootloader
  facts, so persisting it binds the store to exactly the
  layout the operator consented to. It is persisted as the
  record node identity; no new on-disk format.
- Classification runs in the STO-08 mount scan
  (`MountScan::store_identity`), only when the plan is ready
  and the journal is `formatted` with matching identity:
  - `provisioned`: no valid identity yet (empty store, or
    only torn slots from a power-lost provision append).
    The boot append persists the plan identity with
    boot_count 1. A corrupt-only scan is the torn case, not
    a legacy corrupt disk, because the consent format erased
    the slots and the journal identity already matched.
  - `reused`: last-good identity equals the plan identity;
    preserved verbatim, never rewritten, boot_count
    increments as usual.
  - `mismatch`: last-good identity differs. Fail closed:
    read-only mount, every append refused, disk unchanged.
  - `duplicate`: valid records carry two different nonzero
    identities. Fail closed the same way; the
    highest-sequence record never silently wins.
  - `unsupported`: an intact unknown-version record exists;
    the FIX-02 read-only rule, never overwritten.
- The consent format provisions in the same boot: the fresh
  in-memory store carries the plan identity and the first
  append persists it (`store-identity=provisioned` on the
  install-format record).
- Boot logs one bounded record:
  `[INFO] store-identity state=provisioned|reused|mismatch|duplicate|unsupported identity=0x... generation=N`,
  and `install-state ... store=refused` when the identity
  class refuses appends.
- Legacy/fresh disks and demo counters are unchanged: the
  random NV-08 identity generation still applies there.

## Proof

`scripts/test_store_identity.py`: consent-format, reboot
with no writes in between (provision, boot_count=1), reboot
again (reuse, boot_count=2, GPT/ESP/headers unchanged), torn
provision twin re-provisions the same identity, mismatch and
duplicate twins refuse writes byte-identically. Host model
test `sto09_store_identity_provision_reuse_and_refusals`
covers every class. Not CI-wired yet (manual workflow
package); STATUS stays candidate until exact-commit CI.

## Limits

The identity is the non-cryptographic FNV-1a target digest:
it binds consent to layout, it does not authenticate the
disk or the operator. Single virtio-blk disk, partition-level
separation, no AHCI/NVMe or physical claim. Pre-STO-08
formatted media with stale slot bytes classify by the same
rules and will normally land in `mismatch`/`duplicate`
refusal rather than being adopted.
