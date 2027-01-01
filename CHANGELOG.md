# Changelog

All notable changes to ZyrOS are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and releases use
[Semantic Versioning](https://semver.org/) as defined in
[docs/RELEASE_POLICY.md](docs/RELEASE_POLICY.md). A milestone is recorded as
accepted only after exact-commit CI passes; see
[docs/STATUS.md](docs/STATUS.md) for the full evidence record and
[docs/decisions/](docs/decisions/README.md) for architecture decisions.

## [Unreleased]

### Added

- IPC uid authority (IPC-01, ADR-162): channel
  endpoints carry owner uid/gid/mode in the kernel
  (send = write, recv = read, delegation = execute,
  owner/group/other precedence over the grant
  model; console-out/in 622, channel 3 660,
  channel 2 established by first receiver
  claim at 770), kernel-stamped sender uid/gid,
  ABI v0.31 `ipc_policy` (set/get/delegate/
  audit-drain), denials audited to the persistent
  log as `ipc_deny_<uid>`. Guest proof
  `scripts/test_ipc_guest.py` passes locally;
  STATUS candidate until exact-commit CI and the
  manual workflow package.

- Groups and group permissions (USR-05, ADR-161):
  record v10 group table (at most 8 groups,
  member/primary masks, synthesized personal
  groups on legacy records, materialized by
  explicit group ops/`chgrp`), owner/group/other
  mode-bit enforcement in kernel and shell,
  default primary gid on create, ABI v0.30
  `STORE_USERS` subops 13-20, operator
  `group ...`/`fs chgrp` and shell
  `groups`/`chmod`/`chgrp` (codes 81-85), stat
  reports `uid= gid= mode=`. Init frame claim
  25 -> 27. Guest proof
  `scripts/test_groups_guest.py` passes locally;
  STATUS candidate until exact-commit CI and
  the manual workflow package.

- Persistent system log (LOG-01, ADR-160):
  record v9 log ring (at most 6 entries, seq,
  boot counter, level, source, sanitized
  message), ABI v0.29 `STORE_LOG`, shell `log`
  (operator code 80, root/operator only), boot
  event in the boot append, init events for
  login, service lifecycle, permission denials
  and install/repair/format success (consent
  refusals stay zero-write). Guest proof
  `scripts/test_log_guest.py` passes locally;
  STATUS candidate until exact-commit CI and
  the manual workflow package.

- Persisted service units (SVC-02, ADR-159):
  record v8 unit table (at most 4 units, owner
  uid, fixed spawnable image set, restart policy
  with bounded restarts, dependency mask,
  autostart, persisted last exit), ABI v0.28
  `STORE_UNITS`, shell `service` commands
  (operator code 79, session-owner permission,
  root any), init-inline supervision with
  dependency order and production-boot autostart.
  Init frame claim 21 -> 24. Guest proof
  `scripts/test_service_units_guest.py` passes
  locally; STATUS candidate until exact-commit
  CI and the manual workflow package.

- Password authentication and login (USR-04,
  ADR-158): salted iterated SHA-256 digests in
  record v7, shell login/logout/passwd, su needs
  the target password unless root, must-set for
  legacy users, 3-failure lockout, kernel
  secret-line mode (no echo/checksum/history).
  ABI v0.27, operator codes 75-78. Guest proof
  `scripts/test_login_guest.py` passes locally;
  STATUS candidate until exact-commit CI and the
  manual workflow package.

- Process uid (USR-03, ADR-157): every process
  descriptor carries a uid (init/services root,
  children inherit, init/root-only `spawn-as
  <user>`, audited root `setuid`, non-root refused);
  store/VFS syscalls enforce the caller uid against
  owner/mode in the kernel, `fabric.key` root-only,
  administrative ops init/root-only (identity
  operator-selected, no authentication). ABI v0.26
  (`getuid`/`setuid`/`spawn_as`), operator code 74,
  uid-probe image 14. Guest proof
  `scripts/test_uid_guest.py` passes locally;
  STATUS candidate until exact-commit CI and the
  manual workflow package.

- Interactive shell (SHL-01, ADR-156): operator
  shell session in init over the VFS-01 tree with
  prompt (user/cwd), pwd/cd/ls/cat/echo>file/mkdir/
  rmdir/rm/mv/stat/whoami/su/history/help/exit,
  relative paths and USR-02 mode enforcement for
  the operator-selected session user (no
  authentication; root bypasses). Operator codes
  59-73; init frame claim 18 -> 21 and ELF
  mapped-bytes quota 40 -> 48 KiB. Guest proof
  `scripts/test_shell_guest.py` passes locally;
  STATUS candidate until exact-commit CI and the
  manual workflow package.

### Fixed

- Storage guest proofs verified end-to-end (STO-20,
  ADR-153): shutdown accounting gained partitioned and
  AHCI/NVMe session store shapes (failure detail is now
  a per-clause mask), AHCI/NVMe BAR MMIO is mapped into
  retained page-table frames (HHDM covers RAM only),
  NVMe queues are page-aligned, format-boot records
  carry `boot_count=1` so they survive reboot, and the
  shutdown invariant accepts session stores. All
  STO-02..STO-19 proofs plus PCI/panel/UEFI/keyboard
  pass locally; CI wiring is prepared as an
  owner-applied patch (`docs/CI_WORKFLOW_BUNDLE.diff`)
  and STATUS records remain candidate until it lands.
  Clippy baseline regenerated 286 -> 295 for the
  STO-11..19 dead_code surface.

- Bootstrap-stack headroom at the unified dispatcher
  checkpoint (STO-07): the owner CI log showed calibration
  samples passing and 32104 bytes headroom vs the 32 KiB
  gate. The install-plan builder and journal sector moved
  to a registered static install workspace; threshold
  unchanged, calibration icount narrowing reverted.

- LAPIC calibration robustness (ADR-069 amendment): the
  isolated calibration profile failed three consecutive
  hosted CI runs at the STO-07 head while the normal-boot
  probe passed. Capture now discards a 16 ms warmup window
  after the load and measures two 16 ms gaps instead of
  4 ms, at the unchanged 3% rate-interval and 5% bracket
  requirements; host checkers pin the new minimum gap and
  poll bound. No retry and no wider bound.

### Added

- Users and owner/mode candidate (USR-02, ADR-155):
  v6 user/metadata tables over the named-object
  store, built-in root/operator plus bounded
  create/list/disable with provisioned homes,
  chmod/chown, mode-bit enforcement on the operator
  `as <user> read|write` surface (operator-selected
  identity, no passwords), ABI v0.25 `STORE_USERS`.
  Candidate until exact-commit CI.

- Directories and paths candidate (VFS-01, ADR-154):
  v5 directory table over the named-object store,
  bounded absolute paths, mkdir/rmdir/list/stat/
  rename, small+big files in directories, legacy
  flat objects in the root, ABI v0.24 `STORE_FS_VFS`.
  Candidate until exact-commit CI.

- Multi-sector named objects candidate (STO-19,
  ADR-152): one big object up to 3840 bytes over 8
  chunk sectors, v4 descriptor, chunks flushed before
  the header record, CRC-validated get, ABI v0.23.
  Candidate until exact-commit CI.

- Store capacity scaling candidate (STO-18, ADR-151):
  journal-recorded slot capacity up to 1024 derived
  from the data partition, format erases all recorded
  slots, legacy 16-slot headers mount exact and are
  never widened. Candidate until exact-commit CI.

- Primary GPT repair candidate (STO-17, ADR-150):
  consent-gated repair of the primary GPT from a
  validated backup on virtio/AHCI/NVMe, entries first
  and header last with flush/readback, ABI v0.22
  `STORE_GPT_REPAIR`; format consent allowed in the
  same boot after repair. Candidate until exact-commit
  CI.

- NVMe consent-gated install format candidate
  (STO-16, ADR-149): window-checked Write + Flush in
  the NVMe session; exact consent runs the journal
  format, provisions identity and mounts the store,
  later boots reuse it with bounded note/object
  writes. Candidate until exact-commit CI.

- AHCI consent-gated install format candidate
  (STO-15, ADR-148): window-checked WRITE DMA EXT +
  FLUSH in the AHCI session; exact consent runs the
  journal format, provisions identity and mounts the
  store, later boots reuse it with bounded note/object
  writes. Candidate until exact-commit CI.

- NVMe discovery candidate (STO-14, ADR-147):
  GPT/ESP/bootloader/install-plan discovery over bounded
  read-only NVMe sector reads with `source=nvme` records;
  the disk is never mounted or written and consent
  format refuses `class=nvme-readonly`. Candidate until
  exact-commit CI.

- NVMe read-only data path candidate (STO-13, ADR-146):
  bounded controller discovery, admin/I/O queue
  bring-up, Identify Controller/Namespace and sector
  0/1 Read classification with classified failures and
  no write path; the NVMe disk is observed, not
  mounted. Candidate until exact-commit CI.

- AHCI discovery candidate (STO-12, ADR-145):
  GPT/ESP/bootloader/install-plan discovery over bounded
  read-only AHCI sector reads with `source=ahci` records;
  the disk is never mounted or written and consent
  format refuses `class=ahci-readonly`. Candidate until
  exact-commit CI.

- AHCI read-only data path candidate (STO-11, ADR-144):
  bounded controller/port discovery, IDENTIFY DEVICE and
  sector 0/1 READ DMA EXT classification with classified
  failures and no write path; the AHCI disk is observed,
  not mounted. Candidate until exact-commit CI.

- Backup GPT recovery candidate (STO-10, ADR-143):
  read-only discovery through the backup GPT when the
  primary does not validate, cross-checked against the
  readable primary fields; an existing formatted store
  may mount, but consent format is refused on a recovered
  layout. Candidate until exact-commit CI.

- Store identity provisioning candidate (STO-09, ADR-142):
  first boot on the formatted data store provisions the
  install-plan identity as the store identity; reuse is
  idempotent and mismatch/duplicate identities fail closed
  read-only. Candidate until exact-commit CI.

- Data-partition store mount candidate (STO-08, ADR-141):
  a formatted, identity-matching data partition mounts the
  named-object store after the journal headers with checked
  slot-to-LBA bounds; the consent format erases the store
  slots inside the journal sequence and mounts fresh in the
  same boot. Candidate until exact-commit CI.

- Consent-gated journaled install format candidate
  (STO-07, ADR-140): boot-time read-only journal
  classification (none/intent/formatted/corrupt) and the
  exact `install INSTALL ZYROS <suffix>` operator command
  (ABI v0.21 `STORE_INSTALL_FORMAT`) writing only the two
  header sectors inside a ready plan's data partition
  (intent/flush/committed/readback journal, power-loss
  states, zero-write refusals). Candidate until
  exact-commit CI.

- Streamed install-plan inputs candidate (STO-06,
  ADR-139): plan builder fed every validated GPT entry
  during the mount scan (up to 128, bounded state, no
  stored records), reserved MSR/BIOS-boot partition class
  that neither blocks nor targets, identity v2, and
  first-ESP tracking beyond the four-partition report.
  Still dry-run only with writes refused. Candidate until
  exact-commit CI.

- Target identity and dry-run install plan candidate
  (STO-05, ADR-138): FNV-1a identity over GPT disk GUID,
  partition tuples and verified bootloader facts, classed
  blockers, enumerated future steps and a host-tested
  consent model with no execution path, inside the
  partitioned mount with writes still refused and media
  byte-identical. Candidate until exact-commit CI.

- ESP bootloader verification candidate (STO-04, ADR-137):
  read-only fixed-path `EFI/BOOT/BOOTX64.EFI` lookup on
  the ESP inspected by STO-03, bounded exact-chain
  streaming with an FNV-1a digest and PE32+ EFI
  application header validation, inside the partitioned
  mount with writes still refused and media
  byte-identical. Candidate until exact-commit CI.

- ESP/FAT inspection candidate (STO-03, ADR-136):
  read-only FAT32 BPB validation and bounded root
  listing on the ESP discovered by STO-02, inside the
  partitioned mount with writes still refused and media
  byte-identical. Candidate until exact-commit CI.

- GPT partition discovery candidate (STO-02, ADR-135):
  read-only primary-GPT validation during store mount
  (protective MBR, header/entry CRC32, bounded entry
  array, range/overlap checks) with a bounded boot
  record; protective-MBR disks mount `partitioned` and
  refuse the raw store, valid GPT or not, leaving media
  byte-identical. Candidate until exact-commit CI.

- QUAL-01 kernel Clippy quality (ADR-133): kernel
  Clippy diagnostics 436 -> 286 (one hard
  reversed-empty-range error fixed; mechanical
  warning classes fixed in kernel and memory-core),
  plain build warnings 285 -> 252 (all dead_code from
  host-model/feature-profile code), and a warning
  ratchet gate (`scripts/check_kernel_clippy.py`,
  baseline in `docs/kernel-clippy-baseline.json`)
  whose CI step ships as a manual workflow package.
  No behavior or ABI change.

- UEFI disk boot candidate (ADR-134): verified file-only
  GPT/ESP image builder (no-clobber publish, per-file
  readback), direct ACPI RSDP handoff, 256 zone plans and
  bounded masked firmware-timer takeover, with OVMF guest
  proof at 256/512 MiB. Candidate until the UEFI gate runs
  in exact-commit CI.

- PCI controller inventory candidate: bounded bus-zero
  AHCI/NVMe/xHCI enumeration before virtio setup (counts and
  first device per class, no BAR/DMA/config writes), with
  q35 guest proof. Candidate until the focused proof runs
  in exact-commit CI.

- Early boot panel candidate: validated, fail-closed
  480x144 framebuffer diagnostic showing memory-map and
  ACPI status during Limine handoff, with screendump pixel
  and no-VGA guest proofs. Candidate until the proof runs
  in exact-commit CI.

- Local PS/2 keyboard candidate: opt-in q35 operator input
  (`ZYROS_SCENARIO=keyboard`) with bounded read-only port
  polling, fail-closed line editing and provenance counters;
  serial stays the default. Candidate until the keyboard
  guest proof runs in exact-commit CI.

- SEC-01 Fabric/network security (ADR-132):
  Fabric wire v2 (recipient+session in the signed
  header), challenge-response session
  establishment fixing reflection, replay after
  receiver restart and rebooted-sender lockout;
  operator `fabric key <64 hex>` provisioning with
  no compiled-in key (`fabric` refuses without
  one); netsvc DRBG (RDRAND/TSC) randomizing TCP
  ISNs, DNS id/source port and DHCP xid. No ABI
  change, still authentication only.

- INT-01 Intelligence Core foundation (ADR-131, accepted `0d513e3`):
  deterministic goal planner over the agent
  diagnosis, six-tool registry (single
  side-effecting, confirmation-requiring
  `restart-service`), structural plan validation,
  atomic policy preflight, bounded 32-event
  episodic memory with failed-remedy escalation
  (`remedy-failed`) instead of repeating an
  ineffective restart, operator `agent` line
  `plan=/mem=/tools=` visibility. No ABI change,
  no new agent authority, no language model yet.

- NET-03 DHCP + DNS (ADR-130, accepted `dec5443`): operator `dhcp`
  DORA exchange applying the lease (address/mask/
  gateway/DNS) to the netsvc configuration with
  mask-based next-hop selection, and `dns <name>`
  bounded A-record resolution through the
  configured server; classed ok/timeout/refused/
  absent results, kernel DHCP/DNS codecs and
  classed drops, guest proof with the host peer
  as DHCP+DNS server. ELF memory quota raised
  32 -> 40 KiB for the grown netsvc image.
  No ABI change.
- NET-02 bounded TCP (ADR-129, accepted
  `b496d6f`): operator `tcp`
  echo listen window (port 7779, at most 1024
  bytes) and `tcp <ipv4>:<port>` client exchange
  with verified 32-byte echo, in ring-3 netsvc;
  MSS 512, window 1024, in-order only, tracked
  segment retransmit, 3072-tick overall deadline,
  classed ok/timeout/reset/absent results. Kernel
  net model gains the TCP segment codec and
  classed drops; guest proof with forced SYN-ACK
  retransmit. No ABI change.

### Changed

- Reliability stage 3 refactors (ADR-128,
  REF-01..06), behavior-preserving: boot phases
  split to `orchestrator/phases.rs`; schedpol and
  unified geometry/snapshot splits via `#[path]`
  re-export; central storage `next_record()`
  builder for boot/note/fs appends; behavioral
  state-transition test; ABI version table in
  `docs/ABI_SDK.md`.

### Fixed

- Reliability stage 2 (ADR-127, REL-01..04):
  independent per-operation agent ack arms (late ack
  matched to its own incarnation, never finalizes a
  newer task); central service registry
  (`short_name`/`ack_tag` in `SERVICE_TABLE`, duplicate
  name/tag tables deleted); memory boundary guest
  matrix 64 MiB..4 GiB; fabric two-node proof on an
  ephemeral port with readiness wait instead of fixed
  port/sleep. Toolchain pin + release CI-evidence
  gate prepared as manual workflow package.

## [0.4.1] — Reliability and correctness

Release: <https://github.com/alimousavifard/ZyrOS/releases/tag/v0.4.1>

### Fixed

- FIX-MEM-01 + FIX-STO-01 reliability stage 1 rest
  (ADR-126): memory-core zone-planner tests bind
  the regions array before `SliceMap` (23 sites;
  Rust 1.85.1 rejected the temporary-borrow form
  with E0716); storage sequence/boot counters are
  checked on every append path — exhaustion at
  `u64::MAX` refuses classed (boot append skipped
  degraded, note refused, fs `-ENOSPC`
  `class=exhausted`) instead of wrapping to the
  invalid 0; `zyros-abi` package version and
  description synced to ABI v0.20 (`0.20.0`).
  FIX-CI-01 wires device-model tests + agent/
  fabric/memory/fs/quota/storage-recovery guest
  proofs into CI (`72735e0`, exact-commit CI
  green).

- FIX-AGT-01..04 agent reliability (ADR-125): a
  policy-denied restart candidate no longer blocks
  agent recovery of other failed services (skipped
  denials are audited once per diagnosis key); the
  diagnosis dedup key covers cause, health,
  generation and deciding policy; a restart is
  `Completed` only after the spawned service's start
  ack or first heartbeat inside a bounded window
  (spawn alone is `AwaitingConfirmation`, timeout or
  exit fails closed); evidence manifests seal the
  real operation fields and counters instead of a
  constant outcome string.

### Added

- STO-01 disk recovery (ADR-124): operator `format`
  prompts, exact `format confirm` erases and
  reinitialises a recovery mount only
  (corrupt/unsupported-version/read-only; healthy
  disks refuse, identity is never reset), ABI v0.20
  `STORE_FORMAT`; booting without a disk is now a
  degraded boot (`mount=absent`, classed refusals,
  console/services keep running) instead of a halt.
  Guest proof `scripts/test_storage_recovery_guest.py`.

## [0.4.0] — First agent, first Fabric link, memory ceiling fixed

Release: <https://github.com/alimousavifard/ZyrOS/releases/tag/v0.4.0>

### Added

- MEM-01 RAM sizes above 256 MiB (ADR-123,
  accepted on main `77d8524`): Buddy metadata and
  coupled per-image-page capacities sized for
  64 MiB to 4 GiB, fixing the `[RT-SKIP]
  class=buddy-capacity` boot failure above 256 MiB
  found by external review; above 4 GiB the explicit
  capacity fallback remains. Local proof
  `scripts/test_memory_sizes.py` clean at
  64M/256M/512M/4G.

- FAB-02 fabric on the native node (ADR-122,
  accepted on main `49b98cb`): operator `fabric`
  (code 36) opens one bounded netsvc listen window
  on UDP 7778; broadcast Hello, policy-gated remote
  observe, kernel-built inventory summary via ABI
  v0.19 `NODE_OP_FABRIC`; build-time public test key
  and trust-on-first-use peer learning (enrollment
  deferred). Guest proof
  `scripts/test_fabric_guest.py` and two-QEMU-node
  proof `scripts/test_fabric_two_node.py`.

- FAB-01 authenticated two-node fabric link
  (ADR-121, accepted on main `6eeaa58`):
  HMAC-SHA-256-authenticated, nonce-replay-guarded
  UDP frames in `zyros-device-model::fabric`,
  fixed inventory-summary exchange, remote
  `Observe` only through the policy gate, all other
  remote capabilities denied with provenance.
  Two-node host proof over real UDP sockets
  (`tests/fabric_udp.rs`). Authentication only:
  no encryption, key exchange, discovery, or
  kernel/netsvc fabric transport yet (FAB-02).

- AGT-01 first real agent (ADR-120, accepted on
  main `238f04c`): operational agent cycle every 128
  ticks observes the device-model inventory plus
  supervisor health/status, diagnoses a stopped or
  degraded service, and restarts it only inside policy
  (operator intent, 2 restarts/service/boot, 512-tick
  cooldown, dependency and `evaluate_policy` gates);
  every diagnosis/denial/restart/completion is
  `[RT-AGENT]`-recorded and audited with denial
  provenance and an evidence manifest. Operator
  `agent` (code 35) via ABI v0.18 `NODE_OP_AGENT`;
  help gains `agent` (console pins 977 -> 983,
  983 -> 989). Guest proof
  `scripts/test_agent_guest.py`. No planner/model/
  Fabric; the only action is a supervised restart.

## [0.3.0] — Stabilization and device model

Release: <https://github.com/alimousavifard/ZyrOS/releases/tag/v0.3.0>

### Added

- D-01 device model and native inventory
  (ADR-119, accepted `ee9d121`): allocation-free `no_std`
  `zyros-device-model` crate (Node/Device/Identity/
  Inventory/Health/Capability/Policy/Workload/Task/
  ExecutionResult/AuditEvent, model v0.1); kernel
  builds the native inventory from actual live
  devices/services (identity/boot, RAM, blk mount
  health, COM1, LAPIC, net presence/link, supervised
  service state/generation) and serves operator
  `device` via ABI v0.17 `NODE_OP_DEVICE` selector
  in the 256-byte node-line frame; help gains
  `device` (console pins 970 -> 977, 973 -> 983).
  Policy epoch/nonce staleness, denial provenance
  and evidence manifest are design-only model types
  (attribution in ADR-119), not kernel-enforced.
  FS-01 acceptance at `c8884ab` is bundled.

- FS-01 general persistent storage service —
  named objects (ADR-118, accepted `c8884ab`): up to 8 named
  objects (names 1..=16 bytes, data 0..=192 bytes,
  404-byte shared packed region) inside the existing
  append-slot record as format v3; every put/delete
  is the same crash-safe whole-state append + flush
  as a note write (torn appends fall back to
  last-good objects/identity/note/boot), object-free
  records stay v2, and recovery/read-only mounts
  refuse object writes classed without minting
  identity. ABI v0.16 appends `store` put/get/list/
  delete ops and `ENOSPC` (no new syscall number)
  with typed SDK wrappers; operator `fs put/get/
  ls/rm` in Rust init with classed replies, help
  gains `fs` (console pins 967 -> 970, 973 -> 976).
  Storage quotas charge object writes/reads.
  ARCH-01 + PERF-12 acceptance at `f6c047a` is
  bundled.

- ARCH-01 + PERF-12 module split and performance
  regression gate (ADR-117, accepted `f6c047a`):
  `src/process.rs` (6,759 -> 2,727) split into six
  `#[path]` submodules under `src/process/` and
  `unified_guest/mod.rs` (4,852 -> 1,001) into
  recovery/dispatcher/validation/production
  submodules, re-exported so caller paths, MODEL host
  steps and the inventory `CONTEXT` symbol are
  unchanged; zero behavior change. PERF-12 adds
  `scripts/perf_gate.py` and `docs/perf-baseline.json`
  gating `[RT-PERF]`/`[RT-PHASE]` count metrics
  against locally calibrated thresholds (ticks only
  at phase budgets/cap); local/manual until CI
  wiring. USR-01 acceptance at `e6ac6e8` is bundled.

- USR-01 Rust init in userspace (ADR-116, accepted
  `e6ac6e8`):
  pid 1 is the Rust `userspace/init` program (image
  13, not spawnable), loaded at boot through the ELF
  loader quota path; the assembly init blob and
  kernel-written reply slots are removed. ABI v0.15
  appends the init boot-flags slot (validation vs
  operational scenario, no renumbering) and the SDK
  gains typed init-only wrappers (`spawn`, `wait`,
  `svc_status`, `opcmd`, `kill`, `power`, note
  store/read, `node_line`, `svc_control`,
  `net_status`). Operator commands, reply texts,
  lifecycle, health/status and demo accounting are
  unchanged; init's frame claim moves 10 -> 14
  (Buddy deltas +4, pinned exactly). REC-01
  acceptance at `46e8e1a` is bundled.

- REC-01 error recovery completion (ADR-115,
  accepted `46e8e1a`): stall auto-restart for heartbeat
  services in the operational scenario (watchdog
  contained record, `heartbeat-missing` kill,
  supervisor budget/backoff, kernel reap + `spawn=auto`
  respawn, operator override during Backoff, init
  `-ECHILD` acceptance); storage/device I/O failure
  contained with mount degradation to read-only,
  last-good reads served, failed write/flush never
  acknowledged, `-EIO`/`-ETIMEDOUT` to init with
  `note: error` reply, degraded power-stop flush;
  console-line drop, second net-recv waiter `-EBUSY`
  and second deferred kill `-EAGAIN` contained
  instead of halting; ABI v0.14 appends `EIO=5`;
  `store_io_failures` evidence field with exact
  degraded accounting shape. Storage containment is
  guest-proven under blkdebug write/flush injection;
  stall auto-restart is host-model proven, guest
  injection pending an operator path.

- TEST-01..03 stability validation, guest quota
  boundary and cross-layer contract tests (ADR-114,
  accepted `656fe29`): stability suites judge parsed replies
  (health identity/uptime advance, mixed ping 4/4,
  churn spawn/reap/buddy bounds, boot-loop node id
  persistence with boot count +1); guest storage
  quota proof admits exactly 32 writes / 128 reads
  per window, refuses the rest classed, recovers
  after rollover; host quota tests cover
  reach/exceed/recover for every class; 16
  cross-layer contract tests pin kernel↔init,
  supervisor↔init, quota↔userspace, storage↔node
  and SDK↔ABI from both sides.

- FIX-05..08 health/status contract, quota errno
  handling, signed spawn and dynamic status
  (ADR-113, accepted `6eaf422`): ABI v0.13 appends the
  256-byte node-line contract with health/status
  selectors, variable-length lines with a provable
  bound, init acceptance up to 256 bytes and kernel
  write chunking; init note read/write reply
  `note: refused`/`busy`/`error`/`empty` on expected
  errnos and continue; spawn results signed-checked
  before PID use with `spawn: error`/`svc: error`
  replies; operator `status` formatted live from
  the supervisor with restart count and last cause;
  net requests to a stopped netsvc reply
  `net: stopped`.

- NET-01 independent RX, overall deadlines, link
  state and Rust netsvc (ADR-112, accepted
  `9d523b3`):
  dispatcher-harvested bounded 16-frame kernel RX
  ring with classed ring-full/TX-full/TX-link
  backpressure counters in `[RT-PERF]`; overall
  512/1024-tick ping/udp deadlines with
  ETIMEDOUT-class `timeout=N` replies and `link=N`
  in `net status`; virtio `F_STATUS` link tracking
  with `[RT-NET-LINK]` transitions and reconnect
  re-notify; netsvc migrated from assembly blob to
  Rust on the SDK (wire behavior preserved); ABI
  v0.12 appends `SYS_NET_INFO`, `ETIMEDOUT` and SDK
  net wrappers; UDP peer burst mode in the demo
  harness.

- SVC-01 complete service lifecycle (ADR-111,
  accepted `b688f8a`): oksvc becomes the production heartbeat
  service (1024-tick period, 4096-tick stall window,
  kernel-consumed heartbeats, on-failure restarts);
  per-service 64-tick graceful-stop deadline with
  `[RT-SVC-STOP-TIMEOUT]` escalation to kill;
  exponential restart backoff with per-service cap;
  dependency refusal extended to restart; operator
  `svc start|stop|restart` for all five services
  (net codes/replies unchanged, fault/once
  validation-only); generic reverse-dependency
  shutdown order in init and `SYS_POWER`.

- RES-01 complete resource quotas (ADR-110,
  accepted `36098f6`): fixed-epoch-window quota model keyed by
  stable service identity + generation (never pid);
  per-service CPU budget with throttle-not-kill
  dispatch (init/console critical-exempt), IPC queued
  accounting summed over restart generations, storage
  note request/byte quotas, net packet quotas per
  direction (netsvc and operator ping/UDP), concurrent
  child quota checked before any frame claim, and
  logging rate quotas overall (Error never dropped)
  plus per-service console output; classed `quota-*`
  refusals with existing errnos and nine appended
  `[RT-PERF]` quota counters.

- STB-01+02 stability suites and error classification
  (ADR-109, accepted `ac7f0bd`): separate boot-loop/idle/mixed/
  churn suites under the strict FIX-01 verdict with
  exact marker counts and preserved failed logs
  (long-run delegates to boot-loop budget mode);
  six-domain error classification by class-string
  prefix (default kernel-invariant) with one recovery
  action per domain, `domain=` on `[RT-FAIL]`, and
  four contained sites (console echo drop,
  operator-line refuse, spurious heartbeat refuse)
  recorded as `[RT-CONTAINED]` instead of halting.

- FIX-01..04 stability/storage/spawn/health
  (ADR-108, accepted `bc04e35`): strict stability-boot
  verdict with negative test; storage mount states
  (fresh/healthy/degraded/corrupt/
  unsupported-version/read-only) with recovery
  mounts never minting identity or overwriting the
  disk; transactional spawn frame claim with
  `-ENOMEM` rollback at every stage; health line
  full 64-bit decimal fields, no modulo wrap.

- AD-09 ABI freeze and SDK (ADR-107, accepted
  `803516b`):
  ABI v0.11 frozen append-only with version/entry
  constants in `zyros-abi` (crate `0.11.0`); typed
  `sdk` feature wrappers, each exactly one gate;
  `hello` and `oksvc` migrate onto the SDK with
  unchanged syscall totals; compatibility test pins
  the frozen table; `docs/ABI_SDK.md` documents the
  contract and example.

- AD-08 service lifecycle (ADR-106, accepted `c3e8767`):
  explicit `stopping` state with desired state,
  init-only `svc_control` syscall (ABI v0.11) and
  operator commands `svc start/stop/restart net` over
  the clean IPC stop; explicit service dependencies
  with reverse-order stop; named failure classes in
  `[RT-SVC-EXIT]`; per-run heartbeat obligation and
  per-service heartbeat deadline; shutdown stops
  netsvc only when running.

- PERF-10+11 runtime split, service migration, quotas
  and stability (ADR-105, accepted `4ac936f`): I/O/phase
  trackers move to `src/trackers.rs`; oksvc migrates
  to the Rust `userspace/oksvc` program (image 8
  unchanged); per-service frame and IPC quotas are
  enforced at spawn and send; 1000 spawn/reap cycles
  are proven in a host test with a 1-hour long-run
  harness script.

- PERF-08+09 memory/ELF efficiency and batch network RX
  (ADR-104, candidate): spawn pre-zeroing covers only
  frames not overwritten in full (root clone, stack fill
  and exact-cover ELF pages skip it), halving validation
  spawn zeroing locally; ELF page accounting is cached
  and one-pass; user copies are per page-chunk; frame
  reuse is measured in `[RT-PERF]`. RX completions
  batch-harvest into held DMA buffers in one drain and
  deliver directly to the receiver; TX reap polls skip
  when nothing is outstanding.
- PERF-06+07 console/IPC batching and scheduler efficiency
  (ADR-103, merged `1266df5`): console echo coalesces per input
  burst into one bounded IPC message (byte stream identical,
  lone byte still echoes immediately), IPC wake notifications
  coalesce for already-runnable receivers, and the scheduler
  gains a ring queue with ready bitmap, incremental
  blocked/exited counts and a next-wake deadline that skips
  sleeper scans. `[RT-PERF]` gains echo batch/byte, coalesced
  wake and scan-skip counters. Diagnostic shutdown dispatches
  45 -> 29 locally; the no-NIC validation demo completes
  locally at 529 ticks.
- PERF-04+05 I/O deadlines and test stabilization (ADR-102,
  merged `84e8d6d`): per-class storage deadlines (write 2048 ticks,
  flush/stop-flush 4096, below the 8192 progress window) with
  `[RT-IO-TIMEOUT]` classed failure, per-service progress with
  heartbeat-service stall detection, and `[RT-PHASE]` milestone
  accounting (console/net/store/shutdown budgets summing to the
  1024-tick cap, exact net-wait vs kernel ticks, over-budget
  recorded never failing). `[RT-PERF]` gains `io_timeouts` /
  `io_last_success_tick`; the validation watchdog record names
  the last phase reached. The tick cap is not widened.
- PERF-03 leveled logging and bounded ring buffer (ADR-101,
  merged `f2f25ad`): Error/Warn/Info/Debug/Trace levels classified by
  record prefix, operational cap at Info with full detail only in
  validation, 4 KiB ring drained outside the scheduler hot path,
  suppressed-record counters in `[RT-PERF]`. Operational trace
  volume down ~89-93% locally against the PERF-01 baseline.
- PERF-01+02 performance baseline and full Production/Validation
  separation (ADR-100, merged `3c08cc5`): `[RT-PERF]` count-based
  time-to-console and trace-volume record in every scenario; the init
  validation script and faultsvc/oksvc/oncesvc run only in the `demo`
  validation scenario, so production boots straight to the operator
  prompt. Baseline in `docs/PERFORMANCE_BASELINE.md`.
- AD-07 (ADR-099, exact commit `94b9e65`, CI Run #474): independent Rust userspace workspace, `zyros-hello` multi-page W^X ELF, per-process quota enforcement and proportional frame allocation. Kernel package version remains `0.2.0`.

- AD-05+06 persistent runtime and production isolation (ADR-098, PR #37,
  merged `a09df2d`): the default `serial` boot is the operational runtime —
  no kernel test workers, no 1024-tick or dispatch cap, indefinite idle with
  late operator commands, and a progress-based watchdog that bounds wedges
  rather than uptime. The `demo` scenario remains the bounded validation
  script. Kernel package version stays `0.2.0`.

## [0.2.0] — Networking

Release: <https://github.com/alimousavifard/ZyrOS/releases/tag/v0.2.0>
(tagged at `2a8cd1f`, PR #36).

### Added

- NW-01 host-only network protocol model: Ethernet II, ARP, IPv4, ICMP echo
  and UDP with classed drops (ADR-094, PR #32).
- NW-02 legacy virtio-net device with a grant-gated raw frame pipe
  (ADR-095, PR #33).
- AD-01 to AD-04 architecture refactor: runtime/demo separation, drivers out
  of boot, process/syscall/ABI split (`zyros-abi` crate), memory-ownership
  and non-blocking I/O cleanup (PR #34).
- NW-03 supervised ring-3 network service with ARP/ICMP `ping`
  (ADR-096, PR #35).
- NW-04 UDP echo on guest port 7777 and the Node v0.1 two-boot demo gate;
  ABI v0.10 versioned 64-bit `net_status` counters (ADR-097, PR #36).

### Limitations

- Static addressing, polling, legacy virtio only, proven against QEMU
  user-net (slirp). No TCP, DHCP, DNS, IPv6 or socket API.

## [0.1.0] — Node v0

Release: <https://github.com/alimousavifard/ZyrOS/releases/tag/v0.1.0>
(tagged at `8f0c208`, PR #31).

### Added

- Production CR3 activation with rollback probe and readiness gate
  (GATE-01, ADR-083), live periodic tick, scheduler and embedded init
  PID 1 in normal boot (GATE-02, ADR-084/085).
- Unified kernel-and-user dispatcher (NV-01, ADR-086), spawn/wait/reap
  (NV-02, ADR-087), bounded capability-checked IPC and console service
  (NV-03, ADR-088), static ELF64 loader with W^X (NV-04, ADR-089),
  service supervision (NV-05, ADR-090), operator commands and clean
  shutdown (NV-06, ADR-091), persistent virtio-blk storage (NV-07,
  ADR-092), and persistent node identity, health reporting and the
  end-to-end demo gate (NV-08, ADR-093).
- Repository governance: labels, issue/PR templates, branch protection,
  governance and draft-only release workflows (PR #24).

### Limitations

- A single native node in QEMU (x86-64, single BSP). Not a usable server
  OS; no networking in this release.

## Historical engineering log (pre-0.1.0)

Before the 0.1.0 milestone, work was recorded as a per-package engineering
log (WP03–WP06 and earlier). That detailed record is preserved in
[docs/STATUS.md](docs/STATUS.md),
[docs/REFERENCE/PROJECT_HISTORY.md](docs/REFERENCE/PROJECT_HISTORY.md) and
the ADR series, which remain the canonical evidence archive. Accepted
exact-commit evidence from that period includes CI #147
(`905044332dfa15ea3229cb32557a98ed7707a985`).
