# ADR-157 — Process uid and kernel caller-uid enforcement

Candidate for USR-03 (per-process identity over the
USR-02 user/owner/mode tables). Acceptance requires
exact-commit CI; the guest proof's CI wiring rides
the pending manual workflow package.

## Decision

1. Every process descriptor (`SpawnEntry`) carries a
   uid. Init and every legacy/supervised service are
   root (uid 0), so their behavior is unchanged. A
   plain `spawn` child inherits its parent's uid
   (reparenting to init does not change it); only
   init/root may `spawn_as(image, grants, uid)` an
   unsupervised child under an enabled user's uid
   (unknown `-ENOENT`, disabled `-EACCES`, non-init
   or non-root caller `-EPERM`). The uid is immutable
   for the process lifetime except a root `setuid`
   transition, which the kernel audits
   (`[RT-UID] op=setuid pid= old= new= result=...`);
   a non-root `setuid` is `-EPERM` with the uid
   unchanged, and root dropping to another uid has
   no way back. `getuid` returns the descriptor uid.
   Identity remains operator-selected, never
   authenticated: there is no password, secret or
   login in the record, ABI or operator surface.
   Operator code 74 adds `spawn-as <user>`, which
   runs the embedded uid-probe image (14) under that
   uid and reports its exit status.
2. Store/VFS syscalls enforce the caller descriptor
   uid against owner/mode in the kernel, not only on
   the shell/`as` surface. Any process may call the
   fs/VFS/users ops; a disabled or unknown caller
   uid is denied everything (`-EACCES`). Reads
   (get/getbig/stat/list/meta) need read access,
   existing-file writes need write access, and
   create/delete/rename/mkdir/rmdir need
   write+execute on the parent directory; ancestors
   need execute. A path a non-root caller creates is
   owned by the caller (file 644, directory 755);
   an existing file keeps owner/mode. Listings hide
   children the caller may not read. Root bypasses
   mode bits, as in USR-02. The reserved
   `fabric.key` basename is root-only for every op
   (read/write/create/delete/rename/stat/list
   visibility), whatever its owner/mode says.
   Administrative ops stay init/root-only: note
   read/write, format, install-format, GPT repair,
   and user create/disable/chmod/chown.
   `STORE_USERS` check/read-as/write-as may name
   only the caller unless the caller is root, so a
   non-root process cannot borrow another identity
   through the `as` surface. Denial is `-EACCES`
   (admin gate `-EPERM`) and appends nothing; every
   mutation is still one flushed whole-record append
   with the USR-02 crash semantics.
3. The single-outstanding store append is no longer
   init-owned: the pending append carries its owner
   slot, completion/containment wake that process,
   a second concurrent writer is classed `-EAGAIN`,
   and the io owner cannot be killed mid-append
   (`-EAGAIN`). ABI v0.26 appends `getuid` (21),
   `setuid` (22) and `spawn_as` (23); no existing
   number, errno or record shape changes, and the
   demo/legacy counters are unchanged (init and
   services stay root, the probe is never spawned
   by the validation script).

## Consequences

- A spawned process now runs under a real kernel
  identity: it can read its own 600 file, is denied
  another user's 600 file and `fabric.key`, and
  cannot setuid away, all enforced below the shell.
- Still no authentication, groups, ACLs, per-process
  cwd, or uid-based IPC/channel authority; grants
  remain the channel authority. A root process that
  drops uid cannot regain it, and init doing so
  would lose the administrative surface for the
  boot (the operator surface never offers it).
- Guest proof `scripts/test_uid_guest.py` covers
  spawn-as alice/bob/root decisions, fabric.key
  denial, write ownership, setuid refusal,
  unknown/disabled targets and reboot persistence;
  it is not CI-wired yet, so STATUS stays candidate.
