# ADR-140 — Consent-gated journaled data-partition format

Candidate for WBS 02.01 and delivery-plan phase 3 (persistent
storage, seventh increment). Acceptance requires exact-commit
CI; the guest proof's CI wiring rides the pending manual
workflow package.

## Decision

Execute exactly one installer step — journaled format of the
ready plan's data partition header — under explicit consent:

1. Boot stays read-only. A ready plan's two data-partition
   header sectors are classified `none` / `intent` /
   `formatted` / `corrupt` and logged; nothing is written
   without the operator.
2. The only execution surface is the exact operator line
   `install INSTALL ZYROS <suffix>` (code 44) carrying the
   identity confirmation suffix, through ABI v0.21
   `STORE_INSTALL_FORMAT` (init-only). Blocked plan or wrong
   suffix refuses `-EPERM` zero-write; formatted or corrupt
   journal refuses `-EBUSY` zero-write.
3. The journal is two 512-byte header slots (magic
   `ZYROSDAT`, version, state, slot, generation, identity,
   data bounds, ESP index, bootloader facts, CRC32),
   validated against the exact ready plan. Sequence: intent
   A, flush, committed B, flush, readback both, committed A,
   flush, readback A — one bounded io-engine request at a
   time, write LBAs bounds-checked at the sink to the header
   sectors inside the data partition. GPT/ESP/reserved are
   never written; the general store stays refused.
4. Power loss at any point classifies as none, intent
   (consent completes at the same generation), formatted
   (re-format refused, idempotent) or corrupt (CRC/fields/
   identity/generation mismatch; blocks all writes).
   Contained device failure stays intent-retryable; readback
   mismatch blocks for the boot.

## Rationale

STO-02..06 proved discovery, verification, identity and plan
without writing a byte. The first write must be the smallest
auditable unit: two sectors, one partition, one consent token
bound to the observed layout, and a journal whose every
interruption state is classifiable before any filesystem or
store identity exists on the partition.

## Limits and follow-ups

- No filesystem creation, no store mount on the data
  partition, stale bytes beyond the headers, no re-format.
- Non-cryptographic identity; single virtio-blk disk; no
  AHCI/NVMe or physical-hardware claim.
- Next: write-store-identity inside the formatted partition
  and mount it as the named-object store, then upgrade/
  rollback and rescue flows.

## Amendment: bootstrap-stack headroom (2026-12-30)

The owner-supplied CI log for the unified dispatcher step
showed LAPIC calibration samples passing (998-1000 MHz) and
the real failure: 32104 bytes of bootstrap-stack headroom,
below the 32 KiB gate. The streaming plan builder (128-entry
range array) and the journal sector therefore live in the
registered static install workspace (2704 bytes), reset and
finished in place; the dispatcher context is 11048 bytes.
The 32 KiB threshold is unchanged. The earlier icount
narrowing of the calibration claim was reverted as
unnecessary; the longer 16 ms windows and failure-evidence
logging remain.
