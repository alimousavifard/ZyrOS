# ADR-060 — Exercise the spurious-vector entry ABI on q35

WP06-01 follows Run 362 on `7d6a1c884c89c2d24ea1d91f19d6d5b00b27bd1f`.

## WP05 acceptance review

The full workflow, two mask-policy tests, APIC replay and B.4 serial
records passed. For one BSP on q35, ID and GSI reconciliation preceded
24 ordered low-word writes. Each observed value was already 0x10000.
The mask remained set. Selector 0x3e was restored. Teardown verified
11 tables, zero target aliases, release of three frames and 16 free
frames. The prior local device traces on the matching source cover
write addresses. Synthetic tests cover initially unmasked inputs.

Accept ADR-048 Gate B and WP05 in this bounded test configuration.
No APIC mapping survives teardown. No permission to use a stale
pointer, enable interrupts, send EOI or switch production CR3 follows.

## WP06 decision

Use the vector partition in ADR-034. Add one software INT 0xff in
a separate telemetry image before the final stack watermark. Do not
combine it with the Buddy or APIC experiments. Require IF clear on
the sole BSP, matching live IDTR, ring zero and a vacant final slot.
Install a DPL0 interrupt gate with IST zero, verify it and restore the
vacant slot after return. No exception gate or exception entry changes.

The new entry saves 15 integer registers and a 64-bit vector above the
five hardware return words. It clears DF and aligns the stack for a
SysV Rust call. Require known full-width register sentinels, expected
return address, CS, SS, RSP and saved flags. Only a single validated
spurious entry can resume using IRETQ. The caller checks the restored
registers, stack and flags before returning to Rust with DF clear.
Unexpected entry state halts with IF clear. Keep logging, allocation,
device access and locks outside the handler.

The test image has no EOI or controller access path. A software INT
does not prove physical delivery. Keep timer interrupts and all other
vectors closed. Review bounded tick accounting and exactly-once EOI
with a test sink next. Live EOI needs a separately owned APIC mapping
and a real interrupt in service. WP06 stays open.
