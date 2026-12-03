# ZyrOS 0.0.31 — Address-space activation readiness

## Purpose

Evaluate whether the complete detached kernel address space from 0.0.30 can be
activated safely. This release does not activate it.

## Compiler compatibility follow-up

The IDT audit now obtains the raw pointer to `IDT.entries` once inside a
narrowly scoped `unsafe` block and reuses it for the IDTR-base comparison and
the volatile gate reads. `addr_of!` still avoids creating a Rust reference to
the mutable static. The safety invariant is explicit: IDT initialization has
completed on the current single-BSP kernel, and no concurrent IDT writer exists.
This addresses the `E0133` mutable-static access reported by the current stable
Rust compiler without changing the IDT layout, installed gates, or audit behavior.

The source correction has been checked for patch whitespace and shell-script
syntax. Rust compilation, ELF inspection, and both QEMU boot tests remain
pending verification on the exact updated commit.

## Implemented

- Read-only before/after snapshots of CR0, CR3, CR4, EFER, descriptor registers,
  CS/SS/TR/LDTR, and current stack location.
- Full current bootstrap-stack bounds and headroom validation.
- GDT audit for the active ring-0 64-bit code descriptor.
- Live IDT audit for all 32 exception gates, including selectors, attributes,
  reserved fields, IST=0, and candidate handler RX mappings.
- Candidate and rollback-root reachability through candidate HHDM.
- Allocator, HHDM, page-table workspace, descriptor, and stack dependency checks.
- Candidate CR3 proposal with current PCID retained and no-flush bit cleared.
- TLB strategy report: CR3 reload for non-global entries; INVPCID type 2
  when PCID and INVPCID are available, otherwise CR4.PGE toggle for global pages.
- Pure contract tests for Go/No-Go decisions and CR3 encoding.
- QEMU acceptance checks for the read-only rehearsal and expected NO-GO result.

## Expected readiness decision

`NO-GO`

The only expected blocker is `RollbackMechanismNotImplemented`. The old root is
kept reachable through the candidate HHDM, but no tested post-switch rollback
stub exists. This is an intentional safety boundary.

## Explicitly not performed

- No MOV CR3.
- No active page-table modification.
- No INVLPG or INVPCID.
- No CR4.PGE toggle.
- No interrupt enable or privilege transition.
- No AP startup or TLB shootdown.

## Acceptance

Rust build, ELF inspection, normal QEMU boot, and controlled-exception QEMU
tests must pass on the exact pushed commit before 0.0.31 is accepted.
