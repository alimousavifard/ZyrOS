// SPDX-License-Identifier: MIT OR Apache-2.0
//! Append-only user/kernel ABI v0.31. IPC-01 appends
//! `ipc_policy` (24); USR-05 appends
//! group subops to `STORE_USERS`; LOG-01 appends
//! the `STORE_LOG` system-log store op; SVC-02 appends
//! the `STORE_UNITS` service-unit store op; USR-04 appends password subops; USR-03 appended
//! the process-uid syscalls (`getuid`/`setuid`/
//! `spawn_as`, below) and caller-uid enforcement on
//! the store ops; USR-02 appends
//! the `STORE_USERS` store op; VFS-01 appends
//! the `STORE_FS_VFS` store op; STO-19 appends
//! the `STORE_GPT_REPAIR` store op; STO-07 appends
//! the `STORE_INSTALL_FORMAT` store op; STO-01 appends
//! the `STORE_FORMAT` store op (below); FAB-02 appends
//! the `NODE_OP_FABRIC` summary selector (below);
//! AGT-01 appends
//! the `NODE_OP_AGENT` node-line selector (below);
//! D-01 appends
//! the `NODE_OP_DEVICE` node-line selector (below);
//! FS-01 appends
//! the named-object `store` ops and `ENOSPC` (below);
//! USR-01 appends the init boot-flags slot; REC-01 appends
//! EIO for contained storage/device I/O failure;
//! FIX-05..08 append
//! the `node` line selector and 256-byte line cap;
//! NET-01 appends
//! `net_info` (20) and ETIMEDOUT. AD-08 appends
//! `svc_control` (19) for operator service lifecycle
//! control. NW-04 appended no syscall number: it
//! versions the `net_status`
//! arguments (rdi = version, rsi = selector; version 2
//! returns full 64-bit counters) and gives blocking
//! `net_recv` a bounded deadline argument in rdx
//! (0 = 64-tick default, 1..=512 explicit).
/// AD-09 (ADR-107): the ABI is frozen at v0.11. The
/// contract is append-only: numbers, errno values and
/// argument conventions below never change meaning;
/// new capability appends a number or versions its
/// arguments (as `net_status` did). A breaking change
/// requires a new major version and a new ADR.
#[allow(dead_code)]
pub const ABI_VERSION_MAJOR: u64 = 0;
#[allow(dead_code)]
pub const ABI_VERSION_MINOR: u64 = 31;
/// Entry ABI v1: `rdi = pid`, `rsi = process magic`,
/// `rsp = STACK_TOP`, no argv/envp/auxv. The loader
/// publishes magic at `DATA_VA` and pid at
/// `DATA_VA + 8` in every process window.
#[allow(dead_code)]
pub const ENTRY_ABI_VERSION: u64 = 1;
#[allow(dead_code)]
pub const DATA_VA: u64 = 0x401000;
/// Well-known IPC channels (grants still gate access).
#[allow(dead_code)]
pub const CHAN_CONSOLE_OUT: u64 = 0;
#[allow(dead_code)]
pub const CHAN_CONSOLE_IN: u64 = 1;
/// USR-01 (ADR-116): init boot flags. The kernel
/// publishes one flags word in init's data page at
/// `DATA_VA + INIT_BOOT_FLAGS_OFFSET` before first
/// entry (the magic/pid slots at +0/+8 are entry ABI
/// v1 for every process; this slot is init-only and
/// zero for every other process). Bit 0 selects the
/// bounded validation (demo) script; clear is the
/// operational operator loop. No syscall number or
/// argument convention changes.
#[allow(dead_code)]
pub const INIT_BOOT_FLAGS_OFFSET: u64 = 48;
#[allow(dead_code)]
pub const INIT_BOOT_FLAG_DEMO: u64 = 1;
pub const SYSCALL_VECTOR: u64 = 0x80;
pub const SYS_EXIT: u64 = 0;
pub const SYS_WRITE: u64 = 1;
pub const SYS_YIELD: u64 = 2;
pub const SYS_GETPID: u64 = 3;
pub const SYS_SLEEP: u64 = 4;
pub const SYS_SPAWN: u64 = 5;
pub const SYS_WAIT: u64 = 6;
pub const SYS_SEND: u64 = 7;
pub const SYS_RECV: u64 = 8;
pub const SYS_SVC_STATUS: u64 = 9;
pub const SYS_OPCMD: u64 = 10;
pub const SYS_KILL: u64 = 11;
pub const SYS_POWER: u64 = 12;
pub const SYS_STORE: u64 = 13;
pub const STORE_WRITE_NOTE: u64 = 0;
pub const STORE_READ_NOTE: u64 = 1;
/// FS-01 (ADR-118): named objects (small files) over
/// the same `store` syscall, init-only like the note.
/// Every fs op takes rsi = ptr to a writable
/// `FS_BUFFER_BYTES` buffer; rdx is the input length:
/// PUT buffer is `[name_len u8][name][data]` and
/// returns the data length, GET/DELETE buffer is the
/// name (GET copies the data back to the buffer start
/// and returns its length, DELETE returns 0), LIST
/// takes rdx = 0 and copies `name:len` entries joined
/// by single spaces, returning that length (0 when no
/// objects). Names are 1..=16 bytes `[a-z0-9]` then
/// `[a-z0-9._-]`; data is 0..=192 arbitrary bytes.
/// Refusals: `-EPERM` non-init or recovery/read-only
/// mount, `-EINVAL` bad name/length/buffer shape,
/// `-EFAULT` bad buffer, `-ENOENT` missing object,
/// `-ENOSPC` object-count/packed-region capacity,
/// `-EAGAIN` storage quota, `-EIO`/`-ETIMEDOUT`
/// contained device failure. Put/delete append and
/// flush before returning, like the note write.
pub const STORE_FS_PUT: u64 = 2;
pub const STORE_FS_GET: u64 = 3;
pub const STORE_FS_LIST: u64 = 4;
pub const STORE_FS_DELETE: u64 = 5;
/// STO-01 (ADR-124): confirmed disk format/repair,
/// init-only like the note. No buffer arguments
/// (rsi/rdx ignored, must be 0). Only a recovery mount
/// (corrupt, unsupported-version, read-only) may be
/// formatted: every slot is erased, flushed, and a
/// fresh record (seq/boot 1, new node identity) is
/// written and flushed before returning 0. A writable,
/// fresh or absent mount is `-EPERM` (identity is
/// never reset under a healthy disk, and there is
/// nothing to erase without a device);
/// `-EIO`/`-ETIMEDOUT` is contained device failure
/// (the mount stays in recovery and format may be
/// retried). The operator surface requires the exact
/// `format confirm` line; bare `format` only prompts.
pub const STORE_FORMAT: u64 = 6;
/// STO-07 (ADR-140): consent-gated journaled format
/// of the ready plan's data partition, init-only.
/// rsi = ptr to the 8-byte lowercase-hex identity
/// confirmation suffix, rdx = 8. The kernel checks
/// the exact consent phrase model plus suffix against
/// the boot-time ready plan, the journal state
/// (none/intent only), and writes only the two header
/// sectors inside the data partition (intent A, flush,
/// committed B, flush, readback, committed A, flush,
/// readback) before returning 0. Blocked plan, wrong
/// suffix: `-EPERM`, zero writes. Already formatted
/// or corrupt journal: `-EBUSY`, zero writes. Bad
/// shape `-EINVAL`, bad buffer `-EFAULT`, contained
/// device failure `-EIO`/`-ETIMEDOUT` (journal is
/// intent-classifiable and consent may retry).
pub const STORE_INSTALL_FORMAT: u64 = 7;
/// STO-17 (ADR-150): consent-gated primary-GPT repair
/// from a validated backup GPT, init-only. rsi = ptr
/// to the 8-byte lowercase-hex identity confirmation
/// suffix, rdx = 8. Only a ready backup-recovered plan
/// (primary invalid, backup fully valid and consistent)
/// may repair: the backup entry array is copied to
/// LBA 2.., flushed, the reconstructed primary header
/// is written at LBA 1 last, flushed, and read back
/// (header byte-exact, entries CRC) before returning
/// 0. The protective MBR, ESP, data and reserved
/// partitions are never written. Wrong suffix or
/// blocked plan: `-EPERM`, zero writes. Primary already
/// valid or no repair facts: `-EBUSY`, zero writes.
/// Bad shape `-EINVAL`, bad buffer `-EFAULT`, contained
/// device failure `-EIO`/`-ETIMEDOUT` (the layout stays
/// backup-recoverable and repair may retry).
pub const STORE_GPT_REPAIR: u64 = 8;
/// STO-19 (ADR-152): multi-sector named object ops,
/// init-only. The operator input surface is one
/// 256-byte line, so PUT_BIG materialises the
/// deterministic generated pattern (byte i =
/// name[0] + i*31 + (i>>8), wrapping) kernel-side:
/// buffer is `[name_len u8][name][total_len u16 LE]`,
/// total_len 1..=3840 (8 chunk sectors x 480 payload
/// bytes). Chunk sectors are written and flushed
/// first, the v4 header record last, flushed and read
/// back before returning total_len; a torn put leaves
/// the previous last-good record/object intact. One
/// big object coexists with the small packed objects;
/// replacing a different big name, a small-name
/// collision, or a span that cannot avoid the live
/// chunks plus last-good header is `-ENOSPC`.
/// GET_BIG buffer is the name; on success the buffer
/// holds `[total_len u16 LE][total_crc u32 LE]
/// [chunk_count u8]` and returns total_len, after the
/// cached chain validates exactly against the
/// descriptor CRCs. Missing `-ENOENT`, torn/corrupt
/// chain `-EIO`, recovery mount put `-EPERM`.
pub const STORE_FS_PUT_BIG: u64 = 9;
pub const STORE_FS_GET_BIG: u64 = 10;
/// VFS-01 (ADR-154): directories/paths over the
/// named-object store, init-only. Buffer is
/// `[subop u8][path_len u8][path][payload]`; path is
/// absolute, at most 63 bytes and 4 components, each
/// a valid object name (root `/` only for list/stat).
/// Subops: 1 mkdir, 2 rmdir (empty only), 3 list
/// (buffer gets `name:kind:size` entries joined by
/// spaces), 4 stat (buffer gets `kind:size`), 5
/// rename (payload is the new path, same directory),
/// 6 put (payload is data, returns its length), 7
/// get (data at buffer start), 8 delete, 9 putbig
/// (payload `total_len u16 LE`, generated pattern),
/// 10 getbig (7-byte header like STORE_FS_GET_BIG).
/// Legacy flat objects appear in the root. Every
/// mutation is one whole-record append (v5 directory
/// table) flushed before returning; putbig flushes
/// chunks first and the header last. Refusals:
/// `-EPERM` non-init/read-only, `-EINVAL` bad
/// path/shape, `-EEXIST` path exists, `-ENOENT`
/// missing, `-ENOTDIR`, `-EISDIR`, `-ENOTEMPTY`,
/// `-ENOSPC` capacity, `-EAGAIN` quota, `-EIO`
/// torn big chain/device failure.
pub const STORE_FS_VFS: u64 = 11;
/// USR-02 (ADR-155): users and file owner/mode over
/// the named-object store, init-only. USR-04 adds
/// password authentication (subops 10-12 below). Buffer is
/// `[subop u8][arg_len u8][arg][payload]`; arg is a
/// user name (create/disable), an absolute path
/// (chmod/chown/check/read-as/write-as/meta, root
/// `/` allowed except write-as), or empty (list).
/// Subops: 1 create (payload optional home path,
/// empty = `/home/<name>` provisioned with `/home`
/// when missing; returns the new uid), 2 list
/// (payload `[offset]`, buffer gets
/// `[returned][uid:name:home:enabled|disabled]`
/// entries joined by spaces, whole entries only),
/// 3 disable (created users only; built-ins refuse
/// `-EACCES`), 4 chmod (payload mode u16 LE,
/// 0..=0o777), 5 chown (payload owner user name,
/// must be enabled), 6 check (payload
/// `[access u8: 0 read, 1 write][user name]`;
/// returns 1 allow / 0 deny, `-ENOENT` unknown
/// user/path), 7 read-as (payload user name; buffer
/// gets `[0][data]` for a small file or
/// `[1][total_len u16][total_crc u32][chunks u8]`
/// for the big object, returns its length; denied
/// is `-EACCES`), 8 write-as (payload
/// `[name_len u8][user name][data]`; mode bits are
/// enforced in the same append, a new file is owned
/// by the user mode 644, returns data length), 9
/// meta (buffer gets `uid:mode` with mode as three
/// octal digits). Root bypasses mode bits, disabled
/// users are denied everything, ancestors need
/// execute. Users are capped at 6 including the
/// built-in root (0) and operator (1); metadata at
/// 12 entries; the packed record region may refuse
/// earlier with `-ENOSPC`. Every mutation is one
/// whole-record append (v6 user/metadata tables)
/// flushed before returning. Other refusals mirror
/// `STORE_FS_VFS`: `-EPERM` non-init/read-only,
/// `-EINVAL` bad shape, `-EEXIST`, `-ENOENT`,
/// `-ENOTDIR`, `-EISDIR`, `-EAGAIN` quota, `-EIO`
/// torn big chain/device failure.
pub const STORE_USERS: u64 = 12;
#[allow(dead_code)]
pub const USER_OP_CREATE: u8 = 1;
#[allow(dead_code)]
pub const USER_OP_LIST: u8 = 2;
#[allow(dead_code)]
pub const USER_OP_DISABLE: u8 = 3;
#[allow(dead_code)]
pub const USER_OP_CHMOD: u8 = 4;
#[allow(dead_code)]
pub const USER_OP_CHOWN: u8 = 5;
#[allow(dead_code)]
pub const USER_OP_CHECK: u8 = 6;
#[allow(dead_code)]
pub const USER_OP_READ_AS: u8 = 7;
#[allow(dead_code)]
pub const USER_OP_WRITE_AS: u8 = 8;
#[allow(dead_code)]
pub const USER_OP_META: u8 = 9;
/// USR-04 (ADR-158): set/replace a password digest.
/// Arg is the user name, payload the plaintext
/// (4..=64 printable non-space bytes); init/root
/// only. The kernel salts, hashes (iterated
/// SHA-256), appends one v7 record and never logs
/// or returns the plaintext or digest.
#[allow(dead_code)]
pub const USER_OP_PASSWD: u8 = 10;
/// USR-04: verify a password. Arg is the user
/// name, payload the plaintext; init only.
/// Returns the uid on success; `-EACCES` wrong or
/// disabled, `-ENOENT` unknown user, `-EAGAIN`
/// user has no password yet (must-set).
#[allow(dead_code)]
pub const USER_OP_AUTH: u8 = 11;
/// USR-04: mark the next console line secret:
/// the kernel suppresses echo and the line
/// checksum log and delivers it as operator code
/// 78. Init only, no arg/payload.
#[allow(dead_code)]
pub const USER_OP_SECRET_NEXT: u8 = 12;
/// USR-05 (ADR-161): groups and group permissions
/// over `STORE_USERS`. Groups are capped at 8
/// including built-in root (gid 0) and operator
/// (gid 1); every user has exactly one primary
/// group (a personal group by default) plus any
/// additional memberships. File/dir metadata
/// carries a gid; group mode bits apply to members
/// (owner class first). Subops: 13 group-create
/// (arg group name; returns the new gid), 14
/// group-list (payload `[offset]`, buffer gets
/// `[returned][gid:name:members:primary]` entries
/// joined by spaces, member/primary as comma-
/// joined uids or `-`), 15 group-add (arg user
/// name, payload group name), 16 group-remove
/// (additional membership only; removing the
/// primary is `-EACCES`), 17 group-primary (arg
/// user, payload group; adds membership if
/// needed), 18 chgrp (arg path, payload group
/// name; preserves owner/mode), 19 meta-group
/// (arg path; buffer gets `uid:gid:mode`), 20
/// groups-of (arg user name; buffer gets
/// `primary_gid:additional_gids_csv_or_-`).
/// Administrative subops (13/15/16/17/18) are
/// init/root-only like create/chmod/chown;
/// group-list/groups-of/meta-group follow the
/// list/meta caller rules. Root membership is
/// fixed (`-EACCES`). Every mutation is one
/// whole-record append (v10 group table) flushed
/// before returning.
#[allow(dead_code)]
pub const USER_OP_GROUP_CREATE: u8 = 13;
#[allow(dead_code)]
pub const USER_OP_GROUP_LIST: u8 = 14;
#[allow(dead_code)]
pub const USER_OP_GROUP_ADD: u8 = 15;
#[allow(dead_code)]
pub const USER_OP_GROUP_REMOVE: u8 = 16;
#[allow(dead_code)]
pub const USER_OP_GROUP_PRIMARY: u8 = 17;
#[allow(dead_code)]
pub const USER_OP_CHGRP: u8 = 18;
#[allow(dead_code)]
pub const USER_OP_META_GROUP: u8 = 19;
#[allow(dead_code)]
pub const USER_OP_GROUPS_OF: u8 = 20;
/// SVC-02 (ADR-159): persisted service units over
/// the named-object store, init-only (pid 1) like
/// the administrative store ops; init enforces the
/// shell-session owner rule before calling, and the
/// kernel re-validates every define. Buffer is
/// `[subop u8][arg_len u8][arg][payload]`; arg is
/// the unit name (1..=12 bytes, sanitized like user
/// names) or empty (list). Subops: 1 define
/// (payload `[owner_uid u16 LE][image u8][policy
/// u8: 0 never, 1 on-failure][max_restarts u8
/// <= 3][dependency unit name, empty = none]`; the
/// owner must exist and be enabled (`-ENOENT`/
/// `-EACCES`), the image must be in the fixed
/// spawnable set {1, 2, 8, 9, 11} (once/fault/ok/
/// waiter/hello; grants are fixed in init, never
/// user-controlled), the dependency must exist
/// (`-ENOENT`), a self-dependency or cycle is
/// `-EINVAL`, a duplicate name is `-EEXIST`, and
/// the unit cap (4) or packed region is
/// `-ENOSPC`), 2 list (buffer gets `[count]` then
/// `name:owner_uid:image:policy:max_restarts:
/// autostart:dep_index_or_-:last_exit_or_-` entries
/// joined by single spaces, returns that length),
/// 3 set-autostart (payload `[0|1]`), 4 record-exit
/// (payload wait status u16 LE, 0..=511). Every
/// mutation is one whole-record append (v8 unit
/// table after the v7 password table) flushed
/// before returning; list serves last-good. Other
/// refusals mirror `STORE_USERS`: `-EPERM`
/// non-init/read-only mount, `-EINVAL` bad shape,
/// `-ENOENT` unknown unit/owner/dependency,
/// `-EAGAIN` quota, `-EIO` contained device
/// failure.
pub const STORE_UNITS: u64 = 13;
/// LOG-01 (ADR-160): persistent system log,
/// init-only. Buffer shape mirrors `STORE_UNITS`
/// (`[subop u8][arg_len u8][arg][payload]`, arg
/// always empty): 1 append (payload
/// `[level u8][source u8][msg]`, level 0 info /
/// 1 warn / 2 error, source 0 kernel / 1 boot /
/// 2 login / 3 service / 4 perm / 5 install; the
/// kernel sanitizes msg to `[a-z0-9._-]` truncated
/// to 20 bytes, so no secret can persist), 2 list
/// (payload `[level_filter u8]`, 255 = all; buffer
/// gets `[count]` then
/// `seq:boot:level:source:msg` entries oldest
/// first joined by single spaces, returns that
/// length). Append is one whole-record append
/// (v9 log ring after the v8 unit table) flushed
/// before returning; list serves last-good.
/// Refusals mirror `STORE_UNITS`.
pub const STORE_LOG: u64 = 14;
#[allow(dead_code)]
pub const LOG_OP_APPEND: u8 = 1;
#[allow(dead_code)]
pub const LOG_OP_LIST: u8 = 2;
#[allow(dead_code)]
pub const UNIT_OP_DEFINE: u8 = 1;
#[allow(dead_code)]
pub const UNIT_OP_LIST: u8 = 2;
#[allow(dead_code)]
pub const UNIT_OP_SET_AUTOSTART: u8 = 3;
#[allow(dead_code)]
pub const UNIT_OP_RECORD_EXIT: u8 = 4;
#[allow(dead_code)]
pub const VFS_OP_MKDIR: u8 = 1;
#[allow(dead_code)]
pub const VFS_OP_RMDIR: u8 = 2;
#[allow(dead_code)]
pub const VFS_OP_LIST: u8 = 3;
#[allow(dead_code)]
pub const VFS_OP_STAT: u8 = 4;
#[allow(dead_code)]
pub const VFS_OP_RENAME: u8 = 5;
#[allow(dead_code)]
pub const VFS_OP_PUT: u8 = 6;
#[allow(dead_code)]
pub const VFS_OP_GET: u8 = 7;
#[allow(dead_code)]
pub const VFS_OP_DELETE: u8 = 8;
#[allow(dead_code)]
pub const VFS_OP_PUT_BIG: u8 = 9;
#[allow(dead_code)]
pub const VFS_OP_GET_BIG: u8 = 10;
#[allow(dead_code)]
pub const VFS_PATH_MAX_BYTES: usize = 63;
#[allow(dead_code)]
pub const BIG_OBJECT_MAX_BYTES: usize = 3840;
pub const FS_BUFFER_BYTES: usize = 256;
#[allow(dead_code)]
pub const OBJECT_NAME_MAX_BYTES: usize = 16;
#[allow(dead_code)]
pub const OBJECT_DATA_MAX_BYTES: usize = 192;
#[allow(dead_code)]
pub const MAX_OBJECTS: usize = 8;
pub const SYS_NODE: u64 = 14;
/// FIX-05/FIX-08 (ADR-113): node(rdi = ptr, rsi = cap,
/// rdx = selector) -> line length. Selector 0 is the
/// health line, selector 1 the dynamic supervisor
/// status line. Cap must equal `NODE_LINE_BYTES`; the
/// line is variable-length and never truncated (the
/// 256-byte bound covers full 64-bit boot/uptime/RAM
/// plus supervisor-bounded restart counts). Unknown
/// selector is -EINVAL, wrong cap is -EINVAL.
pub const NODE_LINE_BYTES: usize = 256;
pub const NODE_OP_HEALTH: u64 = 0;
pub const NODE_OP_STATUS: u64 = 1;
/// D-01 (ADR-119): selector 2 formats the native
/// device-model inventory line (identity, kind, boot,
/// rolled-up health, devices with health/detail,
/// workloads with state/generation) from live kernel
/// state, in the same 256-byte frame.
pub const NODE_OP_DEVICE: u64 = 2;
/// AGT-01 (ADR-120): selector 3 formats the agent line
/// (cycles, last diagnosis/action, audit count/latest,
/// tracked service pids for init resync after an
/// agent restart) in the same 256-byte frame.
pub const NODE_OP_AGENT: u64 = 3;
/// FAB-02 (ADR-122): selector 4 returns the binary
/// 40-byte fabric inventory summary (device-model
/// `InventorySummary` encoding) built by the kernel
/// from live native state. Init or the supervised
/// netsvc process only; every other selector stays
/// init-only. Same 256-byte cap argument.
pub const NODE_OP_FABRIC: u64 = 4;
pub const SYS_NET_SEND: u64 = 15;
pub const SYS_NET_RECV: u64 = 16;
pub const SYS_NET_STATUS: u64 = 17;
pub const SYS_NET_MAC: u64 = 18;
/// AD-08 (ADR-106): svc_control(rdi = op, rsi = service
/// id) -> 0, init-only operator lifecycle control. The
/// supervisor model records the intent and validates the
/// transition; init then executes it with the existing
/// spawn/wait/kill/stop machinery. Ops below.
pub const SYS_SVC_CONTROL: u64 = 19;
pub const SVC_CONTROL_START: u64 = 0;
pub const SVC_CONTROL_STOP: u64 = 1;
pub const SVC_CONTROL_RESTART: u64 = 2;
pub const GRANT_NET: u64 = 1 << 8;
pub const ESRCH: i64 = 3;
pub const POWER_SHUTDOWN: u64 = 0;
pub const POWER_REBOOT: u64 = 1;
pub const DEBUG_EXIT_PORT: u16 = 0x501;
pub const DEBUG_EXIT_VALUE: u32 = 0x10;
pub const EPIPE: i64 = 32;
pub const EBUSY: i64 = 16;
pub const IPC_MSG_BYTES: usize = 128;
pub const ENOSYS: i64 = 38;
pub const EFAULT: i64 = 14;
pub const EINVAL: i64 = 22;
pub const EPERM: i64 = 1;
pub const ENOENT: i64 = 2;
pub const ECHILD: i64 = 10;
pub const EAGAIN: i64 = 11;
/// AD-07 (ADR-099): per-process memory quota exceeded at
/// spawn; the ELF loader rejects before any frame claim.
pub const ENOMEM: i64 = 12;

/// NET-01 (ADR-112): net_info(rdi = selector) -> value.
/// Grant-gated like the frame pipe (init may also call
/// it); unknown selector is -EINVAL, no grant is
/// -EPERM. Selectors below: link state, the tick clock
/// the service bounds operator commands by, and the
/// classed backpressure counters. Absent NIC reports
/// link=0 and zero counters, never an error, except
/// the tick selector which always answers.
pub const SYS_NET_INFO: u64 = 20;
pub const NET_INFO_LINK: u64 = 0;
pub const NET_INFO_TICK: u64 = 1;
pub const NET_INFO_RX_QUEUED: u64 = 2;
pub const NET_INFO_RX_RING_DROPS: u64 = 3;
pub const NET_INFO_TX_FULL_DROPS: u64 = 4;
pub const NET_INFO_LINK_TRANSITIONS: u64 = 5;
/// USR-03 (ADR-157): process identity. Every process
/// carries a uid in its descriptor: init and legacy/
/// supervised services are root (0), a child inherits
/// its parent's uid, and only init (root, pid 1) may
/// `spawn_as` a child under another enabled user's
/// uid. Identity stays operator-selected, never
/// authenticated: no password exists in this contract.
/// `getuid()` -> the caller's uid. `setuid(rdi = uid)`
/// is a root-only, audited transition (the kernel
/// records old/new uid); a non-root caller is `-EPERM`
/// and its uid is unchanged, and there is no way back
/// once root drops to another uid. The target must be
/// an enabled user in the mounted user table, else
/// `-ENOENT` (unknown) / `-EACCES` (disabled).
/// `spawn_as(rdi = image, rsi = grants, rdx = uid)`
/// is init/root-only and unsupervised (no service id);
/// unknown/disabled uid is `-ENOENT`/`-EACCES`, other
/// refusals mirror `spawn`. Store/VFS ops enforce the
/// caller uid against owner/mode in the kernel (root
/// bypasses mode bits; the reserved `fabric.key`
/// basename is root-only for every op); administrative
/// store ops (note, format, install-format, GPT
/// repair, user create/disable, chmod/chown) stay
/// root-only, and `STORE_USERS` check/read-as/write-as
/// may name only the caller unless the caller is root.
pub const SYS_GETUID: u64 = 21;
pub const SYS_SETUID: u64 = 22;
pub const SYS_SPAWN_AS: u64 = 23;
/// IPC-01 (ADR-162): channel endpoint authority.
/// `ipc_policy(rdi = op, rsi = channel, rdx = arg)`.
/// Every directed channel carries owner uid, group
/// gid and a 9-bit mode in the kernel: send needs the
/// write bit, recv the read bit and delegation the
/// execute bit of the caller's owner/group/other
/// class (owner precedence, root bypasses, a grant
/// alone is never enough). Ops: 0 set (arg packs
/// owner uid | gid<<16 | mode<<32; owner or root
/// only, target uid enabled and gid known), 1 get
/// (returns the same packed word; grant holder,
/// owner or root), 2 delegate (arg packs target pid
/// | kind<<32, kind 0 send copy / 1 recv transfer;
/// caller must hold the grant and the execute bit,
/// target class must hold the matching write/read
/// bit), 3 audit-drain (init/root only; returns one
/// packed kernel-recorded denial uid | channel<<16 |
/// op<<24, or 0 when empty, so init can persist it
/// through STORE_LOG). Sender uid/gid on a message
/// are kernel-stamped from the descriptor and the
/// primary group; payload claims are never trusted.
/// Policy is runtime state, not persisted: system
/// channels have fixed defaults and channel 2 is
/// established by its first receiver claim
/// (owner = claimant uid, gid = claimant primary
/// gid, mode 0o770).
pub const SYS_IPC_POLICY: u64 = 24;
#[allow(dead_code)]
pub const IPC_POLICY_SET: u64 = 0;
#[allow(dead_code)]
pub const IPC_POLICY_GET: u64 = 1;
#[allow(dead_code)]
pub const IPC_POLICY_DELEGATE: u64 = 2;
#[allow(dead_code)]
pub const IPC_POLICY_AUDIT_DRAIN: u64 = 3;
#[allow(dead_code)]
pub const IPC_DELEGATE_SEND: u64 = 0;
#[allow(dead_code)]
pub const IPC_DELEGATE_RECV: u64 = 1;
/// Overall operator net-command deadline expired
/// (NET-01): the classed reply errno, distinct from
/// the per-wait -EAGAIN.
pub const ETIMEDOUT: i64 = 110;

/// REC-01 (ADR-115): contained storage/device I/O
/// failure. The request failed, the device is degraded
/// to read-only recovery, and the caller continues;
/// distinct from -EPERM (mount refused the write
/// before any I/O) and -ETIMEDOUT (deadline expired).
pub const EIO: i64 = 5;

/// FS-01 (ADR-118): named-object capacity reached
/// (object count or the packed record region). The
/// mutation appended nothing; deleting or shrinking
/// an object makes room.
pub const ENOSPC: i64 = 28;
/// USR-02 (ADR-155): mode bits / disabled identity
/// deny the operator-selected user.
pub const EACCES: i64 = 13;
/// VFS-01 (ADR-154) path refusal classes.
pub const EEXIST: i64 = 17;
pub const ENOTDIR: i64 = 20;
pub const EISDIR: i64 = 21;
pub const ENOTEMPTY: i64 = 39;
