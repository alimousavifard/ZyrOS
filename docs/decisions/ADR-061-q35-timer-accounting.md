# ADR-061 — Bound the software timer probe to one tick and one mock EOI

## Evidence and decision

[Run 363](https://github.com/alimousavifard/ZyrOS/actions/runs/50614650622)
passed on `2151d390501d79b8234fb0f43e61c5082bd888e6`. All five supplied
ZIP digests matched the job log. The source manifest matched 297 files.
The normal control and the software INT 0xff replay passed with 41,544
bytes of final stack headroom in the probe. Accept WP06-01 within
ADR-060's one-BSP, synchronous software entry scope.

## WP06-02

Reuse the same assembly and frame checks in a separate q35 image. Install
only slot 0x40 for the duration of one software INT. Require IF clear.
Compare the full vector with the selected slot before accounting. Retain
the independent 0xff control with no tick or end-of-interrupt (EOI) sink.

Use two one-byte atomics in the timer image. Each permits a single 0 to 1
transition. A duplicate tick cannot reach the mock sink. An inconsistent
sink fails closed. No reset, retry loop, heap, locks, serial I/O or device
access in dispatch. Read both counters again after IRETQ and gate removal.
Reject a missing acknowledgement even if the caller's state is intact.
The counters are diagnostic state for a synchronous BSP test only.

## Boundary for the next review

Software INT does not create a LAPIC in-service entry. Never send a device
EOI for it. Review the lifetime and ownership of a live mapping, how to
identify the in-service vector, and how to mask, drain and tear down on
every exit before a physical single-shot test. Keep STI, live EOI, timer
programming, production CR3 changes and scheduling closed. WP06 stays open.
