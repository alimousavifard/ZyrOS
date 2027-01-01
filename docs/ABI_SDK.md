# ZyrOS ABI & SDK (AD-09)

The user/kernel contract is **frozen at ABI v0.31**
(ADR-107, appended by ADR-112, ADR-113, ADR-115,
ADR-116, ADR-118, ADR-119, ADR-120, ADR-122, ADR-124,
ADR-140, ADR-150, ADR-152, ADR-154, ADR-155,
ADR-157, ADR-158, ADR-159, ADR-160 and ADR-161).
USR-05 appends no syscall number: it adds
`STORE_USERS` subops 13-20 (groups and group
permissions). LOG-01
appends no syscall number: it adds the
`STORE_LOG` (14) op to `store` (persistent
system log, init-only). SVC-02 appends
no syscall number: it adds the `STORE_UNITS`
(13) op to `store` (persisted service units,
init-only). USR-03 appends `getuid` (21), `setuid`
(22, root-only audited transition) and `spawn_as`
(23, init/root-only) and makes the store ops
enforce the caller descriptor uid against
owner/mode in the kernel (root bypasses,
`fabric.key` root-only, administrative ops stay
init/root-only). USR-02 appends no syscall number: it adds the
`STORE_USERS` (12) op to `store` (users and file
owner/mode; identity is operator-selected,
never authenticated). VFS-01 appends
no syscall number: it adds the `STORE_FS_VFS` (11) op
to `store` (directories/paths, init-only). STO-19 appends no
syscall number: it adds the `STORE_FS_PUT_BIG` (9) and
`STORE_FS_GET_BIG` (10) ops to `store` (multi-sector
named objects, init-only). STO-17 appends no syscall number:
it adds the `STORE_GPT_REPAIR` (8) op to `store`
(consent-gated primary-GPT repair, init-only). STO-07
appends no syscall number: it adds
the `STORE_INSTALL_FORMAT` (7) op to `store`
(consent-gated journaled data-partition format,
init-only). STO-01 appends no syscall number: it adds
the `STORE_FORMAT` (6) op to `store` (confirmed
format/repair of a recovery mount, init-only).
FAB-02 appends no syscall number: it adds the
`NODE_OP_FABRIC` (4) selector to `node`, returning
the binary 40-byte fabric inventory summary to init
or the running netsvc process. AGT-01 appends
no syscall number: it adds the `NODE_OP_AGENT` (3)
selector to `node`, formatting the agent
cycle/diagnosis/action/audit line plus tracked service
pids in the same 256-byte frame. D-01 appends no
syscall number: it adds the `NODE_OP_DEVICE` (2)
selector to `node`, formatting the native
device-model inventory line in the same 256-byte
frame. FS-01 appends no syscall
number: it adds named-object ops to `store` and the
`ENOSPC` errno (below). USR-01 appends no syscall
number either: it adds
the init boot-flags slot (below) and typed SDK
wrappers for the existing init-only numbers, so the
Rust init (`userspace/init`) runs entirely on the SDK. The single source of truth is the
`zyros-abi` crate (`crates/zyros-abi`): the kernel and
every ring-3 program compile against the same
constants, so the two sides cannot drift. The
`zyros-abi` package version tracks the ABI minor
(`0.31.0` for ABI v0.31, ADR-126); every append
bumps the package version and this document
together.

## Version numbers (REF-06, ADR-128)

Four distinct numbers; do not conflate them:

| Number | Value | Source of truth |
|---|---|---|
| Kernel package | `0.4.1` | root `Cargo.toml` |
| ABI protocol | v0.31 | `ABI_VERSION_MAJOR/MINOR` in `crates/zyros-abi/src/numbers.rs` |
| `zyros-abi` package | `0.31.0` | `crates/zyros-abi/Cargo.toml` (tracks ABI minor) |
| Entry ABI | v1 | `ENTRY_ABI_VERSION` in `crates/zyros-abi/src/numbers.rs` |

## Compatibility rules

- **Append-only.** Syscall numbers, errno values and
  argument conventions never change meaning. New
  capability appends a number (bumping the minor
  version) or versions its arguments, as `net_status`
  did in NW-04.
- A breaking change requires a new major version and
  a new ADR; it is never a silent edit.
- `crates/zyros-abi/tests/abi_compat.rs` pins the
  whole frozen table from outside the crate. Changing
  any pinned value fails that test first, by design.

## Entry ABI v1

A program starts at `_start(pid, magic)` with
`rdi = pid`, `rsi = process magic`, `rsp = STACK_TOP`,
no argv/envp/auxv. The loader publishes the magic at
`DATA_VA` (`0x401000`) and the pid at `DATA_VA + 8`;
`sdk::verify_entry` checks both slots against the
registers before anything else runs. Init's data page
additionally carries the boot-flags word at
`DATA_VA + INIT_BOOT_FLAGS_OFFSET` (+48, ABI v0.15):
bit `INIT_BOOT_FLAG_DEMO` selects the bounded
validation script, clear is the operational operator
loop; `sdk::init_boot_flags` reads it. Every other
process reads the zero its loader left there.

## Syscall convention

`int 0x80` (`SYSCALL_VECTOR`): rax = number,
rdi/rsi/rdx = arguments, rax = result. Failures
return `-errno` with the frozen errno values
(`EPERM` 1, `ENOENT` 2, `ESRCH` 3, `ECHILD` 10,
`EAGAIN` 11, `ENOMEM` 12, `EFAULT` 14, `EBUSY` 16,
`EINVAL` 22, `EPIPE` 32, `ENOSYS` 38,
`ETIMEDOUT` 110, `EIO` 5, `ENOSPC` 28). Pointer
arguments are copy-in/out through writable NX leaves
only: a message in rodata is rejected, so copy
constants into a RW buffer first. IPC messages are at
most `IPC_MSG_BYTES` (128) bytes; channels are gated
by per-process grants (`CHAN_CONSOLE_OUT` 0,
`CHAN_CONSOLE_IN` 1 are the well-known pair).

| # | Name | Arguments |
|---|---|---|
| 0 | `exit` | rdi = code |
| 1 | `write` | rdi = ptr, rsi = len up to 256, kernel-chunked (console) |
| 2 | `yield` | — |
| 3 | `getpid` | — |
| 4 | `sleep` | rdi = ticks |
| 5 | `spawn` | rdi = image id (init) |
| 6 | `wait` | rdi = pid (init) |
| 7 | `send` | rdi = channel, rsi = ptr, rdx = len |
| 8 | `recv` | rdi = channel, rsi = ptr, rdx = cap |
| 9 | `svc_status` | rdi = service id (init) |
| 10 | `opcmd` | operator command path (init) |
| 11 | `kill` | rdi = pid (init) |
| 12 | `power` | rdi = shutdown/reboot (init) |
| 13 | `store` | rdi = op, note write/read + FS-01 named objects (init) |
| 14 | `node` | rdi = ptr, rsi = cap 256, rdx = selector 0 health / 1 status / 2 device (init) |
| 15 | `net_send` | frame pipe, grant-gated |
| 16 | `net_recv` | rdx = deadline ticks |
| 17 | `net_status` | rdi = version, rsi = selector |
| 18 | `net_mac` | grant-gated |
| 19 | `svc_control` | rdi = op, rsi = service id (init) |
| 20 | `net_info` | rdi = selector (link/tick/queues/drops), grant-gated |

Init-only syscalls refuse other callers with
`-EPERM`; grants refuse ungranted channels and the
network pipe the same way. The kernel never trusts a
pointer: every copy validates the caller's leaves.

FS-01 `store` ops (ABI v0.16, ADR-118): `STORE_FS_PUT`
2, `STORE_FS_GET` 3, `STORE_FS_LIST` 4,
`STORE_FS_DELETE` 5 over a writable 256-byte
(`FS_BUFFER_BYTES`) buffer at rsi, rdx = input
length. Put input is `[name_len u8][name][data]`
(name 1..=16 bytes, first `[a-z0-9]`, rest
`[a-z0-9._-]`; data 0..=192 arbitrary bytes) and
returns the data length; get/delete input is the
name (get copies data to the buffer start and
returns its length, delete returns 0); list takes
rdx = 0 and copies `name:len` entries joined by
single spaces. At most 8 objects share the packed
record region; capacity refusal is `-ENOSPC`,
recovery/read-only mount `-EPERM`, missing object
`-ENOENT`, storage quota `-EAGAIN`. Put/delete
append and flush before returning, like the note.

STO-01 `store` op (ABI v0.20, ADR-124):
`STORE_FORMAT` 6, init-only, no buffer arguments
(rsi/rdx must be 0). Only a recovery mount (corrupt,
unsupported-version, read-only) may be formatted:
every slot is erased and flushed, then a fresh
record (seq/boot 1, new node identity) is written
and flushed before returning 0. Writable, fresh and
absent mounts refuse `-EPERM`; contained device
failure is `-EIO`/`-ETIMEDOUT` and format may be
retried. The operator surface requires the exact
`format confirm` line; bare `format` only prompts.

STO-07 `store` op (ABI v0.21, ADR-140):
`STORE_INSTALL_FORMAT` 7, init-only, rsi = ptr to the
8-byte identity confirmation suffix, rdx = 8. Only a
ready install plan with the exact consent suffix and a
none/intent journal executes the two-header-sector
journal inside the data partition before returning 0.
Blocked plan or wrong suffix refuses `-EPERM` zero-write;
already-formatted or corrupt journal refuses `-EBUSY`
zero-write; contained device failure is
`-EIO`/`-ETIMEDOUT` and consent may retry the intent.
The operator surface is the exact
`install INSTALL ZYROS <suffix>` line.

STO-17 `store` op (ABI v0.22, ADR-150):
`STORE_GPT_REPAIR` 8, init-only, rsi = ptr to the
8-byte identity confirmation suffix, rdx = 8. Only a
ready backup-recovered plan with the exact repair
consent executes the entry-copy/flush/header/flush/
readback sequence before returning 0. Blocked plan or
wrong suffix refuses `-EPERM` zero-write; an already
valid primary refuses `-EBUSY` zero-write; contained
device failure is `-EIO`/`-ETIMEDOUT` and consent may
retry. The operator surface is the exact
`repair-gpt REPAIR GPT <suffix>` line.

STO-19 `store` ops (ABI v0.23, ADR-152):
`STORE_FS_PUT_BIG` 9, init-only, buffer
`[name_len u8][name][total_len u16 LE]`, total_len
1..=3840. The payload is the deterministic generated
pattern (byte i = name[0] + i*31 + (i>>8), wrapping);
chunk sectors are written and flushed first, the v4
header record last, flushed and read back before
returning total_len. Capacity/name collisions refuse
`-ENOSPC`, recovery mounts `-EPERM`, contained device
failure `-EIO`/`-ETIMEDOUT` with the previous last-good
intact. `STORE_FS_GET_BIG` 10 takes the name and, after
exact chain CRC validation, copies
`[total_len u16 LE][total_crc u32 LE][chunk_count u8]`
to the buffer and returns total_len; missing is
`-ENOENT`, a torn chain `-EIO`. Operator surface:
`fs putbig <name> <len>` / `fs getbig <name>`.

VFS-01 `store` op (ABI v0.24, ADR-154):
`STORE_FS_VFS` 11, init-only, buffer
`[subop u8][path_len u8][path][payload]`. Paths are
absolute, at most 63 bytes and 4 components, each a
valid object name; `/` is list/stat only and legacy
flat objects appear in the root. Subops: 1 mkdir,
2 rmdir (empty only), 3 list (payload optional
child-offset byte; output `[returned_count u8]` then
whole `name:kind:size` entries, page until count 0),
4 stat (`kind:size`), 5 rename (payload new path,
same directory), 6 put (payload data), 7 get,
8 delete, 9 putbig (payload `total_len u16 LE`),
10 getbig (7-byte header). Mutations append one v5
record and flush before returning (putbig chunks
first, header last). Refusals: `-EPERM`
non-init/read-only, `-EINVAL` bad path/shape,
`-EEXIST`, `-ENOENT`, `-ENOTDIR`, `-EISDIR`,
`-ENOTEMPTY`, `-ENOSPC`, `-EAGAIN` quota, `-EIO`
torn chain/device failure. Operator surface:
`fs mkdir|rmdir|stat <path>`, `fs mv <from> <to>`
(codes 48-51); put/get/rm/ls/putbig/getbig also
accept absolute paths.

USR-02 `store` op (ABI v0.25, ADR-155):
`STORE_USERS` 12, init-only, buffer
`[subop u8][arg_len u8][arg][payload]`. Arg is a user
name (create/disable), an absolute path
(chmod/chown/check/read-as/write-as/meta) or empty
(list). Subops: 1 create (payload optional home path,
empty provisions `/home/<name>`; returns uid), 2 list
(payload optional offset byte; output
`[returned_count u8]` then whole
`uid:name:home:enabled|disabled` entries), 3 disable
(built-ins refuse `-EACCES`), 4 chmod (payload mode
u16 LE, 0..=0o777), 5 chown (payload owner name),
6 check (payload `[access u8][user name]`; returns
1 allow / 0 deny), 7 read-as (payload user name;
output `[0][data]` small or `[1][7-byte big header]`,
denied `-EACCES`), 8 write-as (payload
`[name_len u8][user name][data]`; enforced in the
same append, new files owned by the user mode 644),
9 meta (`uid:mode`, mode three octal digits). Root
bypasses mode bits, disabled users are denied
everything, ancestors need execute, at most 6 users
(including built-in root 0 and operator 1) and 12
metadata entries. Mutations append one v6 record
and flush before returning. Operator surface:
`user create|list|disable`, `fs chmod|chown`,
`as <user> read|write <target> [text]` (codes 52-58).

USR-03 process uid (ABI v0.26, ADR-157): every
process descriptor carries a uid (init/legacy
services root 0, children inherit, `spawn_as` fixes
an enabled user's uid at spawn). `getuid()` returns
it; `setuid(uid)` is a root-only audited transition
(non-root `-EPERM`, unknown `-ENOENT`, disabled
`-EACCES`, no way back after dropping). Store/VFS
ops enforce the caller uid: read/stat/list/meta
need read access, existing-file writes need write
access, create/delete/rename/mkdir/rmdir need
write+execute on the parent, new paths are owned
by the caller (644/755), listings hide unreadable
children, and `fabric.key` is root-only for every
op. Note/format/install-format/GPT-repair and user
create/disable/chmod/chown stay init/root-only;
check/read-as/write-as may name only the caller
unless root. Operator surface: `spawn-as <user>`
(code 74) runs the uid-probe image under that uid.

USR-04 password authentication (ABI v0.27,
ADR-158): `STORE_USERS` subops 10 passwd
(init/root, salted iterated SHA-256 digest in
record v7), 11 auth (init only; uid or
`-EACCES`/`-ENOENT`/`-EAGAIN` must-set), 12
secret-next (next console line unechoed, code
78). Shell `login|logout|passwd` codes 75-77.

SVC-02 service units (ABI v0.28, ADR-159):
`STORE_UNITS` (13) subops 1 define (arg unit
name, payload owner uid/image/policy/max
restarts/dependency name; kernel validates
owner enabled, image in {1,2,8,9,11}, dependency
exists, no self-dependency/cycle, unique name),
2 list (count byte plus
`name:owner:image:policy:restarts:autostart:dep:last_exit`
entries), 3 set-autostart, 4 record-exit.
Init-only; mutations append one v8 record and
flush before returning. SDK wrapper
`sdk::store_units`. Shell `service ...` is
operator code 79.

LOG-01 system log (ABI v0.29, ADR-160):
`STORE_LOG` (14) subops 1 append (payload
level/source/message; kernel sanitizes the
message to `[a-z0-9._-]` truncated to 20 bytes)
and 2 list (level filter, 255 = all; count byte
plus `seq:boot:level:source:msg` entries).
Init-only; append is one v9 record flushed
before returning. SDK wrapper `sdk::store_log`.
Shell `log [tail <n>] [info|warn|error]` is
operator code 80, root/operator sessions only.

USR-05 groups (ABI v0.30, ADR-161): `STORE_USERS`
subops 13 group-create (arg group name, returns
gid), 14 group-list (payload offset byte; output
`[returned_count u8]` then whole
`gid:name:members:primary` entries, uids
comma-joined or `-`), 15 group-add / 16
group-remove / 17 group-primary (arg user name,
payload group name; removing a primary group is
`-EACCES`, root membership is fixed), 18 chgrp
(arg path, payload group name), 19 meta-group
(`uid:gid:mode`; subop 9 `uid:mode` unchanged),
20 groups-of (arg user name;
`primary_gid:additional_csv_or_-`). At most 8
groups including built-in root/operator; legacy
records synthesize a personal group per user
(gid == uid) until an explicit group op or chgrp
materializes record v10. Access is
owner/group/other precedence; new non-root paths
default to the caller's primary gid.
Administration (13, 15-18) is init/root-only;
14/19/20 serve last-good. Operator surface:
`group list|create|add|remove|primary`,
`fs chgrp` (codes 81-82); shell `groups`,
`chmod`, `chgrp` (codes 83-85).

IPC-01 endpoint authority (ABI v0.31, ADR-162):
`ipc_policy(op, channel, arg)` (24). Every channel
carries owner uid/gid/mode; send/recv/delegate need
the write/read/execute bit of the caller's
owner/group/other class on top of the grant (root
bypasses, mode denial `-EACCES`). Op 0 set (arg
owner | gid<<16 | mode<<32, owner/root only), 1 get
(same packed word), 2 delegate (arg target pid |
kind<<32, 0 send copy / 1 recv transfer; execute
bit plus target-class bit required), 3 audit-drain
(init/root only, packed denial or 0). Sender
uid/gid are kernel-stamped. SDK wrapper
`sdk::ipc_policy`.

## SDK

Enable the `sdk` feature of `zyros-abi` for typed
wrappers. Each wrapper is exactly one syscall — no
allocation, no hidden state, no extra gates — so
syscall accounting matches hand-written code.

```rust
#![no_std]
#![no_main]
use core::panic::PanicInfo;
use zyros_abi::sdk;

static mut BUFFER: [u8; 8] = *b"rust-ok\n";

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop { core::hint::spin_loop(); }
}

#[no_mangle]
pub extern "C" fn _start(pid: u64, magic: u64) -> ! {
    if !sdk::verify_entry(pid, magic) || sdk::getpid() != pid {
        sdk::exit(90);
    }
    // SAFETY: single-threaded entry; BUFFER is this
    // program's own RW page.
    let message = unsafe { &*core::ptr::addr_of!(BUFFER) };
    if sdk::write_console(message) != Ok(message.len()) {
        sdk::exit(94);
    }
    sdk::exit(0);
}
```

Wrappers today: `exit`, `getpid`, `write_console`,
`yield_now`, `sleep`, `send`, `recv`, `net_send`,
`net_recv`, `net_mac`, `net_info` (NET-01),
`verify_entry`, plus `raw_syscall` for deliberate
probes and `Error::decode` for the `-errno`
convention. USR-01 adds the init-only wrappers
`spawn`, `wait`, `svc_status`, `opcmd`, `kill`,
`power`, `store_write_note`, `store_read_note`,
`node_line`, `svc_control`, `net_status` and
`init_boot_flags` over the existing frozen numbers.
STO-01 adds `store_format` (the caller owns the
explicit-confirmation duty). FS-01 adds
`store_fs_put`, `store_fs_get`,
`store_fs_list` and `store_fs_delete`, STO-19 adds
`store_fs_put_big`/`store_fs_get_big`, VFS-01
adds `store_fs_vfs`, USR-02 adds `store_users` and
USR-03 adds `getuid`, `setuid` and `spawn_as`
over the
caller-supplied 256-byte buffer
(the kernel enforces the caller uid, USR-03);
negative results decode to `Error`, so a
refused spawn can never be mistaken for a pid.
`userspace/hello`, `userspace/oksvc`,
`userspace/netsvc`, `userspace/uidprobe` and
`userspace/init` are the
living examples; all run entirely on the SDK.
