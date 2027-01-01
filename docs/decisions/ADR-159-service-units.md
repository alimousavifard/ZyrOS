# ADR-159 — Persisted service units and init supervision

Candidate for SVC-02 (service-manager units over
the USR-02 user table and the USR-04 login
session). Acceptance requires exact-commit CI; the
guest proof's CI wiring rides the pending manual
workflow package.

## Decision

1. Record v8 appends a unit table after the v7
   password table: at most 4 units, each a name
   (at most 12 bytes, sanitized like user names),
   owner uid, image byte, autostart flag, restart
   policy (never / on-failure), max restarts
   (at most 3), a dependency mask over unit
   indices, and the persisted last exit status
   (`-1` = never ran). A v8 record always carries
   the password table too, possibly empty when
   units were defined before any password was set;
   v7 keeps its at-least-one-digest form and
   decodes with zero units, as do all older
   records. Older kernels class v8 unsupported
   (FIX-02) and never overwrite it. Every mutation
   (define, set-autostart, record-exit) is one
   whole-record append flushed before returning,
   so a torn mutation falls back to the last-good
   table; other mutations preserve the unit table
   verbatim. The packed 404-byte region may refuse
   earlier than the unit cap with `-ENOSPC`.
2. ABI v0.28 appends the `STORE_UNITS` (13) store
   op, init-only (pid 1), buffer
   `[subop][arg_len][arg][payload]`: 1 define
   (payload owner uid, image, policy, max
   restarts, optional dependency name), 2 list
   (count byte plus
   `name:owner:image:policy:restarts:autostart:dep:last_exit`
   entries), 3 set-autostart, 4 record-exit. The
   kernel validates every define in the storage
   model: the owner exists and is enabled, the
   image is in the fixed spawnable set
   {once=1, fault=2, ok=8, waiter=9, hello=11},
   the dependency exists, a self-dependency or
   dependency cycle is refused by a mask walk,
   and the name is unique (`-EEXIST`). Grants are
   fixed per image in init (ok=2, fault/once=0,
   hello=1, waiter=66), never user-controlled, so
   a unit can never name an arbitrary image or
   grant mask. `[RT-UNITS]` lines log every op.
3. Shell surface (operator code 79, one code for
   every `service ...` line): `service define
   <name> <image> <never|on-failure> <restarts>
   [dep]` (owner = session user), `list`,
   `status`, `start`, `stop`, `restart`, `enable`,
   `disable`. Permission is enforced in init's
   session: root may act on any unit, any other
   session only on units it owns (including the
   whole dependency chain it starts); `list` is
   visible to all. A denied command replies
   `service: denied` and spawns/writes nothing.
   The kernel define validation above is the
   second, independent check.
4. Supervision is init-inline. Starting a unit
   starts its dependency first (the order is
   printed); a failed dependency aborts the start
   (`dep-failed`). Short-lived images
   (fault/once/hello) are waited on inline: the
   exit is persisted, and a failure exit (nonzero
   or killed) with policy on-failure restarts
   with backoff `min(2<<n, 16)` ticks, at most
   `max_restarts` times, then replies the final
   state. Long-running images (ok/waiter) record
   their pid in init's 4-slot runtime table and
   reply running; stop is kill + wait +
   record-exit (a unit that died on its own
   classes by its real wait status), restart is
   stop then start, and starting a running unit
   replies `already-running` with no double spawn.
   Units spawn via `spawn_as` under the owner uid.
   The ok image's heartbeat wire format is
   kernel-consumed for any ok-image sender (as it
   already was for the supervised oksvc), so an
   unsupervised unit cannot fill init's inbox and
   die on its fifth beat.
5. Autostart runs at operator-loop entry on
   production boots only: autostart units start
   in dependency order (a dependency starts first
   even when it is not itself autostart), printing
   `service: autostart <name>` lines. The demo
   boot is gated out entirely — even the one list
   read would move its exact store-read accounting
   — so zero units is zero behavior change there.
6. Init grew with the service surface: text
   9 -> 11 pages, rodata 2 -> 3, segment pages
   12 -> 15, frame claim 21 -> 24 (exactly the
   per-process frame quota), Buddy delta
   127/111/95 -> 130/114/98, and the ELF
   mapped-bytes quota 48 -> 60 KiB (pages and
   frame bounds unchanged).

## Limits

- Short-lived supervision blocks the shell for
  the bounded retry span (backoffs plus run
  time); there is no background supervisor task
  for units yet.
- No cgroups or per-unit resource limits beyond
  the fixed image/grants and the existing
  per-process quotas.
- Status is the persisted last exit plus init's
  runtime pid/state table: a long-running unit
  that dies on its own still shows running until
  a stop reaps it and classes its real status.
  Stopping a dependency does not stop dependents
  (no reference counting).
- A failure exit is any nonzero wait status, so
  `once` (exit 7) and `hello` (exit 43) class
  failed and restart under on-failure; that is
  the images' contract, not a health claim.
- Units are define-only: no delete or redefine;
  a cycle cannot form through the surface (a new
  unit may only depend on an existing one), and
  the kernel mask walk plus the record validator
  reject one defensively anyway.
- Permission is session-owner in init plus kernel
  define validation; the console itself remains
  trusted, as in ADR-158.
