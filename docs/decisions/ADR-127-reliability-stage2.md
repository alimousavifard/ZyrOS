# ADR-127: Reliability stage 2 (REL-01..04)

Status: accepted on main `52616f2` (PR #72, exact-commit CI green)

## Context

External review of 0.4.0 proposed stage 2 after the
0.4.1 stage-1 checkpoint: independent agent ACK
handling, a central service registry, memory
boundary tests, fabric test stabilization, and
toolchain/release evidence gates.

## Decision

- REL-01: agent start-ack arms are independent per
  restart operation (bounded ring of 4, keyed by
  task id + pid + tag). A late ack after confirmation
  timeout is matched to its own incarnation, consumed
  and counted dropped; it can never finalize a newer
  pending confirmation or reach init. Exit-before-
  confirm drops only that operation's arm.
- REL-02: `SERVICE_TABLE` is the single service
  registry: `ServiceDef` gains `short_name` and
  `ack_tag`. Agent, status line and inventory read
  names/tags from the table; the duplicated
  `SHORT_NAMES`/`NAMES` arrays and the agent's
  hardcoded tag match are deleted. Adding a service
  updates one entry.
- REL-03: memory-size guest proof covers the boundary
  matrix 64/128/255/256/257/512/1024/2048 MiB and
  4 GiB, with monotonic frame counts. Above 4 GiB
  remains the documented capacity fallback, not
  claimed supported.
- REL-04: fabric two-node proof uses an ephemeral
  port and waits for the listener socket (deadline-
  bounded, `/proc/net/tcp` LISTEN state; no probe
  connection, which would consume QEMU's single
  accept) instead of a fixed port and fixed sleep.
- Toolchain pin and release CI-evidence gate touch
  `.github/workflows/*`, which the automation cannot
  push; they are prepared as a manual package
  (pin `rust-toolchain.toml` channel to the current
  stable version, release workflow verifies a green
  CI run for the tagged SHA before drafting). Not
  claimed done until applied and a run passes.

## Limits

One pending agent confirmation at a time remains
(diagnosis cycles defer); ack arms are bounded, so
an ack later than four newer ack-armed restarts can
still reach init. Registry covers kernel services;
userspace init keeps its own spawn table. Memory
proof is QEMU-only. Fabric proof still binds
localhost TCP via QEMU socket netdev.
