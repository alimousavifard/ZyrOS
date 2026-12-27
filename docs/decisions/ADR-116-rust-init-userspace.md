# ADR-116: Rust init in userspace (USR-01)

Status: USR-01 candidate pending exact-commit CI
(34 profiles, version stays `0.2.0`). REC-01 is
accepted: merged to `main` as `46e8e1a`. This package
is based on `46e8e1a` and bundles that acceptance
record (decisions index, STATUS, CHANGELOG, ADR-115
status line).

## Context

Init (pid 1) was the last large hand-written assembly
blob: ~1,350 lines of `global_asm!` in
`src/execution/programs.rs`, squeezed into one code
page, with demo/production variants selected by a
compile-time `DEMO` constant, reply strings written
by the kernel into its data page in 128-byte slots,
and every operator/lifecycle behavior (FIX-05..08,
SVC-01, NET-01, REC-01) encoded as register-level
exact checks. hello (AD-07), oksvc (PERF-10) and
netsvc (NET-01) had already proven the Rust
userspace path: freestanding ring-3 ELF, entry ABI
v1, typed SDK, loader quota, exact accounting. Init
is the program that most needs to be maintainable
Rust, and the one whose behavior must not change.

## Decision 1: init is image 13, loaded like a child

`userspace/init` (crate `zyros-init`) is a new
workspace member with the same layout as the other
programs (text RX at `0x410000`, rodata R, data/bss
RW, W^X page-aligned PT_LOADs). The kernel build
embeds it as image 13 (`IMAGE_INIT`); at boot the
guest loads it through the same `parse_elf` quota
path as a spawned ELF — segment pages W^X per
segment, data page, guard, 16 KiB stack — and enters
it through entry ABI v1 at the ELF entry point.
Image 13 is deliberately absent from `check_spawn`:
`spawn(13)` is `-ENOENT`, so init can never spawn a
second init. An over-quota or malformed init image
fails closed at boot (`init-elf`, kernel-invariant)
instead of booting a partial init.

The compiled claim is 14 frames (4 tables + 4 stack
+ data page + 5 segment pages: text 3, rodata 1,
data/bss 1), up from the blob's 10, still inside the
24-frame per-process quota the loader enforces on
init exactly as on a child. `INIT_FRAMES` moves
10 -> 14 and every Buddy delta moves +4 (validation
104 absent / 120 present, operational 88 / 104);
`[RT-INIT-BASE]` records `frames=14 user_leaves=10
image=13 entry=... segments=3 pages=5` and
`[RT-LOAD]` `user_leaves=10 frames=14`. Checkers and
fixtures pin the new exact values; no checker was
widened. The boot load is not counted in
`elf_loads` (that counter is spawned ELF children,
still 6 in the demo); it is recorded in
`[RT-INIT-BASE]` instead. The reply-string slots the
kernel used to write into init's data page are gone:
reply texts are init's own rodata constants,
byte-exact, pinned by the cross-layer contract test.

## Decision 2: scenario is a boot-flags slot, ABI v0.15

One init ELF serves both scenarios. The kernel
publishes a flags word in init's data page at
`DATA_VA + INIT_BOOT_FLAGS_OFFSET` (+48) before
first entry; `INIT_BOOT_FLAG_DEMO` selects the
bounded validation script, clear is the operational
operator loop. This appends two constants and bumps
the ABI minor to v0.15 (crate `0.15.0`); no syscall
number, errno or argument convention changes, and
the compat gate pins the new constants. The
validation evidence slots the kernel audits after a
clean demo (+16 yield, +24 error mask, +32 spin,
+40 sleep request) are published by the Rust init
exactly as the blob published them.

## Decision 3: SDK grows the init-only wrappers

`zyros-abi`'s `sdk` feature gains typed wrappers
over the existing frozen init-only numbers: `spawn`,
`wait`, `svc_status`, `opcmd`, `kill`, `power`,
`store_write_note`, `store_read_note`, `node_line`,
`svc_control`, `net_status`, plus `init_boot_flags`.
Each is exactly one gate; negative results decode to
`Error`, so FIX-07 signed spawn handling is
structural — a refused spawn cannot be mistaken for
a pid. `yield_now`/`sleep` now return the raw result
so init's exactness checks stay typed. The only raw
gates left in init are the three deliberate probes
(bad-pointer write `-EFAULT`, unknown syscall
`-ENOSYS`, net-recv grant `-EPERM`), pinned by the
cross-layer test.

## Decision 4: behavior is the blob's, step for step

The Rust init performs the identical syscall
sequence: entry/getpid checks, validation script
(error probes, 24M compute with spin counter,
sleep/yield, versioned net_status and grant probes,
spawn/wait/cap, IPC fill/ping/pong, malformed/quota/
hello ELF proofs, fault/ok/once supervised phase
with exact status words), console bring-up and
banner, oksvc + netsvc start, then the operator
loop. Operator codes, reply texts, FIX-05 variable
node line (1..=256, written whole), FIX-06 note
`refused`/`busy`/`error`/`empty`, FIX-07
`spawn: error`/`svc: error` on signed refusals,
FIX-08 dynamic status and `net: stopped`, SVC-01
start/stop/restart for all five services with the
kill -> net -> ok shutdown order, NET-01
net/ping/udp replies with timeout/link bits, and
REC-01 `-ECHILD` wait acceptance are all preserved.
Exactness failures fault with `ud2`, the blob's
failure shape, classed as an init fault.

Because the sequence is identical, the demo pins do
not move: init syscalls 168, spawns/reaps 31,
console 39 messages / 973 bytes, `elf_loads=6`,
resumes-plus-blocks 451 absent / 528 present. The
only accounting deltas are the +4 init frames above
and the classification audit (+4 literal fail sites
for the `init-elf` boot load, minus the removed
`init-blob` sites; 726 sites, still 140 classes).
Cross-layer contract tests now parse the Rust init
semantically (errno set, svc code order and dispatch
arms, reply texts and handler selection, boot-flags
slot, image-13 non-spawnability) instead of assembly
labels, keeping the same contract assertions.

## Consequences and honest limits

- Init is maintainable Rust on the typed SDK; the
  remaining assembly blobs are the kernel-adjacent
  child/service programs (console, ping/pong, waiter,
  exit/fault children), each still to migrate.
- The +4 retained frames (16 KiB) are the honest
  cost of a compiled init; the quota gate now also
  covers init, which the blob path never checked.
- Local evidence: format all workspaces, ABI tests,
  15 MODEL host steps, Python suite, metadata/license,
  footprint + inventory (26 objects, 99.66% BSS
  coverage, unchanged), no-NIC demo clean
  (terminal=clean, buddy_delta=104), serial
  production clean (buddy_delta=88, svc stop net ->
  status/health/ping `net: stopped`, note write/read,
  spawn, clean shutdown), storage fault injection,
  isolated profile sample builds. Present-NIC demo
  remains watchdog/slirp-limited locally and was not
  used as evidence; exact-commit CI (34 profiles) is
  the gate.
- Not proven: init under memory exhaustion at boot
  (the degraded `svc: error` operator path is
  code-preserved from the blob, not guest-injected),
  and any behavior beyond the scripted demo and the
  serial operator surface exercised locally.
