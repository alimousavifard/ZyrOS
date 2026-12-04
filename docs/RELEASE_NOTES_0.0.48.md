# ZyrOS 0.0.48 — bootstrap-stack watermark and canary-zone diagnostics

## Changes

- The assembly entry trampoline fills the full 64 KiB bootstrap stack with a
  known 64-bit pattern before switching from the Limine handoff stack.
- Added a volatile watermark scan that combines the lowest modified pattern word
  with the current RSP to estimate conservative high-water usage.
- Added a 256-byte bottom canary-zone canary and a 2 KiB minimum headroom policy.
- Run the stack audit before bootloader-memory reclaim and during activation
  preflight.
- Added deterministic contract coverage for watermark arithmetic, canary-zone
  corruption, and an RSP that enters the reserved canary zone.
- Require QEMU debug markers for the stack contract and runtime audit.
- Generate the uploaded ISO artifact name from the Cargo package version rather
  than a hard-coded historical version.

## Safety boundaries

- The watermark is diagnostic and conservative; it is not a precise compiler
  stack-usage proof.
- The bottom canary zone is a software canary, not a hardware-unmapped guard page.
- The active Limine page tables are not modified.
- No CR3 switch, APIC enablement, SMP, remote TLB shootdown, external interrupt
  enablement, or user-mode transition is introduced.

## Validation

Exact-commit Rust Build, ELF inspection, normal QEMU boot, exception, IST1, and
CR3 rollback tests passed in GitHub Actions #64 on commit `7183275` (maintainer-
provided result). The workflow produced `zyros-0.0.48-iso` and
`zyros-boot-diagnostics` artifacts.
