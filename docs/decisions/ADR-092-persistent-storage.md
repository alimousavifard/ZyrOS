# ADR-092 — Persistent storage in normal boot (NV-07)

Status: candidate pending exact-commit CI. NV-06 is
accepted: PR #29, exact-commit CI green after a
replay-checker fix (#448) and a `lapic-expiry` host
flake (#449), squash-merged as `9bc3353`. WBS
`ZYR.02.03` and `ZYR.03.03`. Version stays `0.0.80`
until the Node v0 demo gate. Profile count stays 34;
no new profile. One `ci.yml` addition is required (a
host-model step for `src/storage.rs`, see below); the
two-boot disk proof itself needs no workflow change.

## Context

Node v0 requires small persistent state across reboot
plus a boot counter (design NV-07): NV-07a a block
layer and ramdisk, host-modelled; NV-07b a virtio-blk
driver over PCI config ports, DMA buffers from Buddy
with exact accounting, a tiny slot/append filesystem
with CRC and torn-write last-good recovery, operator
`write note` / `read note`, and a checker replay
across a scripted reboot (two QEMU runs, same disk).

## Decision

- NV-07a model `src/storage.rs` (pure, allocation-free,
  host-tested standalone): 512-byte sectors, 16 slots,
  note cap 64 printable-ASCII bytes, CRC-32 IEEE record
  (`ZYROSFS1`, version, sequence, boot count, note
  length, note, zero padding; any flipped byte, bad
  magic/version/length or nonzero padding is corrupt),
  slot scan where the highest valid sequence wins and a
  torn/corrupt newest slot falls back to last-good,
  append state that overwrites the torn successor slot
  first and wraps over the oldest record (never the
  last-good slot), a bounded request queue with exact
  submitted/completed/refused accounting, and a
  host-modelled ramdisk behind a block-device trait.
- NV-07b guest adapter (inside the unified dispatcher
  context, no new large static): PCI config mechanism
  #1 (`0xCF8`/`0xCFC`), bounded bus-0 scan including
  multifunction devices, legacy/transitional virtio-blk
  only (vendor `0x1af4`, device `0x1001`; a modern-only
  `0x1042` device is a classed absence, MMIO capability
  negotiation is not claimed). BAR0 must be an I/O BAR;
  PCI command enables I/O space, bus mastering and INTx
  disable (memory space stays off). Legacy init:
  reset, ACKNOWLEDGE|DRIVER, negotiate only
  `VIRTIO_BLK_F_FLUSH` when offered, queue 0 with a
  validated power-of-two size (8..=256), suppressed
  used-ring interrupts, queue PFN publish, capacity
  read, DRIVER_OK. Requests are polled with a bounded
  spin; descriptor chain header/data/status lives in a
  bounce frame, status preset to `0xff` and verified.
- DMA accounting exact: one order-2 Buddy allocation
  (4 frames, virtqueue) plus one bounce frame = 5
  retained DMA frames, audited before/after the claim
  (`[RT-STORE-BASE] buddy_free_before/after`). Buddy
  delta 95 -> 100 (arena 64 + stacks 16 + tables 5 +
  init 10 + DMA 5). Device-writable ranges are exactly
  those retained frames.
- Mount before first dispatch: read all 16 slots,
  scan, append a boot-counter record (sequence and
  boot count incremented, note preserved), flush, emit
  `[RT-STORE-BASE]`. ABI v0.6 appends `store` (13,
  init-only): write-note copyin/appends/flushes,
  read-note copyout of the mounted note or `-ENOENT`;
  `-EPERM`/`-EINVAL`/`-EFAULT` classes. Operator
  commands `read note` / `write note <text>` join the
  scripted sequence (`read`, `write note hello-zyros`,
  `read` before `shutdown`), so the first read after a
  reboot is the persistence proof. Power-stop flushes
  storage between the service stops and the console
  stop (console is step 5).
- Harness: `scripts/test-qemu.sh` normal profile
  creates a fresh 16 MiB disk, boots once (fresh:
  `boot_count=1`, `note: empty` -> `note: stored` ->
  `note: hello-zyros`), then boots again on the same
  disk as the audited run (`boot_count=2`,
  `note_at_boot=1`, first read returns the stored
  note). Legacy device presented with
  `disable-modern=on`, `cache=writethrough`. The
  runtime replay checker replays both logs and
  requires the boot1->boot2 sequence/boot-count/note
  relation. `scripts/run-qemu.sh` attaches a persistent
  disk image the same way.
- Totals exact: children 28, init syscalls 116, total
  syscalls 533, resumes+wait_blocks+ipc_blocks 504,
  ipc_send_ok 81, ipc_recv_ok 184, ipc_kernel_sends
  91, console_out 102 messages / 349 bytes fresh /
  355 bytes note-at-boot, console_lines 10,
  injected_bytes 90, op_cmds 9, store reads 2, writes
  1, flushes 3, requests 21, 638 `[RT-` records.
  Sequence relation `boot_count < seq <= 2*boot_count`
  tolerates a torn newest append.
- Default ELF 608,192 B, sha256
  `7d15bd8e8521bf46732eecddecdf4ad4b3a335cf648f874577d9ae1026852452`
  (local release build).

## Consequences and honest bounds

- Normal boot now requires the attached legacy
  virtio-blk disk; absence (or a modern-only device)
  is a classed retained failure (`store-absent`), not
  a degraded boot. This is a Node v0 appliance
  assumption, recorded as a deviation.
- Single-note store only: no directories, deletion,
  multiple files or general filesystem. Note reads
  return mounted state loaded at boot and updated on
  write; they do not re-read the sector.
- Polling completion; no IOAPIC/device IRQ routing
  (INTx disabled at the device). Bus 0 only. Flush
  uses virtio flush when negotiated, otherwise
  durability rests on the harness writethrough cache;
  the base record labels which (`flush=virtio` /
  `flush=writethrough`).
- A storage write/flush/mount failure is a classed
  retained kernel failure, not a recoverable syscall
  error.
- `ci.yml` needs one added host-model step for
  `src/storage.rs` (workflow files cannot be pushed
  through the GitHub App route; the prepared file and
  marker are handed to Mimo). Everything else rides
  the existing normal profile and replay checker.
- Require exact-commit CI with all 34 profiles before
  accepting NV-07. Node v0 is not complete: the demo
  gate (NV-08) remains.
