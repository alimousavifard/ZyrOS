# ADR-107: ABI freeze and SDK (AD-09)

Status: AD-09 candidate pending exact-commit CI
(34 profiles, version stays `0.2.0`). AD-08 is
accepted: merged to `main` as `c3e8767`. This
package is based on `c3e8767` and bundles that
acceptance record (decisions index, STATUS,
CHANGELOG).

## Context

The syscall contract grew append-only through
ABI v0.11 (AD-08), and `crates/zyros-abi` already
held the shared constants. But nothing froze the
contract: the crate version (0.8.0) disagreed with
the ABI version, entry-ABI facts (`DATA_VA`, the
console channels) were re-declared by hand in each
userspace program, every program hand-wrote its own
`int 0x80` gate, and no test pinned the table from a
consumer's point of view. AD-09 is the last P0
architecture-debt item: make the contract a product
surface a third program can build against.

## Decision

- **Freeze ABI v0.11.** `ABI_VERSION_MAJOR/MINOR`
  (0/11) and `ENTRY_ABI_VERSION` (1) are constants in
  `zyros-abi`; the crate version aligns to `0.11.0`.
  Compatibility rules are written in
  [docs/ABI_SDK.md](../ABI_SDK.md): append-only
  numbers/errno/arguments, argument versioning for
  extension, breaking change only under a new major
  version and a new ADR.
- **One source of truth.** `DATA_VA` and the
  well-known channels (`CHAN_CONSOLE_OUT/IN`) move
  into `zyros-abi`; userspace programs stop
  re-declaring them.
- **Typed SDK.** The `sdk` cargo feature adds
  `zyros_abi::sdk`: `exit`, `getpid`,
  `write_console`, `yield_now`, `sleep`, `send`,
  `recv`, `verify_entry`, `raw_syscall` and the
  `Error` decode of the `-errno` convention. Every
  wrapper is exactly one gate — no allocation, no
  hidden state — so syscall/resume accounting is
  identical to hand-written code. The kernel builds
  the crate without the feature and sees only the
  numeric contract; no kernel code changes.
- **Programs migrate.** `userspace/hello` and
  `userspace/oksvc` drop their private gates and run
  entirely on the SDK, preserving their exact
  syscall sequences (hello: getpid/write/exit 43;
  oksvc: getpid/send/exit 0, failure codes 94/95).
- **Compatibility gate.**
  `crates/zyros-abi/tests/abi_compat.rs` pins the
  frozen table (all 20 numbers, errno values, entry
  ABI, channels) from outside the crate, the way a
  third-party program depends on it. It runs in the
  existing `cargo test -p zyros-abi` CI step; no
  workflow change.
- **Docs.** `docs/ABI_SDK.md` documents the freeze,
  entry ABI, register convention, the full syscall
  table, grant/copy-in rules and a complete SDK
  example; `userspace/README.md` points at it.

## Consequences

A new userspace program needs only the `sdk`
feature and the documented entry check; the frozen
table test makes accidental renumbering a CI failure
instead of a broken binary. Deferred honestly:
wrappers for init-only syscalls (spawn/wait/power/
store/node/svc_*) and the net pipe — init and
netsvc are still blobs, so those wrappers land with
their migrations, not before. No `ci.yml` change;
34 profiles; version stays `0.2.0`.
