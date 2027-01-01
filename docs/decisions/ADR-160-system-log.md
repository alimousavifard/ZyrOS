# ADR-160 — Persistent system log

Candidate for LOG-01 (bounded system-log ring over
the SVC-02 unit table). Acceptance requires
exact-commit CI; the guest proof's CI wiring rides
the pending manual workflow package.

## Decision

1. Record v9 appends a log ring after the v8 unit
   table: at most 6 entries, each a per-store
   monotonic sequence (u32), the boot counter at
   append time (u16), a level (0 info / 1 warn /
   2 error), a source (0 kernel / 1 boot / 2 login
   / 3 service / 4 perm / 5 install), and a
   message of at most 20 bytes in the sanitized
   charset `[a-z0-9._-]`. A v9 record always
   carries every earlier tail table (password and
   unit tables possibly empty) plus at least one
   log entry; v8 and older records decode with
   zero entries. Older kernels class v9
   unsupported (FIX-02) and never overwrite it.
   The record validator rejects non-increasing
   sequences, out-of-range level/source, and any
   unsanitized message byte even with a repaired
   CRC, so a torn or forged tail cannot smuggle
   console escapes or a secret into `log` output.
   Every mutation preserves the ring verbatim;
   an append past capacity drops the oldest entry
   (ring wrap). The packed 404-byte region may
   refuse an append with `-ENOSPC`; event logging
   is best-effort and never fails the operation
   being logged — a non-log mutation that cannot
   fit beside the whole ring evicts the oldest
   entries — in the limit the whole ring, falling
   back to the pre-log record form — instead of
   failing, so the log can never block the
   filesystem. (The guest proofs caught exactly
   this: shell/uid stores are packed-region-tight.
   They also caught a latent dispatch bug where
   the shell code range swallowed operator code
   74 `spawn-as`; the range now excludes it.)
2. The boot event rides the boot-counter append
   itself, so it is atomic with the increment and
   costs no extra sequence; a region too full for
   the log tail keeps the verbatim boot record
   instead of failing the boot append. Other
   events are one whole-record append each,
   flushed before returning, so a torn event
   falls back to the last-good ring.
3. ABI v0.29 appends the `STORE_LOG` (14) store
   op, init-only (pid 1), buffer
   `[subop][arg_len=0][payload]`: 1 append
   (payload level/source/message; the kernel
   sanitizes the message — case folded, every
   byte outside `[a-z0-9._-]` folded to `_`,
   truncated to 20 bytes — so no caller can
   persist a secret verbatim), 2 list (level
   filter, 255 = all; count byte plus
   `seq:boot:level:source:msg` entries, oldest
   first). `[RT-LOG]` lines log every op; the
   message is never echoed to serial beyond its
   sanitized persisted form.
4. Init emits the events: boot (kernel, in the
   boot append), login success/failure (user name
   only, never the password), service
   start/exited/failed/crash/stop, permission
   denials in the shell session (`deny_<user>`),
   and install-format / GPT-repair / format
   success. Consent refusals are deliberately
   **not** persisted: the zero-write guarantee
   for a refused consent (STO-07/STO-17) outranks
   logging the outcome, and the refusal is
   already on the serial record.
5. Shell surface (operator code 80): `log`,
   `log tail <n 1..=6>`, `log <info|warn|error>`,
   `log tail <n> <level>`. Root/operator sessions
   only; any other session is denied (and the
   denial itself is logged). Output lines are
   `log: <seq> boot=<n> <level> <source> <msg>`,
   oldest first.

## Consequences

- Once the first event lands, every later record
  is v9; downgrading to an older kernel classes
  the store unsupported/read-only instead of
  stripping the log (same rule as passwords and
  units).
- The ring is small by design (6 entries): it is
  a last-events journal for diagnosis, not an
  audit archive. Raising the cap needs a format
  decision, because the packed region is shared
  with objects, users, digests and units.
- The log command grew init text 11 -> 12 pages
  (16 segment pages, frame claim 24 -> 25, Buddy
  delta 130/114/98 -> 131/115/99); the ELF page
  quota rises 15 -> 16, the frame quota 24 -> 25,
  and the ELF file cap 64 -> 72 KiB (init file
  ~66 KiB, mapped memsz still under 60 KiB).
- Guest proof `scripts/test_log_guest.py` covers
  install/login/perm events, level filter, tail,
  ring wrap, reboot persistence with the boot
  event, a torn newest record, and password
  non-leakage; its CI wiring rides the pending
  manual workflow package, so STATUS stays
  candidate until exact-commit CI.
