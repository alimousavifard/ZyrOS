# ADR-062 — Read the xAPIC in-service registers before teardown

[Run 364](https://github.com/alimousavifard/ZyrOS/actions/runs/50617100472)
passed on `ecdf1808bfa280c6e56ff91170776c952544d401`. The supplied
diagnostics confirm one software INT 0x40, one tick, one mock EOI and
zero hardware EOIs with IF clear. Both IRQ controls passed. Accept
WP06-02 within ADR-061. No device acknowledgement was exercised.

## WP06-03 decision

Use an isolated, reclaiming q35 image. Borrow the same temporary
uncacheable xAPIC page as ADR-057. The sole reader is inside the live
transaction after publication, guard and alias checks, token and CPU
validation, and successful version decode. Require the BSP with IF clear.
Exclude cancellation, IOAPIC tests, software IRQ tests and terminal
publication. Never export an address, reference or device handle.

Read eight aligned 32-bit words once in ascending order at 0x100 through
0x170, stride 16. Bit b in word i describes vector 32*i+b. See Intel
SDM Volume 3A, Local APIC Register Address Map and Interrupt Acceptance.
The idle baseline requires every word to be zero. A single set bit
identifies its vector. Multiple set bits are ambiguous for this
single-interrupt experiment. No snapshot authorizes an EOI.

Keep raw words on the stack only while logging. Carry the decoded
classification through ordinary unmap, invalidation, scrubbing and
release. Reject missing or nonempty samples after cleanup. An ownership
or CPU-state failure still enters the existing retained halt path.
Check the read sequence and release evidence independently in CI.

## Next review

A future hardware test needs ownership spanning setup, asynchronous
entry and shutdown. Establish the timer's masked and pending state,
bound the wait and account for delivery races. Require evidence for the
expected in-service vector at dispatch, then verify drain before teardown.
An idle snapshot cannot establish any of those properties. Leave
timer programming, live EOI, STI, scheduling and production CR3 closed.
