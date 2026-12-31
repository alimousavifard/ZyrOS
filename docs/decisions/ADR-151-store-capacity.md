# ADR-151 — Store capacity scaling

Candidate for WBS 02.01 and delivery-plan phase 3
(persistent storage, eighteenth increment). Acceptance
requires exact-commit CI; the guest proof's CI wiring
rides the pending manual workflow package.

## Decision

1. A consent format records the store slot capacity in
   journal header bytes 58..62: data-partition sectors
   minus the two headers, capped at 1024 slots
   (`storage::MAX_SLOT_COUNT`). The format erase walks
   every recorded slot between intent and committed
   (io steps are u16 and tail steps derive from the
   capacity), so stale records cannot resurrect at any
   capacity; scan streams sector-by-sector into the
   existing static `MountScan`, and appends wrap at the
   recorded capacity. Session read/write budgets
   (40000) already bound the worst case.
2. Legacy compatibility is exact: a header with a zero
   capacity field (every pre-STO-18 format) mounts as
   precisely 16 slots and is never reinterpreted
   upward, whatever the partition size. A recorded
   capacity outside 16..=1024 or beyond the partition
   is corrupt (`capacity`), and header slots
   disagreeing on capacity are corrupt
   (`capacity-mismatch`); both block writes.
3. All three transports size their armed write windows
   from the recorded/derived capacity: headers plus
   slots during format, slots only once mounted.
   GPT/ESP/reserved stay outside every window. The
   legacy raw-disk store and demo counters are
   unchanged at 16 slots; `slots=` in boot records
   reports the mounted capacity.

## Consequences

- A 64 MiB data partition now holds 1024 append slots
  (512 KiB of records) instead of 16; larger partitions
  do not grow scan/format cost past the cap.
- Capacity is fixed at format time by the journal; it
  changes only by a future re-format design, never by
  reinterpretation.
- Guest proof `scripts/test_store_capacity.py` covers
  20 notes past the legacy wrap point, reboot
  persistence at `slots=1024`, and the legacy
  zero-field twin mounting at `slots=16`; it is not
  CI-wired yet, so STATUS stays candidate.
