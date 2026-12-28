# ADR-124: Disk recovery — confirmed format and degraded no-disk boot (STO-01)

Status: STO-01 implemented locally; exact-commit CI
is the acceptance gate.

## Context

External review found two storage recovery gaps.
First, a corrupt disk boots into FIX-02 recovery
(identity unknown, every write refused classed) but
there was no operator path out: no `format` or
repair command, so the disk stayed unusable until
replaced from outside the guest. Second, booting
without a disk halted the whole node
(`store-absent`), even though the console, services
and network do not need storage to run.

## Decision

### Confirmed format, recovery mounts only

- Operator `format` (code 37) never erases: init
  replies `format: type 'format confirm' to erase
  disk`. Only the exact `format confirm` line
  (code 38) executes. Confirmation is therefore
  explicit and two-step; a stray or scripted bare
  `format` writes nothing (guest-proven byte-exact).
- The kernel still decides eligibility in the
  storage model (`MountState::format_eligible`):
  only recovery mounts — corrupt,
  unsupported-version, read-only — may be formatted.
  A writable (fresh/healthy/degraded) disk refuses
  `-EPERM`, so identity is never reset under a
  healthy disk; an absent device refuses `-EPERM`
  (nothing to erase).
- ABI v0.20 appends `STORE_FORMAT` (6) to the
  init-only `store` syscall, no buffer arguments.
  No storage quota is charged: quota exhaustion
  must not block repair.
- Execution runs in the io engine, one request at
  a time with per-request deadlines and REC-01
  containment: zero every slot, flush, write the
  fresh record (seq/boot 1, new node identity) at
  slot 0, flush, commit as a healthy mount. A
  device failure mid-format leaves the mount in
  recovery (some slots may already be zero) and
  format may be retried; eligibility is the mount
  state, not the slot contents. Crash safety is the
  same shape: a crash before the fresh record lands
  leaves a corrupt/fresh disk that boots recovery
  or fresh, never a half-identity.
- Records: `[RT-STORE-FORMAT] result=start|ok|refused`
  with mount class; exact request accounting counts
  completed formats (`store_formats`, +15 requests
  per format boot versus the boot-append shape).

### Degraded boot without a disk

- Absence (or a modern-only virtio-blk function) is
  a classed degraded boot, not a halt: no DMA
  frames are claimed, the mount is the new
  `MountState::Absent`, identity is unknown
  (`generated=0 persisted=0 recovery=1`), note/fs
  writes and format refuse `-EPERM` classed by
  mount, reads serve empty, and console, services,
  agent, device inventory (`blk:absent`) and clean
  shutdown all keep working. The power-stop flush
  completes clean with no device.
- A present device that fails prepare/init is still
  a classed retained failure: degraded means
  *absent*, not *broken*.
- `[RT-STORE-BASE]` keeps its shape with zeroed
  device fields, `mount=absent`, `dma_frames=0`,
  `retained=0`; Buddy delta accounting accepts the
  0-frame store geometry.

## Evidence

- Host: storage model tests pin format eligibility
  (recovery only), fresh-record shape/round-trip,
  commit-to-healthy, and the absent state; process
  model pins operator codes 37/38 and exact parse
  shapes; ABI compat pins v0.20/`STORE_FORMAT`;
  cross-layer contract test pins operator/init/ABI/
  model/kernel agreement.
- Guest: `scripts/test_storage_recovery_guest.py`
  (serial production ISO): corrupt disk boots
  recovery, bare `format` prompts with the disk
  byte-identical, `format confirm` reinitialises,
  note/fs work again; reboot keeps the new identity
  (boot 2, healthy), healthy `format confirm` is
  refused and boot 3 proves identity survived; a
  no-disk boot serves health/status/device/help
  with classed refusals and shuts down clean. All
  exits 33, `terminal=clean`, no `[RT-FAIL]`.

## Limits

- Format erases only the 16 storage slots (8 KiB),
  not the whole device; there is no secure-erase
  claim.
- No hot-plug: attaching a disk after a degraded
  boot needs a reboot.
- Identity after format is new by design; there is
  no identity backup/restore path.
- The guest proof is local/manual like the other
  operator-paced proofs; exact-commit CI (34
  profiles, disk attached) is the acceptance gate.
