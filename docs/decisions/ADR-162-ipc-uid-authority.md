# ADR-162 — IPC uid authority

Candidate for IPC-01 (channel endpoint owner/gid/mode
over the NV-03 grant model, USR-03 process uid and
USR-05 groups). Acceptance requires exact-commit CI;
the guest proof's CI wiring rides the pending manual
workflow package.

## Decision

1. Every directed channel carries an endpoint policy
   in the kernel: owner uid, group gid and a 9-bit
   mode. A grant alone is never enough: send needs
   the write bit, recv the read bit and delegation
   the execute bit of the caller's owner/group/other
   class (owner precedence even when the owner is
   also a group member; root bypasses; unknown or
   disabled descriptor uids are denied everything).
   Membership is resolved by the kernel from the
   persistent group table (primary plus additional);
   no identity is ever taken from an argument or a
   payload. Grant refusal stays `-EPERM`, mode
   refusal is `-EACCES`.
2. Fixed system endpoints: console-out root/root
   `0o622` (any enabled uid may write, only the
   owner reads), console-in root/root `0o622`
   (grant-holding services of any uid ack init,
   only init reads operator lines), channel 3
   root/root `0o660`. Channel 2 has no
   preset owner: its first receiver claim establishes
   owner = claimant uid, gid = claimant primary gid,
   mode `0o770`; later claims never move the owner,
   so claiming a receiver cannot take over an
   endpoint. Policy is runtime state, not persisted:
   after reboot channel 2 is re-established by its
   first claim from the persisted users/groups.
3. Message sender uid/gid are kernel-stamped from the
   descriptor uid and primary gid (`[RT-IPC-SEND]`
   `uid=/gid=`, `[RT-IPC-RECV]` `suid=/sgid=`
   appended, prefix format unchanged); a payload
   claiming another identity is inert.
4. ABI v0.31 appends `ipc_policy` (24):
   `ipc_policy(op, channel, arg)`. Op 0 set (arg
   packs owner uid | gid<<16 | mode<<32; owner or
   root only, new owner must be enabled, gid must
   exist, mode at most `0o777`), op 1 get (same
   packed word; grant holder, owner or root), op 2
   delegate (arg packs target pid | kind<<32, kind
   0 send copy / 1 recv transfer; caller must hold
   the grant and the execute bit, the target class
   must hold the matching write/read bit, recv
   transfer moves the receiver slot and revokes the
   caller's grant), op 3 audit-drain (init/root
   only). SDK wrapper `sdk::ipc_policy`.
5. Every mode denial is recorded in a bounded
   4-entry kernel audit ring (uid, channel, op) and
   as a `[RT-IPC-DENY]` serial record. Init drains
   the ring after `spawn-as` and persists each denial
   through `STORE_LOG` as a warn/perm `ipc_deny_<uid>`
   event, so denials survive reboot in the system
   log. The ring keeps the newest four.
6. The uid probe (image 14) now also probes channel
   2 (send with a `uid=0` payload claim, recv,
   delegate send to init, set-policy to the current
   word) and prints an `ipcprobe` line; init spawns
   it with console-out plus channel-2 send/recv
   grants (69). Kernel-consumed service heartbeats
   and agent acks on console-in stay image-checked
   kernel signals, not queued IPC, so a non-root
   service unit's heartbeat is not a policy bypass
   into init's inbox.

## Consequences

- A non-root process handed a channel-3 grant at
  spawn can hold it but cannot use it until policy
  allows its class; console-in send stays open to
  grant holders (service acks) while recv is
  owner-only. Spawn-time
  grant assignment by init is creation, use and
  onward delegation are policy-checked.
- Blocked recv delivery completes the recv that was
  authorized at entry; a policy change does not
  retroactively cancel a parked receiver, and
  queued messages keep the sender stamp from send
  time.
- Init geometry is unchanged (18 segment pages,
  frame claim 27); demo IPC counters are unchanged
  (demo processes are root).
- Guest proof `scripts/test_ipc_guest.py` covers
  owner/group/other allow/deny, delegation
  permitted and refused, set-policy owner-only,
  audit denial persisted to the system log, and
  reboot re-establishment from persisted groups;
  its CI wiring rides the pending manual workflow
  package, so STATUS stays candidate until
  exact-commit CI.
