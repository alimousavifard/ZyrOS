# ADR-065 — Verify the original masked configuration before release

## Scope

WP06-06 extends the unmerged WP06-05 host model in ADR-064. The last
accepted device evidence is Run 366. This decision tightens the
release rule in ADR-064. Neither host step programs a timer.

## Rules

- Model an abort before arming only if delivery has never been enabled.
  Accept either the unchanged q35 baseline or the exact masked vector
  configuration with its original divider. Request verification in
  the first case and restoration in the second. Any other observation
  retains the token.
- A producer can report one queued interrupt before or during stop.
  Remember it even if the next IRR sample is empty. Only a validated
  entry consumes it. Duplicate signals or an unexpected vector stop the
  attempt with ownership retained.
- After arming, require verified stop readback, no unresolved request
  and a separate delivery-closed event. Only then request restoration.
  Never interpret a timeout as proof of delivery closure.
- Both paths require a fresh baseline readback. Only the restoration
  state can release, exactly once. The final check has no retries.
  It verifies the masked LVT, both counts, original divider, and all
  ISR and IRR banks. Any new activity or drift retains the token.

The q35 decoder accepts one LVT baseline, zero counts and exactly eight
unique divider encodings. This permits exact comparison using the saved
divisor without storing a second 80-byte register snapshot.

## Open hardware requirement

The model has an independent producer signal. It cannot establish a
physical delivery barrier. Before a live attempt, specify where the
producer can be stopped, what proves no queued or in-service delivery
can appear later, and how a mapping stays owned if that is uncertain.
Without such evidence keep delivery disabled. A separate masked-only
experiment must preserve the original configuration on every exit.
