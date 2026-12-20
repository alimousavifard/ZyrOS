# ADR-064 — Model timer cancellation and ownership before programming

[Run 366](https://github.com/alimousavifard/ZyrOS/actions/runs/50630829960)
passed at `e8b09d5118f9640fd75eb20e20853b236435f822`. The q35 BSP
reported masked LVTT, zero counts, divisor two, empty ISR and IRR,
and zero device EOIs. All three frames returned to the allocator.
Accept WP06-04 for that read-only snapshot.

## WP06-05 decision

Build the lifecycle model as a separate Rust host test. Compile the
existing ISR and timer decoders into that test. Keep the model outside
the kernel module graph. Run this check before QEMU builds.

One attempt owns one nonduplicated mock token. Begin at the verified
baseline, check masked vector 0x40 setup, and model exactly one arm.
Use separate finite observation budgets for waiting and shutdown.
An entry before timeout or cancellation counts once. Once cancellation
or timeout wins, later delivery can consume one mock EOI but cannot
create a tick or change the outcome. Require the full vector and the
single matching in-service bit. Reject foreign or duplicate delivery.

A stop request alone leaves the token held. Require masked, stopped
readback and a later clean observation with explicit delivery closure.
A pending request must be accounted for even if its bit later disappears.
After late delivery require fresh readback. A bad transition, ambiguous
sample or exhausted drain budget retains the token permanently.
Release is a single terminal transition.

Delivery closure is an independent assumption supplied by the host model.
No number of empty snapshots proves that a device cannot deliver later.
Budgets count input events, with no wall-clock guarantee. This model
serializes events on one BSP and does not prove concurrent execution.

## Next gate

Design the source of a delivery-closure guarantee and the masked
configuration rollback contract. Require a provable ownership handoff
or retain the mapping on uncertainty. No live timer programming, EOI,
STI, scheduling or production CR3 changes are authorized by this model.
