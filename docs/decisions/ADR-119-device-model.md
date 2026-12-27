# ADR-119: Device model and native inventory (D-01)

Status: D-01 accepted, merged to `main` as `ee9d121`
with exact-commit CI green (34 profiles); kernel
package version `0.3.0` from the 0.3.0 release
checkpoint. FS-01 is
accepted: merged to `main` as `c8884ab`. This package
is based on `c8884ab` and bundles that acceptance
record (decisions index, STATUS, CHANGELOG, ADR-118
status line).

## Context

ZyrOS's goal is an agent-native platform, not only a
kernel: a Fabric that manages devices and nodes needs
one shared vocabulary for what a node is, what devices
it has, how healthy they are, what they can do, what
policy allows, what work runs, and what evidence a run
produced. Until now those facts existed only as
scattered kernel records (`[RT-HEALTH]`, supervisor
status, mount state, link state). D-01 introduces the
model and proves it against the one node that exists:
the native QEMU node, inventoried from live state.

## Decision 1: one allocation-free model crate

`crates/zyros-device-model` (`no_std`, no dependencies,
workspace member, kernel dependency) defines:

- `Identity` (node id, boot count, `NodeKind::Native` /
  `Managed`; id 0 is the FIX-02 recovery identity and
  is reported, never hidden or re-minted) — identity
  is not authority.
- `Node`, `Device` (kind, name, health, a provable
  detail quantity, capabilities), `Health` /
  `HealthState` (healthy/degraded/failed/absent/
  stopped/unknown; absent is probed-and-not-there,
  never silently healthy).
- `Capability` / `CapabilitySet` (observe, console,
  storage-read/write, network, spawn, service-control,
  power): what a node *can* do, before policy decides
  what it *may* do.
- `Inventory`: bounded (12 devices, 8 workloads),
  validated (unique ids/names, count/slot agreement,
  name shape), with worst-of health rollup (idle/stopped
  optional workloads do not degrade the node) and a
  capability union.
- `Workload` (state, generation = start count matching
  RES-01 service+generation accounting, restarts).
- `Policy`, `Task`, `ExecutionResult`, `AuditEvent`
  (Decision 3, design only).

Model version 0.1, append-only within a major version.

## Decision 2: native inventory from actual state

`native_inventory(&NativeFacts)` builds the inventory;
the kernel supplies every fact from the running system
at the call: identity/boot from the store record, RAM
frames, virtio-blk presence plus FIX-02 mount health
(fresh/healthy -> healthy, degraded/read-only ->
degraded, corrupt/unsupported -> failed; writable only
on writable mounts, so storage-write capability tracks
the mount), COM1 console, LAPIC timer, single BSP,
virtio-net presence/link (absent -> absent device with
no network capability; link down -> degraded), and the
five supervised services with live state, generation
and restarts. Device ids/names are stable
(cpu/ram/blk/com1/lapic/net), so two boots inventory
identically apart from health/detail.

Operator surface: `device` (operator code 34, appended
after FS-01 codes 30..=33) in Rust init, served by ABI
v0.17 selector `NODE_OP_DEVICE` (2) on the existing
init-only `node` syscall, formatted by the model crate
into the FIX-05 256-byte frame, e.g.
`device: id=<hex> native boot=1 health=healthy
dev=cpu:healthy/1,ram:healthy/65536,blk:healthy/1,
com1:healthy/1,lapic:healthy/1,net:absent/0
svc=fault:idle/0,ok:running/1,...`. Full-width
identity/boot/RAM values fit untruncated (host-pinned);
a foreign inventory that would overflow is cut at a
field boundary with a `+` marker, never mid-field.
Help gains `device` (+7 bytes), moving the derived
console pins 970 -> 977 and 973 -> 983 exactly. No new
record type: like `status`, the console line is the
operator evidence and demo record counts stay exact.

ABI v0.17 is append-only: no syscall number, errno or
argument convention changes.

## Decision 3: policy/task/audit are design only

`Policy` (epoch, nonce, content hash, ordered
allow/deny rules, fail-closed no-rule), the pure
`evaluate_policy`, `Task`, `ExecutionResult`,
`EvidenceManifest` and the bounded `AuditLog` ring are
defined and host-tested, but **no kernel gate enforces
policy yet and no task executes through the model**.
Three design inputs are recorded for the Fabric/policy
layer:

- a policy staleness guard: monotonic epoch plus nonce
  checked before rules, so a delayed policy update
  cannot silently widen bounds;
- denial provenance: every denial carries the exact
  policy epoch and hash that rejected it, recorded at
  the deciding gate before any mutation;
- a per-run evidence manifest: run id, policy
  epoch/hash and accepted/rejected/dropped/error
  counts tied to a content hash.

Attribution: these three ideas were flagged during
design review of a technical briefing shared privately
by Joshua Kleinsasser (Sovereign Intelligence
Protocol), whom Mimo is in contact with. They are
recorded here as design inputs only; no SIP code, text
or specific mechanism is used, and Joshua is to be
credited and asked before anything specific from SIP
is adopted when Fabric/policy work begins.

## Honest limits

- One native node in QEMU; no managed/Linux agent, no
  Fabric transport, no wire format, no policy
  enforcement, no task execution. `NodeKind::Managed`
  exists so the future agent shares this model.
- Inventory is sampled on demand, not maintained as a
  live registry; health is the state at the call.
- Capabilities are descriptive claims backed by the
  devices/services present, not a permission system.
- The model crate's host tests run via `dev-check.sh
  host` / DEVELOPMENT commands; adding them to CI needs
  Mimo's manual `ci.yml` package (the GitHub App cannot
  push workflow files). The kernel build compiles the
  crate in every CI profile regardless.

## Evidence

Recorded in `docs/STATUS.md` with the exact local runs;
exact-commit CI (34 profiles) is the acceptance gate.
