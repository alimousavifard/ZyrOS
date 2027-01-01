# ADR-158 — Password authentication and login

Candidate for USR-04 (passwords over the USR-02
user table, login in the SHL-01 shell). Acceptance
requires exact-commit CI; the guest proof's CI
wiring rides the pending manual workflow package.

## Decision

1. Record v7 appends a password table after the
   v6 user/metadata tables: per user, uid, an
   8-byte salt and a 16-byte digest. The digest is
   the first 16 bytes of iterated SHA-256
   (4096 rounds: `SHA256(salt || password)`, then
   `SHA256(digest || salt)`), implemented in the
   storage model with FIPS 180-4 test vectors; the
   kernel has no crypto dependency. Truncation and
   salt size are bounded by the 404-byte packed
   region so all 6 users can hold a password
   beside the other tables; a fuller region
   refuses `-ENOSPC` and appends nothing. Older
   kernels class v7 unsupported (FIX-02) and never
   overwrite it.
2. Plaintext is never stored or logged. The shell
   asks for the password as the next console line;
   init first arms kernel secret-line mode
   (`USER_OP_SECRET_NEXT`), so the kernel suppresses
   echo and the line checksum/length log and
   delivers the line as operator code 78. Init
   zeroes its line buffer after use and never puts
   the secret line in history. Cumulative console
   byte counters still advance.
3. `STORE_USERS` subops append: 10 passwd
   (init/root only, arg user, payload plaintext
   4..=64 printable non-space bytes; the kernel
   salts from tick/node-id/seq/uid SplitMix64
   expansion — uniqueness per set, not a CSPRNG
   claim — hashes and appends one v7 record),
   11 auth (init only; returns uid, `-EACCES`
   wrong/disabled, `-ENOENT` unknown, `-EAGAIN`
   must-set), 12 secret-next (init only). ABI
   v0.27. No syscall returns a salt or digest.
   Verification compares digests in constant time.
4. Shell: `login <user>` prompts and sets the
   session user only on success, landing in the
   home directory; `su <user>` requires the target
   password unless the session is root; `passwd
   <user>` (operator/root session, or the user
   itself) prompts new + confirm; `logout` returns
   to the operator identity. A legacy user with no
   digest classes must-set at login, never a silent
   pass. Three failed attempts lock login/su for
   the next 5 shell commands (init-local state,
   reset by exit).
5. Every mutation is the same whole-record append:
   a torn set-password record falls back to the
   last-good digest; other mutations preserve the
   password table verbatim.

## Limits

- The operator console itself is trusted: anyone
  with the console can enter the shell as operator
  and set passwords. Authentication gates session
  identity selection, not console access.
- Salt entropy is the boot tick/node/seq mix, not
  a hardware RNG; iteration count is fixed by the
  format (raising it needs a version bump).
- Process uid (USR-03) is still fixed at spawn by
  init/root; login changes the shell session user,
  not init's own uid.
