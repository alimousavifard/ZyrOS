# ADR-113: Health/status contract, quota errno handling, signed spawn, dynamic status (FIX-05..08)

Status: FIX-05..08 accepted: merged to `main` as
`6eaf422` (34 profiles, version stays `0.2.0`). NET-01 is
accepted: merged to `main` as `9d523b3`. This package
is based on `9d523b3` and bundles that acceptance
record (decisions index, STATUS, CHANGELOG, ADR-112
status line).

## Context

An external review of `36098f6` (RES-01) found four
cross-layer contract bugs that SVC-01/NET-01 did not
close. (1) The health producer emits a variable-length
line (full-width numbers since FIX-04) while init
accepted only a fixed/bounded length, so a long
uptime or a stopped netsvc truncated or faulted the
`health` command after roughly 16m40s. (2) RES-01
quota refusals return `-EAGAIN` (and storage can
return `-ENOMEM`/`-EPIPE`/`-ENOENT`/`-ETIMEDOUT`),
but init's note read/write paths treated unexpected
errnos as fatal, so an expected quota refusal could
fault init. (3) FIX-03 made spawn transactional and
able to return `-ENOMEM`, but init compared the raw
result unsigned (`cmp rax,2`), reading a negative
errno as a huge PID. (4) The operator `status` reply
was a static template that disagreed with real
supervisor state after `svc stop net`, and net
requests to a stopped netsvc could fault init.

## Decision 1: one 256-byte node-line contract (FIX-05)

ABI v0.13 appends `NODE_LINE_BYTES=256`,
`NODE_OP_HEALTH=0` and `NODE_OP_STATUS=1` to
`zyros-abi` (crate `0.13.0`). `SYS_NODE` becomes
`node(rdi=ptr, rsi=cap=256, rdx=selector) -> length`,
init-only: unknown selector or wrong cap is
`-EINVAL`, a bad 256-byte span is `-EFAULT`, non-init
is `-EPERM`. The 256-byte bound is provable for
supervisor-reachable values: full u64 boot/uptime/RAM
plus restart counts bounded by the service table
(max 3) and the longest state/cause names stay under
~180 bytes; host tests pin the extremes (uptime
3,600,000 and 86,400,000 ticks with netsvc stopped,
extreme u64 fields) complete and newline-terminated.
Init accepts any positive length up to 256 and writes
the whole line. `SYS_WRITE` now accepts up to 256
bytes and the kernel chunks non-console writes into
at most 128-byte console IPC messages, each chunk
quota-charged and recorded; `[RT-INIT-WRITE]` stays
whole-line length/checksum. Caveat: if a later chunk
errors after an earlier chunk was sent, the errno is
returned and the first chunk may already be
delivered; the bounded queue and console-dead
reasoning keep this contained to a partial operator
line, never a fault.

## Decision 2: expected errnos are replies, not faults (FIX-06)

Init note write: exact stored reply only on exact
length; `-EPERM` replies `note: refused`, `-EAGAIN`
replies `note: busy`, any other negative errno
(`-ENOMEM`/`-EPIPE`/`-ENOENT`/`-ETIMEDOUT` and the
rest) replies `note: error`; a positive short count
remains a fault. Note read: `-ENOENT` replies
`note: empty`, other negatives share the same
classification, bounds stay exact 1..64. In every
expected-errno case init returns to the operator
loop and continues.

## Decision 3: spawn results are signed (FIX-07)

Operator `spawn` checks the raw result signed
(`test rax,rax; js`) before any PID use: a negative
errno replies `spawn: error` and returns to the
operator loop; only a real PID is waited for exact
exit 42. `spawn_child` returns `-ENOMEM`/`-EAGAIN`
signed to its caller and faults on other values;
`spawn_wait` signed-checks before wait. Supervised
spawn (ok/kill/net, now table-driven) on a negative
result clears the running flags, replies
`svc: error` and returns to the operator loop; at
boot this is the degraded path after console-up and
the operator can retry `svc start ...`.

## Decision 4: dynamic status and stopped-service requests (FIX-08)

`SYS_NODE` selector 1 formats the live supervisor
state: `status: fault=<state>/<restarts>/<cause>
ok=... once=... net=... kill=...\n` with restart
count and last failure cause per service, no new
record type (demo record counts stay exact). The
demo line is 112 bytes:
`status: fault=failed/2/killed ok=running/0/none
once=stopped/0/nonzero-exit net=running/0/none
kill=idle/0/none`. The console parser maps
`net status`/`ping`/`udp`/`kill net` while netsvc is
not Running to the new operator command code 29
(`net-stopped`), and init replies `net: stopped`
instead of sending to an absent service. The old
static status template slot is repurposed to
`spawn: error`; `note: busy`, `note: error` and
`net: stopped` templates are appended.

## Accounting and blob

One extra init node syscall for status: init
syscalls 167 -> 168, total syscalls 559 -> 560
present / 482 -> 483 absent, resumes-plus-blocks
527 -> 528 / 450 -> 451, console bytes 943 -> 973 /
937 -> 967 (status 82 -> 112 bytes). Error audit:
726 fail sites / 145 classes (kernel-invariant
534 / 102) for the new `node-status` site. Init blob
4,084 B demo (12 B spare in one code page) / 2,885 B
production, after factoring shared subroutines
(table-driven supervised spawn, template copy,
ack-pid, kill-exact, drops-digit clamp); loop
counters avoid `rbx`/`r13`/`r14`, which hold init
magic/pid/canary state. No `ci.yml` change; version
stays `0.2.0`.

## Verification (local, this package)

All 14 MODEL host steps standalone pass (process 59,
unified 29, runtime 20, timer_lifecycle 200, net 22,
schedpol 17, sched 10, cr3s 10, usermode 10, heap 8,
storage 8, thread 7, cr3sched 6, gate 5); ABI compat
3 tests; Python 812 OK; rustfmt check all three
workspaces. No-NIC demo boot clean
(`terminal=clean`, init_syscalls=168,
console_out_bytes=967, min_headroom=14920) with the
dynamic 112-byte status line in the guest log.
Serial production clean (ticks=3365, dispatches=729,
buddy_delta=84, zero injected bytes) including
`ping`/`status` after `svc stop net` proving
`net: stopped` and `net=stopped/1/operator-stop`,
and a 130-byte final status line chunked 128+2 by
the kernel. Footprint/inventory OK: PT_LOAD memory
2,003,647 B, 26 registered objects, tracked symbol
bytes 1,490,976, named BSS coverage 99.66%.
Not run locally: present-NIC demo (known local
tick-cap/slirp class; exact-commit CI is the gate),
full 34 isolated profiles, guest quota-boundary and
guest ENOMEM spawn injection (host tests and code
paths cover the errno classification and signed
check; not claimed as guest-proven).
