# ADR-066 — Exercise masked vector restoration on q35

## Decision

Run 367 accepted the host models in ADR-064 and ADR-065. WP06-07
exercises only the pre-arm rollback path in an isolated image. It keeps
the read-only ISR image as a control and leaves production unchanged.

On the single BSP with IF clear, retain all three table frames and the
audited UC mapping. Require a supported version, zero ISR and IRR banks,
masked one-shot LVTT 0x10000, zero initial and current counts, and a
known divider. Write 0x10040 to LVTT, read it once, then immediately
write 0x10000 even on mismatch. Neither write can enable delivery.
Read all twelve timer and IRR words and eight ISR banks again. Compare
every word to the baseline before unmapping. No count, divider, EOI,
SVR or IOAPIC write is authorized by this profile.

The written page must have both Accessed and Dirty set. Clear that
exact leaf with one compare-exchange and verify zero. The IOAPIC test
uses slot one and the restore image uses slot zero. They cannot be
combined. All other leaves still reject Dirty. A failed readback or
uncertain mapping halts with ownership retained. Success requires
unmap, invalidation, clear, release and the normal terminal marker.

## Evidence and next decision

The status record is emitted only after equality checks. Independently
compare QEMU APIC device traces against the version and ISR controls.
The extra suffix must contain two masked LVTT writes and 21 reads.
Fault tests perturb the observed staging value and final divider in
isolated builds. Both must restore LVTT and withhold the mapping and
frame tokens from reuse.

For a future armed test, define a producer-specific stop and completion
observation that covers requests already issued but not yet in IRR.
Record the vector owner, resolve every queued entry, and require an
idle ISR, idle IRR and stopped counter after the last acknowledgement.
An empty sample, IF clear or elapsed timeout alone cannot establish
closure. Without an independent completion guarantee the owner must
remain held. This decision does not enable delivery or scheduling.
