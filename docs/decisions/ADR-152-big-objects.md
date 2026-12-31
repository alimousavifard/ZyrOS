# ADR-152 — Multi-sector named objects

Candidate for WBS 02.01 and delivery-plan phase 3
(persistent storage, nineteenth increment). Acceptance
requires exact-commit CI; the guest proof's CI wiring
rides the pending manual workflow package.

## Decision

1. One multi-sector object coexists with the FS-01
   packed small objects. A v4 record carries its
   descriptor (name, total length, chunk count,
   generation = creating header sequence, first chunk
   slot, total CRC-32, per-chunk CRC-32s) in the
   packed-region tail; up to 8 chunk sectors of 480
   payload bytes (3840 bytes max) follow the header
   slot, wrapping at the mounted capacity. Chunk
   sectors carry magic, generation, index/count,
   lengths and a sector CRC; intact chunks class as
   chunk slots at scan, torn chunks class corrupt and
   degrade the mount while last-good keeps serving.
2. Write order is chunks, flush, header record last,
   flush, header readback byte-exact. Power loss
   before the header leaves the previous last-good
   record and object intact; orphan chunks are
   ignored. Span allocation never overwrites the
   last-good header or the live chunk slots, for big
   puts and ordinary appends alike, so capacity
   refusal is classed (`-ENOSPC`): a maximum-size
   object cannot be replaced on a 16-slot store while
   its predecessor stays live. Replacing a different
   big name or colliding with a small name also
   refuses; `fs rm` deletes the big object and later
   records return to v2/v3 form. Older kernels class
   v4 unsupported (FIX-02) and never overwrite it;
   legacy v1/v2/v3 records decode unchanged.
3. The operator input surface is one 256-byte line,
   so ABI v0.23 appends `STORE_FS_PUT_BIG` (9) and
   `STORE_FS_GET_BIG` (10): put materialises the
   deterministic generated pattern (byte i =
   name[0] + i*31 + (i>>8), wrapping) kernel-side for
   `fs putbig <name> <len>` (code 46); get validates
   the cached chain exactly against the descriptor
   CRCs and returns len/crc/chunks for
   `fs getbig <name>` (code 47), `-ENOENT` missing,
   `-EIO` torn/corrupt chain. The validated chunk
   cache (8 x 480 bytes) lives in the registered
   static install workspace (4528 -> 8408 bytes in
   ELF); the dispatcher context grows 11056 -> 11064
   for the last-good slot the allocator needs. All
   three transports write only inside the armed store
   slot window; GPT/ESP/reserved stay outside.

## Consequences

- Objects past the 192-byte packed bound persist
  across reboots on virtio, AHCI and NVMe stores,
  with exact CRC evidence instead of silent trust.
- Payload is pattern-generated in this increment;
  arbitrary multi-sector payloads need a wider input
  surface and append later without format change.
- Guest proof `scripts/test_big_object.py` covers
  format+putbig+getbig, reboot persistence, a torn
  chunk twin and a legacy 16-slot twin; it is not
  CI-wired yet, so STATUS stays candidate.
