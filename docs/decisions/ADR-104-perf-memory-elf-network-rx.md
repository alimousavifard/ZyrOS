# ADR-104: Memory/ELF efficiency and batch network RX (PERF-08+09)

Status: PERF-08+09 candidate pending exact-commit CI
(34 profiles, version stays `0.2.0`). PERF-06+07 is
accepted: merged to `main` as `1266df5`. This package
is based on `1266df5` and bundles that acceptance
record (decisions index, STATUS, CHANGELOG).

## Context

Every spawn pre-zeroed every claimed child frame
(10-24 frames, 40-96 KiB), then overwrote several of
them in full: the cloned root (all 512 entries
written), the four stack pages (`STACK_FILL`), and any
ELF page fully covered by segment file bytes. The ELF
loader also rescanned segment pages quadratically
(`page_at(index)` per page, `page_count` per call).
User-memory copy-in/copy-out moved bytes one at a
time with volatile accesses through the HHDM. On the
network side, each dispatcher pass reaped TX
completions unconditionally, each RX frame cost its
own used-ring poll, ISR read, stack-buffer copy
(zero-initialising 1514 bytes per poll pass while
parked) and repost notify, and device init posted the
eight RX buffers with eight notifies.

## Decision: PERF-08 memory/ELF efficiency

- **Exact zero set at spawn** (guest,
  `execution/unified_guest/mod.rs`): frames are claimed
  without pre-zeroing; once the leaf plan is known,
  only the three lower page tables, the data page and
  partial segment/blob pages (bss tails, segment
  edges) are zeroed. The root, stack pages and
  exact-cover ELF pages are skipped because a later
  write overwrites every byte before first run -- no
  frame reaches a child with stale bytes, and the
  skip set is exact, never approximate.
- **ELF model** (`src/process.rs`): `ElfImage` caches
  the distinct page count computed once in `parse_elf`;
  `page_plan()` returns every distinct page in one
  pass for the guest leaf plan; `page_fully_file_backed`
  is the exact-cover test above. Host tests pin plan
  order against `page_at` and conservative cover
  detection (edge/bss pages never skip).
- **Chunk copies** (`user_memory.rs`): copy-in and
  copy-out copy per page-chunk with
  `copy_nonoverlapping` instead of byte-at-a-time
  volatile accesses. The leaf audit is unchanged and
  remains the access check; the HHDM names ordinary
  RAM and the receiver cannot unmap mid-copy (single
  BSP, IF clear in the dispatcher).
- **Frame-reuse measurement**: `[RT-PERF]` gains
  `spawn_frames`, `spawn_zero_bytes`,
  `spawn_zero_skipped_bytes`, `frames_freed` and
  `child_frames_max` (live child-frame high-water).
  The checker pins zero+skipped = claimed bytes,
  skipped >= 5 frames per spawn (root+stack), freed
  <= claimed (equal in validation), and the
  high-water bounds.

## Decision: PERF-09 network receive architecture

- **Batch harvest** (`drivers/virtio/net.rs`): one
  poll drains every completed RX buffer from the used
  ring (bounded by the 8-buffer pool), holding good
  frames in their DMA buffers (pool state `Filled`)
  in FIFO order. Classed drops are reposted with a
  single batched avail publish/notify
  (`publish_many` in `queue.rs`); the ISR is read once
  per non-empty drain instead of once per frame.
  Device init posts the whole RX ring with one notify.
- **Direct delivery**: the dispatcher copies a held
  frame straight from its DMA buffer into the parked
  receiver, then consumes/reposts it. A held frame
  delivers with no device poll and no intermediate
  stack buffer; the deterministic one-frame-per-park
  transition and record semantics are unchanged.
- **TX reap skip**: with no TX buffer outstanding the
  used ring cannot advance, so the per-pass reap poll
  is skipped and counted (`tx_reap_skips`).
- **`[RT-PERF]`** gains `net_rx_polls`,
  `net_rx_harvested`, `net_rx_batches`,
  `net_rx_held_max`, `net_rx_isr_reads`,
  `net_rx_notifies` and `tx_reap_skips`. The checker
  pins batches/ISR-reads <= polls, held depth <= 8,
  harvested >= delivered, and all-zero RX counters
  without a NIC.

## Local evidence (measured, QEMU 8.2.2)

Before = `1266df5` base, after = this candidate,
same host and method; count-based only, no
wall-clock claims.

| Boot | Before | After |
|---|---|---|
| Diagnostic shutdown dispatches / ticks | 29 / 16 | 29 / 18 |
| Diagnostic spawn zeroing (2 spawns, 20 frames) | 81,920 B | 40,960 B (-50%) |
| Validation spawn zeroing (32 spawns, 326 frames) | 1,335,296 B | 663,552 B (-50%) |
| Validation zero-skipped | 0 | 671,744 B (164 frames) |
| RX init notifies | 8 | 1 |

Diagnostic shutdown after: `spawn_frames=20
spawn_zero_bytes=40960 spawn_zero_skipped_bytes=40960
frames_freed=20 child_frames_max=20
net_rx_notifies=1 tx_reap_skips=14`, clean terminal.
Validation demo, no NIC: completes locally both
boots (593 dispatches / 549 ticks on the measured
boot, base 596/553 and 590/537 -- timing noise, not
claimed as a gain), `frames_freed=326` equals
`spawn_frames=326`, `child_frames_max=70`; the 164
skipped frames are 160 root+stack plus 4 exact-cover
pages of the multi-page hello ELF. Serial production
passes (556 dispatches, as base).

Production serial with slirp user-net, operator
`ping 10.0.2.2`: `replies=4/4 arp=ok drops=0`,
`net_rx_polls=6 net_rx_harvested=5 net_rx_batches=5
net_rx_held_max=1 net_rx_isr_reads=5
net_rx_notifies=6 tx_reap_skips=548`. Honestly,
slirp answers one frame at a time, so held depth
stayed 1: the batch drain is exercised (every poll
drains all completions, drops repost batched, init
is one notify) but a multi-frame burst is not
produced by this peer, and no burst-depth claim is
made. Validation demo, present NIC: still reaches
the 1024-tick watchdog locally, as on the base
(`last_phase=net-first-rx`, `net_wait_ticks=515`,
`kernel_ticks=509` vs base 514-516 / 508-510); the
cap is not widened and exact-commit CI remains the
acceptance gate for the present-NIC boot.

## Consequences

- Context growth is registered: the unified
  dispatcher context measured 8,728 -> 8,888 bytes
  (+160: frame-reuse counters, held-RX queue and RX
  counters) in `docs/resource-workspaces.json`.
- Checker fixture pins and negative mutations cover
  the new `[RT-PERF]` fields (zero accounting,
  freed==claimed in validation, harvested >=
  delivered, held depth bound). No `ci.yml` change.
- Held RX buffers stay `Filled` in the ownership
  pool until delivery; a parked receiver is still
  required for delivery, so service-death semantics
  are unchanged (buffers are never reclaimed while
  held, exactly as while device-owned).
