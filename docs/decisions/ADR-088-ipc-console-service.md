# ADR-088 — IPC and console service in normal boot (NV-03)

Status: accepted. PR #26; CI Run #440 failed only on
the `lapic-expiry` host flake, Run #441 on a stale
`[RT-INIT-WRITE]` pin in the APIC replay checker
(fixed), Run #442 passed (5m13s, all 34 profiles),
Governance green; squash-merged as `46297a7`. WBS `ZYR.02.03` and `ZYR.03.03`. Version stays
0.0.80. Default ELF (local release build): 574,480 B, sha256
`dd1fdd8eea05046bf4e48c2e7cf92ef70851cccaf0436435824d6bbf16781363`.

## Context

NV-02 acceptance is bundled with this package: PR #25;
exact-commit CI Runs #435, #436 and #437 failed only on the
known `lapic-expiry` host flake; Run #438 passed (5m3s, all
34 profiles) and the Governance check was green;
squash-merged to `main` as `b5310da`. Spawn/wait/reap
(ABI v0.2, cap 8, zombie until reaped, exact 10-frame Buddy
claim/free per child) is the accepted production process
lifecycle.

Node v0 next needs services that can talk and an operator
channel: bounded capability-checked IPC between
init-spawned services, a console service process owning
serial output, and console input. The design
(`NODEV0-DESIGN.md`) split this into NV-03a (IPC) and
NV-03b (console); this package implements both coherently
in one change because the console is itself an IPC service
and splitting would have shipped a console with no input
path or IPC with no consumer. No ELF loader yet (NV-04),
no supervision policy (NV-05), no operator commands
(NV-06), no IOAPIC routing (COM1 polling, as designed).

## Decision

Syscall ABI v0.3 appends two numbers; existing numbers and
error discipline are unchanged (`-ENOSYS` unknown,
`-EFAULT` bad user pointer):

1. **`send(channel, ptr, len)` = 7, `recv(channel, ptr,
   cap)` = 8.** Four directed channels, each a bounded FIFO
   (depth 4) of fixed-capacity 128-byte frames carrying
   1..=128 payload bytes, exactly one receiver and any
   number of granted senders: channel 0 console-out
   (receiver: console service), channel 1 console-in line
   plus service ack (receiver: init), channel 2
   ping/producer to pong/consumer, channel 3 pong/acks
   back. Copyin/copyout use the existing bounded path
   (range + writable-user leaf walk through HHDM; the RX
   code page fails); a user VA is never dereferenced at
   CPL0. Recv cap must equal the 128-byte frame capacity.
2. **Capability is the spawn grant.** `spawn(image_id,
   grant_mask)` takes the mask in `rsi`: send grant for
   channel c is bit c, recv grant is bit 4+c; other bits
   are `-EINVAL`, and a recv grant naming a channel whose
   receiver is live is `-EBUSY`. There is no ambient
   channel authority: an ungranted send/recv is `-EPERM`.
   Init holds predefined creator grants (send console-out,
   recv console-in, send ping) and notably no grant on the
   pong channel. A terminated receiver's slot may be
   reclaimed by a later spawn; stale queued messages are
   discarded, never delivered to the new receiver.
3. **Classed errors, blocking recv.** Send is
   non-blocking: queue-full `-EAGAIN`, terminated receiver
   `-EPIPE`, unknown channel or bad length `-EINVAL`, bad
   source `-EFAULT`. Send before the receiver is spawned
   queues (bounded), which is how queue-full is proven
   before the consumer exists. Recv blocks in the unified
   dispatcher (a distinct IPC-blocked state the tick wake
   never wakes, like wait-blocked) until a send delivers:
   copyout into the parked buffer, saved `rax` set to the
   message length, wake exactly once.
4. **Console service owns serial output.** Image 3 is the
   console service. `write` becomes IPC to console: a
   granted sender's bytes (now bounded to 128) enqueue on
   channel 0 and the console service writes the real bytes
   to COM1; only the console service's own `write` is the
   serial path. Write before the console exists (or after
   it dies) is `-EPIPE`; ungranted write is `-EPERM`.
   Evidence records remain: `[RT-INIT-WRITE]` per init
   write (exactly 2 in normal boot: banner + console-line
   echo; the APIC replay checker pins 2, updated from the
   pre-NV-03 count of 1 after CI Run #441 caught the stale
   pin), `[RT-CONSOLE-OUT]` per console output message,
   and the raw bytes themselves in the serial log.
5. **Console input: COM1 polling + labelled injection.**
   The boot dispatcher polls COM1 (data-ready bit, counted
   in `console_polls`; no interrupts, IOAPIC deferred).
   Minimal line discipline (host-modelled): printable
   bytes append (128-char bound) and echo, backspace/DEL
   erases, CR/LF completes; echo and the completed line
   travel by IPC (echo to the console service, line to
   init on channel 1). CI serial injection is not feasible
   without a `ci.yml` change, so the scripted input is a
   deterministic in-kernel injected byte script
   (`statux`, backspace, `s`, CR, producing `status`),
   consumed only when no real serial byte is present and
   labelled `source=injected` in `[RT-CONSOLE-LINE]` with
   exact injected/serial byte counts; the polling code
   path is exercised every dispatch. This is a scripted
   boot proof, not an operator shell: general multiplexed
   console input and commands are NV-05/NV-06.
6. **Script and totals.** After the NV-02 script, init
   spawns the console (pid 18), writes the banner through
   it, fills channel 2 (fifth send `-EAGAIN`), spawns
   pong/consumer (image 5, pid 19) which drains the fill
   and acks, spawns ping/producer (image 4, pid 20):
   capability probes (`-EPERM`/`-EFAULT`/`-EINVAL` x3,
   recv `-EFAULT`), 16 ping-pong rounds, 32 producer
   messages in 8 acked batches of 4 (queue depth) with
   exact value sum 11440, exits 21/22 reaped, dead-peer
   send `-EPIPE`, console line `status` received and
   verified, final console write, shutdown message,
   console reaped exit 0. Totals are exact: children 19,
   spawn_ok 19, wait_ok 19, reaps 19, child_exits 18,
   child_kills 1, exits 24, init syscalls 59, total
   syscalls 274, `resumes + wait_blocks + ipc_blocks =
   253` (the split depends on scheduling and is not
   pinned), ipc_send_ok 78, ipc_recv_ok 90 (78 sends + 2
   write enqueues + 10 kernel echo/line sends),
   console_out 11 messages / 40 bytes.
7. **Records and model.** `[RT-IPC-SEND]`, `[RT-IPC-RECV]`,
   `[RT-CONSOLE-OUT]` and `[RT-CONSOLE-LINE]` join the
   `[RT-` family; the checker replays the exact
   per-channel FIFO send/recv sequences (sender, via,
   length, FNV-1a checksum) and the console output
   sequence. The IPC table and line discipline are host
   models in `src/process.rs`, reusing its existing
   standalone `MODEL=` CI step; profile count stays 34
   and there is no `ci.yml` change. The dispatcher
   dispatch bound rises 512 to 1024 for the longer script;
   the 1024-tick watchdog is unchanged.

## Consequences

Services can now exchange bounded, capability-checked
messages and the operator channel exists in scripted form:
real bytes out through a console process, a polled input
path with line discipline, and every claim replayed by the
checker. Still missing for Node v0: ELF loader (NV-04),
service supervision (NV-05), operator commands and clean
shutdown (NV-06), minimal persistent storage (NV-07), and
the demo gate (NV-08). ZyrOS remains experimental and is
not a usable server OS.
