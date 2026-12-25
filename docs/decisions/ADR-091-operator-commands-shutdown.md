# ADR-091 — Operator commands, shutdown/reboot in normal boot (NV-06)

Status: accepted. PR #29; exact-commit CI green
after a replay-checker fix (#448) and a
`lapic-expiry` host flake (#449); squash-merged as
`9bc3353` (all 34 profiles). WBS `ZYR.02.03` and `ZYR.03.03`. Version stays
0.0.80. Default ELF (local release build): 598,736 B, sha256
`767a2732bd43bb3540c25c2862652eb3d409d18993e15086123fce127075c426`.

## Context

NV-05 acceptance is bundled with this package: PR #28,
exact-commit CI Run #446 green (4m25s, all 34 profiles),
Governance check #21 green, squash-merged to `main` as
`72033aa`. Service supervision (static table, restart
policies/budgets/backoff, heartbeat + exit-watch health,
`svc_status`) is the accepted service layer, with the
honest bound that its phase was bounded and scripted and
the full non-terminating boot was deferred to NV-06.

Node v0 next needs the operator channel to become real:
console commands parsed from console line input, a clean
shutdown path that stops services in reverse order and
exits QEMU through a defined mechanism, a reboot path,
and a normal boot that no longer self-terminates — it
runs until the operator says `shutdown`, with the
tick-cap watchdog retained fail-closed.

## Decision

1. **ABI v0.5 appends three syscalls.** `opcmd` (10),
   `kill` (11) and `power` (12); existing numbers and
   error discipline are unchanged. All three are
   init-only (`-EPERM` otherwise): init is the operator
   shell and the supervisor, so command execution reuses
   the spawn/wait/`svc_status`/write machinery it already
   owns.
2. **`opcmd(ptr, cap)` is the ack-based prompt.** Init
   parks in the unified dispatcher until the console line
   discipline completes a line; the kernel copies the
   line into the parked buffer, parses it with the pure
   `parse_operator_command` model in `src/process.rs`
   (existing `MODEL=` step reused), records
   `[RT-OP-CMD]` and returns the command code
   (help 1, status 2, spawn 3, kill 4, reboot 5,
   shutdown 6) or `-EINVAL` for unknown/empty lines.
   Console input bytes are consumed only while init is
   parked waiting for that line (the NV-03 first-line
   recv, then each `opcmd`), never ahead of the operator
   and never sleep-based; COM1 is still polled first and
   the deterministic injected script is still labelled
   `source=injected`. Commands take no arguments in v0;
   `write`/`read` parse as unknown until NV-07 storage.
3. **Scripted operator sequence.** After the NV-05
   supervised phase, init loops on `opcmd`:
   `bogus` (unknown, `-EINVAL`, reply
   `unknown command`), `help` (command list reply),
   `status` (re-verify the three exact packed
   `svc_status` words, reply with the service states),
   `spawn` (operator-launched ELF workload image 6,
   waited/reaped at exit 42), `kill` (below), and
   `shutdown`. Replies are real bytes through the
   console service. The boot does not self-terminate:
   without the shutdown command it stays in the operator
   loop until the 1024-tick watchdog records
   `terminal=watchdog`, a checker failure.
4. **`kill(pid)` terminates a live child, exactly
   accounted.** Init-only; target pid 1 is `-EPERM`, a
   non-child/zombie/unknown pid is `-ESRCH`. A blocked
   target terminates immediately; a Ready target defers
   delivery to its next block (recv/sleep/wait) while
   init wait-blocks, so the target's syscall accounting
   is exact either way (`mode=immediate|deferred` in
   `[RT-KILL]`). The zombie status is 265 (256 + 9),
   reaped by init's `wait`; a supervised target would go
   through the supervisor termination decision. The
   script spawns the waiter image 9 (ack on channel 1,
   then blocks in recv on channel 2), probes
   `-ESRCH`/`-EPERM`, kills it and reaps 265. A target
   that never blocks delays the kill until the watchdog
   fails the boot closed; that bound is documented, not
   hidden. The unified model gains `kill_entity`
   (Ready dequeue / Blocked termination) and the
   dispatch-end identity subtracts the one
   non-running kill.
5. **`power(0|1)` records shutdown/reboot and the
   reverse-order stop.** Init-only; unknown request
   `-EINVAL`, a supervised service not yet terminal
   `-EBUSY`, a second request `-EAGAIN`. The kernel
   records `[RT-POWER]` and `[RT-POWER-STOP]` steps in
   reverse start order (oncesvc, oksvc, faultsvc already
   terminal; console service stop-next), init then
   writes the final console line, sends the console
   shutdown message, reaps the console at exit 0 and
   exits 0 (`terminal=clean`). Only after the
   controlled tick stop, final audit and final boot
   marker does finalize execute the mechanism:
   shutdown writes the QEMU isa-debug-exit port 0x501
   (QEMU exits with status 33; the harness adds the
   device and accepts that status for the normal
   profile), reboot pulses the keyboard-controller
   reset line (0x64 <- 0xFE after the input buffer
   drains, bounded). ACPI S5 was the design preference
   if FADT parsing sufficed; it does not — the FADT
   snapshot carries no PM1 control block and no DSDT
   `_S5_` package — so debug-exit is used and labelled
   as such in every record, with a halt fallback when
   the device is absent. There is no storage to flush
   yet (NV-07); the stop order is where the flush will
   slot in. The scripted CI sequence ends in
   `shutdown`, so CI terminates deterministically;
   `reboot` is implemented and host-modelled but not
   exercised by the scripted sequence, because a reset
   would restart the deterministic script (and QEMU
   runs with `-no-reboot` in CI).
6. **Records and totals are exact.** `[RT-CONSOLE-LINE]`
   7 (NV-03 line + six operator lines, sequence and
   cumulative injected bytes), `[RT-OP-CMD]` 6,
   `[RT-KILL]` 1, `[RT-POWER]` 1, `[RT-POWER-STOP]` 4;
   children 28, spawn_ok/wait_ok/reaps 28, child_exits
   23, child_kills 5, exits 33, init syscalls 107, total
   syscalls 432, `resumes + wait_blocks + ipc_blocks =
   403` (split not pinned), sleeps/wakes 12,
   sleep_requested 122, ipc_send_ok 81, ipc_recv_ok 138,
   ipc_kernel_sends 48, console_out 56 messages / 249
   bytes, console_lines 7, injected_bytes 47,
   elf_loads 2, svc_status_queries 6, op_cmds 6,
   op_unknown 1, op_kills 1, power_shutdown 1,
   power_reboot 0, 486 `[RT-` records. Every checker,
   fixture and harness pinning a changed count was
   updated (runtime checker, APIC publication checker,
   `test-qemu.sh`, both Python fixtures — the NV-03
   stale-pin lesson). Profile count stays 34; no
   `ci.yml` change. The unified context static grew to
   7,088 B and its inventory manifest entry was updated.

## Consequences

The node now boots to a supervised service set and an
operator console that stays up until commanded down:
unknown/help/status/spawn/kill/shutdown are parsed from
console lines and executed by init with exact records,
services stop in reverse order, and QEMU exits through
the defined debug-exit path with `terminal=clean`.
Still missing for Node v0: minimal persistent storage
(NV-07, including `write`/`read` note commands, boot
count across reboot and the storage flush in the stop
sequence), ACPI S5 poweroff once PM1/DSDT parsing
exists, IOAPIC console interrupts (polling retained),
and the demo gate (NV-08). ZyrOS remains experimental
and is not a usable server OS.
