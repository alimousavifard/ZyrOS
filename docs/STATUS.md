## IPC uid authority (IPC-01, ADR-162, candidate)

Every directed channel carries owner uid, group
gid and a 9-bit mode in the kernel; a grant alone
is never enough (send = write bit, recv = read
bit, delegation = execute bit, owner/group/other
precedence, root bypasses, unknown/disabled uid
denied, membership from the persistent group
table, never from arguments or payload). Fixed
endpoints: console-out root/root 622, console-in
root/root 622, channel 3 root/root 660; channel 2
is established by its first receiver claim
(owner = claimant uid, gid = claimant primary
gid, mode 770) and later claims never move the
owner. Policy is runtime state, re-established
after reboot from persisted users/groups. Sender
uid/gid are kernel-stamped on every message.
ABI v0.31 `ipc_policy` (24: set owner/root-only,
get, delegate send-copy/recv-transfer with
execute-bit and target-class checks, audit-drain
init/root-only); mode denial is `-EACCES`, grant
denial stays `-EPERM`. Denials enter a bounded
4-entry kernel audit ring plus `[RT-IPC-DENY]`
serial records; init drains the ring after
`spawn-as` into the persistent log as warn/perm
`ipc_deny_<uid>`. Init geometry and demo IPC
counters unchanged. Acceptance after exact-commit
CI; guest proof `scripts/test_ipc_guest.py` passes
locally (owner/group/other, delegation, audit
log, reboot) and its CI wiring rides the pending
manual workflow package.

## Groups and group permissions (USR-05, ADR-161, candidate)

Persistent groups (at most 8 including built-in
root/operator) in record v10 between the user and
metadata tables (member/primary masks over
append-only user indices, monotonic gid, unique
name; validator rejects duplicate gid/name, bad
built-ins, unknown-user masks, primary not subset
of member, a user without exactly one primary,
root outside the root group, metadata with unknown
gid, even with repaired CRC; v10 always carries
password/unit/log tails, possibly empty; older
kernels class v10 unsupported). Legacy records
synthesize one personal group per user (gid == uid);
user creation alone does not materialize the table
(packed-region bound), explicit group ops and
`chgrp` do. Access is owner/group/other precedence
on target and ancestors; root bypasses, disabled
denied, `fabric.key` root-only; new non-root paths
default to creator uid + primary gid. ABI v0.30
`STORE_USERS` subops 13-20 (group-create/list/add/
remove/primary, chgrp, meta-group `uid:gid:mode`,
groups-of); administration init/root-only, root
membership fixed, removing a primary refused.
Operator `group ...` / `fs chgrp` (codes 81-82);
shell `groups`, `chmod`, `chgrp` (codes 83-85,
owner-or-root, non-root chgrp only to own groups);
stat reports `uid= gid= mode=`. Init text 12 -> 14
pages, frame claim 25 -> 27, Buddy delta
133/117/101, ELF page quota 18, frame quota 27,
mapped-bytes quota 68 KiB, ELF file cap 80 KiB.
Acceptance after exact-commit CI; guest proof
`scripts/test_groups_guest.py` passes locally
(allow/deny, shell, reboot, torn, legacy) and its
CI wiring rides the pending manual workflow
package.

## Persistent system log (LOG-01, ADR-160, candidate)

Bounded log ring (at most 6 entries: monotonic
seq, boot counter, level info/warn/error, source
kernel/boot/login/service/perm/install, sanitized
message at most 20 bytes `[a-z0-9._-]`) in record
v9 after the v8 unit table (password/unit tables
possibly empty; older records decode zero
entries, older kernels class v9 unsupported;
validator rejects non-increasing seq and
unsanitized bytes even with repaired CRC; wrap
drops the oldest; a full packed region drops the
event, never the operation; a mutation that
cannot fit beside the ring evicts oldest
entries, in the limit the whole ring). The boot event
rides the boot-counter append atomically. ABI
v0.29 `STORE_LOG` (14, init-only:
append/list with level filter; kernel sanitizes
messages so no secret persists). Init emits
login ok/fail (name only), service
start/exited/failed/crash/stop, shell permission
denials, and install/repair/format success;
consent refusals stay zero-write and are not
persisted. Shell `log [tail <n>] [level]`
(operator code 80, root/operator sessions only).
Init text 11 -> 12 pages, frame claim 24 -> 25,
Buddy delta 131/115/99, ELF page quota 16, frame
quota 25, ELF file cap 72 KiB. Acceptance after
exact-commit CI; guest proof
`scripts/test_log_guest.py` passes locally and
its CI wiring rides the pending manual workflow
package.

## Service units (SVC-02, ADR-159, candidate)

Persisted service-manager units (at most 4) in
record v8 after the v7 password table (possibly
empty password table; older records decode zero
units, older kernels class v8 unsupported). ABI
v0.28 `STORE_UNITS` (13, init-only:
define/list/set-autostart/record-exit; the kernel
validates owner enabled, image in the fixed
spawnable set {once/fault/ok/waiter/hello} with
fixed init grants, dependency exists, no
self-dependency/cycle, unique name). Shell
`service define|list|status|start|stop|restart|
enable|disable` (operator code 79): root any
unit, other sessions only their own (dependency
chain included), list visible to all, denial
spawns/writes nothing. Init supervises inline:
dependency first, short-lived units waited on
with bounded on-failure restarts (backoff
min(2<<n,16), at most 3) and persisted exits,
long-running ok/waiter pid-tracked with
kill+wait+record-exit stop; autostart at
operator-loop entry on production boots only
(demo accounting untouched). Init text 9 -> 11
pages, frame claim 21 -> 24, Buddy delta
130/114/98, ELF mapped-bytes quota 60 KiB.
Acceptance after exact-commit CI; guest proof
`scripts/test_service_units_guest.py` passes
locally and its CI wiring rides the pending
manual workflow package.

## Password authentication and login (USR-04, ADR-158, candidate)

Salted iterated SHA-256 password digests persist
in record v7 (8-byte salt, 16-byte truncated
digest, 4096 rounds, constant-time verify; older
kernels class v7 unsupported). Shell `login` sets
the session user only on success, `su` requires
the target password unless root, `passwd` prompts
new+confirm, `logout` returns to operator; legacy
users without a digest class must-set; 3 failures
lock login/su for 5 commands. The password line
is kernel secret-line mode: no echo, no checksum
log, never in history or the record. ABI v0.27
(`STORE_USERS` subops 10-12), operator codes
75-78. Acceptance after exact-commit CI; guest
proof `scripts/test_login_guest.py` passes locally
and its CI wiring rides the pending manual
workflow package.

## Process uid (USR-03, ADR-157, candidate)

Every process descriptor carries a uid (init and
legacy/supervised services root, children inherit,
only init/root `spawn-as <user>` fixes another
enabled uid at spawn; root `setuid` is audited,
non-root refused, no way back). Store/VFS syscalls
enforce the caller uid against owner/mode in the
kernel (read/write/create/delete/rename/mkdir,
listings hide unreadable children, `fabric.key`
root-only, administrative ops init/root-only,
check/read-as/write-as may name only the caller
unless root; identity operator-selected, never
authenticated). ABI v0.26 (`getuid`/`setuid`/
`spawn_as` 21-23), operator code 74, uid-probe
image 14; the single store append is owner-aware
(second writer `-EAGAIN`). Init geometry and the
demo counters are unchanged. Acceptance after
exact-commit CI; guest proof
`scripts/test_uid_guest.py` passes locally and
its CI wiring rides the pending manual workflow
package.

## Interactive shell (SHL-01, ADR-156, candidate)

An operator shell session in init over the VFS-01
tree: prompt with user and cwd, pwd/cd/ls/cat/
echo>file/mkdir/rmdir/rm/mv/stat/whoami/su/history/
help/exit, relative paths resolved lexically
against the cwd, USR-02 mode enforcement for the
session user (identity operator-selected, never
authenticated; root bypasses). Serial and PS/2 feed
the same console line surface. Operator codes
59-73, no new syscall. Init text grew 6 -> 9 pages:
frame claim 18 -> 21, Buddy delta 127/111/95, ELF
mapped-bytes quota 40 -> 48 KiB. Acceptance after
exact-commit CI; guest proof
`scripts/test_shell_guest.py` passes locally and
its CI wiring rides the pending manual workflow
package.

## Users and owner/mode (USR-02, ADR-155, candidate)

A v6 record carries a user table (at most 6 users
including built-in root/operator) and a metadata
table (at most 12 owner/mode entries) after the
directory table: create/list/disable users with
provisioned homes, chmod/chown, and mode-bit
enforcement on the operator `as <user> read|write`
surface (identity is operator-selected, never
authenticated; no passwords). Legacy files default
to root 644/755. Every mutation is one flushed
whole-record append; a torn append falls back to
the previous tables. ABI v0.25 `STORE_USERS`,
operator codes 52-58. Init text grew to 6 pages:
frame claim 17 -> 18, Buddy delta 124/108/92.
Acceptance after exact-commit CI; guest proof
`scripts/test_users_guest.py` passes locally and
its CI wiring rides the pending manual workflow
package.

## Directories and paths (VFS-01, ADR-154, candidate)

A v5 record carries a directory table (up to 12
entries) after the small entries and big descriptor:
absolute paths up to 63 bytes / 4 components, mkdir,
rmdir-empty, list (paginated, whole entries), stat,
same-directory rename, small+big files in
directories, legacy flat objects in the root, flat
surface root-scoped. Every mutation is one flushed
whole-record append; a torn append falls back to the
previous table. ABI v0.24 `STORE_FS_VFS`, operator
codes 48-51. Init frame claim 16 -> 17 (rodata grew
a page), Buddy delta 123/107/91. Acceptance after
exact-commit CI; guest proof
`scripts/test_vfs_guest.py` passes locally and its CI
wiring rides the pending manual workflow package.

## Guest-proof verification (STO-20, ADR-153, candidate)

Every storage/hardware guest proof now passes locally
against the serial ISO: GPT, ESP FAT/bootloader, install
plan/format, data store, identity, backup GPT, AHCI and
NVMe read-only and format, GPT repair, capacity, big
object, PCI, boot panel, UEFI (256M/512M) and keyboard.
Running them exposed real defects, now fixed: shutdown
accounting had no partitioned/session store shapes,
AHCI/NVMe MMIO was unmapped under the Limine HHDM (BAR
leaves are now installed in retained table frames),
NVMe queue bases were not page-aligned (`CSTS.CFS`),
format-boot records carried `boot_count=0` and vanished
on reboot, and the shutdown invariant rejected session
stores. The CI wiring for all proofs plus the Clippy
ratchet is prepared as `docs/CI_WORKFLOW_BUNDLE.diff`
for the owner to apply (ADR-133); records stay candidate
until the first green exact-commit run on `main`.

## Multi-sector named objects (STO-19, ADR-152, candidate)

One big object up to 3840 bytes (8 chunk sectors x 480)
coexists with the packed small objects: v4 descriptor in
the packed-region tail, chunks written and flushed
before the header record, header flushed and read back,
span allocation never overwrites last-good or live
chunks, torn chain classed corrupt with last-good
serving. ABI v0.23 `STORE_FS_PUT_BIG`/`STORE_FS_GET_BIG`,
operator codes 46/47, generated-pattern payload.
Legacy records decode unchanged. Acceptance after
exact-commit CI; guest proof
`scripts/test_big_object.py` CI wiring rides the
pending manual workflow package.

## Store capacity scaling (STO-18, ADR-151, candidate)

Consent format records slot capacity in the journal
header (partition sectors minus headers, capped 1024),
erases every recorded slot, and mount/scan/append wrap
at that capacity on virtio, AHCI and NVMe with armed
windows sized to match. Legacy zero-field headers mount
as exactly 16 slots, never widened; out-of-range or
disagreeing recorded capacities are corrupt and block
writes. Legacy raw store and demo counters unchanged.
Acceptance after exact-commit CI; guest proof
`scripts/test_store_capacity.py` CI wiring rides the
pending manual workflow package.

## Primary GPT repair (STO-17, ADR-150, candidate)

A ready backup-recovered layout (primary invalid, backup
fully validated and cross-checked) can repair the primary
GPT behind the exact `repair-gpt REPAIR GPT <suffix>`
line (code 45, ABI v0.22 `STORE_GPT_REPAIR`) on virtio,
AHCI and NVMe: entry sectors copy to LBA 2.., flush,
reconstructed header written at LBA 1 last, flush,
readback header byte-exact plus entries CRC. Writes stay
inside LBA 1..2+entry-array-sectors (session window on
AHCI/NVMe); MBR/ESP/data/reserved/backup never written.
Wrong suffix/blocked refuses `-EPERM` zero-write, valid
primary `-EBUSY`; power loss before the header stays
backup-recoverable and repair is idempotent; success
allows format consent in the same boot. Acceptance after
exact-commit CI; guest proof `scripts/test_gpt_repair.py`
CI wiring rides the pending manual workflow package.

## NVMe consent-gated install format (STO-16, ADR-149, candidate)

The NVMe session now carries bounded single-block Write
+ Flush behind an armed write window enforced at the
sink (header sectors + store slots during the consent
format, store slots only once mounted; GPT/ESP/reserved
never writable, hard write budget, latched classified
failures, Flush only with a volatile write cache). The
exact consent command on an NVMe plan (installed only
with no virtio or AHCI plan) runs the STO-07 journal
sequence, provisions the STO-09 identity and mounts the
store in the same boot; later boots mount a formatted
NVMe store under the STO-08/09 identity rules with boot
append and note/object writes bounded inside the data
partition. Wrong suffix, blocked, recovered, formatted
and corrupt states refuse zero-write. Acceptance after
exact-commit CI; guest proof
`scripts/test_nvme_format.py` (wrong suffix
byte-identical, consent format window, reboot identity
reuse and note persistence) CI wiring rides the pending
manual workflow package.

## AHCI consent-gated install format (STO-15, ADR-148, candidate)

The AHCI session now carries bounded single-sector
WRITE DMA EXT + FLUSH CACHE EXT behind an armed write
window enforced at the sink (header sectors + store
slots during the consent format, store slots only once
mounted; GPT/ESP/reserved never writable, hard write
budget, latched classified failures). The exact consent
command on an AHCI plan (installed only with no virtio
plan) runs the STO-07 journal sequence, provisions the
STO-09 identity and mounts the store in the same boot;
later boots mount a formatted AHCI store under the
STO-08/09 identity rules with boot append and
note/object writes bounded inside the data partition.
Wrong suffix, blocked, recovered, formatted and corrupt
states refuse zero-write; NVMe stays read-only.
Acceptance after exact-commit CI; guest proof
`scripts/test_ahci_format.py` (wrong suffix
byte-identical, consent format window, reboot identity
reuse and note persistence) CI wiring rides the pending
manual workflow package.

## NVMe GPT/ESP/install-plan discovery (STO-14, ADR-147, candidate)

GPT validation (including backup recovery), ESP/FAT
inspection, bootloader verification and install-plan
streaming now run over bounded read-only NVMe sector
reads through the shared sector-read source; the
virtio/AHCI paths and demo counters are unchanged.
NVMe reads run in an enabled session with a hard read
budget, latched classified failures (mid-scan failure
discards the plan fail-closed) and the controller shut
down on close. Boot records mirror the virtio records
with `source=nvme` and `class=nvme-readonly`; the NVMe
disk is never mounted or written, and the exact consent
command refuses zero-write `class=nvme-readonly` when
no virtio or AHCI plan exists (priority virtio, AHCI,
NVMe). Acceptance after exact-commit CI; guest proof
`scripts/test_nvme_readonly.py` (ready plan, consent
refusal, corrupt twin, byte-identical) CI wiring rides
the pending manual workflow package.

## NVMe read-only data path (STO-13, ADR-146, candidate)

First NVMe function (class 01/08) on bus 0: BAR0
decoded bounded, BAR0 page proven present via HHDM
before any MMIO access, memory+bus-master enabled
with INTx disabled, CAP validated (NVM command set,
4 KiB page, depth capped at 16). Two Buddy DMA frames
claimed/retained only when a controller exists
(diskless accounting exact); admin queue bring-up,
Identify Controller/Namespace 1 (512-byte sectors
only, other formats classified), one I/O queue pair,
single-block Read of LBAs 0/1 polled with classified
status, controller shut down after. Boot record
`[INFO] nvme class=ok ... model=.. serial=..
capacity_sectors=.. boot=protective-mbr+gpt
writes=refused`; no write command exists in the
driver and the NVMe disk is not mounted. Acceptance
after exact-commit CI; guest proof
`scripts/test_nvme_readonly.py` CI wiring rides the
pending manual workflow package.

## AHCI GPT/ESP/install-plan discovery (STO-12, ADR-145, candidate)

GPT validation (including backup recovery), ESP/FAT
inspection, bootloader verification and install-plan
streaming now run over bounded read-only AHCI sector
reads through a shared sector-read source; the virtio
path and demo counters are unchanged. AHCI reads run in
a started session with a hard read budget, latched
classified failures (mid-scan failure discards the plan
fail-closed) and the port stopped on close. Boot
records mirror the virtio records with `source=ahci`
and `class=ahci-readonly`; the AHCI disk is never
mounted or written, and the exact consent command
refuses zero-write `class=ahci-readonly` when no virtio
plan exists. Acceptance after exact-commit CI; guest
proof `scripts/test_ahci_readonly.py` (ready plan,
consent refusal, corrupt twin, byte-identical) CI
wiring rides the pending manual workflow package.

## AHCI read-only data path (STO-11, ADR-144, candidate)

First AHCI function on bus 0: BAR5/ABAR decoded bounded,
ABAR page proven present via HHDM before any MMIO read,
memory+bus-master enabled with INTx disabled, PI ports
scanned for DET=3/IPM=1 and ATA signature. One Buddy DMA
frame claimed/retained only when an ATA port exists
(diskless accounting exact); IDENTIFY DEVICE and
single-sector READ DMA EXT of sectors 0/1 through slot 0,
bounded polling, classified timeouts, port stopped after.
Boot record `[INFO] ahci class=ok ... model=..
capacity_sectors=.. boot=protective-mbr+gpt
writes=refused`; no write command exists in the driver
and the AHCI disk is not mounted. Acceptance after
exact-commit CI; guest proof
`scripts/test_ahci_readonly.py` CI wiring rides the
pending manual workflow package.

## Backup GPT recovery (STO-10, ADR-143, candidate)

A protective-MBR disk whose primary GPT header or entry
array fails validation is discovered through the backup
GPT at the last LBA: same bounded parser mirrored
(my/alternate LBA, entry array after the usable range),
cross-checked against readable primary alternate-LBA and
disk GUID (`backup-mismatch` refuses), boot record
`gpt=backup-recovered class=<primary class>`. ESP, plan
and journal flow proceed as from a valid primary,
including mounting an existing formatted store under
STO-08/09 identity rules; consent format execution is
refused zero-write (`class=gpt-recovered`) until the
primary is repaired. Both copies invalid keeps the
primary class and byte-identical refusal; valid primary
takes no extra reads. Dispatcher context unchanged.
Acceptance after exact-commit CI; guest proof
`scripts/test_backup_gpt.py` CI wiring rides the pending
manual workflow package.

## Store identity provisioning (STO-09, ADR-142, candidate)

A ready plan with a formatted, identity-matching journal
classifies the mounted store identity in the mount scan:
provision (empty or torn-only store; the boot append
persists the plan identity as the node identity,
boot_count 1), reuse (verbatim, never rewritten), mismatch
and duplicate (fail closed read-only, appends refused,
disk unchanged) and unsupported (FIX-02 rule). The consent
format provisions in the same boot. Legacy/fresh identity
generation and demo counters unchanged; classification
state lives in the static install workspace, dispatcher
context unchanged. Acceptance after exact-commit CI; guest
proof `scripts/test_store_identity.py` CI wiring rides the
pending manual workflow package.

## Data-partition store mount (STO-08, ADR-141, candidate)

A ready plan with a formatted, identity-matching journal
mounts the append-slot named-object store at
`data.first_lba + 2`, bounded by the partition end; every
write sink translates through checked `slot_lba`, legacy
disks keep `0..16`, and unformatted/intent/corrupt journals
stay refused. Recovery is the legacy scan at the offset and
boot_count increments across reboots. The consent format now
erases the 16 store slots between durable intent and the
first committed header (stale records cannot resurrect;
interruption stays intent) and mounts fresh in the same
boot. Dispatcher context unchanged at 11048 bytes; region
bounds and mount scan live in the static install workspace.
Acceptance after exact-commit CI; guest proof
`scripts/test_data_store.py` CI wiring rides the pending
manual workflow package.

## Consent-gated journaled install format (STO-07, ADR-140, candidate)

First destructive installer step, bounded to the two header
sectors inside a ready plan's data partition. Boot classifies
the journal read-only (`none`/`intent`/`formatted`/`corrupt`);
only the exact `install INSTALL ZYROS <suffix>` operator line
(code 44, ABI v0.21 `STORE_INSTALL_FORMAT`) executes:
intent A, flush, committed B, flush, readback, committed A,
flush, readback, with write LBAs bounds-checked at the sink.
Wrong suffix/blocked plan and formatted/corrupt journal refuse
zero-write; intent completes at its generation after power
loss; re-format is refused. GPT/ESP/reserved never written,
general store stays refused, no filesystem or mount yet.
Dispatcher context 10856 -> 11048 bytes; the plan
builder and journal sector live in the registered 2704-byte
install workspace, off the bootstrap stack (owner CI log:
32104 bytes headroom vs the 32 KiB gate, calibration samples
passing, so the LAPIC icount narrowing was reverted).
Acceptance after exact-commit CI; guest proof CI wiring rides
the pending manual workflow package. The isolated LAPIC
calibration profile failed three consecutive hosted runs at
this head while the normal-boot probe passed; ADR-069 was
amended to a discarded 16 ms warmup plus two 16 ms measured
gaps at the unchanged 3%/5% requirements.

## Streamed install-plan inputs (STO-06, ADR-139, candidate)

Install-plan inputs now stream over all 128 GPT entries
during the mount scan into a bounded builder (class counts,
ESP/data candidates, fixed range array, running digest; no
stored records), so >4-partition layouts can be ready.
Microsoft Reserved / BIOS boot classify as `reserved`
(counted in identity, never block, never targeted);
unknown types still block and `partition-list-truncated`
means only an incomplete scan. Identity canonical form is
v2 (count after tuples; values differ from STO-05). The
first ESP is tracked wherever it sits, so ESP inspection
works beyond the four-partition report. Still dry-run
only, writes refused, media byte-identical. Acceptance
after exact-commit CI; guest proof CI wiring rides the
pending manual workflow package.

## Target identity and dry-run install plan (STO-05, ADR-138, candidate)

Read-only install-plan evaluation after STO-04: GPT disk GUID
(required non-zero) and partition type/unique GUIDs feed an
FNV-1a target identity over capacity, layout and bootloader
facts; ready only with the full partition list, exactly one
ESP with verified FAT32/bootloader, exactly one data
partition of at least 64 MiB and no unknown partitions, else
classed blockers with `confirm=none`. Future steps are
enumerated, never executed; the consent model (exact phrase
plus identity suffix) is host-tested with no guest command,
and acceptance still yields `execution=unavailable-dry-run`.
Writes stay refused and media byte-identical. Identity is
non-cryptographic; partition-level separation on one
virtio-blk disk only. Acceptance after exact-commit CI; guest
proof CI wiring rides the pending manual workflow package.

## ESP bootloader verification (STO-04, ADR-137, candidate)

Read-only fixed-path `EFI/BOOT/BOOTX64.EFI` verification after
STO-03 ESP inspection: case-insensitive 8.3 component lookup
through bounded, loop-checked directory chains (64 clusters),
file streamed under a bounded plan (at most 16 MiB, exact chain
length with terminal EOC, classed truncated/extra/free/bad/range
stops), FNV-1a 64-bit digest over exactly the directory size, and
PE/COFF validation (MZ, bounded e_lfanew, PE signature, machine
0x8664, PE32+ optional header, sane size_of_image, subsystem 10)
reported in one bounded `[INFO] ESP boot ...` record. Missing or
invalid loader is a classed record; writes stay refused and the
disk stays byte-identical either way. Digest is integrity
evidence, not Secure Boot authenticity. No mount, general file
API, LFN decoding, AHCI/NVMe data path or physical-hardware
claim. Acceptance after exact-commit CI; guest proof CI wiring
rides the pending manual workflow package.

## ESP/FAT inspection (STO-03, ADR-136, candidate)

Read-only FAT32 inspection of the first reported ESP inside the
STO-02 partitioned mount: BPB validated against the GPT partition
size (geometry, FAT/data layout with checked arithmetic, active-FAT
selection), root directory listed through a bounded, loop-checked
FAT chain (64 clusters), LFN entries counted not decoded, first four
sanitised 8.3 entries reported in one bounded `[INFO] ESP ...`
record. Invalid FAT is a classed record; writes stay refused and
the disk stays byte-identical either way. No mount, file read API,
subdirectory descent, AHCI/NVMe data path or physical-hardware
claim. Acceptance after exact-commit CI; guest proof CI wiring
rides the pending manual workflow package.

## GPT partition discovery (STO-02, ADR-135, candidate)

Read-only GPT discovery during the store mount scan: a legacy store
disk (record magic) or fresh disk takes the unchanged path with no
extra reads; any other protective-MBR disk has its primary GPT
validated (header/entry CRC32, bounded 128-entry/16 KiB array
streamed sector by sector, range and overlap checks) and reported
in one bounded `[INFO] GPT ...` record. Valid or invalid, the store
mounts `mount=partitioned`: appends, format and identity minting
refuse classed and the disk stays byte-identical. No partition
filesystem mount, backup-GPT recovery, AHCI/NVMe data path or
physical-hardware claim. Acceptance after exact-commit CI; guest
proof CI wiring rides the pending manual workflow package.

## QUAL-01 — Kernel Clippy quality (ADR-133, proposed)

Kernel Clippy measured for the first time on
`5b51be8`: 436 diagnostics including one hard error
(reversed empty range in the stack-window audit,
WORKERS=0 operationally), which alone blocked wiring
kernel Clippy into CI. Error fixed, every safely
mechanical warning class fixed in kernel and
memory-core, cfg-only bindings/re-exports gated or
scoped-allowed with reasons, intentional forget/Store*
names scoped-allowed. Diagnostics 436 -> 286; plain
build warnings 285 -> 252, all dead_code (host-model
and feature-profile code, not deletable without losing
MODEL coverage). New ratchet gate
`scripts/check_kernel_clippy.py` +
`docs/kernel-clippy-baseline.json` fails on any error,
new lint code, or count increase; CI step ships as a
manual workflow package (App cannot push workflows),
not claimed CI-enforced until applied. No behavior,
ABI or console change. Acceptance after exact-commit
CI.

## UEFI disk boot (ADR-134, candidate)

File-only GPT/ESP disk image with the normal serial kernel, Limine
configuration and x64 fallback loader; no raw disk writes and no
installer. Direct ACPI RSDP handoff without the legacy 16-byte scan
alignment assumption (checked spans and checksums retained), zone plans
128 -> 256, and an exact-signature, fail-closed takeover of a masked
firmware LAPIC timer. Local q35 + OVMF evidence at 256/512 MiB (and
1/4 GiB) reaches production init, answers health/device, reports absent
data storage and exits cleanly. Acceptance requires the UEFI gate
(`scripts/check-uefi.sh`) in exact-commit CI; not a physical-hardware
compatibility claim.

## PCI controller inventory (candidate)

Bus-zero PCI enumeration once before virtio setup, publishing AHCI,
NVMe and xHCI counts plus the first slot/function/packed ID per class
in at most four serial records. Bounded at 768 configuration reads; no
BAR access, DMA or configuration-data writes, and no data drivers.
Local q35 guests report the chipset AHCI and, with extra controllers,
NVMe and xHCI, with absent data storage and clean shutdown. Acceptance
requires the focused guest proof in exact-commit CI; secondary buses
and physical hardware remain out of scope.

## Early boot panel (candidate)

Optional 480x144 framebuffer panel during Limine handoff showing
memory-map and ACPI discovery status when no serial terminal is
available. Metadata chain and the full pitched surface are validated
fail-closed before any store; clipped volatile writes, no retained
framebuffer pointer, unsupported displays skip. Local q35 evidence
checks screendump pixels with standard VGA and the skip path without
VGA. Acceptance requires the panel guest proof in exact-commit CI and
hardware-access review; no runtime graphics claim.

## Local PS/2 keyboard (candidate)

Opt-in `ZYROS_SCENARIO=keyboard` build: single PS/2 operator input
source on q35, COM1 output-only, serial remains the default. Read-only
status/data port access with a bounded per-pass budget, fail-closed
decode that invalidates damaged edits instead of submitting shortened
commands, and recorded input provenance. Anyone controlling the local
keyboard has full operator rights; no authentication, USB or physical
hardware claim. Local guest proof covers present and absent i8042.
Acceptance requires the keyboard guest proof in exact-commit CI.

## SEC-01 — Fabric/network security (ADR-132, accepted `5b51be8`)

External-review fixes: Fabric wire v2 signs
sender+recipient+random session+sequence;
`sender == own_id` reflection and wrong-recipient
frames rejected; session establishment is
challenge-response (Hello learns nothing, Proof
echoing a fresh challenge establishes), so captured
frames cannot replay after receiver restart and a
rebooted sender re-proves instead of lockout. No
compiled-in key: operator `fabric key <64 hex>`
(code 43) provisions the pre-shared key into the
persistent store (reserved `fabric.key`, fs surface
refuses it); `fabric` without a key is refused.
Netsvc HMAC-DRBG (RDRAND, else TSC/tick/MAC)
randomizes TCP ISNs/client port, DNS id/source
port, DHCP xid and fabric entropy. No ABI change,
remote Observe only, still no encryption or
enrollment. Acceptance after exact-commit CI.

## INT-01 — Intelligence Core foundation (ADR-131, accepted `0d513e3`)

Deterministic planner over the AGT-01 diagnosis:
goal `maintain-node-health`, six registered tools
(only `restart-service` has a side effect and it
requires ack/heartbeat confirmation), bounded plans
with rationale classes, structural plan validation
and atomic policy preflight before any side effect.
Bounded 32-event episodic memory records diagnoses,
denials, queued/confirmed/failed restarts and
escalations; a remedy that already failed for the
same service+cause is escalated to the operator
(`remedy-failed`) instead of repeated, recurrence
after a confirmed remedy is named. Operator `agent`
line gains `plan=/mem=/tools=6`; `[RT-AGENT]` gains
plan/why/mem. No ABI change, no new authority, no
language model yet. AGENT static 3256 -> 4664 bytes.
Acceptance after exact-commit CI.

## NET-03 — DHCP + DNS in netsvc (ADR-130, accepted `dec5443`)

Operator `dhcp` (41) runs one bounded DORA
exchange in ring-3 netsvc and applies the lease
(address/mask/gateway/DNS) to the service
configuration; `dns <name>` (42) resolves one A
record through the configured server (static
slirp defaults before any lease). Mask-based
next-hop selection replaces the fixed /24 +
gateway; `net status` reports the leased
address. Retransmits inside one overall deadline
per command (2048 dhcp / 1024 dns ticks), classed
ok/timeout/refused/absent results. Kernel
`src/net.rs` gains DHCP/DNS codecs and classed
drops; guest proof `scripts/test_dhcp_dns_guest.py`
(host peer as DHCP+DNS server, lease applied,
A answer via leased server, NXDOMAIN classed).
Netsvc grew to 11 segment pages (claim 20, frame
quota 17 -> 20); ELF memory quota raised
32 -> 40 KiB. No DHCP renewal/persistence, no
DNS caching/CNAME/EDNS, no IPv6. Acceptance after
exact-commit CI; CI wiring of the guest proof
needs the manual workflow package.

## NET-02 — bounded TCP in netsvc (ADR-129, accepted `b496d6f`)

First TCP: operator `tcp` echo listen window
(port 7779, at most 1024 echoed bytes) and
`tcp <ipv4>:<port>` client exchange (fixed 32-byte
pattern, verified echo), both in ring-3 netsvc over
the kernel frame pipe. Single connection, MSS 512,
window 1024, in-order only, tracked SYN/data/FIN
retransmit every 128 ticks, one 3072-tick overall
deadline, classed result ok/timeout/reset/absent.
Kernel `src/net.rs` gains the TCP segment codec and
classed drops; guest proof
`scripts/test_tcp_guest.py` (raw-Ethernet host peer,
forced SYN-ACK retransmit, client echo, bounded
timeout window). No socket API, DHCP, DNS or IPv6.
Acceptance after exact-commit CI; CI wiring of the
guest proof needs the manual workflow package.
TCP grew init text to 4 pages (INIT_FRAMES 14 -> 15,
buddy delta +1) and netsvc to 8 segment pages
(frame quota 16 -> 17); serial production proof
passes with buddy_delta=89.

## Reliability stage 3 — REF-01..06 (ADR-128, accepted `e41150c`)

Behavior-preserving refactors: orchestrator phases
split (`mod.rs` 4920 -> 171 lines + `phases.rs`),
schedpol/unified geometry and snapshot splits via
`#[path]` re-export, central storage next-record
builder, behavioral state-transition test, ABI
version table. Function-size limits remain (see
ADR-128). Accepted on main `e41150c`.

## Reliability stage 2 — REL-01..04 (ADR-127, accepted `52616f2`)

Independent agent ack arms, central service registry,
memory boundary matrix, fabric test stabilization.
Toolchain/release gate is a manual workflow package,
not yet applied. Acceptance after exact-commit CI.

## Release 0.4.1 — reliability and correctness

STO-01 accepted `5ebd780`, FIX-AGT-01..04
accepted `818bc3c`, FIX-MEM-01/FIX-STO-01
accepted `082ef44`, FIX-CI-01 applied `72735e0`
with exact-commit CI green on the new
device-model and guest-proof steps; kernel
package version bumped to `0.4.1` for this
checkpoint. Live QEMU ISO only, not an
installer; see release notes. Honest limits
unchanged from 0.4.0: Fabric authentication and
replay guard only (public test key,
trust-on-first-use, no encryption, remote
Observe only); the agent's only action is a
policy-bounded supervised restart, now confirmed
by ack/heartbeat before completion; RAM support
is 64 MiB to 4 GiB; format erases only the 16
storage slots (no secure erase, no backup).

## FIX-MEM-01 / FIX-STO-01 / FIX-CI-01 — reliability stage 1 rest (accepted `082ef44` / `72735e0`)

[ADR-126](decisions/ADR-126-reliability-stage1-rest.md)
documents the rest of the v0.4.1 stage-1 fixes:
memory-core zone-planner tests bind the regions
array before `SliceMap` (23 temporary-borrow sites
Rust 1.85.1 rejected); storage seq/boot counters
are checked on every append (exhaustion refuses
classed, never wraps to invalid 0; fs answers
`-ENOSPC` `class=exhausted`, boot append skipped
degraded); `zyros-abi` package synced to ABI
v0.20 (`0.20.0`). FIX-CI-01 device-model + guest
proof CI wiring applied in `72735e0`; exact-commit
CI green. Accepted on main `082ef44` (PR #70)
and `72735e0`.

## FIX-AGT-01..04 — agent reliability (accepted `818bc3c`)

[ADR-125](decisions/ADR-125-agent-reliability-fixes.md)
documents the fixes for the external-review agent
defects on 0.4.0: `diagnose_cycle` skips
policy-denied candidates and recovers the first
allowed service (skipped denials audited once per
structured `DiagnosisKey`, which now covers cause,
health, generation and denial provenance); a restart
is `Completed` only after the spawned incarnation's
start ack (net/kill) or first heartbeat (ok) inside
512 ticks, with timeout/exit failing closed and late
acks consumed as dropped; evidence manifests seal
the real task/service/generation/pid/state/cause/
decision/ticks/policy/counters. Agent static state
1920 -> 3112 bytes, registry updated. Device-model
host tests and the agent guest proof cover the new
behavior; accepted on main `818bc3c` after
exact-commit CI green (PR #69).

## STO-01 — disk recovery (accepted `5ebd780`)

[ADR-124](decisions/ADR-124-disk-recovery-format.md)
documents STO-01: operator `format` only prompts;
the exact `format confirm` erases and reinitialises
a recovery mount only (corrupt/unsupported-version/
read-only), healthy disks refuse so identity is
never reset, ABI v0.20 `STORE_FORMAT`. Booting
without a disk is a degraded boot (`mount=absent`,
identity unknown, classed storage refusals, console
and services keep running, clean shutdown) instead
of the old `store-absent` halt. Guest proof
`scripts/test_storage_recovery_guest.py` passes
locally (corrupt format + reboot persistence +
healthy refusal + no-disk degraded); dispatcher
context 10848 -> 10856 bytes (completed-format
counter), inventory registry updated; accepted on
main `5ebd780` after exact-commit CI green
(PR #68).

## Release 0.4.0 — first agent, first Fabric link, memory ceiling fixed

AGT-01 accepted `238f04c`, FAB-01 accepted
`6eeaa58`, MEM-01 accepted `77d8524`, FAB-02
accepted `49b98cb`, each after exact-commit CI
green; kernel package version bumped to `0.4.0`
for this release checkpoint. Live QEMU ISO only,
not an installer; see release notes. Honest
limits: Fabric authentication and replay guard
only (public test key, trust-on-first-use, no
encryption, remote Observe only); the agent's
only action is a policy-bounded supervised
restart; RAM support is 64 MiB to 4 GiB.

## FAB-01/FAB-02 — authenticated two-node Fabric link (accepted `6eeaa58` / `49b98cb`)

[ADR-121](decisions/ADR-121-fabric-two-node-link.md)
and [ADR-122](decisions/ADR-122-fabric-on-native-node.md)
document the Fabric link: HMAC-SHA-256-authenticated,
nonce-replay-guarded UDP frames, fixed inventory
summary, policy-gated remote Observe only, running
on the native node via operator `fabric` (bounded
netsvc listen window, ABI v0.19 `NODE_OP_FABRIC`)
with a two-QEMU-node proof. No encryption,
enrollment, or always-on Fabric runtime yet.

## MEM-01 — RAM sizes above 256 MiB (accepted `77d8524`)

[ADR-123](decisions/ADR-123-memory-size-support.md)
documents MEM-01. External review reproduced the
>256 MiB boot failure (`[RT-SKIP]
class=buddy-capacity`, no init/console); root cause
was Buddy metadata sized for exactly 65,536 frames.
Free-block slots 65,536 -> 1,048,576 and bitmap
2,048 -> 16,384 words cover 4 GiB; reservation and
critical-mapping capacities 1,024 -> 8,192 follow
the larger kernel image (one record/mapping per
image page). Registry capacities and Python pins
updated. Supported RAM is 64 MiB to 4 GiB; above
4 GiB the explicit capacity fallback remains until
a dynamic metadata arena exists. BSS grows ~15 MiB,
so 64 MiB boots report 11,759 usable frames.
Local evidence: reproduced at 512 MiB before the
fix; `scripts/test_memory_sizes.py` clean at
64M/256M/512M/4G (health frames 11,759 / 60,911 /
126,447 / 1,043,948, terminal clean, exit 33);
Python 851 OK; metadata pass; fmt pass; serial
production clean. RAM-size proof is local/manual
until Mimo's manual `ci.yml` package; exact-commit
CI (34 profiles) is the gate.

## AGT-01 — first real agent (accepted `238f04c`)

[ADR-120](decisions/ADR-120-first-agent.md)
documents AGT-01. The operational agent cycle (every
128 ticks, never in validation) observes the D-01
native inventory plus supervisor health/status,
diagnoses the most important stopped/degraded
service with pure device-model logic (`diagnose` /
`agent_policy`, host-tested), and restarts it only
inside policy: operator intent is never overridden
(`operator-intent` denial), at most 2 agent restarts
per service per boot, 512-tick cooldown, dependency
gate, and the epoch/nonce `evaluate_policy` gate
(power rule-denied; spawn/storage/network fail
closed). Execution is supervisor `control(Start)`
plus the pending-spawn machinery; the restarted
service's ack is kernel-consumed and init resyncs
tracked pids from the agent line before lifecycle/
power commands. Every diagnosis change, denial,
allowed restart and completion emits `[RT-AGENT]`
and appends to the bounded 16-event audit log with
denial provenance and an evidence manifest.
Operator `agent` (code 35) via ABI v0.18
`NODE_OP_AGENT` (3); help gains `agent` (+6 bytes),
console pins 977 -> 983, 983 -> 989. Agent state is
its own registered static workspace (`agent-state`,
1920 bytes, 27 registered objects, 99.66% BSS).
Attribution for the staleness/provenance/manifest
design inputs is in ADR-119/ADR-120; no specific
external mechanism is used. Limits: one native QEMU
node, no planner/model/memory/Fabric/managed agent;
the only action is a supervised restart; audit is
in-memory only.
Local evidence: format all 3 workspaces; Python 851
(incl. agent cross-layer contract; error audit 730
sites / 143 classes); device-model cargo test 11 +
freestanding check; ABI cargo test 1+3; 14 unique
MODEL steps standalone (process 64, timer_lifecycle
205, unified 29, runtime 20) + layout 2; metadata
pass; ELF segment audit pass; footprint+inventory
(27 objects, 99.66% BSS); serial production clean
(ticks=3616, dispatches=751, buddy_delta=88);
agent guest proof (`scripts/test_agent_guest.py`)
clean: operator-stop denial audited, netsvc Failed
after budget exhaustion, autonomous policy-gated
restart (`restart-queued` -> `restarted svc=4`),
`agent`/`status` show net running with restarts=1,
clean shutdown. Not run locally: present-NIC demo
(local watchdog/slirp limit, as before; agent
correctly absent in validation); device-model host
tests are not in CI until Mimo's manual `ci.yml`
package. Exact-commit CI (34 profiles) is the gate.

## Release 0.3.0 — stabilization and device model

D-01 accepted: merged to `main` as `ee9d121` with
exact-commit CI green; kernel package version
bumped to `0.3.0` for this release checkpoint.
Live QEMU ISO only, not an installer; see release
notes. FS-01 accepted at `c8884ab`.

## D-01 — device model and native inventory (accepted `ee9d121`)

[ADR-119](decisions/ADR-119-device-model.md)
documents D-01. New allocation-free `no_std` crate
`crates/zyros-device-model` (workspace member, kernel
dependency, model v0.1 append-only) defines Node,
Device, Identity (id 0 = FIX-02 recovery, reported
never re-minted; identity is not authority),
Inventory (bounded 12 devices / 8 workloads,
validated, health rollup where absent optional
devices and idle/stopped workloads do not degrade
the node, capability union), Health, Capability,
Policy, Workload (generation = start count), Task,
ExecutionResult and AuditEvent. The kernel builds
the native inventory from actual live state at the
call: identity/boot from the store record, RAM
frames, virtio-blk presence + FIX-02 mount health
(storage-write capability only on writable mounts),
COM1, LAPIC, single BSP, virtio-net presence/link
(absent = absent device, no network capability),
and the five supervised services with live
state/generation/restarts. Operator `device`
(code 34) in Rust init is served by ABI v0.17
selector `NODE_OP_DEVICE` (2) on the init-only
`node` syscall, formatted by the model crate into
the 256-byte frame (full-width identity/boot/RAM
fit untruncated, host-pinned); help gains `device`
(+7 bytes), console pins 970 -> 977, 973 -> 983.
Policy/task/audit are design only: epoch+nonce
staleness guard, denial provenance (policy
epoch/hash) and evidence manifest are defined and
host-tested in the pure model, with attribution in
ADR-119; no kernel gate enforces policy and no task
executes through the model yet. No managed agent,
Fabric transport or wire format.
Local evidence: format all 3 workspaces, 14 unique
MODEL steps standalone (process 64, storage 12,
unified 29, timer_lifecycle 205) + pm_clock/layout,
ABI cargo test (1+3, sdk 2+4), device-model cargo
test 7 + freestanding check, Python 850 (incl.
device cross-layer contract; error audit 727 sites
/ 141 classes with the new node-device invariant
site), metadata/license (92 packages) pass,
footprint+inventory (26 objects, 99.66% BSS),
serial production clean with `device` inventory
asserted from live state (ticks=3617,
dispatches=738, buddy_delta=88), no-NIC demo clean
(console 977, min_headroom=14920). Not run locally:
present-NIC demo (local watchdog/slirp limit, as
before); device-model host tests are not in CI
until Mimo's manual `ci.yml` package (wired in
dev-check/DEVELOPMENT; kernel build compiles the
crate in every profile). Exact-commit CI
(34 profiles) is the gate.

## FS-01 — general persistent storage: named objects (accepted)

FS-01 accepted: merged to `main` as `c8884ab`,
version `0.2.0`. ARCH-01 + PERF-12 accepted: merged
to `main` as `f6c047a`.

[ADR-118](decisions/ADR-118-fs-named-objects.md)
documents FS-01. Named objects (small files) live
inside the existing append-slot record: a v3 record
packs up to 8 objects (names 1..=16 bytes
`[a-z0-9][a-z0-9._-]*`, data 0..=192 arbitrary
bytes, 404-byte shared packed region at sector
bytes 108..512) and every put/delete is the same
crash-safe whole-state append + flush as a note
write, so torn appends fall back to last-good
objects/identity/note/boot together and boot/note
appends preserve objects. Object-free records stay
v2 (demo and note-only disks byte-compatible with
older kernels; deleting the last object returns to
v2); a v3 disk is intact-unknown-version to an older
kernel, served read-only recovery under FIX-02.
ABI v0.16 appends `store` ops put/get/list/delete
(2..=5, 256-byte buffer) and `ENOSPC` 28, no new
syscall number; SDK gains `store_fs_*` wrappers.
Operator `fs put/get/ls/rm` (codes 30..=33) in Rust
init with classed replies (`fs: stored/missing/
refused/busy/full/error`); help gains `fs` (+3
bytes), moving derived console pins 967 -> 970 and
973 -> 976 exactly and no other demo count.
Refusals mirror the note: shape/buffer, mount/model
class (recovery `-EPERM` with exact mount logged,
capacity `-ENOSPC`, missing `-ENOENT`), RES-01
storage quota `-EAGAIN` (put by data bytes, delete
by name bytes, get/list read quota), contained
device failure `-EIO`/`-ETIMEDOUT` with read-only
degradation; nothing appends on refusal. Dispatcher
context 9976 -> 10848 bytes (packed region +
in-flight append kind), inventory registry updated.
Local evidence: format all workspaces, 14 unique
MODEL steps standalone (storage 9 -> 12, process 64,
unified 29, timer_lifecycle 205) + pm_clock/layout,
ABI cargo test (1+3, sdk 2+4), Python 849 (incl.
FS cross-layer contract), metadata/license/
memory-core pass, footprint+inventory (26 objects,
99.66% BSS), serial guest proof
`scripts/test_fs_guest.py` (put/get/ls/rm +
overwrite, reboot persistence same identity
boot_count 2, torn-append degraded last-good,
corrupt/unsupported recovery refusal with disk
byte-unchanged, clean shutdowns), storage fault
injection write+flush contained, quota guest
(32/16 writes, 128/32 reads, rejects 48 exact),
serial production clean (buddy_delta=88), no-NIC
demo clean both boots (console 970/976,
buddy_delta=104, bootstrap headroom 41,168 >=
32,768). Not run locally: present-NIC demo (local
watchdog/slirp limit, as before). Exact-commit CI
(34 profiles) is the gate.

## ARCH-01 + PERF-12 — module split and perf gate (accepted)

USR-01 accepted: merged to `main` as `e6ac6e8`,
version `0.2.0`.

[ADR-117](decisions/ADR-117-arch-split-perf-gate.md)
documents ARCH-01 + PERF-12. ARCH-01 is a
behavior-preserving split: `src/process.rs`
6,759 -> 2,727 lines plus six `#[path]` submodules
under `src/process/` (lifecycle, spawn, elf, ipc,
supervisor, operator) re-exported at the root, so both
`MODEL=src/process.rs` host steps and every
`crate::process::...` path are unchanged;
`unified_guest/mod.rs` 4,852 -> 1,001 plus recovery,
dispatcher, validation and production submodules,
with `CONTEXT` staying in `mod.rs` so the inventory
symbol suffix is unchanged. No record, count, reply,
accounting or checker pin changed; Python source
audits read the owning submodule. PERF-12 adds
`scripts/perf_gate.py` + `docs/perf-baseline.json`:
`[RT-PERF]`/`[RT-PHASE]` count metrics gated at
calibrated baseline + ~10% (ring drains +~25%), tick
metrics only at PERF-05 phase budgets / tick cap /
generous console bound, production total ticks
ungated (scripted idle). Calibrated on local QEMU
8.2.2, 3 runs each: validation dispatches 573-574,
trace 98,610 exact, ticks 602-607; production
dispatches 729 exact, trace 47,726 exact, console
tick 10-12. Local/manual until CI wiring (exact step
in ADR-117; recalibrate on the CI runner class
first). Local evidence: format all workspaces, 14
unique MODEL steps standalone (process 64, unified
29, timer_lifecycle 205) + pm_clock/layout, Python
848 (incl. 9 perf-gate tests), metadata,
footprint+inventory (26 objects, 99.66% BSS,
unchanged), serial/demo/unified-isolated/
user-process profile builds, no-NIC demo clean x3
(final bootstrap headroom 41,568), serial production
clean x3 (buddy_delta=88), perf gate PASS on all six
calibration logs, FAIL on synthetic regressed and
missing-record logs. Not run locally: present-NIC
demo (local watchdog/slirp limit, as before).
Exact-commit CI (34 profiles) is the gate.

## USR-01 — Rust init in userspace (accepted)

REC-01 accepted: merged to `main` as `46e8e1a`,
version `0.2.0`.

[ADR-116](decisions/ADR-116-rust-init-userspace.md)
documents USR-01. Init (pid 1) is now the Rust
`userspace/init` program (image 13, not spawnable),
loaded by the kernel at boot through the same
`parse_elf` per-process quota path as a spawned ELF
and entered through entry ABI v1; the hand-written
assembly init blob and the kernel-written reply
slots are removed. One ELF serves both scenarios via
the ABI v0.15 boot-flags slot (validation script vs
operational operator loop); the SDK gains typed
wrappers for the existing init-only syscalls, so
FIX-07 signed spawn handling is structural. The
syscall sequence, operator replies, FIX-05..08 /
SVC-01 / NET-01 / REC-01 behaviors and demo pins are
unchanged (init syscalls 168, console 39/973,
`elf_loads=6`); the only accounting delta is init's
compiled frame claim 10 -> 14, moving every Buddy
delta +4 (validation 104/120, operational 88/104),
pinned exactly in checkers and fixtures.
Cross-layer contract tests parse the Rust init
semantically (18 tests). Local evidence: format all
workspaces, ABI cargo test (1+3, sdk 2+4) + layout 2,
15 MODEL steps (timer_lifecycle 205, process 64,
runtime 20, unified 29, storage 9), Python 839,
metadata/license/memory-core/platform pass,
footprint+inventory pass (26 objects, 99.66% BSS
coverage, unchanged), no-NIC demo clean
(terminal=clean, buddy_delta=104, bootstrap final
headroom 41232), serial production clean
(buddy_delta=88, svc stop net -> status/health/ping
`net: stopped`, note write/read, spawn, clean
shutdown), storage fault injection write+flush
contained, isolated sample builds (user-process,
unified-sched, buddy-page-table). Not run locally:
present-NIC demo (attempted; local watchdog/slirp
tick-cap, as before). Exact-commit CI (34 profiles)
is the gate.

## REC-01 — error recovery completion (accepted)

TEST-01..03 accepted: merged to `main` as `656fe29`,
version `0.2.0`.

[ADR-115](decisions/ADR-115-error-recovery-completion.md)
documents REC-01. A stalled heartbeat service
(oksvc, operational scenario) is no longer a retained
halt: the watchdog records `[RT-SVC-STALLED]
retained=0 action=restart`, kills with class
`heartbeat-missing`, the supervisor budget/backoff
decides Restart vs Failed, the kernel reaps the
zombie itself and respawns after backoff as
`spawn=auto` without writing init's return register;
operator stop/restart/start during auto-restart
Backoff wins, a refused auto-respawn marks Failed
and `svc start` recovers, and init `wait_slot`
accepts `-ECHILD` for a kernel-reaped incarnation.
Storage/device I/O failure (error completion, submit
refusal, deadline expiry) is contained: head request
abandoned and counted, last-good record never
advanced or acknowledged, DMA bounce frame not
recycled, writable mount degrades to read-only with
last-good reads still served and later appends
refused classed, recovery mounts keep exact
Corrupt/UnsupportedVersion state, init wakes `-EIO`/
`-ETIMEDOUT` and replies `note: error`, and a failed
stop-flush completes power stop degraded. First
console-line IPC refusal drops one line classed,
second blocking net-recv waiter refuses `-EBUSY`,
second deferred operator kill refuses `-EAGAIN`.
ABI v0.14 appends `EIO=5`; `store_io_failures` joins
the `[RT-RESULT]` evidence with an exact degraded
accounting shape; dispatcher context 9920 -> 9976
bytes registered. Classification audit: 722 fail
sites, 140 classes, contained classes asserted
non-halting. Local evidence: format all workspaces,
ABI cargo test + layout 2, 15 MODEL steps
(timer_lifecycle 205, process 64, storage 9, unified
29, runtime 20), Python 837, metadata/license/
memory-core/platform pass, footprint+inventory pass
(26 objects, 99.66% BSS coverage), serial production
clean (ticks=3606), demo no-NIC clean (bootstrap
final headroom 42112), storage fault injection
write+flush contained with clean shutdown, quota
guest exact 48 rejects, stability boot-loop 3 /
idle 5 s / mixed / churn clean. Not run locally:
present-NIC demo, isolated profiles; stall
auto-restart is host-model proven, not yet
guest-injected (no operator injection path).
Exact-commit CI (34 profiles) is the gate.

## TEST-01..03 — stability validation, guest quota boundary, cross-layer contracts (accepted)

FIX-05..08 accepted: merged to `main` as `6eaf422`,
version `0.2.0`.

[ADR-114](decisions/ADR-114-test-stability-quota-contracts.md)
documents TEST-01..03. Stability suites now judge
parsed replies, not marker presence: health identity
constant within a boot, idle uptime gains at least
half the idle duration, mixed ping must be 4/4 with
netsvc running and uptime increasing, churn
spawn/reap/buddy bounds, and boot-loop node id
persists with boot count +1 per boot on the shared
disk; the reproduced identical-uptime and 0/4-ping
false passes are regression tests.
`scripts/test_quota_guest.py` drives the storage
quotas to their exact guest boundary (32 writes /
128 reads per 1024 ticks admitted, rest `note: busy`,
recovery after the window; operational checker takes
the exact expected storage-reject count, all other
quota counters stay zero-pinned). Host quota boundary
tests now cover reach/exceed/recover for every class.
`tests/test_cross_layer_contracts.py` pins
kernel↔init, supervisor↔init, quota↔userspace,
storage↔node and SDK↔ABI contracts from both sides.
Local evidence: 15 MODEL steps (timer_lifecycle 203,
process 62), Python 837, metadata/format pass, quota
guest exact (48 rejects, ticks=5427), stability
boot-loop 3 / idle 5 s / mixed 2 / churn 3 clean,
serial production clean (ticks=3418). No kernel
behavior change, no `ci.yml` change; exact-commit CI
is the gate.

## FIX-05..08 — health/status contract, quota errnos, signed spawn, dynamic status (accepted)

NET-01 accepted: merged to `main` as `9d523b3`,
version `0.2.0`.

[ADR-113](decisions/ADR-113-health-status-contract-quota-errno-signed-spawn.md)
documents FIX-05..08, closing four cross-layer
contract bugs from the external review of `36098f6`.
ABI v0.13 appends a 256-byte node-line contract
(`NODE_LINE_BYTES`, `NODE_OP_HEALTH`,
`NODE_OP_STATUS`): `SYS_NODE` takes a selector,
health/status lines are variable-length with a
provable 256-byte bound (host tests pin long uptime,
stopped netsvc and extreme u64 fields), init accepts
any positive length up to 256, and `SYS_WRITE`
accepts up to 256 bytes with kernel chunking into
128-byte console IPC messages. Init note read/write
classify expected errnos as replies (`note: refused`
/ `note: busy` / `note: error` / `note: empty`) and
continue instead of faulting on quota refusals.
Spawn results are signed-checked before PID use:
operator `spawn` replies `spawn: error`, supervised
spawn replies `svc: error` on `-ENOMEM`/`-EAGAIN`,
and init continues. Operator `status` is formatted
live from the supervisor (state/restarts/last cause
per service, 112 bytes in the demo), and net
requests while netsvc is stopped reply
`net: stopped` (operator code 29). Demo deltas:
init syscalls 168, syscalls 560/483, resumes
528/451, console bytes 973/967. Init blob 4,084 B
demo (12 B spare) / 2,885 B production. Local
evidence: 14 MODEL steps, ABI compat 3, Python 812,
no-NIC demo clean, serial production clean including
stopped-net `ping`/`status` and a 130-byte status
line chunked 128+2, footprint/inventory OK.
Present-NIC demo and full 34 profiles are the
exact-commit CI gate. No `ci.yml` change; version
stays `0.2.0`.

## NET-01 — independent RX, deadlines, link state, Rust netsvc (accepted)

SVC-01 accepted: merged to `main` as `b688f8a`,
version `0.2.0`.

[ADR-112](decisions/ADR-112-net-independent-rx-deadlines-link-rust-netsvc.md)
documents NET-01. The dispatcher harvests inbound
frames into a bounded 16-frame kernel RX ring on
every pass, waiter or not, reposting DMA buffers in
the same drain; ring-full, TX-full and TX-link drops
are classed and counted in six appended `[RT-PERF]`
fields. Operator `ping`/`udp` carry overall
512/1024-tick deadlines (per-wait caps unchanged,
junk never resets the total) with an ETIMEDOUT-class
`timeout=N` reply field; `net status` gains
`link=N`. Link state is tracked via negotiated
`VIRTIO_NET_F_STATUS` config status (assumed-up /
absent classes otherwise), transitions recorded once
in `[RT-NET-LINK]`, down->up re-notifies RX, and
netsvc restart re-establishes with gratuitous ARP.
netsvc is migrated to Rust on the SDK (image 10,
wire behavior preserved, blob deleted, 13 frames,
quota 16); ABI v0.12 appends `SYS_NET_INFO` (20),
`ETIMEDOUT` (110) and SDK net wrappers. Demo deltas
are derived in ADR-112 (records 578/532, elf_loads
6, present resumes 527 / syscalls 559, absent
unchanged; frame totals tx=21 rx=27 drops=0). Init
blob 4,072 B demo (24 B spare) / 2,846 B production.
Context 9,928 -> 9,920 B; the RX ring is its own
24,304 B registered workspace. Local evidence:
no-NIC demo clean, serial production clean, burst
12-datagram guest proof both before and after the
`udp` command, QMP link down/up reconnect; the
present-NIC demo still reaches the local tick cap
and local slirp loses UDP echo replies, so
exact-commit CI (34 profiles, burst peer) is the
acceptance gate. No `ci.yml` change; version stays
`0.2.0`.

## SVC-01 — complete service lifecycle (accepted)

RES-01 accepted: merged to `main` as `36098f6`,
version `0.2.0`.

[ADR-111](decisions/ADR-111-service-lifecycle-complete.md)
documents SVC-01. oksvc is the production heartbeat
service (on-failure, max 3 restarts, 1024-tick period,
4096-tick stall window, kernel-consumed heartbeats,
starts before netsvc in every scenario). Every
service carries a 64-tick graceful-stop deadline;
expiry records `[RT-SVC-STOP-TIMEOUT]` and escalates
to a kill through the operator-kill machinery, with
the termination class staying operator-stop/restart
(oksvc/killsvc have no clean-stop channel, so
deadline-then-kill is their designed stop). Restart
backoff is exponential with a per-service cap
(faultsvc 4/8/16/32, others 2/4/8/16). Restart is
refused `dependency` while a dependent runs, like
stop. Operator commands cover all services
(`svc start|stop|restart <fault|ok|once|net|kill>`,
net codes/replies unchanged; fault/once execution
validation-only, production classed-refused).
Shutdown order is generic reverse-dependency
(`Supervisor::shutdown_order()`, `[5,4,3,2,1]`);
init stops tracked running services in that order
before `SYS_POWER`, whose power-stop steps use the
same order. Demo accounting moves by the derived
deltas in ADR-111 (children 31, heartbeats 1,
IPC 93/133, records 575/529); init blob 4,071 B demo
(25 B spare) / 2,845 B production, still one code
page. Context 9,856 -> 9,928 B registered in the
inventory manifest. Exact-commit CI is the
acceptance gate. No ABI or `ci.yml` change; 34
profiles; version stays `0.2.0`.

## RES-01 — complete resource quotas (accepted)

STB-01+02 accepted: merged to `main` as `ac7f0bd`,
version `0.2.0`.

[ADR-110](decisions/ADR-110-resource-quotas.md)
documents RES-01. One fixed-epoch-window quota model
(`src/quotas.rs`, covered by the existing process MODEL
host steps) keyed by stable service identity +
generation, never pid: CPU budget per service
(128 ticks/256, netsvc 192; exhaustion throttles
dispatch until the window resets, never kills, and
init/console/kernel workers are critical-exempt), IPC
queued accounting summed over generations so a restart
inherits the previous generation's queued messages,
storage note write/read request+byte quotas, net
packet quotas per direction for netsvc and through it
operator ping/UDP, a 7-child concurrent quota checked
before any frame claim (FIX-03 transactional spawn
preserved), and logging rate quotas overall in the
serial layer (Error never dropped) plus per-service
console output, all beyond the PERF-03 level cap.
Refusals are classed (`quota-*`, STB-02 resource
domain) with existing errnos; `[RT-PERF]` appends nine
quota counters (zero rejects/drops in clean boots
except the demo cap proof's one guest-visible
quota-child refusal).
Context 8,992 -> 9,856 B registered in the inventory
manifest. Exact-commit CI is the acceptance gate. No
ABI or `ci.yml` change; 34 profiles; version stays
`0.2.0`.

## STB-01+02 — stability suites, error classification (accepted)

FIX-01..04 accepted: merged to `main` as `bc04e35`,
version `0.2.0`.

[ADR-109](decisions/ADR-109-stability-suites-error-classification.md)
documents STB-01+02. Four separate stability suites
(`scripts/stability_suites.py`: boot-loop on one disk
or a seconds budget, idle, mixed operator workload,
process/service churn) each judge every boot by the
strict FIX-01 verdict plus exact reply-marker counts,
preserve a failed log and stop there;
`stability-long-run.sh` keeps its interface and
delegates to the boot-loop budget mode. The error
classification model (`src/errors.rs`, covered by the
existing unified MODEL host step) maps every `fail()`
class string by prefix to one of six domains
(Process/Service/Resource/Device/Storage/
KernelInvariant, default KernelInvariant) with one
recovery action each; `[RT-FAIL]` records gain
`domain=`. Four provably safe sites are contained
instead of halting (console echo drop, operator-line
refuse x2, spurious heartbeat refuse), each counted
and recorded as `[RT-CONTAINED]`; the remaining 722
literal halt sites are audited by domain in ADR-109
and stay halts honestly. Context 8,984 -> 8,992 B
registered in the inventory manifest. Exact-commit CI
is the acceptance gate. No `ci.yml` change; 34
profiles; version stays `0.2.0`.

## FIX-01..04 — stability, storage, spawn, health (accepted)

AD-09 accepted: merged to `main` as `803516b`,
version `0.2.0`.

[ADR-108](decisions/ADR-108-fix-stability-storage-spawn-health.md)
documents FIX-01..04, from the independent review
of `4ac936f`. The stability harness verdict is
strict (QEMU debug-exit status, `terminal=clean`,
`power_shutdown=1`, no `[RT-FAIL]`/watchdog, shared
operational checker; failed log preserved) with a
negative test for the reproduced false pass.
Storage mounts classify
fresh/healthy/degraded/corrupt/unsupported-version/
read-only; corrupt and unsupported disks enter
recovery, never mint a new identity and are never
overwritten (note writes refused classed, clean
shutdown, disk byte-identical in local proof).
Spawn frame claims are transactional: exhaustion
refuses `-ENOMEM` with full rollback at every
stage, pid committed only after the claim. Health
numeric fields are minimum-width full 64-bit
decimal, no modulo wrap. Exact-commit CI is the
acceptance gate. No `ci.yml` change; 34 profiles;
version stays `0.2.0`.

## AD-09 — ABI freeze and SDK (accepted)

AD-08 accepted: merged to `main` as `c3e8767`,
version `0.2.0`.

[ADR-107](decisions/ADR-107-abi-sdk.md) documents
AD-09. The user/kernel contract is frozen at
ABI v0.11 (append-only; breaking change needs a new
major version and ADR), `zyros-abi` aligns to
`0.11.0` and owns `DATA_VA` and the well-known
channels. The `sdk` feature adds typed wrappers
(`exit`, `getpid`, `write_console`, `yield_now`,
`sleep`, `send`, `recv`, `verify_entry`), each
exactly one gate; `hello` and `oksvc` run entirely
on the SDK with unchanged syscall totals. The
compatibility gate
(`crates/zyros-abi/tests/abi_compat.rs`) pins the
frozen table from a consumer's view, and
[ABI_SDK.md](ABI_SDK.md) documents the contract
with a complete example. Exact-commit CI is the
acceptance gate. No `ci.yml` change; 34 profiles;
version stays `0.2.0`.

## AD-08 — service lifecycle (accepted)

PERF-10+11 accepted: merged to `main` as `4ac936f`,
version `0.2.0`.

[ADR-106](decisions/ADR-106-service-lifecycle.md)
documents AD-08. Services gain an explicit `stopping`
state with recorded desired state; ABI v0.11 appends
init-only `svc_control` (start/stop/restart, manual
start resets the restart budget, classed refusals);
operator commands `svc start net` / `svc stop net` /
`svc restart net` control netsvc over the clean IPC
stop. Dependencies are explicit (`depends_on` mask;
killsvc depends on netsvc; stop refuses under a
running dependent). Every termination records a
failure class (`clean-exit`, `nonzero-exit`, `killed`,
`heartbeat-missing`, `operator-stop`,
`operator-restart`) in `[RT-SVC-EXIT]`; a heartbeat
service must beat once per run and oksvc carries a
512-tick heartbeat deadline. Shutdown stops netsvc
only when it is running. The serial production test
exercises restart/stop/refused-stop/start live.
Exact-commit CI is the acceptance gate. No `ci.yml`
change; 34 profiles; version stays `0.2.0`.

## PERF-08+09 — memory/ELF efficiency, batch RX (accepted)

PERF-06+07 accepted: merged to `main` as `1266df5`,
version `0.2.0`.

[ADR-104](decisions/ADR-104-perf-memory-elf-network-rx.md)
documents PERF-08+09. Spawn pre-zeroing is now the
exact set only: root clone, stack fill and
exact-cover ELF pages skip the redundant zero (every
byte is overwritten before first run), halving spawn
zeroing locally (validation 1,335,296 -> 663,552 B
over 326 claimed frames, 164 frames skipped).
`ElfImage` caches its page count and returns a
one-pass page plan; user copy-in/out copy per
page-chunk instead of byte-at-a-time volatile.
Frame reuse is measured in `[RT-PERF]`
(claimed/freed/high-water; validation frees all 326).
RX completions batch-harvest into held DMA buffers
in one used-ring drain (one ISR read per drain,
drops reposted with one notify, init posts the ring
with one notify instead of eight), deliver directly
DMA-to-receiver with no stack-buffer copy or
per-poll zero-init, and TX reap polls skip when
nothing is outstanding. Slirp ping evidence:
replies 4/4, polls 6, harvested 5, held depth 1
(the peer answers singly; no burst claim),
tx_reap_skips 548. No-NIC validation demo completes
locally; present-NIC still reaches the local cap at
the net phase as on the base. Inventory context
8,728 -> 8,888 B. Exact-commit CI is the acceptance
gate. No `ci.yml` change; 34 profiles; version
stays `0.2.0`.

## PERF-10+11 — runtime split, quotas, stability (accepted)

PERF-08+09 accepted: merged to `main` as `3ff2c5f`,
version `0.2.0`.

[ADR-105](decisions/ADR-105-perf-runtime-split-quotas-stability.md)
documents PERF-10+11. The PERF-04/05 trackers move
from `unified.rs` to `src/trackers.rs` (re-exported,
call sites unchanged). oksvc, the supervised
heartbeat service, migrates from a hand-laid blob to
the Rust `userspace/oksvc` program (image 8, grants,
policy and heartbeat format unchanged); console,
netsvc and the other validation services remain
blobs, netsvc migration deferred to its own package.
Per-service frame quotas (10 blob services, 16
oksvc) refuse over-quota supervised spawns `-ENOMEM`
before any frame claim; per-service IPC quotas
(oksvc 1, killsvc 2, netsvc 4 queued messages) refuse
beyond-quota sends `-EAGAIN` counted separately.
Stability: 1000 spawn/reap cycles proven in a host
test; `scripts/stability-long-run.sh` is the 1-hour
wall-clock harness (shorter proof via
`ZYROS_STABILITY_SECONDS`), not run for a full hour
here. Context 8,888 -> 8,896 B. Exact-commit CI is the acceptance gate. No
`ci.yml` change; 34 profiles; version stays `0.2.0`.

## PERF-06+07 — console/IPC batching, scheduler efficiency (accepted)

PERF-04+05 accepted: merged to `main` as `84e8d6d`,
version `0.2.0`.

[ADR-103](decisions/ADR-103-perf-console-ipc-scheduler.md)
documents PERF-06+07. Console echo coalesces per
available input burst into one bounded console-out
IPC message (flush at line completion, full batch,
burst bound or input exhausted; a lone byte still
echoes immediately; byte stream identical). IPC
sends to an already-runnable/notified receiver
coalesce into the pending wake instead of waking
again, counted in `[RT-PERF]` with echo
batches/bytes and sleeper-scan skips. The scheduler
queue is a ring (O(1) dequeue) with a ready bitmap
(linear `validate`), incremental Blocked/Exited
counts (O(1) `blocked_count`/`all_exited`) and a
next-wake deadline so ticks with no due sleeper skip
the entity scan; FIFO/quantum/wake semantics are
unchanged. Validation exact counts move with the
removed echo messages: console-out 175 -> 39,
kernel sends 154 -> 18, transitions 772 -> 500
(726 -> 454 absent), `[RT-` records 988 -> 580
(942 -> 534 absent). Local QEMU 8.2.2 evidence:
diagnostic shutdown dispatches 45 -> 29, reboot
40 -> 28, trace 14,067 -> 13,605 bytes; serial
production passes with 556 dispatches for 87
commands (87 echo batches, 172 coalesced wakes);
no-NIC validation demo completes locally (529
ticks, 587 dispatches, transitions exactly 454)
where the base hit the 1024-tick watchdog;
present-NIC demo still reaches the cap locally but
at `last_phase=net-first-rx` with kernel_ticks
~510, the remainder network wait -- cap not
widened. Inventory context 8,528 -> 8,728 B (25
objects, BSS coverage 99.67%); final stack headroom
47,808 B. Exact-commit CI is the acceptance gate.
No `ci.yml` change; 34 profiles; version stays
`0.2.0`.

## PERF-04+05 — I/O deadlines, phase accounting (accepted)

PERF-03 accepted: merged to `main` as `f2f25ad`,
version `0.2.0`.

[ADR-102](decisions/ADR-102-perf-io-deadlines-test-stabilization.md)
documents PERF-04+05. Storage requests carry
per-class tick deadlines (write 2048, flush and
stop-flush 4096, below the 8192 progress window),
checked every dispatcher pass; expiry emits
`[RT-IO-TIMEOUT]` and fails classed even while other
entities dispatch. Per-service `last_progress_tick`
(start/heartbeat/terminate) feeds
`Supervisor::stalled`, reported only for Running
heartbeat services (netsvc/console block legitimately
on net/IPC; the only heartbeat service today is
validation-only oksvc, so operationally armed but
inert). `[RT-PERF]` gains `io_timeouts` (checker
requires 0) and `io_last_success_tick`. One
`[RT-PHASE]` record per production boot reports
console-ready / net-first-rx / store-write-complete /
shutdown-request milestone ticks, segment durations
against budgets summing to the 1024-tick cap
(512/160/160/192; over-budget recorded, never a boot
failure), exact net-wait ticks and kernel ticks. The
validation watchdog record names `last_phase`,
`last_phase_tick`, `last_success_tick`,
`net_wait_ticks` and `kernel_ticks`; the cap is not
widened. Local QEMU 8.2.2 evidence: diagnostic
shutdown/reboot pass (console 11/12, ticks 27/28,
net_wait 0, io_timeouts 0); serial production passes
(console 12, store-write 43, ticks 3353 with 3 s
idle); inventory context 8,304 -> 8,528 B (25
objects, BSS coverage 99.67%); minimum stack
headroom in the diagnostic log 47,936 B. Local demo
(present-NIC and no-NIC) still reaches the 1024-tick
watchdog as on the base, now proven not network
wait: `last_phase=console-ready last_phase_tick=796
net_wait_ticks=0 kernel_ticks=1024`, progress at
the cap varying with
host TCG speed; CI passes at ~680 ticks.
Exact-commit CI is the acceptance gate. No `ci.yml`
change; 34 profiles; version stays `0.2.0`.

## PERF-03 — leveled logging, bounded ring buffer (accepted)

PERF-01+02 accepted: merged to `main` as `3c08cc5`,
version `0.2.0`.

[ADR-101](decisions/ADR-101-perf-logging-levels-ring-buffer.md)
documents PERF-03. Logging levels Error/Warn/Info/
Debug/Trace are classified by record prefix at the
serial sink; operational scenarios cap at Info,
validation and isolated profiles keep full detail.
Emitted bytes go through a fixed 4 KiB ring buffer
drained at the dispatcher loop top, on ring-full,
after Error records, in panic and after the terminal
record — syscall/IPC paths only enqueue. Suppressed
Debug/Trace records/bytes and ring drains are
counted in `[RT-PERF]`; the checker requires
positive suppression with zero leakage operationally
and zero suppression in validation. Local QEMU
8.2.2 evidence: diagnostic shutdown trace_bytes
41,385 -> 4,688 (-89%), production
console_trace_bytes 37,564 -> 2,794 (-93%),
dispatches to console unchanged (14/15); serial
production and diagnostic shutdown/reboot controls
pass; inventory registers `serial-log-ring`
(4,096 B, 25 objects, BSS coverage 99.67%);
stack_headroom=65024. Local demo (present and
no-NIC) still reaches the 1024-tick watchdog at the
ping/UDP phase exactly as on the unmodified base;
exact-commit CI is the acceptance gate. No `ci.yml`
change; 34 profiles; version stays `0.2.0`.

## PERF-01+02 — performance baseline, full Production/Validation separation (accepted)

AD-07 accepted: PR #38, exact-commit CI Run #474 green
on `94b9e65`, merged to `main`, version `0.2.0`;
documentation harmonization PR #39 merged as
`f85e928`, then `c56433b`.

[ADR-100](decisions/ADR-100-perf-baseline-production-separation.md)
documents PERF-01+02. The init validation script
(error probes, compute/sleep/yield, spawn/cap/IPC
proofs, malformed/quota/hello ELF, faultsvc/oksvc/
oncesvc intentional crashes) now assembles only in
the `demo` validation scenario; operational init
starts console + netsvc and parks at the operator
prompt. The supervisor refuses validation-only
services operationally. One `[RT-PERF]` record per
boot reports count-based time-to-console and serial
trace bytes; baseline and method in
[PERFORMANCE_BASELINE.md](PERFORMANCE_BASELINE.md).
Local QEMU 8.2.2 evidence: production console at
dispatch 14 / tick 10; diagnostic shutdown totals
123 dispatches / 251 ticks / 67,758 trace bytes
before, 45 / 24 / 45,891 after; serial production
and diagnostic shutdown/reboot controls pass;
no-NIC demo two-boot passes with validation exact
counters unchanged (plus `[RT-PERF]`). Present-NIC
demo still stalls locally at the UDP phase under
the 1024-tick cap, as on the unmodified base;
exact-commit CI is the acceptance gate. No
`ci.yml` change; 34 profiles; version stays
`0.2.0`.

## AD-07 — Rust userspace program, multi-page ELF and per-process quota (accepted)

Exact-commit CI Run [#474](https://github.com/alimousavifard/ZyrOS/actions/runs/51980094239) passed on commit [94b9e65](https://github.com/alimousavifard/ZyrOS/commit/94b9e65d963ea19d51e1f06c67db924569dc79fb). The run completed the full workflow, including the QEMU runtime replay, with the AD-07 userspace workload and the existing 34-profile baseline. Kernel package version remains `0.2.0`; no new release tag is implied.

ADR-099 adds an independent `userspace/` Cargo workspace and the first Rust `no_std` program, `zyros-hello`, built as image 11 and embedded by the kernel build. The ELF loader places three W^X segments across seven pages in the widened user window. The per-process quota fixture (32 KiB / 15 segment pages / 24 child frames) is rejected with `-ENOMEM` before claiming frames; allocation is proportional to image size (hello: 16 frames; existing blob and hand-laid ELF children: 10). Init spawns the quota fixture and hello during normal boot; hello verifies its process identity and memory contents, writes `rust-ok` through the console service and exits with code 43. Init and existing services remain embedded blobs and will migrate incrementally.

The CI log records the quota rejection, seven-page ELF load, 16-frame allocation, `rust-ok`, exit 43 and clean terminal result. A prior local QEMU 8.2.2 demo run had reached its watchdog at the UDP phase; that local observation is retained separately and is not presented as a CI failure. AD-07 is accepted on the exact-commit CI evidence above. Honest boundary: this is the first independent Rust userspace workload, not a general-purpose userspace environment or production-ready OS.

## AD-05+06 — persistent runtime and production isolation (accepted, PR #37)

NW-04 accepted: PR #36, exact-commit CI green,
merged to `main` as `2a8cd1f`, version `0.2.0`.

[ADR-098](decisions/ADR-098-persistent-runtime-production-isolation.md)
documents AD-05+06: scenario classes resolved once
in `build.rs`. Production (`serial`, default) runs
no kernel test workers (init is entity 1), no
1024-tick or dispatch cap, indefinite `sti; hlt`
idle with a late operator command, and a
progress-based watchdog (8192-tick no-progress
window; legitimate operator idle re-arms it) that
bounds wedges, never uptime. Diagnostic
(`shutdown`/`reboot`) is the same operational
geometry with an injected power command.
Validation (`demo`) is unchanged: four kernel test
workers, init entity 5, bounded 1024-tick watchdog,
exact counters, and the two-boot replay pins
`workers=4 entities=5 tick_cap=1024`. Records carry
`mode=production|diagnostic|validation` and
`watchdog=progress|bounded`. Operational retained
memory drops the 16 worker-stack frames (stack
window published guard-only, guard_pages=1); exact
Buddy delta is 84 no-NIC / 100 with NIC at baseline
queue sizes, against 100 / 116 validation, with
worker heap/work/lock accounting exactly zero and
every child reaped before clean shutdown. Tick
counters are `u64`. The serial CI control idles
3 s past the old bound, answers a late `health`,
absorbs an 80-`help` burst, and asserts ticks and
dispatches both exceed 1024 before clean shutdown
with zero injected bytes
(`ZYROS_SERIAL_IDLE_SECONDS` extends the idle for
long-runs). Local QEMU 8.2.2 evidence: serial
ticks=4161 dispatches=1694 buddy_delta=84, plus a
180 s idle long-run ticks=174572 dispatches=1690
buddy_delta=84 with late `health` and clean
shutdown;
diagnostic shutdown ticks=501 buddy_delta=100,
reboot ticks=471 buddy_delta=88, both clean under
the operational checker; storage-failure controls
passed. No `ci.yml` change; 34 profiles; version
stays `0.2.0`. Honest bound: still a single native
node in QEMU, not a usable server OS; persistence
is removal of the test bound plus late-command
evidence, not soak/uptime proof. AD-05+06 is
accepted: PR #37, exact-commit CI green (all 34
profiles), squash-merged to `main` as `a09df2d`,
version stays `0.2.0`.

## NW-04 — UDP echo and Node v0.1 demo gate (accepted, PR #36)

NW-03 accepted: PR #35, exact-commit CI green (all
34 profiles), squash-merged to `main` as `25101b2`,
version `0.1.0`.

[ADR-097](decisions/ADR-097-udp-echo-node-v01.md)
documents NW-04 (`ZYR.04.04`, accepted PR #36,
merged `2a8cd1f`, version `0.2.0`): operator
`udp` echoes exactly 4 byte-exact 32-byte proof
datagrams on guest port 7777 against a deterministic
loopback host peer (`scripts/udp_echo_peer.py`,
QEMU `hostfwd=udp:127.0.0.1:17777-:7777`, ready-line
synchronisation, one malformed datagram classed as a
drop before each valid one, drops delta exactly 4),
proven before `kill net` and again after the
supervised netsvc restart in both demo boots and
over live serial input. ABI v0.10 appends no syscall
number: `net_status` is versioned (version 2 header
plus full 64-bit tx/rx/drops selectors, legacy packed
word kept at version 0, unknown version/selector
`-EINVAL`) and blocking `net_recv` takes a bounded
deadline argument (0 = 64 ticks, 1..=512 explicit,
above is `-EINVAL`; ping 64, UDP wait 512). TX reap
is budgeted to 8 completions per dispatcher poll.
The init blob fits by subroutine extraction, not a
wider code page (demo 3,839 B, 257 B spare; serial
3,763 B; netsvc 2,919 B). Node v0.1 gate
`scripts/check_node_v01.py` replays both boots
through the existing runtime replay step; the Node
v0 gate remains the absent-NIC regression. Demo
totals exact, present / absent: children 31, init
syscalls 166, total syscalls 797 / 751,
resumes+wait+ipc+net blocks 765 / 719, net blocks
26 / 0, console_out 174, op_cmds 16, 978 / 932
`[RT-` records, net tx/rx 21/27 / 0/0, drops 0.
Default (serial) ELF 634,464 B, sha256
`da80a41ccd99b657d1d0a34209717c287b25730fb356520c300bf5b2bef3b7d6`
(local release build). No `ci.yml` change; 34
profiles; version bumps to `0.2.0` at this gate.
Honest bound: Node v0 plus one legacy virtio-net
interface in QEMU user-net with Ethernet/ARP/IPv4/
ICMP echo and UDP echo in a supervised ring-3
service — no TCP/DHCP/DNS/IPv6/routing/sockets, no
network command channel, static addressing, polling,
ARP unauthenticated, idle netsvc answers nothing
until a ping/udp wait, persisted address config
deferred.

## NW-03 — supervised ring-3 net service and ping (accepted, PR #35)

NW-02 accepted: PR #33, exact-commit CI Run #459
green (all 34 profiles), squash-merged to `main` as
`349136f`, version `0.1.0`. AD-01 through AD-04
accepted: PR #34, merged to `main` as `9b7e299`
(runtime/demo scenario separation with serial as the
default, PCI/VirtIO drivers separated from boot,
process/syscall/ABI/user-memory split with the ABI in
`crates/zyros-abi`, memory ownership/scheduling/
nonblocking storage I/O; legacy queues 8 through
1,024 sized independently before DMA allocation;
masked-expiry CI profile on QEMU instruction time).

[ADR-096](decisions/ADR-096-net-service-ping.md)
documents NW-03 (`ZYR.04.04`, in progress), rebuilt
on the AD architecture: `netsvc` (supervised service
4, image 10, grant mask 386 with `GRANT_NET`) runs
the ARP/ICMP stack in ring 3 over the NW-02 frame
pipe; ABI v0.9 appends grant-gated `net_mac` (18, in
`zyros-abi`, absent is classed `-ENOENT`); `net_recv`
blocks deterministically (dispatcher poll delivers
one frame or `-EAGAIN` at a 64-tick deadline, exactly
one net-block transition per frame wait). Scripted
demo boot (`ZYROS_SCENARIO=demo`): `net status`,
`ping 10.0.2.2` 4/4, `kill net` (265) with supervisor
restart and a clean ARP cache, `ping` 4/4 again, Node
v0 note sequence, clean shutdown with netsvc stopped
over IPC. The same commands work over live serial
input in the default serial scenario. Kernel records
mechanism only (`[RT-NET-FRAME]` x22 present, x0
absent); protocol validation lives in ring 3. Absent
NIC: `present=0`, pings `0/4 arp=no`, health
`dev=...,net0`, Node v0 demo still passes. Demo
totals exact, present / absent: children 31, init
syscalls 152, total syscalls 729 / 707,
resumes+wait+ipc+net blocks 697 / 675, console_out
162, op_cmds 14, 902 / 880 `[RT-` records, net tx/rx
13/11 / 0/0, drops 0. Default (serial) ELF 628,952 B,
sha256
`792d4fe3e100366ab6a205f9734c8508ccfc465d8c509f2779cfcf915a8457da`
(local release build). No `ci.yml` change; 34
profiles; version stays `0.1.0`. Honest bound: ARP +
ICMP echo to the slirp gateway only — no UDP until
NW-04, no TCP/DHCP/DNS/IPv6/sockets, inbound requests
answered during a ping operation only, single BSP,
polling, legacy virtio in QEMU only. Require
exact-commit CI with all 34 profiles before accepting
NW-03.

## Historical AD-01 through AD-04 candidate before PR #34

See [architecture debt and migration](ARCHITECTURE_DEBT.md). Version 0.1.0,
ABI v0.8. The kernel now owns PCI and VirtIO drivers independently of boot.
The dispatcher polls submitted store writes and flushes while init waits.
The default bounded console takes serial input. The fixed Node v0 trace
and pre-dispatch gateway proof apply to the explicit demo only.
CI also exercises serial I/O, offline shutdown and a no-NIC reset.
Legacy queues now accept powers of two from 8 through 1,024. The kernel
sizes each ring independently before publishing it. Local two-boot replay
passed with and without a NIC on QEMU 7.2.22 and 10.0.13.
CI injects separate note-write and flush failures on disposable disks.
A failed flush has unknown persistence until remount.
The isolated masked-expiry CI profile uses QEMU instruction time.
Other profiles retain the default clock. See the migration document for
the observed host timing variation and the unchanged evidence checks.
No new release, network service or SMP milestone was claimed then.

## Historical NW-02 baseline at 349136f

NW-01 accepted: PR #32, exact-commit CI Run #457
green (all 34 profiles), squash-merged to `main` as
`488d217`, version `0.1.0`.

[ADR-095](decisions/ADR-095-virtio-net-frame-pipe.md)
documents NW-02 (`ZYR.04.04`, in progress): legacy
virtio-net over PCI config ports (shared scan with
virtio-blk, I/O BAR, bus mastering, INTx disabled,
polling, only `VIRTIO_NET_F_MAC` negotiated), RX/TX
virtqueues with the NW-01 buffer-ownership model
(8+8 x 2048 B), MAC read from config space, and 16
retained Buddy DMA frames with exact before/after
audit (order-2 queue x2 + 8 buffer frames; Buddy
delta 100 -> 116 present, exactly 100 absent — the
design estimate of 10 frames assumed one frame per
queue, corrected at queue size 256). ABI v0.8 appends
grant-gated `net_send`/`net_recv` (15/16, spawn grant
bit 8, single live holder, for the future ring-3 net
service) and init-only `net_status` (17, packed
counters, absent packs 0). Normal boot proves the
raw pipe before first dispatch: one ARP request to
the slirp gateway `10.0.2.2` from `10.0.2.15`, exact
ARP reply counted (`[RT-NET-BASE]`,
`[RT-NET-SELFTEST]`, `[RT-NET-PROBE]`; init probes
status word exact and send/recv `-EPERM` without the
grant). Absent or modern-only NIC is a classed path:
no frames claimed, Node v0 demo still passes
(`QEMU_TEST_NO_NIC=1` control). Harness carries
user-net with fixed MAC `52:54:00:12:34:56` in both
boots; `scripts/check_network.py` replays present
and absent record sets through the existing runtime
replay step. No `ci.yml` change. Totals exact:
children 29, init syscalls 127, total syscalls 563,
resumes+wait_blocks+ipc_blocks 533, console_out 110
messages, op_cmds 10, 681 `[RT-` records. Default ELF
623,400 B, sha256
`3e70601107c623aed9c248a2780df38d892e56fb15ba61f2745c343e9271ff15`
(local release build). Honest bound: a proven raw
frame pipe, not networking — no guest protocol stack,
ping, UDP or operator `net` command until NW-03/04.
Require exact-commit CI with all 34 profiles before
accepting NW-02.

## Historical NW-01 candidate before PR #32


NW-01 was accepted after this candidate text: PR
#32, exact-commit CI Run #457 green, squash-merged
to `main` as `488d217`. Before it, NV-08 was
accepted: PR #31, Run #455 green (5m36s, all 34
profiles), merged `8f0c208`, version `0.1.0`; Node
v0 complete exactly as contracted in ADR-093.

[ADR-094](decisions/ADR-094-net-protocol-model.md)
documents NW-01 (`ZYR.04.04`, in progress), opening
the v0.1 networking track Mimo approved on
2026-12-26: protocol stack in a supervised ring-3
net service with the kernel owning only the
virtio-net device, Ethernet/ARP/IPv4/ICMP echo/UDP
with no TCP, static addressing (`10.0.2.15/24`,
gateway `10.0.2.2`), polling, packages NW-01..NW-04
(ADRs 094-097), version stays `0.1.0` until the
NW-04 demo gate bumps it to `0.2.0`. NW-01 itself is
exactly the pure, allocation-free host model
`src/net.rs`: Ethernet II / ARP / IPv4 / ICMP echo /
UDP parse+build, RFC 1071 and UDP pseudo-header
checksums (zero-checksum UDP accepted and recorded),
a 4-entry ARP cache with tick timeout and exact
counters, the RX/TX packet-buffer ownership state
machine for the fixed 8+8 x 2048 B pool (no
double-post, no use-after-complete, illegal
transitions rejected and counted, generation-exact
wrap), and 23 classed drop reasons checked in a
fixed documented order per layer. Host tests run
standalone (`rustc --test -D warnings`, new
`MODEL=` CI step) and `tests/test_net_model.py`
replays the same classes through an independent
Python validator with one-field mutations. No
device, no guest behaviour change, no new records:
the module is not declared in the guest crate yet
and the default ELF is byte-identical. Profile
count stays 34; `ci.yml` needed one added host-model
step for `src/net.rs` (applied by Mimo, marker step
name contains `NV-01 marker`). Honest bound at the
time: not networking — no network interface until
NW-02 (device + frame pipe) and NW-03 (ring-3
service, ARP + ping).

## Historical NV-08 candidate before PR #31

NV-07 accepted: PR #30, exact-commit CI green,
squash-merged to `main` as `f761b0c`.

[ADR-093](decisions/ADR-093-node-identity-health-demo.md)
documents NV-08 (`ZYR.02.03`, `ZYR.03.03`): persistent
node identity in storage record format v2 (nonzero
`u64` at sector bytes 100..108 inside the whole-sector
CRC-32; v1 records decode with no identity and upgrade
on append; torn/corrupt newest slot falls back to the
last-good identity), generated once at mount from a
SplitMix64 seed mixing `rdtsc`, disk capacity, PCI
device, production root and Buddy free frames, reported
as `node: id=0x... boot_count=N` plus `[RT-NODE-ID]`.
Operator `health` (ABI v0.7 `node`, 14, init-only)
returns one tick-stamped sample: identity, boot count,
uptime ticks, service states/restarts, inventory from
existing discovery (`cpu=1`, `ram=` Buddy total frames,
`dev=blk,com1,lapic`, no networking claimed),
`age_ticks=0`, recorded as `[RT-HEALTH]`. A fourth
service `killsvc` (on-failure, max restarts 1, backoff
2) makes operator `kill` a supervised cycle: pid 29
killed at status 265, supervisor restart pid 30, killed
again, budget exhausted, failed with `node=up`, reply
`kill: status=265 restarted=1`. The demo gate
`scripts/check_node_v0.py` replays the two-boot
sequence in order (identity/health -> `status` ->
`spawn` exit 42 -> kill/restart -> `write note` ->
reboot, same identity and note, `boot_count + 1` ->
`shutdown`, `terminal=clean`) inside the existing
runtime replay step; no `ci.yml` change. Version bumps
`0.0.80` -> `0.1.0`. Totals exact: children 29, init
syscalls 124, total syscalls 560,
resumes+wait_blocks+ipc_blocks 530, ipc_send_ok 82,
ipc_recv_ok 193, ipc_kernel_sends 98, console_out 110
messages / 513 bytes fresh / 519 note-at-boot,
console_lines 11, injected_bytes 97, op_cmds 10,
op_kills 2, svc starts 8, restarts 4, failed 2,
status queries 6, store reads 2, writes 1, flushes 3,
requests 21, 678 `[RT-` records. Default ELF 612,888 B,
sha256
`3b9c5ebe81c8964e2a2e9b1b6dd9742970a59def5330c7c840ee5e126a53d79e`
(local release build). Honest bound: if exact-commit CI
passes with all 34 profiles, Node v0 is complete
exactly as a single native node in QEMU (supervised
services, console input, preemptive ring-3 workloads,
survival of service death, small persistent state
across reboot, clean shutdown) — not a usable server
OS, and with no networking. Issue #3 closure proposal:
close it as completed for that scope after merge,
linking ADR-086..ADR-093; networking, a general
filesystem, SMP and physical hardware get separate
follow-up issues.

## Historical NV-07 candidate before PR #30

NV-06 accepted: PR #29, exact-commit CI green after a
replay-checker fix (#448) and a `lapic-expiry` host
flake (#449), squash-merged to `main` as `9bc3353`.

[ADR-092](decisions/ADR-092-persistent-storage.md)
documents NV-07 (`ZYR.02.03`, `ZYR.03.03`): NV-07a pure
storage model `src/storage.rs` (512-byte sectors, 16
append slots, CRC-32 records, torn/corrupt newest slot
falls back to last-good, bounded request queue,
host-modelled ramdisk); NV-07b legacy/transitional
virtio-blk over PCI config ports `0xCF8`/`0xCFC`
(bus-0 scan, I/O BAR, bus mastering, INTx disabled,
polled completion, flush negotiated when offered),
5 retained Buddy DMA frames with exact before/after
audit (Buddy delta 95 -> 100). Mount before first
dispatch reads all slots and appends a boot-counter
record; ABI v0.6 `store` (13, init-only) backs operator
`read note` / `write note <text>` in the scripted
sequence, so the first read on the second boot of the
same disk is the persistence proof (`note: empty` ->
`note: stored` -> reboot -> `note: hello-zyros`,
boot_count 1 -> 2). Power-stop flushes storage before
the console stop. Totals exact: children 28, init
syscalls 116, total syscalls 533,
resumes+wait_blocks+ipc_blocks 504, ipc_send_ok 81,
ipc_recv_ok 184, ipc_kernel_sends 91, console_out 102
messages / 349 bytes fresh / 355 note-at-boot,
console_lines 10, injected_bytes 90, op_cmds 9, store
reads 2, writes 1, flushes 3, requests 21, 638 `[RT-`
records. Honest bounds: normal boot requires the
attached legacy virtio-blk disk (absence is a classed
retained failure; modern-only devices are not
claimed), single-note store (no general filesystem),
polling only. Profile count stays 34; `ci.yml` needs
one added host-model step for `src/storage.rs`
(prepared for Mimo), while the two-boot disk proof
rides the existing harness and replay checker.
Default ELF 608,192 B, sha256
`7d15bd8e8521bf46732eecddecdf4ad4b3a335cf648f874577d9ae1026852452`
(local release build). Require exact-commit CI with
all 34 profiles before accepting NV-07. Node v0 is not
complete: the demo gate (NV-08) remains.

## Historical NV-06 candidate before PR #29

NV-05 accepted: PR #28, exact-commit CI Run #446 green
(4m25s, all 34 profiles), Governance check #21 green,
squash-merged to `main` as `72033aa`.

[ADR-091](decisions/ADR-091-operator-commands-shutdown.md)
documents NV-06 (`ZYR.02.03`, `ZYR.03.03`): ABI v0.5
appends `opcmd` (10), `kill` (11) and `power` (12), all
init-only. Init parks in `opcmd` for one console line;
the kernel copies and parses it with the pure operator
model in `src/process.rs` (existing `MODEL=` step
reused), records `[RT-OP-CMD]`, and init executes the
command. Console input is ack-based: bytes are consumed
only while init waits for that line, COM1 polled first,
injected script labelled `source=injected`. Scripted
sequence after supervision: `bogus` (unknown, `-EINVAL`),
`help`, `status` (exact packed `svc_status` words
re-verified, states reported through the console),
`spawn` (ELF workload, exit 42), `kill` (waiter image 9
acked then blocked in recv; `-ESRCH`/`-EPERM` probes;
killed at status 265, immediate-or-deferred delivery
with exact accounting), `shutdown`. Normal boot is
non-terminating until the shutdown command; the
1024-tick watchdog records `terminal=watchdog`, a
checker failure. `power` records the request and the
reverse-order stop (`[RT-POWER-STOP]` oncesvc, oksvc,
faultsvc already terminal, console stop-next); init
stops and reaps the console, exits 0
(`terminal=clean`), and finalize executes the mechanism
after the final marker: QEMU isa-debug-exit port 0x501
for shutdown (ACPI S5 is not constructible from the
current FADT snapshot — no PM1 block, no DSDT `_S5_` —
so debug-exit is labelled as such, halt fallback),
keyboard-controller reset pulse for `reboot`
(implemented and host-modelled, not exercised by the
scripted sequence). Totals exact: children 28,
spawn_ok/wait_ok/reaps 28, child_exits 23, child_kills
5, exits 33, init syscalls 107, total syscalls 432,
resumes+wait_blocks+ipc_blocks 403, sleeps/wakes 12,
sleep_requested 122, ipc_send_ok 81, ipc_recv_ok 138,
ipc_kernel_sends 48, console_out 56 messages / 249
bytes, console_lines 7, injected_bytes 47, elf_loads 2,
svc_status_queries 6, op_cmds 6, op_unknown 1, op_kills
1, power_shutdown 1, power_reboot 0, 486 `[RT-`
records. Profile count stays 34; no `ci.yml` change
(the QEMU harness adds the debug-exit device and
accepts its exit status 33 for the normal profile).
Default ELF 598,736 B, sha256
`767a2732bd43bb3540c25c2862652eb3d409d18993e15086123fce127075c426`
(local release build). Require exact-commit CI with
all 34 profiles before accepting NV-06. Node v0 is not
complete: persistent storage and the demo gate remain
later packages.

## Historical NV-05 candidate before PR #28

NV-04 accepted: PR #27, exact-commit CI green,
squash-merged to `main` as `8107443`.

[ADR-090](decisions/ADR-090-service-supervision.md)
documents NV-05 (`ZYR.02.03`, `ZYR.03.03`): init becomes
the supervisor over a static service table (name, image,
grants, restart policy never/on-failure/always, max
restarts, backoff ticks, health mode, start order) in
`src/process.rs` (existing `MODEL=` step reused). ABI
v0.4 appends `svc_status` (9, the `status` data source,
packed state/restarts/starts/heartbeats/last status) and
`spawn` gains `rdx` = service id (0 = unsupervised).
Init drives spawn/wait/`sleep(backoff)`; the pure
supervisor model enforces table match, start order,
policy, budget and backoff before any frame claim.
`faultsvc` (on-failure, max 2, backoff 4, exit watch)
faults every run: 3 starts, 2 restarts, then marked
failed (`[RT-SVC-FAILED] ... node=up`), a 4th start
refused `-EAGAIN`, and the node stays up. `oksvc`
(always, max 1, backoff 2) sends a heartbeat IPC message
per run, exits 0, restarts once, then stops. `oncesvc`
(never) runs once; restart refused `-EPERM`. Exact
records `[RT-SVC-START]` 6, `[RT-SVC-EXIT]` 6,
`[RT-SVC-HEARTBEAT]` 2, `[RT-SVC-FAILED]` 1,
`[RT-SVC-REJECT]` 2, `[RT-SVC-STATUS]` 3; checker
replays sequences and the bounded restart window after
each backoff ready tick. Totals exact: children 26,
spawn_ok/wait_ok/reaps 26, child_exits 22, child_kills
4, exits 31, init syscalls 84, total syscalls 315,
resumes+wait_blocks+ipc_blocks 287, sleeps/wakes 12,
sleep_requested 122, ipc_send_ok 80, ipc_recv_ok 93,
svc_starts 6, svc_restarts 3, svc_failed 1, svc_stopped
2, svc_heartbeats 2, svc_rejects 2, svc_status_queries
3, 320 `[RT-` records. Honest bound: the supervised
phase is bounded and scripted inside the existing boot
with the controlled stop retained; the full
non-terminating boot lands with NV-06 scripted shutdown,
and exceeding the 1024-tick cap records
`terminal=watchdog`, a checker failure. Profile count
stays 34; no `ci.yml` change. Default ELF 588,488 B,
sha256 `6e83290a5ce1002486e14262bbb46ba1ac9170e7ec506d0816a34031708bd620`
(local release build). Require exact-commit CI
with all 34 profiles before accepting NV-05. Node v0 is
not complete: operator commands/shutdown, storage and
the demo gate remain later packages.

## Historical NV-04 candidate before PR #27

NV-03 accepted: PR #26; exact-commit CI Run #440 failed
only on the known `lapic-expiry` host flake; Run #441
failed on a stale `[RT-INIT-WRITE]` count pin in the
APIC replay checker (fixed); Run #442 passed (5m13s,
all 34 profiles) and the Governance check was green;
squash-merged to `main` as `46297a7`.

[ADR-089](decisions/ADR-089-elf-loader.md) documents
NV-04 (`ZYR.02.03`, `ZYR.03.03`): a static, non-PIE
ELF64 loader over the embedded image table. `PT_LOAD`
only (`PT_NULL` ignored, `PT_INTERP`/`PT_DYNAMIC`
rejected); caps 8192-byte file, 8 program headers, 4
segments, 8192 bytes mapped. The pure parser in
`src/process.rs` (existing `MODEL=` step reused) rejects
with one fixed-order class (`size`, `magic`, `class`,
`data`, `version`, `type`, `machine`, `phdr`,
`phdr-type`, `segments`, `segment`, `wx`, `overlap`,
`placement`, `entry`); only R/RX/RW segments survive, so
W^X holds by construction. Placement is the existing
child window (executable in the code page, writable in
the data page, magic/pid slots reserved), so a child
still claims and returns exactly 10 Buddy frames; bss is
the zeroed frame tail. Entry ABI v1: `rip = e_entry`,
`rsp = STACK_TOP`, `rdi = pid`, `rsi = magic`, no
argv/envp/auxv. Image 6 is a real 535-byte ELF64
workload (RX text, RW data + bss) that verifies
getpid/magic/bss, writes `elf-ok` through the console
service under its spawn grant and exits 42 computed;
image 7 is its RWX malformed twin. Init spawns image 7
first: classed `-EINVAL`, `[RT-ELF-REJECT]`, no frames
claimed, init survives; then image 6 (pid 21),
`[RT-ELF-LOAD]`, waited and reaped at exit 42, alongside
the blob services. Host mutation tests plus
`tests/test_elf_loader.py` (independent Python validator
over the embedded bytes) cover every rejection class;
runtime/APIC replay checkers pin the exact ELF records.
Totals exact: children 20, spawn_ok/wait_ok/reaps 20,
child_exits 19, child_kills 1, exits 25, init syscalls
62, total syscalls 282, resumes+wait_blocks+ipc_blocks
260, ipc_send_ok 78, ipc_recv_ok 91, console_out 12
messages / 47 bytes, elf_loads 1, elf_rejects 1.
Profile count stays 34; no `ci.yml` change. Default ELF
578,880 B, sha256 `8431e46c8b03b18f5b321eafe058de29f456ba253a49a36a9c8152c63f5cec8a` (local release build). Require
exact-commit CI with all 34 profiles before accepting
NV-04. Node v0 is not complete: supervision, operator
commands, storage and the demo gate remain later
packages.

## Historical NV-03 candidate before CI Run #442


NV-02 accepted: PR #25; exact-commit CI Runs #435, #436
and #437 failed only on the known `lapic-expiry` host
flake; Run #438 passed (5m3s, all 34 profiles) and the
Governance check was green; squash-merged to `main` as
`b5310da`.

[ADR-088](decisions/ADR-088-ipc-console-service.md)
documents NV-03 (`ZYR.02.03`, `ZYR.03.03`), implementing
the design's NV-03a (IPC) and NV-03b (console) coherently
in one package: syscall ABI v0.3 appends `send` (7) and
`recv` (8) over four bounded directed channels (depth 4,
128-byte frames, one receiver, granted senders only;
capability is the spawn grant mask, no ambient authority).
Errors are classed: `-EPERM` ungranted, `-EINVAL` unknown
channel/bad length/cap, `-EFAULT` bad buffer, `-EAGAIN`
queue-full, `-EPIPE` dead receiver, `-EBUSY` receiver
conflict at spawn. Recv blocks in the unified dispatcher
and wakes exactly once on delivery. A console service
process (image 3) owns serial output: `write` is IPC to
console with real bytes out (`-EPIPE` before it exists);
only the console's own write touches COM1. Console input
polls COM1 in the dispatcher (counted, no IOAPIC yet)
with minimal line discipline (echo, backspace, 128-char
line); CI input is a deterministic in-kernel injected
script (`statux` + backspace + `s` + CR -> `status`),
labelled `source=injected`, consumed only when no serial
byte is present, because CI serial injection would need a
`ci.yml` change. Ping-pong (16 rounds) and
producer/consumer (32 messages, 8 acked batches, sum
11440) run between init-spawned services. Totals exact:
children 19, spawn_ok/wait_ok/reaps 19, child_exits 18,
child_kills 1, exits 24, init syscalls 59, total syscalls
274, resumes+wait_blocks+ipc_blocks 253, ipc_send_ok 78,
ipc_recv_ok 90, console_out 11 messages / 40 bytes.
Records `[RT-IPC-SEND]`, `[RT-IPC-RECV]`,
`[RT-CONSOLE-OUT]`, `[RT-CONSOLE-LINE]`; the checker
replays exact per-channel FIFO sequences. IPC and line
discipline are host models in `src/process.rs` (existing
`MODEL=` step reused); profile count stays 34; no
`ci.yml` change. Default ELF 574,480 B, sha256
`dd1fdd8eea05046bf4e48c2e7cf92ef70851cccaf0436435824d6bbf16781363`
(local release build). Require exact-commit CI with all
34 profiles before accepting NV-03. Node v0 is not
complete: ELF loader, supervision, operator commands,
storage and the demo gate remain later packages.

## Historical NV-02 candidate before CI Run #438

NV-01b accepted: PR #22 conflicted with documentation
standardization and was closed; PR #23 Runs #427/#428
failed metadata/whitespace gates; Run #429 (`51761846321`,
11m11s, all 34 profiles) passed; squash-merged `5677a34`.
Governance accepted/live: templates + 31-label manifest
via PR #24 (Run #431, merged `dbe2ba5`); labels created,
defaults deleted; `governance.yml` (`316bcd2`) and
`release.yml` (`af5572e`) committed; metadata/topics set;
`main` branch protection live (PR + required CI check,
up-to-date branches, conversation resolution, linear
history, no force-push/delete, approvals 0).

[ADR-087](decisions/ADR-087-spawn-wait-reap.md) documents
NV-02 (`ZYR.02.03`, `ZYR.03.03`): syscall ABI v0.2 appends
`spawn(image_id)` (5) and `wait(pid)` (6), init-only
(`-EPERM` otherwise), unknown image `-ENOENT`, cap 8
processes (`-EAGAIN`), non-child wait `-ECHILD`. Children
run from embedded images on cloned roots (10 Buddy frames
each), exit or fault-kill into zombie state, and are
reaped by init with exact status (exit code, or
256+vector for kills; fault child 270). Init runs eight
sequential cycles, one fault child, and seven concurrent
children at the cap; Buddy free returns to baseline after
every cycle and the final reap. Totals exact: spawn_ok 16,
wait_ok 16, reaps 16, child_exits 15, child_kills 1,
exits 21, init syscalls 42, total syscalls 73,
resumes+wait_blocks 55. Records `[RT-SPAWN]`,
`[RT-CHILD-EXIT]`, `[RT-CHILD-KILL]`, `[RT-REAP]`; checker
replays pairing and accounting. Profile count stays 34;
no `ci.yml` change. Default ELF 559,888 B, sha256
`8ae691005cbab270d631afdbd44da291801038653e19aed665330a8be4716a06`
(local release build). Require exact-commit CI with all
34 profiles before accepting NV-02. Node v0 is not
complete: IPC, console, ELF loader and the rest remain
later packages.

## Historical NV-01b candidate before CI Run #429

NV-01a accepted: PR #21; exact-commit CI Run #409 (51672441202, 4m1s) failed at the final unified replay because the checker rejected the designed `[RT-SKIP]` in the Buddy capacity logs (fixed); Runs #410/#411 failed on a `lapic-expiry` host flake (local evidence: 10/10 clean unloaded, 3/5 failures under CPU load with `held_tokens=3`, cfg isolation verified); Run #412 (51743834001, 4m24s, all 34 profiles) passed; squash-merged to `main` as `6914536`.

[ADR-086](decisions/ADR-086-unified-kernel-user-dispatcher.md)
now also documents the NV-01b production flip (`ZYR.02.03`,
`ZYR.03.03`): normal boot replaces the two sequential GATE-02
phases and gate swap with one unified dispatcher — 4 schedpol
kernel workers + embedded init (pid 1) concurrent from the
first dispatch in one FIFO queue, Q=4, one permanent gate set,
one arming, controlled stop `terminal=clean`, count-based
identities, no late timing bound. Records extend `[RT-`
(five `[RT-LOAD]` before the single `[RT-LIVE]`;
`[RT-INIT-LIVE]` removed); the checker replays unified
identities and isolated profiles assert zero `[RT-` except
the designed single `[RT-SKIP]` in the four Buddy capacity
logs. Profile count stays 34; `unified-sched` remains the
isolated regression proof. Static worker TCBs make heap
64/64 and lock 128/128. Idle is classified, not floored;
`deferred_preemptions` observed 0 locally and is not claimed.
Default ELF 548,264 B, sha256
`e69fd8d87e03cf7061642e1a19dc8bdf585e57df83cb8b863dd057ff1a0549ca`
(local release build). Local evidence: normal boot 12/12 QEMU
PASS with the checker clean each time (ticks 246-274,
preemptions 52-59, init preemptions 23-30, dispatches
103-110, idle_ticks 32, Buddy delta 95). Require exact-commit
CI with all 34 profiles before accepting NV-01b; until then it
is a candidate, not accepted. Node v0 is not complete: spawn,
IPC, console and the rest remain later packages.

## Historical NV-01a candidate before CI Run #412

Exact-commit CI Run #407
([51658720873](https://github.com/alimousavifard/ZyrOS/actions/runs/51658720873),
12m44s, all 33 profiles) passed on 2026-12-24; PR #20
squash-merged to `main` as
`80df46298dbe71b866beb247e2b0d17daf3974f0`. Accept GATE-02b
for the ADR-085 scope: embedded init (pid 1) in normal boot
on its own cloned root under the live tick after the worker
phase, getpid/write/compute/sleep/yield/`-EFAULT`/`-ENOSYS`/
exit(0), `terminal=clean` on clean exit, fault kill
`terminal=kill` with no restart, exact Buddy delta 95,
profile count 33.

[ADR-086](decisions/ADR-086-unified-kernel-user-dispatcher.md)
documents the NV-01a candidate (`ZYR.02.03`, `ZYR.03.03`),
the first Node v0 mechanism package. One FIFO run queue in
the new isolated `unified-sched` profile (34th) dispatches
2 kernel workers (guarded stacks, schedpol subset
compute/yield/sleep/heap-lock) and 2 user processes (own
cloned roots, compute canary, sleep, yield, exit 42/7) plus
boot idle, Q=4, tick-cap watchdog, count-based identities,
no late timing bound. Every tick is classified exactly once
(kernel_worker/user_quantum/user_preempt/idle;
dispatcher/IRQ ticks asserted 0), EOI exactly once per tick
before any switch, CR3 loaded only on required root
transitions with the checker recomputing the transition
matrix. The host model (`src/unified.rs`) is a standalone
`MODEL=` CI step. No production boot change, no spawn, no
IPC, no priority; `deferred_preemptions` observed 0 locally
and is not claimed.

Exact-commit CI then accepted NV-01a (Run #412, PR #21,
`6914536`); see the NV-01b section above. The default ELF is unchanged
and byte-identical to GATE-02b: 548,224 B, sha256
`356fef87d126f152a2de138b8fde0e9dd87bdd65a75350598ad268b75007dc5b`
(local release build). Local evidence: 12/12
`unified-sched` QEMU boots PASS (ticks 301-337, preemptions
64-74 with per-entity min 7, dispatches 88-98, switches
176-196, idle_ticks 31-38, exits 42/7, Buddy/heap/lock
accounting exact); normal, `user-preempt`,
`kernel-sched-policy` and `cr3-scheduler` controls PASS
with zero `[USCHED-` contamination.

## Historical GATE-02b candidate before CI Run #407

Exact-commit CI Run #405
([51652696895](https://github.com/alimousavifard/ZyrOS/actions/runs/51652696895),
5m2s total, job 4m58s, all 33 profiles) passed on `aac2044`
on 2026-12-24; PR #19 squash-merged to `main` as
`c76f0364be69a8be1dbfc4744b7ab5cb305537fa`. Accept GATE-02a
for the ADR-084 scope: permanent APIC publication into the
production root, live periodic tick and schedpol scheduler
with kernel workers in normal boot, controlled stop
`terminal=clean`, count-based evidence, profile count 33.

[ADR-085](decisions/ADR-085-production-init-process.md)
documents the GATE-02b candidate (`ZYR.03.03`, `ZYR.02.03`),
the second half of the approved GATE-02 split. After the
worker phase controlled-stops, normal boot claims 10
retained Buddy frames, clones the production kernel half
byte-exact into init's own root (6 user leaves, guard,
16 KiB stack), installs permanent user descriptors, rsp0
entry stack and DPL3 `int 0x80` gate, swaps timer gates to
the user-preempt handler, and dispatches embedded init
(pid 1): getpid, banner write (len + checksum evidence),
24M compute across solo quantum preemptions to the
dispatcher, sleep(32), yield, `-EFAULT`/`-ENOSYS` probes,
exit(0). Clean exit is `terminal=clean`; an authorized
fault kills init (`terminal=kill`, kernel stays alive, no
restart); non-zero exit is `terminal=fail`; the checker
rejects kill/fail. Exact Buddy delta is 95 frames
(64 arena + 16 worker stacks + 5 table + 10 init). Runtime
runs in the normal profile only; isolated profiles carry
zero `[RT-` records and capacity-fallback boots exactly one
`[RT-SKIP] class=buddy-capacity`. Profile count stays 33.

Require exact-commit CI with all 33 smoke profiles and all
controls before accepting GATE-02b (passed in Run #407
above). Until then production ring 3 is a candidate, not
accepted. The default ELF
changes intentionally: 548,224 B, sha256 `356fef87d126f152a2de138b8fde0e9dd87bdd65a75350598ad268b75007dc5b`
(local release build; was 521,984 B after GATE-02a).

## Historical GATE-02a candidate before CI Run #405

## Historical GATE-01 candidate before CI Run #403

Exact-commit CI run
[51523387283](https://github.com/alimousavifard/ZyrOS/actions/runs/51523387283)
(#400) passed on 2026-12-24 for PR #17 head
`645ef32d85efbe821c3bd854b0fc28c32f895e95` in 5m5s total (job
5m1s) with all 33 smoke profiles. Accept UM-02b for the ADR-082
scope; it was squash-merged to `main` as
`1b533acceb4e6fde56f02d5b47def0c2ea476363`. Timer preemption and
sleep for processes are proven in isolation; production CR3
activation is the next package.

[ADR-083](decisions/ADR-083-production-cr3-activation.md)
documents the GATE-01 candidate (`ZYR.03.03`, `ZYR.02.03`). This
is the first package that changes the normal production boot:
after the readiness audit reports the exact pre-gate NO-GO (only
blocker 19, mask 524288) with IF=0, every boot re-verifies
rollback with the production mechanism (switch to the audited
candidate, controlled `#UD`, dispatcher restores and verifies
the exact old root, resume), re-evaluates readiness to `GO`
(`[GATE-GO] decision=GO`, blocker mask 0, 21 checks passed).
Production CR3 activation flips only at this gate point, and commits
permanently to the candidate root. There is no post-commit
rollback; pre-commit failure is a retained halt on the old root
and commit-verify failure a diagnostic halt. The old root is
retained, and only the candidate's live table frames are
retained (`used=9` of `capacity=512`; the 503 unused pool frames
are returned — a deviation from the earlier design sketch that
retained the whole capacity, documented in ADR-083), excluded
from Buddy allocation by reserve-exact exclusion and from the
capacity-fallback PMM by its excluded-address set. No new
profile is added; the profile count stays 33.

Require exact-commit CI with all 33 smoke profiles and all
controls before accepting GATE-01 (passed in Run #403 above). The default ELF changes
intentionally: 487,904 B, sha256
`c8749aaa087cd1143914e81bacddfd170a491bfd32e16b6eccde5382a20a1f34`
(local release build; was 480,304 B before GATE-01).

## Historical UM-02b candidate before CI run 51523387283

Exact-commit CI run
[51517096910](https://github.com/alimousavifard/ZyrOS/actions/runs/51517096910)
(#398) passed on 2026-12-24 for PR #16 head
`d6b09388978236c8a7667552f0043c50470e5c14` in 4m30s total (job
4m27s) with all 32 smoke profiles. Accept UM-02a for the ADR-081
scope; it was squash-merged to `main` as
`d3d14e94e3f343b5693a00e4c02aed4f3177cd29`. Processes and syscall
ABI v0 are proven in isolation; preemptive user scheduling is the
next package.

[ADR-082](decisions/ADR-082-timer-preemption-sleep.md) documents
the UM-02b candidate (`ZYR.02.03`). A separate `user-preempt`
image (33rd profile, `[UPRE-` records, contamination checked both
ways against `[UMODE-`, `[UPROC-`, `[CR3S-`, `[CR3G-` and
`[SCHEDPOL-`) runs the three UM-02a processes with IF=1 in ring 3
under the calibrated one-millisecond periodic LAPIC tick (quantum
4 ticks): every tick is classified exactly once after exactly one
EOI (user quantum, user preempt, user solo, idle; `kernel_ticks=0`
asserted), A and B are each preempted at least 4 times while
computing, `sleep` is appended to the ABI as number 4 (32/64/96
ticks requested, observed at least requested, `sleep(0)` returns
`-EINVAL`), the dispatcher idles with `hlt` while all processes
sleep, and A exits 42 while B and C are killed by exactly
authorized `#PF`s under the live timer. Accounting identities
(tick and dispatch decomposition, sleeps/wakes, CR3 switches,
27 frames claimed and returned, mappings +8 and guards +1
restored) are recomputed by the replay checker, teardown restores
timer baseline, gate, descriptors, rsp0, additions and frames
exactly, and candidate frames are reclaimed
(`root_was_active_preempt=1`). Production activation remains
NO-GO and the default boot is unchanged.

Require exact-commit CI with all 33 smoke profiles, all controls
and the user-preempt replay before accepting UM-02b.

### Quick checks from the source root

```sh
MODEL=src/process.rs
rustc --edition=2021 --test -D warnings "$MODEL" -o /tmp/zyros-model
/tmp/zyros-model
python3 -m unittest discover -s tests -p 'test_user_preempt.py'
python3 scripts/check_user_preempt.py --replay-dir build --require-user-preempt
```

The last check consumes the full boot diagnostics directory.

## Historical UM-02a candidate before CI run 51517096910

Exact-commit CI run
[51467032414](https://github.com/alimousavifard/ZyrOS/actions/runs/51467032414)
(#396) passed on 2026-12-24 for PR #15 head
`9a97af6e31023bc7b4b43ae95690e5eb1fa84c4b` in 4m24s total (job
4m21s) with all 31 smoke profiles. Accept UM-01 for the ADR-080
scope; it was squash-merged to `main` as
`7b2948065ae5815165ebbc07d39cd13092a69113`. Ring-3 entry/exit is
proven in isolation; the process abstraction and syscall ABI are
the next package.

[ADR-081](decisions/ADR-081-process-syscall-abi.md) documents the
UM-02a candidate (`ZYR.02.03`). A separate `user-process` image
(32nd profile, `[UPROC-` records, contamination checked both ways
against `[UMODE-`, `[CR3S-`, `[CR3G-` and `[SCHEDPOL-`) runs three
processes, each in its own root with the kernel half shared
literally (process A on the candidate, B and C on cloned roots),
all at the same user window VA, dispatched cooperatively with
IF=0 and a CR3 switch on every dispatch. Syscall ABI v0 over the
DPL3 `int 0x80` gate provides `exit`/`write`/`yield`/`getpid`
(append-only numbers, ADR-081); unknown numbers return `-ENOSYS`
and invalid write pointers `-EFAULT`, with the process continuing.
Process A exercises the error paths, writes a checksummed record
and exits 42; B probes an A-only VA and C writes its code page,
and both are killed by exactly authorized `#PF`s, never resumed,
with survivors continuing after each kill. Accounting identities
(dispatches, yields, exits, kills, faults, write outcomes,
`-ENOSYS`, CR3 switches, 27 frames claimed and returned) are
recomputed by the replay checker, teardown restores gate,
descriptors, rsp0, additions and frames exactly, and candidate
frames are reclaimed (`root_was_active_process=1`). Preemptive
user scheduling is UM-02b. Production activation remains NO-GO
and the default boot is unchanged.

Require exact-commit CI with all 32 smoke profiles, all controls
and the user-process replay before accepting UM-02a.

### Quick checks from the source root

```sh
MODEL=src/process.rs
rustc --edition=2021 --test -D warnings "$MODEL" -o /tmp/zyros-model
/tmp/zyros-model
python3 -m unittest discover -s tests -p 'test_user_process.py'
python3 scripts/check_user_process.py --replay-dir build --require-user-process
```

The last check consumes the full boot diagnostics directory.

## Historical UM-01 candidate before CI run 51467032414

Exact-commit CI run
[51457931590](https://github.com/alimousavifard/ZyrOS/actions/runs/51457931590)
(#394) passed on 2026-12-24 for PR #14 head
`0895faa2ad5aa187e120c3a25a5806afdfff041e` in 3m18s total (job
3m14s) with all 30 smoke profiles. Accept CR3-02 for the ADR-079
scope; it was squash-merged to `main` as
`cec416652112a7a1bc609056fec68c345429324e`. The first run #393
failed the host timer test on an incomplete `Snapshot` initializer;
fixed in `0895faa` before the green run. The scheduler under the
candidate root with guard pages is proven in isolation; ring-3
entry is the next package.

[ADR-080](decisions/ADR-080-ring3-entry-exit.md) documents the
UM-01 candidate (`ZYR.02.03`). A separate `user-mode` image (31st
profile, `[UMODE-` records, contamination checked both ways
against `[CR3S-`, `[CR3G-` and `[SCHEDPOL-`) extends the candidate
with exactly six user leaves (blob code RX, data RW/NX, 4-page
stack RW/NX) plus one guard, installs DPL3 user descriptors, a
dedicated rsp0 entry stack and a DPL3 `int 0x80` exit gate, and
enters an embedded CPL3 blob twice with IF=0 throughout: phase A
computes and exits cleanly, phase B reads a kernel page and is
killed by the authorized `#PF` (error `0x05`), never resumed.
Authorization is exact and conjunctive; teardown restores gate,
descriptors, rsp0, additions and frames exactly, and candidate
frames are reclaimed (`root_was_active_user=1`). SMEP/SMAP are
enabled only when CPUID advertises them and CR4 is restored
exactly; on the q35 default CPU neither is advertised. This is a
mechanism proof, not the syscall ABI. Production activation
remains NO-GO and the default boot is unchanged.

Require exact-commit CI with all 31 smoke profiles, all controls
and the user-mode replay before accepting UM-01.

### Quick checks from the source root

```sh
MODEL=src/usermode.rs
rustc --edition=2021 --test -D warnings "$MODEL" -o /tmp/zyros-model
/tmp/zyros-model
python3 -m unittest discover -s tests -p 'test_user_mode.py'
python3 scripts/check_user_mode.py --replay-dir build --require-user-mode
```

The last check consumes the full boot diagnostics directory.

## Historical CR3-02 candidate before CI run 51457931590

Exact-commit CI run
[51450276350](https://github.com/alimousavifard/ZyrOS/actions/runs/51450276350)
(#391) passed on 2026-12-24 for PR #13 head
`a4a2611c722c45a06341f3d2c8005f9ea9b137ea` in 4m17s total (job
4m14s) with all 29 smoke profiles. Accept CR3-01 for the ADR-078
scope; it was squash-merged to `main` as
`e6b42450ce47c90561d4088e788150081d3a8b81`. Sustained operation on
the candidate root is proven in isolation; the scheduler under the
candidate is the next package.

[ADR-079](decisions/ADR-079-scheduler-under-candidate-root.md)
documents the CR3-02 candidate (`ZYR.03.03`, `ZYR.02.02`). A
separate `cr3-scheduler` image (30th profile, `[CR3G-` records,
contamination checked both ways against `[SCHEDPOL-` and `[CR3S-`)
runs the full KS-01b script plus a fifth sacrificial victim worker
under the candidate root: candidate-only stack window with a
reserved guard page below each 16 KiB stack, exact-UC APIC alias
mirrored into the candidate, 21-blocker audit requiring exactly
the production NO-GO blocker, both CR3 switches with IF=0 and the
timer masked, timer armed under the candidate, and exactly one
authorized guard kill (exact vector/error/CR2/RIP/CPL/CR3 plus
scheduler-state authorization, never resumed, no EOI on the fault
path). Accounting identities include the kill; teardown runs under
the candidate, switch-back is exact, candidate additions are
removed with mapping/guard/used counts restored, and all candidate
frames are reclaimed (`root_was_active_sched=1`). SMEP/SMAP are
enabled only when CPUID advertises them and CR4 is restored
exactly; on the q35 default CPU neither is advertised. Production
activation remains NO-GO and the default boot is unchanged.

Require exact-commit CI with all 30 smoke profiles, all controls
and the CR3 scheduler replay before accepting CR3-02.

### Quick checks from the source root

```sh
MODEL=src/cr3sched.rs
rustc --edition=2021 --test -D warnings "$MODEL" -o /tmp/zyros-model
/tmp/zyros-model
python3 -m unittest discover -s tests -p 'test_cr3_scheduler.py'
python3 scripts/check_cr3_scheduler.py --replay-dir build --require-cr3-scheduler
```

The last check consumes the full boot diagnostics directory.

## Historical CR3-01 candidate before CI run 51450276350

Exact-commit CI run
[51415155561](https://github.com/alimousavifard/ZyrOS/actions/runs/51415155561)
(#389) passed on 2026-12-23 for PR #12 head
`d4910e383609b3a42cf0efd28a0dd4f129ef2948` in 4m20s total (job
4m17s) with all 28 smoke profiles. Accept KS-01b for the ADR-077
scope; it was squash-merged to `main` as
`87be57d27cd846851cafcd7b8e8531080eb0510a`. The scheduler is
complete in isolation; the CR3 gate is the next stage.

[ADR-078](decisions/ADR-078-sustained-candidate-root.md)
documents the CR3-01 candidate (`ZYR.03.03`). A separate
`cr3-sustained` image (29th profile, `[CR3S-` records) audits the
21-blocker readiness mask in-boot and requires it to equal exactly
the production NO-GO blocker (`RollbackMechanismNotVerified`),
switches to the detached candidate root with IF=0, runs a
deterministic workload under it (serial record, HHDM root-entry
readback, 16-frame Buddy arena, 64 heap blocks with pattern
verification and double-free rejection, 8 Buddy claim/return
pairs), recovers exactly one authorized guard `#PF` (exact
vector/error/CR2/RIP/CPL/CR3 match, one-shot, no transition
rollback armed), switches back to the exact old root, and returns
to the normal flow, which zero-fills and returns all candidate
table frames (`root_was_active_sustained=1`). SMEP/SMAP are
enabled only when CPUID advertises them and CR4 is restored
exactly; on the q35 default CPU neither is advertised. The host
transition model and replay checker recompute the accounting and
join the reclaim record. Production activation remains NO-GO and
the default boot is unchanged.

Require exact-commit CI with all 29 smoke profiles, all controls
and the CR3 sustained replay before accepting CR3-01.

### Quick checks from the source root

```sh
MODEL=src/cr3s.rs
rustc --edition=2021 --test -D warnings "$MODEL" -o /tmp/zyros-model
/tmp/zyros-model
python3 -m unittest discover -s tests -p 'test_cr3_sustained.py'
python3 scripts/check_cr3_sustained.py --replay-dir build --require-cr3-sustained
```

The last check consumes the full boot diagnostics directory.

## Historical KS-01b candidate before CI run 51415155561

Exact-commit CI run
[51408585145](https://github.com/alimousavifard/ZyrOS/actions/runs/51408585145)
(#387) passed on 2026-12-23 for PR #11 head
`7d686270f07557a23ff0c6c52a42a72ee8e312c4` in 3m51s total (job
3m47s) with all 27 smoke profiles. Accept KS-01a for the ADR-076
scope; it was squash-merged to `main` as
`10dafd272029b1e8a6be0ed9fcbcbf72ae9460a7`. The preemption
mechanism is proven; policy and KH-02 are the next package.

[ADR-077](decisions/ADR-077-scheduler-policy-kh02-locks.md)
documents the KS-01b candidate (`ZYR.02.02` and `ZYR.03.04`). A
separate `kernel-sched-policy` image (28th profile, `[SCHEDPOL-`
records distinct from the KS-01a `[SCHED-` prefix, contamination
checked both ways) repeats the calibration and read-only audit
in-boot and runs four script workers on a bounded FIFO run queue
with quantum 4 ticks (reset on dispatch, leftover never banked),
exactly 8 yields and two staggered sleeps (4/8/12/16 ticks) per
worker, the boot context as idle waiting with `sti; hlt` while
every live worker is blocked, level-triggered exactly-once wake,
and 16 locked heap blocks per worker under KH-02 IRQ-save lock
discipline (save IF, clear IF, depth counter, exact IF restore,
deferred-preemption check at unlock, no allocation in IRQ
context, lock never held across a switch; single-BSP IF
discipline, not an SMP spinlock, `GlobalAlloc` deferred). Tick
classification (preempt, quantum, solo, idle, stop) and
switch-cause accounting (preemptions, yields, sleep switches,
exits, boot dispatches, idle dispatches) are exact identities
recomputed by the replay checker; sleep duration is
lower-bounded only, the 512-tick cap aborts classed, PM elapsed
bounds are loose and stall-tolerant, and closure requires heap
zero, Buddy equality and APIC baseline equality except the one
named KS-01a closure IRR bit. Resources come from the inherited
profile-only Buddy zone and 8-frame heap arena. No priorities,
SMP locking, `GlobalAlloc`, IOAPIC routing, production-boot or
CR3 change is introduced.

Require exact-commit CI with all 28 smoke profiles, all controls
and the scheduler-policy replay before accepting KS-01b.

### Quick checks from the source root

```sh
MODEL=src/schedpol.rs
rustc --edition=2021 --test -D warnings "$MODEL" -o /tmp/zyros-model
/tmp/zyros-model
MODEL=src/arch/x86_64/interrupts/active_apic_transaction/timer_lifecycle.rs
rustc --edition=2021 --test -D warnings "$MODEL" -o /tmp/zyros-model
/tmp/zyros-model
python3 -m unittest discover -s tests -p 'test_kernel_sched_policy.py'
python3 scripts/check_kernel_sched_policy.py --replay-dir build --require-sched-policy
python3 scripts/check_apic_publication.py --replay-dir build --require-calibration --require-prediction --require-expiry --require-delivery-prep --require-delivery --require-periodic --require-sched --require-sched-policy
```

The last two checks consume the full boot diagnostics directory.

## Historical KS-01a candidate before CI run 51408585145

Exact-commit CI run
[51390568106](https://github.com/alimousavifard/ZyrOS/actions/runs/51390568106)
(#385) passed on 2026-12-23 for PR #10 head
`86a5208883ad6508e148c378c9c28b070ce30241` in 4m4s total (job
4m0s) with all 26 smoke profiles. Accept TM-01 for the ADR-075
scope; it was squash-merged to `main` as
`dab0fcc807295349feb566644cbf33c533abae85`. The periodic tick is
proven; scheduling is the next package.

[ADR-076](decisions/ADR-076-preemptive-kernel-scheduling.md)
documents the KS-01a candidate (`ZYR.02.02`, mechanism only;
policy, blocked states and KH-02 are KS-01b). A separate
`kernel-sched` image (27th profile) repeats the calibration and
the read-only audit in-boot, installs the 0x40 and 0xFF gates,
prepares four script workers (heap TCBs, 16 KiB Buddy stacks from
a dedicated profile-only Buddy zone, because the APIC mapping
lifetime does not overlap the final Buddy manager KT-01 used),
stages masked periodic LVTT `0x30040`, loads the planned count,
unmasks `0x20040`, and dispatches workers that run with IF=1.
Each tick CAS-claims ownership, increments the tick cell, reads
ISR evidence, writes exactly one EOI, then schedules in fixed
rotation through the unchanged KT-01 context switch; the outgoing
worker's saved rsp points into its IRQ frame and `iretq` resumes
the exact interrupted instruction. Each worker completes exactly
6,000,000 work units and at least 4 preemptions before exiting
through boot; switches decompose exactly into preemptions, exits
and boot dispatches. The 512-tick cap stops the timer in the
handler and aborts classed. PM elapsed bounds are loose and
stall-tolerant; closure restores every register written and
requires baseline equality except one named latched IRR bit for
vector 0x40, recorded as `closure_latched`. Heap accounting
returns to zero and Buddy accounting to the zone baseline. Any
ambiguity retains ownership with a classed failure record; there
is no drain, re-EOI or retry. No scheduling policy, run queue,
blocked state, KH-02, `GlobalAlloc`, IOAPIC routing,
production-boot or CR3 change is introduced.

Require exact-commit CI with all 27 smoke profiles, all controls
and the scheduler replay before accepting KS-01a.

### Quick checks from the source root

```sh
MODEL=src/sched.rs
rustc --edition=2021 --test -D warnings "$MODEL" -o /tmp/zyros-model
/tmp/zyros-model
MODEL=src/arch/x86_64/interrupts/active_apic_transaction/timer_lifecycle.rs
rustc --edition=2021 --test -D warnings "$MODEL" -o /tmp/zyros-model
/tmp/zyros-model
python3 -m unittest discover -s tests -p 'test_kernel_sched.py'
python3 scripts/check_kernel_sched.py --replay-dir build --require-sched
python3 scripts/check_apic_publication.py --replay-dir build --require-calibration --require-prediction --require-expiry --require-delivery-prep --require-delivery --require-periodic --require-sched
```

The last two checks consume the full boot diagnostics directory.

## Historical TM-01 candidate before CI run 51390568106

Exact-commit CI run
[51377921106](https://github.com/alimousavifard/ZyrOS/actions/runs/51377921106)
(#383) passed on 2026-12-23 for PR #9 head
`0596ed5d73e769f3f98ebda8b2ed9de766ee78ed` in 4m22s total (job
4m18s) with all 25 smoke profiles. Accept KT-01 for the ADR-074
scope; it was squash-merged to `main` as
`79485b7e1a34dacb222b08f23a8c27afbc7fcc3a`. Threading is proven
cooperatively; scheduling remains future work.

[ADR-075](decisions/ADR-075-periodic-lapic-tick.md) documents the
TM-01 candidate (`ZYR.02.01.02.002`, discharging the periodic-mode
note on that row on acceptance). A separate `lapic-periodic` image
repeats the calibration and the read-only audit in-boot, installs
the 0x40 and 0xFF gates, masks any unmasked non-timer LVT entry
for the armed window, enables SVR only if the audit found it
clear, stages masked periodic LVTT `0x30040`, loads the planned
count, unmasks `0x20040`, and opens one bounded STI window polling
the tick cell for exactly 16 deliveries at the calibrated nominal
1 ms period. The handler cycles ownership per tick, ticks exactly
once per entry, reads ISR bank 2 as in-service evidence every
tick, sets the need-resched flag, writes exactly one EOI per tick,
and stops the timer itself on the final tick before its EOI;
the spurious handler counts and never acknowledges. Cumulative PM
bounds carry one entry-latency allowance for the whole run, and a
coalesced poll observation (jump of two) is accepted and counted
while a larger jump is a classed failure. Closure masks and
restores every register written and requires exact baseline
equality with IRR and ISR idle before gate removal and teardown.
Any ambiguity retains ownership with a classed failure record;
there is no drain, re-EOI or retry. No scheduler, thread
interaction, heap, IOAPIC routing, production-boot or CR3 change
is introduced; the tick cell and need-resched flag are the KS-01
seam and nobody acts on them yet.

Require exact-commit CI with all 26 smoke profiles, all controls
and the periodic replay before accepting TM-01.

## Historical KT-01 candidate before CI run 51377921106


Exact-commit CI run
[51364507606](https://github.com/alimousavifard/ZyrOS/actions/runs/51364507606)
(#381) passed on 2026-12-23 for PR #8 head
`a8e4b51efe6a07575f143c46f103dcffeb937a1d` in 4m6s total (job
4m3s) with all 24 smoke profiles. Accept KH-01 for the ADR-073
scope; it was squash-merged to `main` as
`c8a9c5abf53dd6304b629a880e1383d64d82c07f`.

[ADR-074](decisions/ADR-074-cooperative-kernel-threads.md)
documents the KT-01 candidate (`ZYR.02.02`, first package under
that row). A separate `kernel-threads` image allocates TCBs from a
KH-01 heap over a 64-frame Buddy arena, claims one 16 KiB Buddy
stack per worker (canary zone, painted watermark, no guard page),
and runs a fixed round-robin script: 4 workers x 64 yields with
per-thread stack pattern verification, clean exit, capacity and
misuse rejection, exact heap accounting back to zero and exact
Buddy accounting equality at teardown. The switch saves only
callee-saved registers and rsp with IF clear; there is no
preemption, timer, scheduler policy, `GlobalAlloc`, production-boot
or CR3 change. KH-02 service wiring is deferred until preemption
(KS-01). Any mismatch retains every claim with a classed failure
record.

Require exact-commit CI with all 25 smoke profiles, all controls
and the threads replay before accepting KT-01.

### Quick checks from the source root

```sh
rustc --edition=2021 --test -D warnings src/thread.rs -o /tmp/zyros-threads
/tmp/zyros-threads
python3 -m unittest discover -s tests -p 'test_kernel_threads.py'
python3 scripts/check_kernel_threads.py --replay-dir build --require-threads
```

The last check consumes the full boot diagnostics directory.

## Historical KH-01 candidate before CI run 51364507606


Exact-commit CI run
[51356611838](https://github.com/alimousavifard/ZyrOS/actions/runs/51356611838)
(#379) passed on 2026-12-23 for PR #7 head
`888c6ec62452037f4a55b7061eb11c560aeb3263` in 4m10s total (job
4m7s) with all 23 smoke profiles. The first run #378
(51348618695) failed at the delivery step: the acceptance bound
compared tick-observation time against the expiry prediction with
no entry-latency allowance, although delivery itself worked
(reproduced locally in QEMU); the fix added a bounded 200 µs
entry-latency allowance. Accept WP06-13 for the ADR-072 scope; it
was squash-merged to `main` as
`b18adc703560bb44a3f5ed8f7f6e88a5a0fa2844`. WP06 is closed.

[ADR-073](decisions/ADR-073-kernel-heap.md) documents the KH-01
candidate (`ZYR.03.04`). A separate `kernel-heap` image claims a
fixed 64-frame arena from the committed Buddy runtime, runs a
scripted deterministic workload over the size-class heap core
(pattern verify, page-class exhaustion, double-free/foreign/invalid
rejection), requires exact heap accounting back to zero, returns
the arena and requires exact Buddy accounting equality. Any
mismatch retains the arena with a classed failure record. No
`GlobalAlloc`, `alloc` crate, production-boot or CR3 change is
introduced. Threads and scheduling remain open.

Require exact-commit CI with all 24 smoke profiles, all controls
and the heap replay before accepting KH-01.

## Historical WP06-13 candidate before CI run 51356611838

Exact-commit CI run
[51282631768](https://github.com/alimousavifard/ZyrOS/actions/runs/51282631768)
(#376) passed on 2026-12-23 for PR #6 head
`30b9bb100cf312d69667528dc1bdc0f5ddf0a08a` in 3m31s total (job
3m27s) with all 22 smoke profiles. Accept WP06-12 for the
preparatory scope in ADR-071; it was squash-merged to `main` as
`a3fe51f1996a040bda5a72f706d140ae1f62005b`.

[ADR-072](decisions/ADR-072-live-delivery.md) documents the
WP06-13 candidate. A separate `lapic-delivery` image repeats the
calibration and the read-only audit in-boot, installs the 0x40
and 0xFF gates, masks any unmasked non-timer LVT entry for the
armed window, enables SVR only if the audit found it clear,
stages and loads the timer masked, unmasks it, and opens one
bounded STI window polling the tick cell. The handler ticks
exactly once, reads ISR bank 2 as in-service evidence and writes
exactly one EOI; the spurious handler counts and never
acknowledges. Closure stops and masks the timer, restores every
register written, and requires exact baseline equality with IRR
and ISR idle before gate removal and teardown. Any ambiguity
retains ownership with a classed failure record; there is no
drain, re-EOI or retry. Production boot, the divider and
scheduling do not change.

Require exact-commit CI with all 23 smoke profiles, all controls
and the delivery replay before accepting WP06-13.

### Quick checks from the source root

```sh
MODEL=src/arch/x86_64/interrupts/active_apic_transaction/timer_lifecycle.rs
rustc --edition=2021 --test -D warnings "$MODEL" -o /tmp/zyros-model
/tmp/zyros-model
python3 -m unittest discover -s tests -p 'test_apic*.py'
python3 scripts/check_apic_publication.py --replay-dir build --require-calibration --require-prediction --require-expiry --require-delivery-prep --require-delivery
python3 scripts/check_pm_clock.py build
```

The last two checks consume the full boot diagnostics directory.

## Historical WP06-12 candidate before CI run 51282631768

Exact-commit CI run
[51276198068](https://github.com/alimousavifard/ZyrOS/actions/runs/51276198068)
passed on 2026-12-23 for PR #5 head
`f1599cd9392c50d7e56c68e4a346060ecbcfe83f`. Its
`Build kernel and boot-test in QEMU` job completed successfully in
3m37s with all 21 smoke profiles, including masked prediction and
real masked expiry. Accept WP06-11 for the masked scope in
ADR-070; it was squash-merged to `main` as
`95c4b27ea9ccfadf83ad37b2660a8a8f0dc42ae7`.

[ADR-071](decisions/ADR-071-delivery-preparation.md) documents the
WP06-12 candidate. A separate `lapic-delivery-prep` image repeats
the calibration, audits SVR, TPR and the non-timer LVT entries
read-only, installs and removes the 0x40 and 0xFF IDT gates inside
the APIC transaction lifetime with IF clear, and requires the
whole register set unchanged afterwards. Exact values are recorded
rather than required; reserved bits and undeliverable unmasked
vectors reject. The host ownership model gains the exactly-once
tick/EOI state machine for WP06-13. No SVR write, unmask, STI, EOI,
divider change or production-boot change is introduced. Live
delivery and scheduling remain open.

Require exact-commit CI with all 22 smoke profiles, all controls
and the delivery-prep replay before accepting WP06-12.

### Quick checks from the source root

```sh
MODEL=src/arch/x86_64/interrupts/active_apic_transaction/timer_lifecycle.rs
rustc --edition=2021 --test -D warnings "$MODEL" -o /tmp/zyros-model
/tmp/zyros-model
python3 -m unittest discover -s tests -p 'test_apic*.py'
python3 scripts/check_apic_publication.py --replay-dir build --require-calibration --require-prediction --require-expiry --require-delivery-prep
python3 scripts/check_pm_clock.py build
```

The last two checks consume the full boot diagnostics directory.

## Historical WP06-11 candidate before CI run 51276198068

[Run 371](https://github.com/alimousavifard/ZyrOS/actions/runs/50653516581)
passed on main at `37415ea299afbfcce2a3b2866e9970b1f10fa748` on
2026-12-20. Its `Build kernel and boot-test in QEMU` job completed
successfully in 3m 5s; the whole run took 3m 8s. Accept WP06-10 for
the masked LAPIC calibration scope in ADR-069.

[ADR-070](decisions/ADR-070-masked-one-shot-prediction.md) documents
the WP06-11 candidate. A separate `lapic-prediction` image repeats
the calibration, then loads the masked timer once more and compares
the elapsed counts in an independent four-millisecond PM window with
the interval predicted from the fitted rate. A separate
`lapic-expiry` image repeats the calibration, stages the masked
timer vector, loads a calibration-derived count, polls it to zero,
confirms it stays zero, and requires IRR/ISR to remain idle through
stop and LVTT restoration; a latched IRR bit has no authorized
cleanup and fails retained. Both record sets are replayed on the
host from the logged PM brackets. No unmasked delivery, EOI, divider
change or production-boot change is introduced. Live delivery and
scheduling remain open.

Require exact-commit CI with all 21 smoke profiles, all controls and
the new prediction and expiry replays before accepting WP06-11.

### WP06-11 local evidence

- All 574 Python tests passed, including 166 APIC tests and six new
  prediction and expiry replay tests covering PM wraparound, record
  mutation and control isolation.
- The project metadata check passed for baseline 0.0.80, and the CI
  workflow parsed as valid YAML.
- The Rust host-model tests were added but not run in this
  environment, where `rustc`, Cargo and QEMU are unavailable. QEMU
  and exact-commit CI evidence remain pending.

### Quick checks from the source root

```sh
MODEL=src/arch/x86_64/interrupts/active_apic_transaction/timer_lifecycle.rs
rustc --edition=2021 --test -D warnings "$MODEL" -o /tmp/zyros-model
/tmp/zyros-model
python3 -m unittest discover -s tests -p 'test_apic*.py'
python3 scripts/check_apic_publication.py --replay-dir build --require-calibration --require-prediction --require-expiry
python3 scripts/check_pm_clock.py build
```

The last two checks consume the full boot diagnostics directory.

## Historical WP06-10 candidate before Run 371

[Run 370](https://github.com/alimousavifard/ZyrOS/actions/runs/50650831668)
passed on main at `b8ce32b0b8413c4eeef61b6116dbce1c5d71c228`.
All five supplied artifact digests matched the job log. The 320 files
matched WP06-09. Its q35 PM timer completed two 3,580-tick windows.
All 565 Python tests passed in CI. The APIC, IRQ and PM replays passed.

### Timing and coverage

| CI run | Total | Batched validation build | Smoke profiles |
| --- | ---: | ---: | ---: |
| 368 | 155 s | 15 kernels in 53.87 s | 16 |
| 369 | 176 s | 16 kernels in 68.59 s | 17 |
| 370 | 202 s | 17 kernels in 54.34 s | 18 |

The last batch was 14.25 seconds faster while the whole run took
26 seconds longer. The host tools step rose from about 18 to 31
seconds. Individual runners and network costs vary. WP06-10 keeps
two workers and splits the three lighter profiles across the lanes.
Measure the new 18-kernel batch in CI.

### WP06-10 local evidence

- [ADR-069](decisions/ADR-069-lapic-calibration.md) documents the
  isolated experiment. All 19 smoke profiles passed in QEMU 10.0.13
  TCG on q35 with 256 MiB and one BSP. Three independent halted
  publication walks passed. The calibration profile had 37,128 bytes
  of stack headroom. The countdown control had 37,208 bytes.
- The smoke sample bounded the observed LAPIC countdown rate between
  995,353,257 and 1,000,972,925 counts/s. Twenty additional cold boots
  passed. Their widest relative interval was under 0.76%. Three traced
  boots verified the register order against PM and APIC device events.
  Four disposable builds perturbed load readback, clock progress, rate
  and final readback. All four stopped and retained the three tokens.
- Production (480,304-byte ELF) and exception images matched their
  Run 370 SHA-256 digests. The local model passed 35 tests including
  five PM tests and four new calibration tests. Memory-core tests
  passed in both configurations. Of 568 Python tests, 566 passed
  directly. Two QMP tests could not open filesystem sockets here and
  passed separately on connected socket pairs. Local boots used QMP
  stdio. CI retains its socket tests and hosted dependency checks.
- Require exact-commit CI, all controls and the new calibration replay
  before accepting WP06-10. Live delivery and scheduling remain open.

### Quick checks from the source root

```sh
MODEL=src/arch/x86_64/interrupts/active_apic_transaction/timer_lifecycle.rs
rustc --edition=2021 --test -D warnings "$MODEL" -o /tmp/zyros-model
/tmp/zyros-model
python3 -m unittest discover -s tests -p 'test_apic*.py'
python3 scripts/check_apic_publication.py --replay-dir build --require-calibration
python3 scripts/check_pm_clock.py build
```

The last two checks consume the full boot diagnostics directory.

## Historical WP06-09 candidate before Run 370

[Run 369](https://github.com/alimousavifard/ZyrOS/actions/runs/50647834807)
passed at `176b9107cd103ed0fb7b9a3e77cc2d7eb7af91e9` on main.
The five supplied artifact digests matched the job log. The 314 files
matched the prior WP06-08 candidate. Its masked countdown and synthetic
tick budget are now accepted. WP06-09 has local evidence only.
See [ADR-068](decisions/ADR-068-pm-clock.md).

### Development speed

| Run | Total | Validation builds | Smoke profiles |
| --- | ---: | ---: | ---: |
| 367 | 225 s | 14 serial, about 92.04 s | 15 |
| 368 | 155 s | 15 in two workers, 53.87 s | 16 |
| 369 | 176 s | 16 in two workers, 68.59 s | 17 |

Run 369 took 21 s longer than 368 and 49 s less than 367. These
measurements include changes in runner performance and test coverage.
The 367 estimate uses the sum through each Cargo release completion.
The next workflow keeps two workers and places the three lighter
non-Buddy builds on the longer lane. Measure that change in CI.

### WP06-09 local acceptance

- All 18 smoke profiles passed with QEMU 10.0.13 TCG, q35, one BSP
  and 256 MiB. The separate publication walk passed three times.
  The PM profile read two consecutive intervals of 3,580 ticks each
  during the smoke test. Three independent device traces verified
  the serial endpoints and read counts. The observed FADT is 24-bit.
- Host tests exercised 14,320 synthetic wrap positions across both
  counter widths. The negative VM experiments changed the observed
  firmware port, froze readings or simulated a reversal. All three
  halted before handoff. Incorrect port metadata caused zero PM reads.
- Production and exception ELF hashes match Run 369. The production
  file remains 480,304 bytes. The test adds no production clock code.
  PM profile final stack headroom was 41,544 bytes.
- Five new PM tests and 26 existing timer tests passed. Of 565 Python
  tests, 563 passed directly. Two local QMP socket tests encountered
  EPERM. Both passed with socket pairs. Local VMs used QMP stdio.
  CI retains the original socket tests.

### Fast checks from the source root

```sh
mkdir -p build
rustc --edition=2021 --test -D warnings src/arch/x86_64/pm_clock.rs -o build/test-pm-clock
build/test-pm-clock
python3 -m unittest discover -s tests -p 'test_pm_clock.py'
```

After booting all profiles, run `python3 scripts/check_pm_clock.py build`.
Next measure the masked LAPIC against the reference with explicit
bounds on sampling error. This step does not enable IRQs or scheduling.

## Historical WP06-08 candidate before Run 369

[Run 368](https://github.com/alimousavifard/ZyrOS/actions/runs/50645951807)
passed at `9369a05efd88a32651c4584a241bee3e66a53e49`. It accepted
WP06-07 and the two-worker workflow. The five supplied artifact
digests matched the job log. All 311 source files matched the
previous candidate. The new [ADR-067](decisions/ADR-067-masked-countdown.md)
describes WP06-08. It has only local evidence so far.

### Measured CI performance

| GitHub run | Total duration | Validation builds | Boot profiles |
| --- | ---: | ---: | ---: |
| [367](https://github.com/alimousavifard/ZyrOS/actions/runs/50641988278) | 225 s | 14 serial, about 92.04 s | 15 |
| 368 | 155 s | 15 in two workers, 53.87 s | 16 |

The full workflow took 70 s less (31.1%). Run 367 uses the sum from
each build step start through its Cargo release completion. Run 368
reports the whole batch. These runs differ in profile count and
environment timings. Host tool installation alone went from 26.69 s
to 14.62 s. This pair cannot isolate the effect of parallelism.

### Local candidate

- On q35 TCG with QEMU 10.0.13, one BSP and 256 MiB, all 17 smoke
  tests passed plus three publication walks. The new profile writes
  only the initial count, observes a strict decrease and stops the
  timer before teardown. Three independent traces verify both writes
  and every read against the control. Injected load mismatch, stalled
  observation and final divider mismatch all stopped with three
  tokens retained and zero returned. No interrupt was enabled.
- The production and exception ELF hashes match Run 368. Production
  remains 480,304 bytes on disk. The isolated countdown image
  reported 37,208 bytes of final stack headroom. No minimum RAM or
  timer frequency is inferred.
- All 26 timer tests passed on the host. A synthetic consumer exercised
  255 successive releases and cancellation, late entry, timeout,
  rejected restoration and setup abort. No scheduler is linked.
- Of 561 Python tests, 559 passed directly. Two QMP socket tests hit
  EPERM here and passed separately using connected socket pairs.
  QEMU used QMP stdio. CI keeps the original Unix socket tests.
- CI acceptance requires the full profile set and strict replay with
  `python3 scripts/check_apic_publication.py --replay-dir build --require-countdown`.
  Keep unmasked IRQ delivery, EOI and production CR3 changes closed.
  The next independent step is a reference-clock and wraparound check.

## Historical WP06-07 candidate before Run 368

[Run 367](https://github.com/alimousavifard/ZyrOS/actions/runs/50641988278)
at `2eab87089bd3870c2fa23efa4312166c422e0bed` passed WP06-05 and
WP06-06 on the host. The five supplied artifact digests matched the job
log. The 307 source files matched the prior candidate. WP06-07 and the
workflow change await CI. See [ADR-066](decisions/ADR-066-masked-lapic-restore.md).

### Local evidence

- On q35 TCG with QEMU 10.0.13, one BSP and 256 MiB, 16 boot profiles
  passed, plus three independent walks of the halted APIC image. Three
  device traces showed LVTT changing from 0x10000 to 0x10040 and back,
  with no count write, unmask or EOI. Two additional builds perturbed a
  readback. Both stopped with all three tokens held after restoration.
- All 20 host timer tests passed, including 672 one-bit readback faults.
  The Python suite passed 556 of 558 directly. Two QMP socket tests
  encountered EPERM locally. Both passed with connected socket pairs.
  The VM harness used QMP stdio. CI retains its original socket tests.
- Production and exception ELF digests matched Run 367. The production
  file was 480,304 bytes. Nine-profile allocator peaks remained at
  517 PMM and 15 Buddy frames. The separate restore image reported
  37,208 bytes of final stack headroom. This is a validation image only.

### Build timing and acceptance

Run 367 spent about 92 seconds from start of each of 14 independent
build steps to the corresponding Cargo release completion, summed from
the supplied logs. The new batch includes one additional restore image.
One local cold-target comparison on the same 15 profiles took 124.70 s
with one worker and 67.15 s with two. All 15 ELFs matched byte for byte.
This measures compilation only. Track the new batch and total duration
separately on GitHub before drawing a conclusion about end-to-end CI.

Each worker owns a Cargo target and a linker map, runs one build job at
a time and snapshots each ELF before reuse. Production and resource
inventories run first. VM boots and summaries remain sequential. Use
`python3 scripts/build_qemu_profiles.py --workers 1` to diagnose the
batch serially with Python 3.11 or later. No additional runner is used.

### Fast checks during development

```sh
MODEL=src/arch/x86_64/interrupts/active_apic_transaction/timer_lifecycle.rs
mkdir -p build
rustfmt --edition 2021 --check "$MODEL"
rustc --edition 2021 --test -D warnings "$MODEL" -o build/test-timer-lifecycle
build/test-timer-lifecycle --nocapture
python3 -m unittest discover -s tests -p 'test_apic*.py'
python3 -m unittest discover -s tests -p 'test_qemu_profile_builds.py'
```

Require all 16 QEMU boots and the separate publication walk, strict
`--require-restore` replay, both IRQ controls and normal resource audits.
Next resolve delivery closure before any live timer. In parallel, work
on the hosted tick-consumer contract with synthetic events only.

## Earlier evidence before Run 367

### WP06-05 and WP06-06 — original host candidate

This cumulative candidate starts at [Run 366](https://github.com/alimousavifard/ZyrOS/actions/runs/50630829960)
on `e8b09d5118f9640fd75eb20e20853b236435f822`. Run 366 accepted
WP06-04. Both host changes still require CI on this source.

[ADR-064](decisions/ADR-064-timer-lifecycle.md) covers cancellation,
timeouts and late delivery. [ADR-065](decisions/ADR-065-timer-restore.md)
adds rollback before arming and exact restoration after shutdown.
The mock token stays owned until the original configuration is verified.
A queued request survives an empty IRR sample. A late entry can receive
one mock EOI while preserving the cancellation or timeout with no tick.

### Current local checks

- The standalone Rust suite passed 17 tests including all five existing
  decoder tests. For wait budget 2 and drain budget 4, traversal of the
  13-event alphabet after arming covered 4,813 terminal traces. Release
  followed 15 fired, 28 cancelled and 16 timed-out traces. The other
  4,754 retained ownership. These are synthetic cases, not probabilities.
- Separate tests covered all eight original divider encodings and 640
  single-bit changes across the final 20 register words. Sixteen deliberate
  faults in isolated source copies were detected.
- Fifteen QEMU smoke profiles and three terminal walks passed with QMP
  stdio. Seven local kernel binaries matched the WP06-04 builds byte for
  byte. The production and exception ELF hashes matched Run 366.
  QEMU checks the existing kernel controls. The new model runs only
  on the host and adds no kernel code or storage.
- Of 553 Python tests, 551 passed directly. Two filesystem socket binds
  returned EPERM. The protocol tests passed with connected socket pairs.
  The original bind tests remain in CI.

### Reproduce the host check

```sh
MODEL=src/arch/x86_64/interrupts/active_apic_transaction/timer_lifecycle.rs
mkdir -p build
rustfmt --edition 2021 --check "$MODEL"
rustc --edition=2021 --test -D warnings "$MODEL" -o build/test-timer-lifecycle
build/test-timer-lifecycle --nocapture --test-threads=1
```

Next specify hardware evidence for delivery closure and review the
masked-only rollback path. Event budgets represent observations, not
elapsed time. No hardware timer was armed. Physical delivery, device
EOI, STI, scheduling and production CR3 changes remain closed.

## WP06-05 — earlier standalone host candidate before rollback

[Run 366](https://github.com/alimousavifard/ZyrOS/actions/runs/50630829960)
passed at `e8b09d5118f9640fd75eb20e20853b236435f822`. All five supplied
artifact digests matched GitHub and all 303 files matched the manifest.
CI passed 553 Python tests and the IRQ and APIC replays. The timer was
masked with zero counts, divisor two and no pending requests. Accept
WP06-04 for this read-only q35 snapshot.

[ADR-064](decisions/ADR-064-timer-lifecycle.md) introduces a standalone
Rust host model. One test binary includes the existing ISR and timer
decoders. CI runs it after formatting and before kernel builds.
An armed attempt holds a mock token until stop readback and independent
delivery closure. A late interrupt may receive one mock EOI while the
original cancellation or timeout remains in force. No late tick is
counted. An unresolved request or bad transition retains ownership.

### Local validation

- Rust 1.100.1 passed all 13 host tests including the five existing
  decoder tests. The model checked all 255 nonzero wait budgets and
  drain budgets 2 through 255. For wait 2 and drain 4, exhaustive
  traversal of the nine-event test alphabet after arming reached 897
  terminal traces. Six fired, 14 cancelled and seven timed out with
  release. The other 870 retained ownership. These are synthetic cases,
  with no statistical interpretation.
- Ten deliberate changes to private copies were detected, including a
  second acknowledgement, an extra late tick and a lost pending request.
  Four software IRQ tests also passed. Of 553 Python tests, 551 passed
  directly. Two filesystem socket binds returned EPERM. Both protocol
  cases passed separately on connected socket pairs. CI still tests bind.
- All 15 smoke profiles and three terminal publication walks passed
  under QEMU 10.0.13, q35 TCG, one BSP, 256 MiB, QMP stdio. Three
  independent traces confirmed the existing read-only LAPIC sequence.
  These checks cover the kernel controls. The lifecycle model runs on
  the host only.
- Production and exception ELF hashes matched Run 366. Seven compared
  kernel images were byte-identical to the local WP06-04 builds.
  The ISR image retained 37,160 bytes of stack headroom. No additional
  kernel storage, boot or ISO build is required for the model.

### Acceptance and next priority

From the source root run the following commands.

```sh
MODEL=src/arch/x86_64/interrupts/active_apic_transaction/timer_lifecycle.rs
mkdir -p build
rustfmt --edition 2021 --check "$MODEL"
rustc --edition=2021 --test -D warnings "$MODEL" -o build/test-timer-lifecycle
build/test-timer-lifecycle --nocapture --test-threads=1
```

Require a successful workflow on the new source before accepting WP06-05.
WP06 remains open. The finite model assumes an external guarantee that
delivery has ceased. Next specify how to obtain that guarantee and how
to roll back masked setup on failure. A finite number of empty samples
cannot establish it. Keep device programming, STI, live EOI, scheduling
and production CR3 changes outside this model.

## WP06-04 — masked LAPIC timer and pending requests accepted in Run 366

[Run 365](https://github.com/alimousavifard/ZyrOS/actions/runs/50628123850)
passed at `d7e380ac41b1c9913b5cb0480210ec0325ca794e`. The five supplied
artifact digests matched GitHub. The source manifest verified 301 files.
CI passed 550 Python tests, both ISR tests, the four software IRQ tests,
and the APIC and IRQ replays. Accept WP06-03 for idle ISR detection
and verified teardown on q35 with one BSP. The CI snapshot predates the
timer and IRR reads.

[ADR-063](decisions/ADR-063-lapic-timer-state.md) extends the isolated
ISR image. Reusing the same audited mapping avoids a new kernel build,
boot and frame transaction in CI. The timer probe requires a valid
version, idle ISR, live ownership and IF clear. It reads four timer
registers and all eight IRR banks. It makes no writes to the LAPIC.

### Local validation

- Rust 1.100.1, QEMU 10.0.13, TCG q35, 256 MiB, one BSP and QMP over
  stdio. All 15 smoke profiles and three terminal publication walks
  passed. The previous ISR image was also built and traced as a control.
- Three independent traces added exactly 12 device reads and zero
  writes relative to that control. QMP confirmed a masked one-shot,
  divisor 2, both counts zero, ISR and IRR empty, IF clear, unchanged
  CR3 and empty root slots 507 and 508.
- Eight private fault builds changed sampled data or dropped a result.
  Unmasked LVT, nonzero initial count, nonzero current count, reserved
  divider bit, pending vectors 64 and 255, busy ISR and missing sample
  all failed after release of three frames. Busy ISR skipped all timer
  and IRR reads. Thirteen incompatible feature pairs were rejected.
- Nine IRQ, ISR and timer Rust tests passed. Of 553 Python tests, 551
  passed directly. Two filesystem socket binds returned EPERM. Both
  QMP protocol tests passed on connected socket pairs. The original
  socket tests remain in CI.
- Production and exception ELF hashes matched Run 365. The isolated
  image added 1,120 text bytes and 48 peak stack bytes compared with
  the previous ISR image. Data and BSS section sizes matched. The peak
  reached 28,120 bytes with 37,160 bytes of headroom. Keep these figures
  separate from the nine-profile resource report.

### Acceptance and next priority

Run `python3 scripts/check_apic_publication.py --replay-dir path/to/logs --require-timer-state`
to require all prior controls and the full timer snapshot. For Run 365
archives use `--require-isr`. Device traces, fault injection and QMP
root inspection were local checks. Require a green workflow for the
new source before accepting WP06-04.

WP06 remains open. Next model masked setup, bounded waiting, cancellation,
late delivery and drain on the host. Preserve ownership until the device
is quiescent. An idle snapshot cannot prove delivery or future quiescence.
Hardware timer programming, STI, live EOI, scheduling and production CR3
changes remain outside this experiment.

## WP06-03 — read-only LAPIC in-service check accepted in Run 365

[Run 364](https://github.com/alimousavifard/ZyrOS/actions/runs/50617100472)
passed on main at `ecdf1808bfa280c6e56ff91170776c952544d401`.
All five artifact hashes matched the job and 299 source files matched
the manifest. CI passed 547 Python tests, four IRQ host tests, the APIC
controls and the two software IRQ probes. Accept WP06-02 for one
software tick and one mock EOI on the IF-clear BSP. The Run 364 image
predates the ISR probe.

[ADR-062](decisions/ADR-062-lapic-isr-snapshot.md) limits the
`qemu-lapic-isr-test` image to the audited xAPIC window. A supported
version and retained frame ownership precede eight aligned ISR reads.
The guest reports success only after release and an idle classification.
A nonempty sample diagnoses unexpected in-service state. The guest
issues no EOI and leaves the timer and interrupt routing unchanged.

### Local checks on the candidate

- QEMU 10.0.13, TCG q35, 256 MiB, one BSP and QMP over stdio. Fifteen
  smoke profiles and three terminal publication walks passed.
- Three independent ISR traces added exactly eight reads to the
  version-only control. All eight returned zero. No extra APIC writes
  or IOAPIC operations occurred. QMP confirmed a halted CPL0 CPU,
  IF clear, unchanged CR3 and empty root slots 507 and 508.
- Rust 1.100.1 host tests covered the idle state, all 256 single bits
  and 32,640 distinct pairs. Fault builds injected vector 64, vector
  255, two vectors, a missing result and an invalid version. All five
  rejected after unmap and recovery of three frames. The invalid version
  skipped ISR reads. Thirteen incompatible builds failed as intended.
- Of 550 Python tests, 548 passed directly. Two filesystem socket binds
  returned EPERM. Both protocol tests passed separately with connected
  socket pairs. Keep the original filesystem socket tests in CI.
- Production and exception ELF hashes matched Run 364. Relative to the
  version-only image the ISR test added 1,072 text bytes and 48 bytes of
  peak stack. Data and BSS section sizes matched. The ISR image had
  37,208 bytes of stack headroom. The nine-profile allocator baseline
  remains distinct from this test.

### Acceptance and priority

Replay with `python3 scripts/check_apic_publication.py --replay-dir path/to/logs --require-isr`.
This requires the earlier controls and rejects absent, reordered or active
ISR banks and premature success. Use `--require-mask` for Run 364 archives.
Device traces, QMP root checks and fault injection were local checks.

Require a successful CI run on the candidate before accepting WP06-03.
Next inspect masked timer configuration and pending state without writes.
Review ownership across asynchronous delivery, bounded waiting and drain
before a hardware test. Live EOI, STI, scheduling, production CR3 changes
and physical interrupt delivery remain outside this scope.

## WP06-02 — one software tick and one mock EOI accepted in Run 364

[Run 363](https://github.com/alimousavifard/ZyrOS/actions/runs/50614650622)
passed on main at `2151d390501d79b8234fb0f43e61c5082bd888e6`.
The five artifact hashes matched GitHub. All 297 files matched the
manifest. The job passed 544 Python tests, both IRQ host tests and
the APIC and software INT 0xff replays. Accept WP06-01 on one BSP
under q35. The CI image for Run 363 predates the timer experiment.

[ADR-061](decisions/ADR-061-q35-timer-accounting.md) limits the
new `qemu-irq-timer-test` image to one synchronous INT 0x40. A valid
frame consumes one tick, then records one mock EOI. Both transitions
are bounded. The caller rechecks the counts after IRETQ and IDT
restoration. A software INT never authorizes a LAPIC write.

### Local checks on the candidate

- Rust 1.100.1 and QEMU 10.0.13, TCG q35, 256 MiB, one BSP.
  Fourteen smoke profiles and three terminal walks passed using QMP
  over stdio. Four host IRQ tests passed. Of 547 Python tests, 545
  passed directly. Two filesystem socket binds returned EPERM. Both
  QMP protocol cases passed separately with connected socket pairs.
  GitHub CI retains the original socket tests.
- Three independent timer traces each showed one CPL0 software INT
  0x40, one tick and one mock EOI. The 219 APIC and IOAPIC events
  matched the normal control in order. QMP found IF clear, the CPU
  halted and both words of IDT slot 64 zero after return.
- Wrong vector, corrupt register, incorrect flags, omitted entry,
  changed return register, repeated accounting and missing mock EOI
  all stopped before boot success. Thirteen incompatible feature
  combinations failed at compile time.
- Production and exception ELF hashes matched Run 363. GNU size
  reported 272 more text bytes in the timer image than in the
  spurious image. Data and BSS section sizes matched. Both probes
  and normal telemetry measured 23,736 stack bytes at peak, leaving
  41,544 bytes. Keep these tests separate from the nine-profile
  resource baseline.

### Acceptance and next work

Run `python3 scripts/check_irq_entry.py --replay-dir path/to/logs --require-timer`
with normal, spurious and timer logs. CI requires all three pairs,
ordered markers, exactly one tick and one mock EOI, and no leakage.
For Run 363 archives omit `--require-timer`. Trace inspection and fault
injection were local checks. Require a green workflow on the new
source before accepting WP06-02.

WP06 stays open. Next review LAPIC mapping ownership, in-service
vector verification and teardown on failure. Physical timer delivery,
live EOI, STI, scheduling and production CR3 changes remain closed.

## WP06-01 — software IRQ entry and return accepted in Run 363

[Run 362](https://github.com/alimousavifard/ZyrOS/actions/runs/50295337877)
passed on main at `7d6a1c884c89c2d24ea1d91f19d6d5b00b27bd1f`.
All five supplied artifact hashes matched GitHub. The 292 source files,
539 Python tests, two mask-policy tests and strict APIC replay verified
the B.4 candidate. Gate B and WP05 are accepted on single-BSP q35.
The 24 inputs were already masked. No hardware delivery was exercised.

[ADR-060](decisions/ADR-060-q35-irq-entry.md) limits the new
`qemu-irq-entry-test` image to one software INT 0xff with IF clear.
A temporary DPL0 gate enters a separate assembly stub. A 168-byte frame
carries 15 full-width registers, the vector and five CPU return words.
The handler checks the interrupted state, DF and call alignment.
IRETQ restores the caller, which checks all registers, flags and RSP.
A one-byte atomic records successful dispatch. Only the caller restores
the vacant gate and logs success. The handler has no EOI or MMIO path.

### Local validation

- Rust 1.100.1, QEMU 10.0.13, q35 TCG, one BSP, 256 MiB. Thirteen
  smoke profiles and three terminal walks passed. QMP used stdio.
  Two Rust host tests exercised all 256 vector slots, oversized vectors
  and malformed frames. Of 544 Python tests, 542 passed directly.
  Two filesystem socket binds returned EPERM. Both protocol tests
  passed separately on connected pairs. CI retains real bind tests.
- In three independent traces QEMU recorded one ring-zero INT 0xff.
  The APIC/IOAPIC event stream matched normal boot exactly. At halt,
  QMP showed IF clear and two zero words at IDT base plus 255 times 16.
- Wrong vector, bad register, incorrect saved flags, post-return drift
  and omitted entry all stopped before boot completion. Thirteen
  incompatible feature sets failed to compile as intended.
- Production and exception ELF hashes matched Run 362. The IRQ test
  added 1,448 text bytes versus normal telemetry. Data and BSS section
  sizes were unchanged. Both measured 23,736 stack bytes at peak,
  leaving 41,544 bytes of headroom. The nine-profile resource baseline
  remains separate from the software entry test.

Replay with `python3 scripts/check_irq_entry.py --replay-dir path/to/logs`.
CI checks ordered serial and debug records and rejects leaks into other
profiles. Device traces, QMP memory inspection and faults are local.
Next review the bounded timer counter and exactly-once EOI with a
test sink. Physical IRQ delivery, live EOI, timer programming, SMP
and production CR3 remain outside this probe.

## WP05 T007 B.4 — q35 IOAPIC masking accepted in Run 362

[Run 361](https://github.com/alimousavifard/ZyrOS/actions/runs/50291974295)
passed on main at `d22652b2425771338525d4c30bfdf5d502d66c64`.
The five supplied artifact hashes matched GitHub. All 290 source files
matched the T006 candidate. All 535 Python tests passed. Independent
replay confirmed B.1, B.2 and B.3, including release and GSI 0–23.

[ADR-059](decisions/ADR-059-q35-ioapic-masking.md) scopes the new
`qemu-ioapic-mask-test` to one controller on single-BSP q35 with IF
clear. Reconcile MADT identity and range before the first RTE access.
Check the selector, write only each low word with bit 16 set and check
all writable fields on readback. Restore the selector even on partial
failure. Publish success only after reclamation. Keep discovery and
Local APIC controls separate. No high-half writes, unmask, routing,
IRQ dispatch, SMP or physical device support.

### Local validation

- Rust 1.100.1 and QEMU 10.0.13, q35 TCG, 256 MiB. Twelve smoke
  profiles passed, plus three repeated terminal walks. Local QMP used
  stdio. All 146 APIC tests passed. Of 539 Python tests, 537 passed
  directly. Unix socket binds returned EPERM for two tests. Both passed
  separately on connected pairs. CI keeps the original bind tests.
- Three mask traces matched the discovery control plus exactly 171
  events each, including 24 low writes and 48 data reads. Selectors
  advanced by two from 0x10 to 0x3e and returned to 0x3e. Each input
  was already masked (0x10000). Two Rust host tests checked the actual
  bit policy, including all 65,536 low words with high bits clear or
  set, changes in status and drift of each writable bit.
- Seven fault injections stopped boot. A failed discovery selection
  reclaimed the three frames. Bad ID, short range, selector mismatch
  before a write, lost mask, changed vector and ambiguous restoration
  retained all three without retry. Faults simulate corrupt inputs or
  readbacks. No fault test deliberately unmasked a device. Nine
  incompatible feature combinations were rejected at compile time.
- Production and exception ELF hashes matched Run 361. Compared to
  the current discovery control, B.4 added 1,040 text bytes with
  unchanged data and BSS. Compared to the previous discovery build,
  B.4 added 1,072 text bytes. Its stack peak stayed at 28,296 bytes
  with 36,984 bytes of headroom. The current discovery control peaked
  at 28,312 bytes. The nine-profile resource report remains separate.
  Each successful mask boot restored 11 tables, zero target aliases
  and 16 free frames after releasing all three held frames.

Replay with `python3 scripts/check_apic_publication.py --replay-dir path/to/logs --require-mask`.
Use `--require-ioapic` for Run 361. Device tracing and fault injection
are local checks. The workflow adds host policy tests, one isolated
build and boot, and ordered serial evidence validation. ADR-060 records the Gate B
review following Run 362.

## WP05 T006 B.2–B.3 — IOAPIC discovery accepted in Run 361

[Run 360](https://github.com/alimousavifard/ZyrOS/actions/runs/50289170214)
passed on main at `b30dea70133cccd7a28f0cd561acdc008054b067`.
All 289 source files matched B.1. The 531 Python tests passed.
The supplied logs also passed strict off-runner replay including B.1.
The previous CLI parsed `--require-lapic` but did not forward it.
Both logs were present in Run 360. Regression tests now cover missing
log pairs as well as malformed evidence.

[ADR-058](decisions/ADR-058-q35-ioapic-discovery.md) scopes the new
`qemu-ioapic-discovery-test` to one IOAPIC on single-BSP q35 with
interrupts disabled. Keep B.1 as an independent control. Read ID and
Version once each, restore IOREGSEL and verify the exact second leaf
including its Accessed and Dirty bits. Reuse Gate A.1 to check the
MADT identity and derive inclusive GSI bounds after reclamation.
No IOWIN writes, routing, masking, SMP or physical device support.

### Local validation

- Rust 1.100.1 and QEMU 10.0.13, q35 TCG, 256 MiB. Eleven smoke
  profiles and a separate terminal walk passed. Local QMP used stdio.
  All 142 APIC tests passed. Of 535 Python tests, 533 passed directly.
  Two Unix socket binds returned EPERM. Both protocol tests passed
  separately on connected socket pairs. CI retains the real bind tests.
- Against the B.1 trace, each of three discovery boots added exactly
  nine IOAPIC events. Three selector writes selected 0, 1 and the saved
  0x3e. ID 0 matched MADT. Version 0x00170020 gave 24 entries, GSI
  0–23. Cleanup restored 11 tables, zero target aliases and 16 free
  frames. No register result was published before all three releases.
- Seven injected faults failed closed. Bad ID, reserved bits, bad
  selection echo and invalid LAPIC version failed after reclamation.
  Uncertain restoration, wrong target and unexpected Dirty state
  retained all three frames. Nine incompatible feature sets failed
  compilation as expected.
- Production and exception ELF hashes matched Run 360. Compared with
  B.1 the isolated image added 2,296 text bytes with unchanged data
  and BSS. Peak measured stack grew 272 bytes to 28,296. Headroom
  was 36,984 bytes, 4,216 above the 32 KiB floor. The two device
  profiles remain separate from the nine-profile resource report.

Replay with `python3 scripts/check_apic_publication.py --replay-dir path/to/logs --require-ioapic`.
For Run 360 use `--require-lapic` instead. The independent trace comparison
and fault injection are local checks. Run 361 accepted discovery. ADR-059
reviews T007 for a separate test image.

## WP05 T006 B.1 — one Local APIC Version read, accepted in Run 360

[Run 359](https://github.com/alimousavifard/ZyrOS/actions/runs/50286120858)
passed on main at `f0d2d00ef54ab7d5d0ea126f2b1d6e5628b76064`.
All 288 source files matched the Gate A.2 candidate. All 526 Python
tests, nine regular QEMU profiles, terminal walk and replay passed.

[ADR-057](decisions/ADR-057-q35-local-apic-version-read.md) limits
the new `qemu-lapic-version-test` image to a single xAPIC Version read.
It adds one build and boot to CI. Production, the nine original profiles
and the terminal image retain their access policy. CI checks the new
profile separately from the existing nine-profile resource comparison.

### Local validation

- Rust 1.100.1 and QEMU 10.0.13 on q35 with one BSP, IF clear, 256 MiB,
  no network and QMP over stdio. All ten regular profiles and the
  separate terminal inspection passed. The Run 359 logs also replayed.
- Three QEMU device traces matched the Buddy-only control plus one Local
  APIC register read each. Raw `0x00050014` decodes to version `0x14`,
  maximum LVT index 5 and no EOI broadcast suppression. No extra Local
  APIC write or IOAPIC event occurred. All cases restored 11 active
  tables, zero target aliases and 16 free frames before the result.
- A mismatched physical target stopped before access with three tokens
  retained. Injecting a reserved bit into the saved value failed after
  full reclamation. All nine conflicting feature combinations failed
  compilation at the isolation guard.
- Production and exception ELFs match Run 359 byte for byte. Compared
  with the plain Buddy test, B.1 adds 832 text bytes and 48 observed
  stack bytes. Data and BSS are unchanged. The B.1 stack peaked at
  28,024 bytes, leaving 37,256 bytes above the canary.
- All 138 APIC tests passed. The full Python suite passed 529 of 531
  directly. Two QMP fixtures hit EPERM during filesystem socket bind.
  Both protocol tests passed separately over connected socket pairs.

### Replay

Extract the boot diagnostics and run the host check from the repository.

```sh
python3 scripts/check_apic_publication.py --replay-dir path/to/logs --require-lapic
```

Omit `--require-lapic` for Run 359. Existing B.1 files always trigger
validation. Recorded guest logs check ordering and decoded values.
The independent device trace comparison is local evidence.

Run 360 verified B.1. ADR-058 covers the separate selector contract.
B.1 added no interrupt delivery, masking or production MMIO.

## WP05 Gate A.2 review — q35 lifecycle accepted, host replay accepted in Run 359

[Run 358](https://github.com/alimousavifard/ZyrOS/actions/runs/50282049498)
passed on main at `dd264d83d23cfc17300a5594dc1525e2b1d2c83c`.
All 288 source files matched the A.2.2.3-05 candidate. The 520 Python
tests included both QMP socket cases. Nine regular boots and the separate
terminal inspection passed. All eight reclaiming paths returned to 11
active tables, zero APIC target aliases and 16 free frames. The five final
INVLPG boundaries and all five unlink boundaries were exercised.

[ADR-048](decisions/ADR-048-xapic-ioapic-discovery-safe-initialization.md)
records the review. Acceptance covers a four-level, single-BSP q35 guest
with IF clear. ADR-057 subsequently reviewed the first Local APIC read.

### Host validation candidate

Run the same checks on an extracted boot diagnostics artifact.

```sh
python3 scripts/check_apic_publication.py --replay-dir path/to/diagnostics
```

The new CI step uses the existing logs. It adds no VM boot. The live
and recorded walkers compare halted CR0, CR3, CR4 and EFER with the
guest snapshot before reading any table. Each profile uses its own root.
For example, Run 358 used 0xff91000 for prepared descriptors and
0xff7d000 for the terminal walk. Replaying logs can catch inconsistent
evidence. It cannot independently observe TLB contents or attest origin.

Local checks used Rust 1.100.1 and QEMU 10.0.13, q35, one BSP, 256 MiB,
network disabled and QMP over stdio.

- Both the Run 358 and local diagnostic sets passed replay. All nine
  local profiles, a live terminal inspection and three repeats passed.
- All 133 APIC tests passed. The full suite passed 524 of 526 directly.
  Two filesystem socket fixtures hit EPERM during bind. The protocol
  tests passed separately over connected pairs.
- Kernel sources and build flags are unchanged. Production and exception
  ELF hashes match Run 358 at 480,304 and 716,296 bytes. Run 358 peak
  bootstrap stack use was 28,264 bytes with 37,016 bytes remaining.

Run 359 confirmed the host replay. The first-access review is recorded in ADR-057.

## WP05 A.2.2.3-05 — final invalidation passed Run 358

After removing both leaves and all three parents, the BSP starts a new
four-address INVLPG batch. It keeps all three frames until invalidation
and the independent absence audit finish. Each test pauses at a different
position from its post-install cut so a reused cursor is detectable.

| Profile | Post-install prefix + suffix | Pause after clears | Final prefix + suffix |
|---|---|---:|---|
| Bitmap capacity | 0 + 4 | None | 2 + 2 |
| IST | 1 + 3 | 2 | 3 + 1 |
| CR3 rollback | 2 + 2 | 3 | 4 + 0 |
| HHDM NX rollback | 3 + 1 | 4 | 0 + 4 |
| Prepared descriptors | 4 + 0 | None | 1 + 3 |

Local evidence uses Rust 1.100.1 and QEMU 10.0.13 with one q35 BSP,
256 MiB, no network and QMP over stdio.

- Nine boots and a separate terminal inspection passed. All eight
  reclaiming paths restored 11 tables, zero target aliases and 16 free
  frames. Normal boot emitted no live APIC records.
- Five instruction traces confirmed one install, five clears and the
  ordered batches of four addresses. Five further QMP inspections found
  the parent slot and all 1,536 detached entries zero at halt.
- All 27 fault variants stopped with three tokens and zero returns.
  These include eight failures at the final pause. A second boot per
  variant confirmed the clear count through guest memory reads.
- All 127 APIC tests and 272 host atomic clear cases passed. Both
  Memory Core configurations passed hosted and freestanding checks.
  The Python suite passed 518 of 520 directly. Two QMP fixtures hit
  EPERM while binding filesystem sockets. Both protocol tests passed
  separately using connected socket pairs.
- Production and exception ELFs match Run 357 byte for byte at 480,304
  and 716,296 bytes. The HHDM NX test adds 928 text bytes with unchanged
  data and BSS. Worst observed stack use rose by 256 bytes to 28,264.
  Headroom is 37,016 bytes, 4,248 above the 32 KiB floor. The new checks
  use existing profiles, frames and scratch storage.

Run 358 confirmed all five final splits. Coverage is limited to controlled
instruction boundaries on a single BSP with IF clear. Gate B remains
blocked pending a separate first-access review. No MMIO was added.

## CI Run 50246611325 — A.2.2.3-04 accepted

[Run 357](https://github.com/alimousavifard/ZyrOS/actions/runs/50246611325)
passed on main at `e3366ed6e4d30b3719e1b9789049a89f384a6907`.
All 288 files matched the candidate. All 517 Python tests, nine regular
boots and terminal inspection passed. The five post-install cuts and three
combined pauses passed. Replay of the terminal walk confirmed both targets,
both guards and the three retained tables on four-level q35.

## WP05 A.2.2.3-04 — interior post-install cancellation passed Run 357

The single-BSP QEMU profiles now test every cut in the four-address
post-install batch. The owner can complete only the unexecuted suffix.
A failed instruction, mismatched root or uncertain state halts the BSP
with all three tokens held. No new boot or frame reservation was added.

| Test profile | Completed before cancellation | Completed during rollback | Later teardown pause |
|---|---:|---:|---:|
| Bitmap capacity | 0 | 4 | None |
| IST | 1 | 3 | 2 clears |
| CR3 rollback | 2 | 2 | 3 clears |
| HHDM NX rollback | 3 | 1 | 4 clears |
| Prepared descriptors | 4 | 0 | None |

Local validation used Rust 1.100.1, QEMU 10.0.13, one q35 BSP, 256 MiB,
networking off and QMP over stdio.

- All nine regular boots and the terminal inspection passed. All eight
  reclaiming profiles restored 11 tables, zero APIC target aliases and
  16 free frames. The normal profile had no live APIC markers.
- Five instruction traces independently verified the split at batch
  entry, the ordered addresses, a single installation and five clears.
  Each boot executed 24 window INVLPGs including the private probe.
  In five further boots, QMP found the root slot and all 1,536 words
  zero at halt.
- Nineteen mutated images retained the three tokens with no handoff.
  A second boot of each image confirmed the exact removal prefix via
  QMP. A host harness passed 272 atomic clear cases.
- Production remained identical to Run 356 at 480,304 bytes. The
  exception ELF grew from 711,968 to 716,296 bytes. Executable code
  grew by 784 bytes and crossed a 4 KiB file alignment boundary. BSS
  stayed constant. Peak stack use rose by 16 bytes to 28,008, leaving
  37,272 bytes free, 4,504 bytes above the 32 KiB floor.
- Both Memory Core configurations passed hosted and freestanding
  checks. All 124 APIC Python tests passed. Of 517 Python tests, 515
  passed directly. Two filesystem socket fixtures encountered EPERM
  during setup. Both protocol cases passed on connected socket pairs.

Review the five splits and three combined pauses in exact-commit CI.
Next, test controlled cancellation during the final flush after root
unlink. Gate B, MMIO and SMP remain outside this experiment.

## CI Run 50243779380 — A.2.2.3-03 accepted

Run 356 passed at `65432d0b723bc1555a915a69609472085fd0e966`.
All 288 source files matched the local candidate. The 514 Python tests,
nine regular boots and terminal inspection passed. Both endpoint
cancellations returned all frames. Independent replay verified the
terminal mapping with both guards and all three retained tables.

## WP05 A.2.2.3-03 — controlled cancellation passed Run 356

After a successful parent CAS, two existing capacity tests now cancel
before verification. The bitmap test cancels before local invalidation.
The prepared-descriptor test cancels after all four invalidations.
Each must audit all 1,536 words and emit a rollback-only record. Five
profiles retain their teardown pauses and one remains uninterrupted.

Local validation used Rust 1.100.1 and QEMU 10.0.13 on q35 with one
BSP, 256 MiB, networking off and QMP over stdio.

- All nine standard boots and the terminal test passed. Eight cycles
  returned from 14 tables to 11 with zero target aliases and all 16
  frames free. The normal image had no live markers.
- Both cancellation traces showed one installation, one four-address
  batch after installation, five clears and one final four-address
  batch. Including preflight and the private probe each used 24 INVLPGs.
  Independent QMP reads after halt found the root slot and all 1,536
  retained-page words zero in both profiles.
- Sixteen separately mutated images halted with three tokens held and
  no frame handoff. QMP readback verified each expected prefix of zero
  through five removals. The atomic clear harness passed 272 cases.
- The production ELF is identical to Run 355 at 480,304 bytes. The
  exception ELF grew by 264 bytes to 711,968 with unchanged BSS.
  Peak stack use stayed at 27,992 bytes, leaving 37,288 bytes free.
- Both Memory Core configurations passed host and freestanding checks.
  All 121 APIC Python tests passed. Of 514 Python tests, 512 passed
  directly. Two filesystem socket fixtures hit EPERM at setup. Both
  protocol cases passed separately with connected socket pairs.

Next, review both cancellation records in CI. Exercise an interrupted
invalidation batch before considering any extension to Gate A. Partial
batches and uncertain ownership still halt. No MMIO or SMP is enabled.

## CI Run 50241336853 — A.2.2.3-02 accepted

Run 355 passed at `aeff67057b15766733fe842e5a374bd62148b455`.
All 288 source files matched the candidate. All 511 Python tests,
nine standard boots and the terminal inspection passed. The five
pauses left 14, 14, 13, 12 and 11 active tables respectively. Each
resumed once and recovered all frames. Three clean controls passed.
The independent terminal dump confirmed both guards and the subtree.

## WP05 A.2.2.3-02 — single-pause recovery passed Run 355

The QEMU-only owner can resume once after a verified removal. The
five cut points cover both leaves and all three parent links. A pause
after the last link still requires the final four invalidations. The
other three specialized boots run uninterrupted. No extra profile,
heap allocation or frame reservation is needed.

Local results with Rust 1.100.1, QEMU 10.0.13, q35, 256 MiB, one
BSP, networking off and QMP over stdio follow.

| Profile | Confirmed clears at pause | Active tables at pause | Remaining clears |
|---|---:|---:|---:|
| Exception | 1 | 14 | 4 |
| IST | 2 | 14 | 3 |
| CR3 rollback | 3 | 13 | 2 |
| HHDM NX rollback | 4 | 12 | 1 |
| Free-block capacity | 5 | 11 | 0 |

- All nine standard boots and the terminal test passed. All eight
  reclaiming cycles restored 11 tables and 16 free frames with zero
  target aliases. The normal boot had no live APIC markers.
- The exception TCG trace showed one publication and exactly five
  successful clears. The private probe and live cycle used 12 local
  INVLPGs each. A host harness passed 272 atomic clear cases.
- All 14 deliberately mutated images halted with three tokens held
  and zero returns. In independent boots, QMP confirmed the expected
  prefix in all 14 cases and five cleared words in the original image.
- The production ELF matches Run 354 byte for byte at 480,304 bytes.
  The exception ELF grew by 472 bytes to 711,704 with unchanged BSS.
  Peak measured stack use grew by 32 bytes to 27,992. The lowest
  headroom was 37,288 bytes, 4,520 bytes above the 32 KiB floor.
- Both Memory Core configurations passed host tests and freestanding
  checks. All 118 APIC Python tests passed. Of 511 Python tests, 509
  passed directly. Two filesystem socket fixtures hit EPERM in setup.
  Both protocol cases passed on connected pairs. CI retains the real
  filesystem socket path.

Review the five resume receipts and three controls on the pushed
commit. Next, isolate errors after publication but before verification.
Ambiguous failures retain ownership and halt. Gate B stays closed.

## CI Run 50238124140 — WP05 02c-4 and A.2.2.3-01 accepted

Run 354 passed at `71e34a909441667237748885f605b2ce093867f2`.
The source archive matched all 288 files of the local 02c-3h tree.
All 508 Python tests, nine standard boots and the terminal inspection
passed. The eight live cycles each returned all three frames. The
terminal dump independently confirmed both guards and 1,536 suffix
entries. Acceptance is limited to the verified q35 single-BSP path.

## WP05 02c-3h and A.2.2.3-01 — verified unmap passed Run 354

Each of the eight specialized Buddy profiles now publishes two UC
pages after its private probe. It removes both leaves and three
parent entries before returning any tokens. Normal boot stays outside
this experiment. The independent terminal image still halts with the
mapping intact for a CR3 walk.

Local results with Rust 1.100.1 and QEMU 10.0.13 on q35, one CPU,
256 MiB, networking off and QMP stdio follow.

- Nine standard boots and the terminal boot passed. Eight live cycles
  went from 11 tables to 14 and back to 11. Each left zero APIC target
  aliases and restored the complete 16-frame validation zone.
- A TCG trace showed one install and five successful bottom-up clears.
  The live cycle used 12 INVLPGs, four before publication, four after
  it and four after unmap. The preceding private probe used 12 more.
- Twelve mutated images halted with all three tokens and no handoff.
  QMP readback in separate boots verified the expected removal prefix
  from zero to five entries. In the unmodified exception image all five
  words were zero after release. A host harness exercised 272 atomic
  clear cases including Accessed drift and conflicting bits.
- Production matched Run 353 at 480,304 bytes. The exception test ELF
  grew from 694,904 to 711,232 bytes with unchanged BSS. Peak stack
  use rose from 23,784 to 27,960 bytes. Minimum headroom was 37,320
  bytes, 4,552 above the 32 KiB requirement.
- Both Memory Core configurations passed host tests and freestanding
  checks. Of 508 Python tests, 506 passed directly. Two AF_UNIX socket
  fixtures hit EPERM during setup. Both protocol cases passed separately
  over connected socket pairs. The normal CI socket path is unchanged.

Run 354 verified the eight cycles and the independent terminal dump.
Conflicting or uncertain state still halts with the owner in scope.
Gate B, MMIO access and SMP remain closed.

## CI Run 50140332596 — WP05 02c-3g passed its terminal test

Run 353 on main at `395455094c24ca8cfca10f5f567804836eba7cc4`
passed 504 Python tests, nine standard boots and a terminal publication
boot in 2m 8s. The five supplied artifact hashes matched GitHub and
all 287 source manifest files matched the previous local snapshot.
Replay of the halted CR3 dump confirmed both guards and all 1,536
suffix entries. The eight conventional profiles still ran only the
private probe, leaving ADR-056 matrix acceptance open.

### Earlier local checks for 02c-3g

The additional q35 test image installs one previously absent PML4 entry
with a strong zero-to-child CAS. It checks two exact-UC 4 KiB mappings,
both guards and all three retained table frames. The BSP halts with IF
clear. A host check reads CR3 and walks the tables via QMP without
following the MMIO leaves. The normal ISO and nine existing tests keep
their earlier behavior.

Local checks used Rust 1.100.1 and QEMU 10.0.13 with one CPU, 256 MiB
and networking off. The production and exception ELFs matched Run 352
byte for byte at 480,304 and 694,904 bytes respectively.

- Nine existing profiles passed using QMP stdio. The new image passed
  its separate terminal check. The active table count rose from 11 to
  14. Three frames (12 KiB) remained allocated out of the existing 16.
  Stack high-water was 23,736 bytes with 41,544 bytes of headroom.
- A single-instruction TCG trace recorded four window INVLPG operations,
  one successful locked CMPXCHG at root slot 508, then four more
  window INVLPG operations. The independent QMP dump checked both
  guards and all 1,536 words in the suffix.
- Nine fault boots stopped with three held tokens and zero returned
  slots. Two stopped before installation and seven after it. None
  reported verification or reached reclamation.
- All seven new host tests passed. The full Python run had two local
  AF_UNIX socket creation errors. The same QMP protocol cases passed separately
  with connected socket pairs. Filesystem socket coverage awaits CI.

Review the exact CI commit and its terminal walk before accepting
02c-4. A.2.2.3 must prove safe detach, invalidation and ownership
recovery before any live frame can be recycled. Gate B is closed.

## CI Run 50135528891 — WP05 02c-3f passed CI

Run 352 at `ff40e91f501969e83f4abd1f4b0fea5c2137a223` on main
passed 497 Python tests and nine QEMU profiles in 2m 23s. All five
supplied artifact digests matched GitHub. All 284 manifest files
matched the previous local snapshot including the platform lock.
Eight specialized boots recorded one live zero CAS and no publication.

### Earlier local checks for 02c-3f

The retained single-BSP probe now performs one strong compare-exchange
on the actual missing parent. Both operands are fixed at zero. The probe
counts one active-table write and zero publications. It cannot supply a
child address. A conflict, uncertain readback, re-entry or missing proof
stops boot with the owner in scope.

Local validation used Rust 1.100.1 and QEMU 10.0.13, q35, one CPU,
256 MiB, networking off and QMP over stdio. CI keeps Unix sockets.

- All nine profiles passed. Each of the eight specialized profiles
  recorded one live zero CAS, no APIC publication, 12 local INVLPG
  operations and 16 free frames after cleanup. Normal boot excluded
  the probe.
- A separate single-instruction TCG trace on the exception image showed
  one locked CMPXCHG at the HHDM address of CR3 slot 508. Both operands
  were zero. ZF was set and the subsequent load returned zero. CPL was
  zero and IF was clear. Another trace verified all 12 INVLPG addresses.
- A host fixture exercised the candidate primitive on private memory.
  All 2,048 empty slots across four parent levels passed. All 135,168
  occupied slots kept their words. The fixture rejected 78 invalid inputs.
- Forty injected failures stopped with three held tokens and empty
  return slots. Seven new cases cover re-entry, lost evidence, index
  overflow, a leaf level, a stale snapshot, an occupied shadow word and
  a simulated nonzero readback. The separate pre-install control restored
  16 free frames before propagating the expected private probe error.
- Four compile-fail tests passed, including two overlapping borrow cases.
  Both memory-core configurations and all 55 APIC transaction tests
  passed. Of 497 Python tests, 495 passed. Two QMP tests could not create
  AF_UNIX sockets here. Run 351 passed both on the previous source.
- Production was byte-identical to the 480,304-byte Run 351 ELF. The
  exception ELF grew by 584 bytes to 694,904 bytes. PT_LOAD file sizes
  grew by 768 bytes in total with unchanged page-rounded coverage.
  Stack high-water stayed at 23,784 bytes and minimum headroom at 41,496.

This verifies access to the slot with unchanged contents. No new page
translation or device access is enabled. Before a nonzero publication,
bind ownership to the reachable subtree through verification and every
failure path. Require separate review of rollback and reclamation.

## CI Run 50132572445 — WP05 02c-3e passed CI

Run 351 at `564aa162b88c6b0fe770a1e4b5abf4ee305a82a2` on main
passed 494 Python tests and nine QEMU profiles in a 2m 46s workflow.
The five supplied artifacts matched GitHub's SHA-256 digests. All 284
files matched the local 02c-3e tree including the platform lock.

### Earlier local checks for 02c-3e

The QEMU transaction now checks the active parent before its private CAS
and again before authorizing frame return. Require one 4 KiB HHDM mapping
of the parent frame with writable, supervisor-only, NX permissions and
a write-back PAT selector. Reject a shared ancestor on the target path.
Compare both observations, including the HHDM leaf slot and all bits
except hardware Accessed and Dirty. Stop with the tokens on uncertainty.

Local checks used Rust 1.100.1 and QEMU 10.0.13 on q35 with one CPU,
256 MiB and no network. Local QMP used stdio. CI keeps Unix sockets.

- All nine boots passed. Eight specialized profiles reported one parent
  alias and zero incoming edges because the missing entry was in the
  level-four root at index 508. Each recovered all 16 frames. Normal
  boot excluded the experiment. A filtered trace verified twelve local
  INVLPG operations in order on the exception build.
- A host fixture executed the same path checker on 21 four- and five-level
  layouts. It rejected 20,166 duplicate, missing, altered or malformed
  cases. Deeper paths were tested synthetically only.
- All 33 injected failures halted with three held tokens and empty return
  slots. Eight new mutations change observed alias counts, virtual address,
  PAT, leaf readback, leaf identity, software bits or parent readback.
  The separate before-arm control restored 16 free frames and correctly
  reported its injected failure. No injection is enabled in the source.
- Both memory-core configurations, both compile-fail checks and all 52
  APIC transaction tests passed. Of 494 Python tests, 492 passed. Two QMP
  tests could not create AF_UNIX sockets here. Both passed in Run 350.
- Production matched the 480,304-byte Run 350 binary by SHA-256. Exception
  ELF size increased from 689,552 to 694,320 bytes. The sum of PT_LOAD
  file sizes increased by 2,200 bytes. Zero-fill sections stayed at
  1,609,728 bytes. Maximum stack use was 23,784 bytes, up 48 bytes,
  leaving 41,496 bytes above the canary.

The checks establish the observed mapping and path under the single-BSP
boot contract. They grant no active write authority. After CI, review the
lifetime of the active-slot writer and its owning zone through success and
failure before allowing publication. Gate B remains closed.

## CI Run 50129959975 — WP05 02c-3d passed CI

Run 350 at `9a6561113ec61435b2ccaa40bfa3309a66590916` on main
passed 491 Python tests and nine QEMU profiles in a 2m 02s workflow.
All five supplied artifact hashes matched GitHub. All 284 files in the
source snapshot matched the local 02c-3d tree, including the platform lock.

### Earlier local checks for 02c-3d

A zero parent after a failed probe could previously enter the same
cleanup audit as a failure before installation. The retained owner now
records the attempt before CAS. Only an untouched pre-install error or
a successful detach with complete invalidation can enter the independent
audit. Check unreachability, CPU state, zone and tokens before allowing
handoff. Preserve the owner on ambiguous results. This applies to the
private QEMU slot. Active APIC page-table publication remains disabled.

Local validation used Rust 1.100.1 and QEMU 10.0.13 on q35 with one
CPU, 256 MiB, networking off and QMP over stdio. CI keeps Unix sockets.

- Nine boot profiles passed. Each of eight specialized profiles rejected
  three returns while linked and three while the parent was zero but
  recovery was incomplete. All recovered 16 free frames after 11
  allocations and 11 releases. Normal boot excluded the probe.
- In 25 separate injected failures, all three tokens remained held
  and all return slots stayed empty. Eight new cases exercise an armed
  error, lost link, detached error, short final count, lost invalidation
  state, failed report, missing permit and premature handoff.
- A separate rejection before arming passed the cleanup audit, restored
  16 free frames and reported the expected error. The harness now quits
  promptly on this terminal Buddy marker. This local control took about
  one second after the change versus a 30-second timeout before it.
- The filtered exception trace confirmed twelve ordered local INVLPG
  operations. Both compile-fail checks and both memory-core variants
  passed. The host fixture checked ten recovery state/result pairs,
  46,080 table mutations and 10,400 parent mutations.
- All 49 APIC transaction tests passed. Of 491 Python tests, 489 passed.
  Two QMP transport tests failed during setup because this host prevents
  AF_UNIX socket creation. Both tests passed on Run 349 for the base.
- Production ELF matched the 480,304-byte Run 349 binary by SHA-256.
  Borrowing page-table paths reduced the exception ELF's combined
  PT_LOAD file sizes from 488,751 to 488,431 bytes. Its full file size
  increased from 688,912 to 689,552 bytes. Page-rounded coverage stayed
  unchanged. Stack high-water was 23,736 bytes with 41,544 bytes spare.

Next, verify the exact candidate in CI. Before attempting live publication,
review exclusive atomic access to the real parent and the lifetime of
the issuing zone under every post-publication failure. Reserve 02c-4 for
exact-commit acceptance under ADR-056.

## CI Run 50127236539 — WP05 02c-3c passed CI

Run 349 at `25f4fb7e1e472b02cc461ffcf014866f4929e6f1` on main
passed 488 Python tests and all nine QEMU profiles in a 2m 12s workflow.
The five supplied artifact hashes matched GitHub. All 284 source files
matched the local 02c-3c tree including the platform lock.

### Earlier local checks for 02c-3c

The retained QEMU experiment now executes three four-page batches on
the BSP. Each batch covers the lower guard, two targets and upper guard
in order. Check coverage and CPU state before execution. Repeat the CPU
check after each batch. Reuse the first plan array after unlink. Require
a fresh absence check of all four pages, the frame inventory and the
zero parent before authorizing token return.

Local validation used Rust 1.100.1 and QEMU 10.0.13, q35, one CPU,
256 MiB, no network and QMP over stdio. CI retains Unix sockets.

- All nine boot profiles passed. The eight specialized boots recorded
  4 + 4 + 4 local invalidations, zero active-root APIC PTE writes and
  three blocked early returns. Each recovered 16 free frames with
  11 allocations and 11 releases. Normal boot excluded the probe.
- A separate exception boot traced the instruction and sampled RAX
  immediately after INVLPG at CPL0. The four reserved addresses appeared
  in the expected order three times. The serial counters agree.
- All 17 fault builds stopped with three held tokens and empty return
  slots. Five additions cover incomplete pre-link and post-unlink
  batches, reordered linked plans, interruption after two operations
  and a failed absence check. No injection is enabled in the candidate.
- All 46 transaction tests and both memory-core configurations passed.
  Of 488 Python tests, 486 passed. Two QMP tests could not create
  AF_UNIX sockets in this environment. The two compile-fail checks
  passed. Synthetic checks rejected 46,080 table mutations and 10,395
  parent conflicts, permitting only five Accessed-only retries.
- Production ELF matched Run 348 byte for byte at 480,304 bytes. The
  exception ELF grew by 744 bytes to 688,912 with BSS at 1,609,728
  bytes. Both ELF segment checks passed.

The private link is invisible to hardware page walks. These tests show
instruction execution and continued absence. They cannot prove eviction
of a previously live translation. Next, define and test ownership on
each failure path after a live publication before enabling that path.
Gate B, APIC register access and secondary CPUs remain out of scope.

## CI Run 50082858163 — WP05 02c-3b passed CI

Run 348 on main at `8d5a3de93916ea7d572a645668def94638773aba`
passed 485 Python tests and nine boot profiles. All 284 source files
matched the local 02c-3b tree including the platform lock.

### Earlier local checks for 02c-3b

The local parent is eligible for one exact retry when its Accessed bit
alone changes from zero to one. A dirty bit, changed address, permissions
or software state, or a second mismatch blocks detach. The transaction
holds all three Buddy tokens through the retry. Installation still
requires zero. The private table contents still require exact equality.

Local checks used Rust 1.100.1 and QEMU 10.0.13 on q35 with one CPU,
256 MiB and networking off. QMP used stdio locally. The CI harness keeps
its Unix socket transport.

- All nine boot profiles passed. Each specialized profile recorded one
  simulated Accessed retry, eight rejected detach conflicts and three
  blocked token returns. Each recovered all 16 frames with 11 allocations
  and 11 releases. Normal boot omitted the experiment.
- Twelve separate fault builds halted with three held tokens and empty
  return slots. New cases forced Dirty, a software bit change between
  attempts and loss of the simulated Accessed bit before the retry.
  No injected failure is present in this candidate.
- A standalone Rust fixture exercised 10,400 single and double bit changes
  across five synthetic addresses. Only the five Accessed-only changes
  permitted a retry. The other 10,395 cases preserved the conflicting
  word. Forty invalid baselines were rejected. The table scan also
  rejected 46,080 mutations across 36 synthetic layouts. The borrow and
  single-use compile checks both passed.
- Production matched the Run 347 SHA-256 and 480,304-byte size. Exception
  ELF grew by 792 bytes to 688,168 bytes with BSS fixed at 1,609,728
  bytes. Minimum bootstrap stack headroom stayed at 41,544 bytes.
- Both memory-core configurations and all 43 APIC transaction tests passed.
  Of 485 Python tests, 483 passed. Two QMP tests could not create Unix
  sockets locally. The candidate needs full CI on the pushed commit.

No live parent was modified. The Accessed transition is a deterministic
test on private atomic storage. A live mapping still needs pre/post
invalidation and translation evidence, a separate post-removal audit
and ownership through the end of that audit. See ADR-056.

## CI Run 50078692658 — WP05 02c-3a passed CI

Run 347 passed on main at `07c4416bc2b83d1970b61270ccf1adf82c8f226e`
in 2m 34s. All 482 Python tests passed, including both QMP tests, and
all nine QEMU profiles passed. All eight specialized traces showed
1,536 linked entries and two atomic target leaves. All five uploaded
artifact hashes matched GitHub. The 284 packaged files, platform lock
and both ELF hashes matched the delivered candidate.

### Earlier local checks for 02c-3a

The active path and each private suffix audit now share one aligned
Acquire load. Retained table scans no longer open an exclusive frame
window. The builder still uses exclusive windows while initializing
unreachable tables. An aligned window lets each target index address
its evidence directly. The entire suffix is read and compared.

Local validation used Rust 1.100.1 and QEMU 10.0.13 on q35 with one CPU,
256 MiB RAM and networking disabled. QMP used stdio locally. CI still
uses the original Unix socket transport.

- All nine profiles passed. In eight specialized boots the linked scan
  read 1,536 words, including two target leaves. Three tokens remained
  held until checked detach. The 16-frame zone recovered in full with
  11 allocations and 11 releases. Normal boot omitted the experiment.
- Nine separate fault builds halted with three held tokens and zero
  populated return slots. Cases covered a stale unlink, a lost parent,
  wrong zone capacity, rejected path, unexpected final slot, trailing
  guard, leaf A/D, PAT selector and intermediate NX changes.
- Two compile-fail checks rejected early abort and link reuse. A separate
  host fixture tested the Rust scan with synthetic table storage across
  36 layouts (one to four frames and one to nine target pages). All
  46,080 single-bit mutations were rejected. These fixtures do not
  measure hardware A/D activity.
- The production ELF matches the Run 346 SHA-256 at 480,304 bytes.
  The exception ELF shrank from 687,736 to 687,376 bytes. Its BSS stayed
  at 1,609,728 bytes. Minimum stack headroom remained 41,544 bytes.
  With two targets, the leaf scan makes two evidence lookups instead of
  1,024 in the source loop. No boot-time speedup was measured.
- Both memory-core configurations and all 40 APIC tests passed. Of 482
  Python tests, 480 passed. Two QMP tests could not create Unix sockets
  on this host. Require full CI on the pushed commit.

No active APIC publication, device access or TLB execution was added.
The next review must cover the lifecycle of a reachable suffix, including
hardware A/D transitions, invalidation and verified removal. See ADR-056.

## CI Run 50073564205 — WP05 02c-2e passed CI

Run 346 passed on main at `2650517c43b95244bd09fa1109b9991db407a833`
in 2m 12s. All 479 Python tests passed, including both QMP tests.
All nine QEMU profiles passed. The eight specialized logs recorded 1,536
linked entries, three held tokens and full recovery of the zone. All five
submitted artifact ZIP hashes matched GitHub. The 284 source files and
the generated platform lock matched the delivered candidate.

### Earlier local checks for 02c-2e

A successful private install now returns a single-use link that exclusively
borrows the transaction. Its consumer checks the parent, the issuing zone
and every entry in the held frames before exact detach. The independent
live-path check still precedes any return to Buddy.

Local validation used Rust 1.100.1 and QEMU 10.0.13 on q35 with one CPU,
256 MiB RAM and no network. QMP used stdio because this host denied Unix
socket creation. The committed CI harness retains its Unix transport.

- Nine profiles passed. Each of the eight specialized boots checked 1,536
  entries before install and again while linked, with three held frames,
  13 free and 16 free after cleanup. The allocator recorded 11 allocations
  and 11 releases. Normal boot omitted the experiment.
- Five isolated builds simulated premature loss of the local parent, a
  nonzero unused leaf entry, failed unlink, wrong zone capacity and a
  rejected path check. All halted with three held tokens and empty return
  slots before any release. Two additional compile checks rejected early
  abort during the borrow (E0505) and reuse of a consumed link (E0382).
  No test mutations are present in the candidate.
- The production ELF matches Run 345 byte for byte by SHA-256. Relative to
  a local rebuild of 02c-2d the exception ELF grew by 776 bytes to 687,736
  bytes. Exception BSS stayed at 1,609,728 bytes. Minimum bootstrap stack
  headroom remained 41,544 bytes. The extra pass reads 512 entries per
  held frame, with no additional frame allocation or permanent workspace.
- Both memory-core configurations and all 37 APIC transaction tests passed.
  Of 479 Python tests, 477 passed locally. The two QMP Unix socket tests
  need regular CI. Full CI acceptance remains pending.

The link is private to the experiment. No active APIC page-table writes,
APIC TLB invalidations or device access were added. Before live publication,
choose an owner that lasts through the entire reachable interval and a
reader compatible with hardware page walks. See ADR-056.

## CI Run 50070179764 — WP05 02c-2d passed CI

Run 345 on main at `b6b52a47e389195df24f160915e20bb86fa6ee24` passed
in 2m 13s. All 477 Python tests passed, including both QMP socket tests.
The nine QEMU profiles met their gates. Each specialized trace reported
three held tokens, two blocked returns, three allocated and 13 free
frames while linked, followed by a full 16-frame recovery. All five
uploaded artifact ZIP hashes match the run. The source manifest lists
284 files matching the local 02c-2d snapshot.

### Earlier local checks for 02c-2d

The transaction now borrows the issuing Buddy manager exclusively. After
the stale unlink fails, reconcile the held tokens with the live manager
before detaching the local parent. Repeat the zone audit before returning
tokens. If reachability or ownership cannot be proven, halt inside the
transaction before the manager, claim and metadata can leave scope.

Local checks used Rust 1.100.1 and QEMU 10.0.13, q35, one CPU, 256 MiB
and networking disabled. QMP ran over stdio. The workflow continues to
use its standard Unix socket.

- All nine profiles passed. Each specialized boot showed three allocated
  frames and 13 free while locally linked. All 16 were free after cleanup.
  Normal Boot omitted the experiment.
- Three separate negative builds forced a stuck local parent, a wrong
  zone capacity and a rejected path check. All three halted with the
  original three tokens and zero populated return slots. The smoke test
  rejected each boot through the debug marker without a watchdog timeout.
  None of these injected changes are in the candidate.
- Minimum stack headroom was 41,544 bytes. Production was byte-identical
  to the local 02c-2c ELF and the Run 343 hash. Relative to local 02c-2c,
  the exception ELF grew 344 bytes to 686,960 bytes. BSS stayed at
  1,609,728 bytes.
- Both memory-core configurations and all 35 APIC transaction tests passed.
  Of 477 Python tests, 475 passed. Two QMP tests could not create local
  Unix sockets. Require the complete regular CI matrix for acceptance.

No active APIC publication, TLB execution or device access occurred.
Plan the successful lifetime of a reachable mapping separately from
this non-returning failure path.

## CI Run 50066929043 — WP05 02c-2c passed CI

GitHub reported success for all 70 steps on main at
`12afaef9f8676d2e282c67b6b2bec661f20646c4`. Its Git tree
`37a90d1927590408402dff653938a6116e51eab1` matches the prior local
candidate. The repeated uploads were byte-identical to Run 50063575970.
Run 50066929043 logs and artifact contents were unavailable for an
independent resource comparison. The figures below are local only.

Local Rust 1.100.1 and QEMU 10.0.13 results on q35, one CPU, 256 MiB
and networking disabled follow. QMP used stdio locally. The checked-in
workflow still requires the Unix-socket client.

- All nine profiles passed. Each specialized boot reported three held
  tokens, two blocked returns, one successful local unlink and the
  original 11/11 Buddy balance. Normal Boot omitted these probes.
- A separate fault build intentionally supplied the wrong expected word
  on the final unlink. The kernel reported a linked parent and stopped
  before the clear and release checkpoints. No fault is enabled here.
- The production ELF was byte-identical to Run 50063575970. The exception
  ELF grew by 1,216 bytes to 686,616 bytes with BSS fixed at 1,609,728
  bytes. Minimum stack headroom was unchanged at 41,544 bytes.
- Both memory-core test configurations and all 32 APIC transaction tests
  passed. Of 474 Python tests, 472 passed. Two QMP tests could not create
  Unix sockets in the local environment.

## CI Run 50063575970 — WP05 02c-2b accepted

Commit `d40ce6d78e2e61578a60d043ea7d8783824f497c` passed 471 Python
tests and nine QEMU profiles. Five artifact digests matched the job log.
All 284 source files matched the previous candidate, and 86 packages
passed the license policy. The production and exception ELF hashes
matched the local 02c-2b builds.

All eight specialized profiles confirmed an absent parent by atomic
load and rejected both invalid coordinates. Each cleared three frames,
verified 1,536 zero entries and restored the complete 16-frame zone.
Peak stack use was 23,736 bytes with 41,544 bytes of minimum headroom.
The production ELF stayed at 480,304 bytes. The exception ELF grew
by 4,776 bytes while its PT_LOAD memory sum fell by 3,696 bytes.

## CI Run 49900386636 — WP05 02c-2a accepted

Commit `e03de157d818be578c16cce82de8c1421c11cbb8` passed 468 Python
tests and nine QEMU profiles. Five artifact SHA-256 digests matched the
job log and API. All 284 manifest files matched the Git snapshot. The
license report covered 86 packages without a policy failure.

All eight specialized boots reported one local install and seven rejected
conflicts. Each cleared three frames, verified 1,536 zero entries and
restored all 16 Buddy frames. The local CAS did not publish any APIC PTE.
Normal Boot omitted these records. Relative to Run 49895734792, minimum
stack headroom recovered 3,152 bytes to 41,544 bytes. Peak high-water
fell to 23,736 bytes across 763 phase observations. The production ELF
remained identical at 480,304 bytes. The validation ELF grew by 768
bytes to 680,624 bytes.

## CI Run 49895734792 — WP05 02c-1c accepted

Commit `18c5c8b894dc8cade76353d55513bbdb71050e0b` passed 464 Python tests
and nine QEMU profiles. The job log matched five artifact digests and the
manifest verified 284 source files. All eight specialized boots reported
three frames cleared, 1,536 zero entries, three releases, 16 free frames
and rejection of the simulated parent conflict. All validation Buddy
summaries balanced at 11/11. Normal Boot omitted the retention markers.

Relative to Run 49891050203, the production ELF hash remained unchanged.
The validation file grew by 9,536 bytes. PT_LOAD memory fell by 4,688
bytes and allocated NOBITS stayed flat. Minimum stack headroom fell by
3,152 bytes to 38,392 bytes, 5,624 above the 32 KiB gate. The exception
profile first recorded this peak after offline subtree construction.
Buddy entry depth rose from 12,424 to 15,944 bytes in that profile.
Normal Boot retained 41,544 bytes of headroom.

## CI Run 49891050203 — WP05 02c-1b accepted

Commit `604630fe94f33b2f8318aba8e6a22b8a3b45fb76` passed all 461 Python
tests and nine QEMU profiles. The five artifact digests matched the job
log. All 284 source files matched the previous candidate. Each of eight
specialized profiles reported four plans per set, rejection of both the
missing target and swapped guards, 1,536 entries checked and zero active
APIC PTE writes or TLB invalidations during preflight. Validation Buddy
events balanced at 11 allocations and 11 releases in every profile.

Production SHA-256 matched Run 49886954154. The validation ELF grew by
2,160 bytes and PT_LOAD memory by 1,728 bytes. Allocated NOBITS, minimum
stack headroom and allocator peaks stayed unchanged. The acceptance
covers paired planning only. Active publication remains disabled.

## CI Run 49886954154 — WP05 02c-1a accepted

Commit `7d2ee27be08b8558b05e990a29ec61216af7be7f` passed 458 Python tests
and all nine QEMU profiles. Five artifact digests matched the job log.
The source manifest verified 284 files. Each specialized boot reported
three frames, 1,536 checked entries and four plans, with no APIC active
PTE writes or TLB invalidations in preflight. All eight dedicated Buddy
summaries balanced 11 allocations with 11 releases. Normal Boot emitted
no retention marker.

The production ELF hash matched Run 49881028082. The validation ELF grew
by 1,184 bytes and its PT_LOAD memory by 2,360 bytes. Allocated NOBITS
and minimum stack headroom stayed constant. Peak occupied Buddy free-block
slots across profiles increased from 59 to 60. This run covers a single
set of plans and does not establish paired-plan acceptance.

## CI Run 49881028082 — WP05 02c-0c and 02c-0d accepted

The supplied job log and five matching artifact digests identify commit
`706f05eb67d428386ded65ffb6fcf4aa3e85e3e5`. All nine QEMU profiles and
456 Python tests passed. Eight specialized boots verified three retained
frames, 13 free frames, three abort probes and three prefix releases.
Each validation zone finished with 11 allocations, 11 releases, no live
allocations and one free block. Normal Boot omitted the retention marker.

Compared with Run 49791045271, the validation ELF grew by 4,928 bytes,
its PT_LOAD memory fell by 1,080 bytes and allocated NOBITS stayed flat.
Production SHA-256 remained
`91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`.
This evidence covers the rollback probes and live accounting only.

## CI Run 49791045271 — WP05 02c-0b accepted

Exact upstream commit: `657d1400fa3b8c63488b959272accd75bbb39e3f`.
GitHub Actions Run `49791045271` passed in 2m 46s; all nine QEMU
profiles, 453 Python regressions, both Rustfmt workspaces, dependency
governance (86 packages, zero policy failures), Kernel/ELF/W^X and ISO
completed. The source, diagnostics, resource and license artifacts were
matched to the displayed CI SHA-256 digests.

Eight specialized profiles reported three retained tokens, verified slots,
zero APIC active-root writes and zero TLB invalidations. All three frames
were cleared and released by the 02b path. Normal Boot omitted the marker.
This accepts **02c-0b only**, not retained-across-publication ownership.

The 02c-0c candidate records the physical identity of each audited token
and independently reconciles the issuing Buddy manager while the guard is
still live. Require a fully free 16-frame zone before allocation, exactly
three allocated / thirteen free frames on the observed x86-64 fixture, and
exact baseline accounting after cleanup. A failed live audit fail-stops
before reclamation. No new static or heap workspace, active PTE write,
TLB invalidation, MMIO or publication authority is introduced. QEMU must
verify the extended marker in all specialized profiles and normal boot must
remain unaffected. The 02c-0d changes above extend this path with rollback of incomplete
allocation batches.

Accepted production ELF: 480,304 B, SHA-256
`91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`;
PT_LOAD memory 1,807,743 B; allocated NOBITS 1,425,408 B. Validation ELF
662,048 B. Stack headroom 41,544 B across 763 observations and nine profiles;
PMM/Buddy peak 517/15 frames; peak Buddy free-block metadata occupancy 59.
256 MiB is the tested guest configuration, not a minimum RAM claim.

## CI Run 49788707765 — CRLF parser fix was incorrectly escaped

Run `49788707765` tested source commit
`d3cb15121182ecb1ebfb7d379eded25a5575ba05`.
The raw log shows 452 Python regressions passed, normal QEMU boot passed,
and the exception profile stopped at the retained APIC frame-token ownership
reconciliation. The earlier whitespace failure belonged to Run 49786928536.

Source inspection found the earlier QEMU parser normalization was encoded as
`gsub(/\\r/, "", $i)` (two backslashes in the AWK source), which matches a
literal backslash-r sequence rather than a carriage-return character. The
correct AWK source is `gsub(/\r/, "", $i)`. The follow-up now fixes the
escaping and adds a Python regression assertion to prevent recurrence.
This is a CI parser correction only; it does not change APIC or memory
ownership behavior.

## CI Run 49786928536 — metadata whitespace gate

Run `49786928536` checked out exact commit
`1243e312e4aaa933c8b691e73ecdbe38e499a575`. Repository inventory regressions
passed 452 tests and Project Metadata passed. The workflow then stopped at
`git show --check --oneline HEAD` because
`docs/decisions/ADR-056-controlled-active-apic-subtree-publication.md`
contained an extra blank line at EOF (line 264). Rustfmt, Cargo/Kernel build,
QEMU, ISO generation and runtime APIC checks were not reached. Although
source and license artifacts were uploaded by later `if: always()` steps,
their upload does not mean those validations ran.

The QEMU CRLF parser normalization is present in the source, but it has not
yet been runtime-validated in this run. The immediate correction is limited
to normalizing ADR-056 to exactly one terminal newline. No kernel behavior
or APIC ownership semantics are changed by this fix.

## CI Run 49785238059 — APIC evidence parser failure

Run `49785238059` tested source commit
`fe69d0bfa998293a8ac9128a58876ad67740fbf3`. Repository regressions passed
452 tests; metadata and both Rustfmt workspaces passed; dependency governance
inspected 86 packages with zero policy failures; Memory Core passed 89 host
tests plus its compile-fail documentation test; Kernel Release, ISO creation,
and normal QEMU boot completed.

The exception-profile serial diagnostics contained matching APIC transaction
evidence: `missing_tables=3`, retained ownership `frames=3`,
`token_slots_verified=1`, and zero active-root writes/TLB invalidations.
The offline subtree then cleared and released all three frames, preserving the
existing 02b reclamation behavior. Nevertheless, the QEMU harness exited 1
with `retained APIC frame-token ownership proof did not reconcile`.

The likely parser defect is that the `awk` key/value parser does not strip a
carriage return from CRLF serial fields before comparing `status=passed`.
The follow-up changes `scripts/test-qemu.sh` to normalize CR characters on
each parsed field. This is a harness robustness fix, not evidence that
02c retained ownership now persists beyond the guard's immediate scope.
The source still consumes `retained.into_frame_slots()` and releases the
frames in the 02b cleanup path. A separate retained transaction lifetime
remains unimplemented. Run this exact profile again before accepting the fix.

## CI Run 49784256994 — Kernel Rustfmt blocker

Run `49784256994` checked out exact source commit
`9a633e42ef1556c5ee9e3910a5e4ee032aa0ccb4`. Repository inventory regression
and Project Metadata passed. The Kernel Rustfmt workspace then failed on one
missing trailing comma in
`src/boot/orchestrator/buddy_experiment.rs`, in the argument to
`write_dec_u64` for `apic_retained_frame_tokens_verified()`. Hosted Platform
Rustfmt passed. The workflow stopped before dependency governance, Kernel
build, Clippy, ELF/W^X, ISO, QEMU and resource validation.

The correction is formatting-only: add the trailing comma after the cast
expression. No ownership, allocator, APIC mapping or production behavior is
changed by this correction. The retained-token implementation remains
unverified at compile/runtime until the next complete exact-commit CI run.

## CI Run 49783588749 — ADR-056 EOF whitespace blocker

Run `49783588749` checked out exact source commit
`ee1f77c179af7dbc30ec5cb3b671818779889f04`. Repository inventory regression
passed **452 tests** and Project Metadata passed. The committed-whitespace
check then failed because
`docs/decisions/ADR-056-controlled-active-apic-subtree-publication.md:250`
contains an additional blank line at EOF (`git show --check` exit 2).

The workflow stopped before Rustfmt, Cargo dependency resolution, Kernel
compilation, Clippy, ELF/W^X, ISO generation, QEMU profiles and resource
validation. No conclusion about the Rust implementation or runtime behavior
can be drawn from this run. The `cargo metadata unavailable` message in the
Python regression output is a mocked diagnostic, not the actual dependency
audit; the uploaded governance artifact contains only `platform/Cargo.lock`.

The correction is to normalize ADR-056 to exactly one final newline. The
retained-token marker and parser are present in this source snapshot, but
their compilation and QEMU behavior remain unverified until a complete
exact-commit CI run passes.

## WP05 02c-0b retained-token integrity rehearsal — local candidate

Based on the exact Run332 source commit `e4c3e77d68caa61fcdb1551532604c686e5c7d9f`,
the next QEMU-only increment adds a read-only `frame_tokens_complete()` check
to `RetainedOfflineApicSubtree`. The check verifies that the borrowed token
slice has exactly the report's frame count and that every slot remains
populated while the exclusive retention guard is still alive. The Buddy
orchestrator records this proof before consuming the guard for the existing
02b abort/reclaim path.

A new `[APIC-RETAINED-OWNERSHIP]` serial marker reports the frame count,
token-slot verification, zero active-root PTE writes and zero TLB invalidations.
The QEMU parser requires the marker in specialized profiles and forbids it in
Normal Boot. This is an ownership-integrity rehearsal plus explicit pre-release
abort proof; it does **not** yet keep the tokens alive across a returned
transaction, implement a publication preflight plan, or authorize active PTE
publication.

Local checks on this candidate: 452 repository Python tests passed; the 10
focused APIC transaction tests passed; Project Metadata passed; `bash -n
scripts/test-qemu.sh` passed. Rustfmt, Cargo build, Clippy, ISO and QEMU were
not run locally because the Rust toolchain is unavailable in this environment.
Exact-commit CI is required before acceptance.

## WP05 02c-0 local implementation candidate — Run331 Rustfmt fix prepared

Based on the Run329 accepted source snapshot, the APIC offline-subtree builder
now returns a `RetainedOfflineApicSubtree` guard that exclusively borrows the
Buddy token slots together with the audited report. The caller must explicitly
consume the guard before cleanup/release. The 02b QEMU path still clears and
releases all frames and preserves the full 16-frame Buddy-zone quiescence
assertion; failed partial builds retain the existing clear-and-release path.

Run331 (`49770079619`, source commit `9df1d40679eb115658b1dbb20e39a04806eaea9f`)
passed Repository Regression and Project Metadata, then failed Kernel Rustfmt
on two formatting-only expressions in `buddy_page_table.rs`. Hosted Platform
Rustfmt passed. Kernel Build, Clippy, ELF/W^X, ISO and QEMU were not reached.
The two exact rustfmt changes are prepared in the follow-up candidate. Focused
APIC tests passed locally (10 transaction-plan tests and 7 preflight tests),
and Project Metadata passed locally. The full repository test discovery was
interrupted by the local execution time limit; no full-suite pass is claimed.
Rustfmt/Cargo are unavailable in the local environment. This remains an
unaccepted implementation candidate: it does not retain frames across
preflight/publication and performs no active PTE write or TLB invalidation.

## CI Run 49770079619 — Kernel Rustfmt blocker

The exact source commit `9df1d40679eb115658b1dbb20e39a04806eaea9f`
passed repository inventory regressions and project metadata. Kernel Rustfmt
reported two formatting differences in `src/arch/x86_64/buddy_page_table.rs`:
the successful `Ok(retained)` tuple should be a single line, and the
`free_frame_workspace` match opening brace should remain on the same line.
Hosted Platform Rustfmt passed. The workflow stopped before Cargo build,
Clippy, ELF/W^X, ISO and QEMU.

The follow-up patch changes only these two formatting expressions and
preserves the retained-token guard and 02b cleanup behavior. Focused local
APIC tests passed (10 + 7), and project metadata passed. A full local Python
test discovery did not finish within the execution limit, so no full-suite
result is claimed. Exact-commit CI remains the acceptance authority.

# ZyrOS engineering status

**Snapshot date:** 2026-12-16
**Kernel package version:** `0.4.1`
**Status:** experimental development; no stable or generally usable OS release.

## 1. Validation snapshot

| Evidence | Commit / run | Result |
|---|---|---|
| Latest exact-commit CI | **Run `49895734792`** · `18c5c8b894dc8cade76353d55513bbdb71050e0b` | **SUCCESS** · all nine QEMU profiles; 02c-1c accepted |
| WP05 Gate A.2.2.2-02a | Run `49631331514` · `4b30d24276947e436a1d7b9d401fa5fd74d9c7ef` | **Accepted for read-only exact-path planning** · full parent-slot model, ordered missing levels, paging/NXE and APIC-base revalidation |
| WP05 Gate A.2.2.2-02b | Run `49718908271` · `31239f9567c173fbb65660dafc5d5c9d4eb0c512` | **Accepted** · offline suffix built, audited, cleared and released; active root unchanged |
| WP05 Gate A.2.2.2-01 | Run `49611166261` · `7884c82c2aa1e131f5126c80fc27bf79eee622e1` | **Accepted for read-only scope** · four local INVLPG plans cover two targets and both guards; no PTE writes or TLB execution |
| WP05 Gate A.1 | Run `49338123368` · `9106d521bcb634758a14c0f17290ef3313dfbbe9` | **Accepted** · pure APIC decoders and GSI topology |
| WP05 Gate A.2.1 | Run `49361261614` | **Accepted** · active-root window/guards preflight and read-only CPU-state snapshot |
| WP05 Gate A.2.2.1 | Run `49592809932` · `1d5c093728f9d477a01f740ad494dfa809b77d2b` | **Accepted for QEMU-only scope** · active-table NX transaction, A/D-safe CAS, rollback and alias audit |
| ADR-052 | Run `49592809932` | **Accepted** · deterministic A/D publication/rollback probe passed in all eight specialized profiles |
| Python regressions | Run `49895734792` | **464 passed** |
| Project Metadata / Rustfmt | Run `49895734792` | **Passed** · metadata and both Rustfmt workspaces |
| Dependency governance | Run `49895734792` | **86 packages inspected; zero policy failures** |
| Memory Core / Hosted Platform | Run `49895734792` | Host 89 + compile-fail doc test; telemetry 90 + compile-fail doc test; freestanding check passed; Hosted Platform 33 tests passed |
| Clippy / Kernel / ELF / W^X | Run `49895734792` | **All passed** |
| ISO / QEMU | Run `49895734792` | **ISO builds and all nine QEMU profiles passed** |
| Production ELF | Run `49895734792` | **480,304 B; bit-identical to prior production baseline**; PT_LOAD memory 1,807,743 B; allocated NOBITS 1,425,408 B |
| Validation ELF | Run `49895734792` | **679,856 B**; PT_LOAD memory 2,125,239 B; allocated NOBITS 1,609,728 B |
| Bootstrap Stack | Run `49895734792` | High-water 26,888 B; minimum headroom 38,392 B across 763 observations and nine profiles |
| Runtime allocator telemetry | Run `49895734792` | PMM peak 517 frames; Buddy boot manager peak 15 frames / 4 blocks, validation peak 5 frames / 5 blocks; 60 peak occupied free-block slots |
| WP05 Gate A.2.2.2-02c | Proposed ADR-056 | **02c-1c accepted** · 02c-2a pending CI · publication NO-GO |
| Production CR3 activation | Current | **NO-GO** · candidate-root activation remains test-only |
| APIC/IOAPIC register access | Current | **NO-GO** · Gate B requires separate first-volatile-access review |
| Stable OS release | Current | **Not released** |

## Run327 source review — 02c ownership prerequisite identified

A direct source review of the exact Run327 full-source artifact found that
`src/arch/x86_64/buddy_page_table.rs` clears and releases all APIC offline
subtree frame tokens immediately after `build_offline_apic_subtree` returns.
This is correct for the accepted 02b build-and-reclaim experiment, but it
prevents a valid 02c publication transaction from retaining the child page
tables through preflight, publication and post-publication verification.

No active PTE publication code has been added. 02c-1 remains unimplemented
until a separate QEMU-only retained-frame transaction scope is designed,
including pre-publication abort cleanup, post-publication fail-stop retention,
and explicit Buddy accounting. The existing 02b quiescence test must remain
intact and must not be weakened to accommodate 02c.

## CI Run 49768560225 — documentation whitespace gate

Run `49768560225` tested exact source commit
`06ac8aef8c6b2593102cbce65023e3044412c16f`, subject
`refactor(apic): enforce retained offline frame ownership boundary`.
Repository inventory regression passed **452 tests**. Project metadata
validation passed, but the subsequent `git show --check --oneline HEAD`
failed because `docs/decisions/ADR-056-controlled-active-apic-subtree-publication.md`
contained an extra blank line at EOF. The workflow stopped after 15 seconds.

This is a committed-whitespace failure, not a Rust compile, ownership,
allocator, or runtime failure. Rust toolchain installation, both Rustfmt
workspaces, dependency license resolution, Clippy, Kernel Release, ELF/W^X,
ISO generation and all QEMU profiles were not reached. The `cargo metadata
unavailable` text in the Python regression output is emitted by a deliberate
mocked test and is not the cause of this CI failure.

The correction is limited to reducing ADR-056 to one final newline. The
retained-token guard implementation remains an unaccepted candidate until
Rust borrow checking, formatting, Kernel build and all runtime profiles pass
on a new exact commit. No active PTE publication or TLB invalidation is
implemented by this change.

## CI Run 49733491089 — metadata correction accepted; 02b remains accepted

Run `49733491089` tested exact source commit
`24ef5996e258bbb9b75d90cd07b75b93bbd88d9f`, subject
`Document CI metadata whitespace failure`. The workflow succeeded in 2m31s
and produced six artifacts: the 1.48 MB normal ISO, boot diagnostics, full
source with platform lock, dependency/license report, resource baseline and
resource validation.

Repository regressions passed **452 tests**. Project Metadata passed; both
Kernel and Hosted Platform Rustfmt checks passed. Dependency governance
inspected **86 packages with zero policy failures**. Memory Core host tests
passed 89 tests plus one compile-fail documentation test; the freestanding
check passed; QEMU allocator telemetry tests and Hosted Platform contract
checks completed. Both Clippy jobs, Kernel Release, ELF/W^X, ISO generation
and all nine QEMU profiles completed successfully. The normal QEMU boot smoke
test passed. Bootstrap Stack minimum headroom remained **41,544 bytes**;
allocator peaks remained PMM 517 frames and Buddy 15 frames.

The Production ELF remains 480,304 bytes with SHA-256
`91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`,
PT_LOAD memory 1,807,743 bytes and allocated NOBITS 1,425,408 bytes. The
feature-gated validation ELF is 662,048 bytes with PT_LOAD memory 2,126,191
bytes and allocated NOBITS 1,654,784 bytes. This validation image is not the
Production ELF and its size must not be presented as Production growth.

The CI establishes that the metadata correction and the existing 02b
validation remain healthy. It does **not** implement or validate ADR-056 /
A.2.2.2-02c: no active APIC subtree publication, APIC register access, IRQ
routing, timer/IPI or SMP is authorized. Those remain separate gates.

## CI Run 49730309904 — documentation whitespace blocker

Run `49730309904` tested exact source commit
`882c8ff553c1e8cd64f5d6889a110019476c2013`, subject
`Accept offline APIC subtree construction`. The repository inventory regression
suite passed **452 tests**. Project Metadata then stopped the workflow because
`docs/STATUS.md:29` contained trailing whitespace. This is a documentation
hygiene failure, not a Rust compilation or runtime failure.

The workflow stopped at the metadata gate, approximately 12 seconds after
checkout. Both Rustfmt workspaces, the actual Cargo dependency-license
resolution, Memory Core, Hosted Platform, Clippy, Kernel Release, ELF/W^X,
ISO generation, all nine QEMU profiles and resource-footprint measurements
were not run. The `cargo metadata unavailable` line in the Python test output
is a mocked diagnostic emitted by a regression test; it is not the actual
dependency audit. The uploaded governance artifact contains only
`platform/Cargo.lock`, so no dependency-policy acceptance can be inferred.

The narrow correction is to remove the trailing space from the WP05
A.2.2.2-02c status row. No Kernel source change is required for this failure.
The next pushed commit must rerun the complete workflow before A.2.2.2-02b
can be represented as accepted on this new exact commit. Its previous
acceptance remains grounded in Run `49718908271`; this failed documentation
follow-up does not invalidate that prior accepted implementation evidence.

## CI Run 49718908271 — WP05 Gate A.2.2.2-02b accepted

Run `49718908271` tested exact source commit
`31239f9567c173fbb65660dafc5d5c9d4eb0c512`, subject
`fix(boot): audit APIC offline subtree stack headroom`. The complete workflow
succeeded in 2m57s and produced both ISO/resource artifacts and the full
source/platform-lock/boot-diagnostics artifacts. The GitHub Actions run reports
six artifacts and a 1.48 MB normal ISO.

All nine QEMU serial profiles were inspected. The
`APIC-ACTIVE-SUBTREE` marker appeared in all eight specialized profiles and was
absent from `qemu-normal-serial.log`. Each specialized profile reported
`frames=3`, `frames_zeroed=3`, `frames_cleared=3`, `frames_released=3`,
`intermediate_links=2`, `leaf_mappings=2`, two guard pages with zero guard
slots, `active_parent_unchanged=1`, `active_root_pte_writes=0`,
`tlb_invalidations=0`, `mmio_dereferences=0` and `status=passed`.
The post-page-table-experiment Stack checkpoint reported 41,544 bytes of
headroom in all eight specialized profiles, above the 32 KiB requirement.

The baseline Production ELF remains 480,304 bytes, PT_LOAD memory
1,807,743 bytes and allocated NOBITS 1,425,408 bytes. The feature-gated
validation ELF is 662,048 bytes, PT_LOAD memory 2,126,191 bytes and allocated
NOBITS 1,654,784 bytes. These are separate build profiles: the validation
image growth must not be represented as Production ELF growth. The current
artifacts do not establish steady-state workload memory or a minimum-RAM
hardware support claim.

A.2.2.2-02b is accepted for its offline construction, audit, cleanup and
ownership scope only. It does not authorize active-root publication, APIC
register access, interrupt enablement or SMP. The next design is ADR-056
(A.2.2.2-02c), which remains Proposed until its atomic publication, local
invalidation and post-publication audit implementation passes exact-commit CI.
A.2.2.3 rollback/unmap/reclamation and Gate B first-volatile-access review
remain separate mandatory gates.

## CI Run 49631331514 — WP05 Gate A.2.2.2-02a accepted

Run `49631331514` tested exact source commit
`4b30d24276947e436a1d7b9d401fa5fd74d9c7ef`, subject
`fix(apic): satisfy rustfmt for exact path plan`. The complete workflow succeeded:
451 repository Python regressions, Project Metadata, both Rustfmt workspaces,
dependency governance (86 packages, zero policy failures), Memory Core host
(89 tests plus one compile-fail documentation test), QEMU telemetry (90 tests
plus one compile-fail documentation test), the freestanding check, Hosted
Platform (33 tests), both Clippy jobs, Kernel Release, ELF/W^X, both ISO builds,
all nine QEMU profiles and the resource reports.

The exact-path active APIC plan marker appeared in all eight specialized
profiles and remained absent from Normal Boot. It reported two target pages,
two guard pages, 11 active tables, exactly three missing intermediate tables,
three zeroed/released temporary Buddy frames, zero pre-existing aliases, four
local INVLPG plans and PAT UC index 3. The target path's first missing parent
was level 4 / index 508; the leading guard was independently absent at index
507. No active APIC PTE was written, no TLB invalidation was executed and no
MMIO virtual address was dereferenced. This accepts A.2.2.2-02a only as a
read-only exact-path and CPU-state planning gate.

Production ELF remained 480,304 bytes with SHA-256
`91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`,
bit-identical to the prior production baseline. The QEMU validation ELF was
652,856 bytes, with PT_LOAD memory 2,125,471 bytes and allocated NOBITS
1,609,728 bytes. Bootstrap Stack high-water was 23,736 bytes and minimum
headroom was 41,544 bytes across 747 observations and nine profiles. Runtime
allocator peaks were 517 PMM frames and 15 Buddy frames / five blocks, with
58 peak occupied free-block slots.

The next local candidate is A.2.2.2-02b: construct and audit the exact missing
APIC table suffix in Buddy-owned offline frames, keep the active root unchanged,
then clear and release every token after the audit. This candidate has not yet
been compiled or run by exact-commit CI. Gate A.2.2.2-02c publication and Gate B
register access remain separate future approvals.

## Historical CI Run 49626052066 — A.2.2.2-02a formatting-only blocker (superseded by Run 49631331514)

Run `49626052066` checked out exact source commit
`1e237b0dc904316c3ec93b01bad68f0cf32378f2`, whose subject combined the exact
path-model implementation and architecture/status documentation.

The full repository Python regression suite passed **451 tests**. Project
Metadata and committed-whitespace checks passed. Hosted Platform Rustfmt
passed. Kernel Rustfmt stopped on one formatting-only hunk in
`active_apic_transaction.rs`: the `leading` guard-path call in
`inspect_active_apic_paths` must be assigned over two lines, with the function
call itself on one line. That exact formatter layout has now been applied in
the current working candidate.

The workflow stopped at this formatting gate. The actual dependency-license
audit, Memory Core Rust checks, Hosted Platform build/tests, Clippy, Kernel
Release, ELF/W^X, ISO builds, all nine QEMU profiles and resource reports did
not run. The governance artifact contains only `platform/Cargo.lock` (19,241
bytes), not a dependency-license report. The `Packages inspected: 0 / Policy
failures: 1` line in the Python log is emitted by a regression fixture that
mocks missing Cargo metadata; it is not an actual license-audit result.

The full-source artifact contains 281 source files and identifies the same
snapshot commit. Boot-diagnostics and ISO upload steps found no files because
the build and boot stages had not run. No QEMU, runtime or resource acceptance
is established by this run. At that time A.2.2.2-02a remained pending; the formatting correction and full acceptance were subsequently completed by Run `49631331514`.

## CI Run 49611166261 — WP05 Gate A.2.2.2-01 accepted

Run `49611166261` tested exact source commit
`7884c82c2aa1e131f5126c80fc27bf79eee622e1`. The commit subject recorded the
Rustfmt correction and guard-plan CI status. The complete workflow succeeded:
449 Python regressions, Project Metadata, both Rustfmt workspaces, dependency
governance (86 packages, zero policy failures), Memory Core host (89 tests plus
one compile-fail doc test), QEMU telemetry (90 tests plus one compile-fail doc
test), freestanding Memory Core, Hosted Platform (33 tests), both Clippy jobs,
Kernel Release, ELF/W^X, both ISO builds and all nine QEMU profiles passed.

The active APIC transaction marker appeared in all eight specialized profiles
and remained absent from Normal Boot. It reported two APIC target pages, two
guard pages and four local `INVLPG` plans. The marker continued to report zero
software PTE writes and zero executed TLB invalidations. No APIC virtual address
was dereferenced. This accepts A.2.2.2-01 as a read-only planning gate only.

Production ELF remained 480,304 bytes with SHA-256
`91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`,
bit-identical to the prior baseline. Validation ELF was 647,776 bytes with
PT_LOAD memory 2,125,551 bytes and allocated NOBITS 1,609,728 bytes. Production
allocated NOBITS remained 1,425,408 bytes. No permanent BSS or Production ELF
growth occurred.

Bootstrap Stack high-water was 23,736 bytes and minimum headroom was 41,544
bytes across 747 phase observations and nine profiles. Runtime allocator
telemetry reported PMM peak 517 frames, Buddy peak 15 frames / five blocks,
and 58 peak occupied free-block slots. The Buddy free-block requirement
remained 64,951 of 65,536 slots, leaving 585 slots of headroom.

A.2.2.2-01 is accepted only as a read-only plan. It does not publish APIC PTEs,
execute INVLPG, dereference MMIO or authorize Gate B. The next candidate is
A.2.2.2-02a: exact target/guard parent-path modeling, full CR0/CR3/CR4/EFER.NXE
revalidation and fresh read-only IA32_APIC_BASE verification.

## Accepted implementation — WP05 Gate A.2.2.2-02a exact active-root path model

The exact-path model is based on source commit
`4b30d24276947e436a1d7b9d401fa5fd74d9c7ef`, accepted by Run
`49631331514`. Its implementation replaces the count-only target-path walk
with fixed-capacity records for each parent slot: table physical address,
architectural level, entry index and raw entry. It records the first missing
parent and ordered child-table levels, inspects the leading guard's preceding
2 MiB path independently, checks target/trailing-guard leaves, captures full
`PagingCpuState` including CR0.WP and EFER.NXE, and re-reads IA32_APIC_BASE
against the immutable MADT candidate before and after the walk.

The exact-commit CI passed all required gates and all nine QEMU profiles. The
active-path marker appeared in eight specialized profiles and remained absent
from Normal Boot. This acceptance is strictly read-only: no Buddy frame
allocation by the planner, active-root PTE write, INVLPG execution, CR3/CR4
write, MSR write or MMIO dereference.

## Current local candidate — WP05 Gate A.2.2.2-02b offline APIC subtree

**Base:** exact source commit
`4b30d24276947e436a1d7b9d401fa5fd74d9c7ef`, validated by Run
`49631331514`.

**Proposed subject:** `feat(apic): build audited UC mapping subtree offline`.

The candidate now:
- Re-runs the complete active-table inventory, HHDM permission audit, PAT
  snapshot, APIC physical-alias audit, full paging-state capture and
  IA32_APIC_BASE verification after Buddy frame allocation.
- Allocates exactly the number of missing intermediate tables and retains each
  Buddy ownership token while the table frames are built and audited.
- Requires identity HHDM mappings with RW/Supervisor/NX permissions and
  verifies every allocated table frame is completely zero before construction.
- Builds intermediate links only in the token-backed offline frames and
  populates only the exact 4 KiB APIC UC leaves using the fresh PAT selector.
- Audits all 512 entries in every new table, including zero guard slots and
  unused entries; rechecks that the active target and leading-guard paths,
  PAT, APIC base and CPU paging state have not changed.
- Clears all offline table frames and returns every Buddy token after the audit,
  when build/audit fails and cleanup succeeds. The active root remains unchanged; no INVLPG or
  MMIO dereference occurs.

Local validation:
- Full repository Python regressions: **452 passed**.
- Focused APIC transaction tests: **10 passed**.
- `bash -n scripts/test-qemu.sh`: **passed**.
- Python source compilation: **passed**.

Rustfmt, Cargo/rustc, Kernel build, ELF/W^X, ISO and QEMU are not available in
this local packaging environment. The candidate is therefore **not accepted**:
exact-commit CI must compile it, validate the new offline-subtree marker in all
eight specialized profiles, keep it absent from Normal Boot, preserve at least
32 KiB Bootstrap Stack headroom and confirm no Production ELF or permanent
BSS growth.

## Historical CI Run 49606360378 — A.2.2.2-01 candidate stopped at Kernel Rustfmt

Run `49606360378` tested source commit short hash `877a9d7` with subject
`fix(apic): plan invalidations for target and guard pages`. The repository
regression suite ran **449 tests and passed**. Project Metadata passed, and
the `cargo metadata --manifest-path platform/Cargo.toml --locked
--format-version 1` lockfile-validation step completed successfully.

The Hosted Platform Rustfmt check passed. Kernel Rustfmt failed on exactly one
formatter hunk in
`src/arch/x86_64/interrupts/active_apic_transaction.rs`: the `plan_count`
completeness condition must be formatted on one line. The correction is
formatting-only and does not change the guard-plan algorithm.

The workflow stopped at this point. The actual dependency-license audit,
Memory Core Rust checks, Hosted Platform builds/tests, Clippy, Kernel Release,
ELF/W^X, ISO generation, all nine QEMU profiles and resource-footprint reports
were not run. The uploaded governance artifact contains only `platform/Cargo.lock`;
the license report was not generated. The `Packages inspected: 0` diagnostic in
the Python log is from the regression fixture that deliberately tests a
`cargo metadata` failure, not from the actual CI audit. The QEMU diagnostics
and ISO upload steps found no files because those build/boot steps were skipped.

Therefore A.2.2.2-01 was **not accepted by this run**. Its formatter-only
correction was tested by the later exact-commit Run `49611166261`, which passed
the complete workflow and accepted the read-only guard-plan gate.

## CI Run 49601175481 — ADR-053 active APIC mapping design documented

Run `49601175481` tested exact source commit
`109932d1d076b2a079919fe9a1eda6a99fd664c7` with subject
`docs(apic): specify active-root UC mapping publication`. The workflow reached
job completion. All 448 repository Python regressions and Project Metadata
passed; both Rustfmt workspaces passed; dependency governance inspected 86
packages with zero policy failures; Memory Core host (89 tests plus one
compile-fail doc test), QEMU telemetry (90 tests plus one compile-fail doc
test), the freestanding check, Hosted Platform (33 tests), both Clippy jobs,
Kernel Release, ELF/W^X, both ISO builds and all nine QEMU profiles passed.

The active APIC transaction marker appeared in all eight specialized profiles
and remained absent from Normal Boot. It still reported two APIC target pages,
11 active page-table frames, three missing intermediate tables, three
temporary frames zeroed and released, zero pre-existing aliases, **two**
target-page TLB plans and PAT UC index 3. It performed no APIC PTE write, no
TLB invalidation and no MMIO dereference. Thus this run validates the ADR-053
documentation commit only; it does not accept active-root mapping publication
or the subsequent guard-plan implementation.

The Production ELF remained 480,304 bytes with SHA-256
`91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`,
identical to the prior accepted production baseline. The QEMU validation ELF
remained 647,560 bytes with SHA-256
`c2c31fbe1ca031be919ce24a277410d540f77e328caf0106626f01769d90adb7`.
Production allocated NOBITS remained 1,425,408 bytes; validation allocated
NOBITS remained 1,609,728 bytes. No code or permanent BSS growth occurred.

Stack high-water remained 23,736 bytes with 41,544 bytes minimum headroom over
747 phase observations and nine profiles. Runtime allocator telemetry again
reported PMM peak 517 frames, Buddy peak 15 frames / five blocks, and 58 peak
occupied free-block slots. The measured Buddy free-block requirement remained
64,951 of 65,536 slots, leaving 585 slots of headroom.

Non-fatal compiler/Clippy warnings remain; the Kernel Release build reported
68 warnings. These did not fail the workflow and should be reduced in a
separate warning-cleanup commit, not mixed into APIC mapping work.

That read-only refinement was subsequently accepted by Run `49611166261`.
The next code candidate is A.2.2.2-02a, which adds exact parent-slot path
modeling and full CPU/APIC-base revalidation without publishing any PTE.

## CI Run 49592809932 — atomic active-PTE CAS and WP05 Gate A.2.2.1 accepted

Run `49592809932` tested exact source commit
`1d5c093728f9d477a01f740ad494dfa809b77d2b` with commit subject
`docs(apic): record CI 49587521964 validation result`. The complete workflow
succeeded. All 448 Python regressions and Project Metadata passed; both
Rustfmt workspaces passed; dependency governance inspected 86 packages with
zero policy failures; Memory Core host (89 tests plus one compile-fail doc
test), QEMU telemetry (90 tests plus one compile-fail doc test), the
freestanding Memory Core check, Hosted Platform (33 tests), both Clippy jobs,
Kernel Release, ELF/W^X, both ISO builds and all nine QEMU profiles passed.

The deterministic active-PTE A/D probe appeared in all eight specialized
profiles and remained absent from Normal Boot. Publication and rollback each
required two deterministic retries, preserved both injected A/D bits and
rejected an unexpected software-controlled state. The actual active-table NX
transaction recorded zero natural CAS retries; the deterministic probe, not
a naturally occurring hardware race, is the evidence for the retry path.

The active-table NX transaction committed on 11 active page-table frames
(`ptes_updated=11`, `tlb_invalidations=11`). The dedicated rollback profile
injected failure after five invalidations, restored all 11 PTEs, completed all
11 rollback invalidations and verified restoration of the original alias
audit. Bootstrap Stack high-water remained 23,736 B, minimum headroom was
41,544 B, and the collector accepted 747 phase observations across nine
profiles.

The Production ELF is byte-identical to the CI #313 baseline:
480,304 bytes, SHA-256
`91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`,
PT_LOAD memory union 1,807,743 bytes and allocated NOBITS 1,425,408 bytes.
The QEMU validation ELF is 647,560 bytes with PT_LOAD memory union 2,125,271
bytes and allocated NOBITS 1,609,728 bytes. Its validation `.bss` remains
1,544,192 bytes; no permanent BSS was added. The CAS implementation and probe
remain validation-only.

The APIC active transaction remains read-only. Its plan reported two target
pages, 11 active table frames, three missing intermediate tables, three
temporary frames zeroed and released, zero pre-existing APIC aliases, two
local INVLPG plans and PAT UC index 3. It performed no APIC mapping PTE write,
no TLB invalidation and no MMIO dereference. This completes the prerequisite
for active APIC mapping design; it does not itself publish APIC PTEs.

ADR-050, ADR-051, ADR-052 and WP05 Gate A.2.2.1 are accepted only within the
documented single-BSP, interrupts-disabled, QEMU-validation boundary. WP05
Gate A.2.2.2-DOC passed in Run `49601175481`; A.2.2.2-01 was accepted by Run
`49611166261`; A.2.2.2-02a is the current code candidate. Production CR3, APIC/IOAPIC
register access, interrupt enablement, IRQ routing and SMP remain NO-GO.

## CI Run 49587521964 — Atomic PTE CAS candidate stopped at Rustfmt

Run `49587521964` tested exact source commit
`7d75fa7f76e5da69e6eb50dfd3d0c9a3514d402f`. The 448 repository Python
regressions and Project Metadata passed. Hosted Platform Rustfmt passed, but
Kernel Rustfmt failed in `src/arch/x86_64/buddy_page_table.rs` on four
formatter-reported changes: one strong-CAS call layout, the NX publication
helper-call layout and two PTE equality-condition layouts.

The workflow stopped at that formatting gate. The actual dependency-license
audit, Memory Core and Hosted Platform Cargo checks, Clippy, kernel build,
Production ELF/W^X audit, ISO generation and all QEMU profiles were not
executed. The `cargo metadata unavailable` output within the Python test log
comes from the passing mocked failure-path test
`test_main_writes_report_when_metadata_fails`; it is not evidence that the
workflow's real license audit ran.

The full-source and platform-lock artifacts were uploaded, but no boot
diagnostics or ISO were produced. Therefore this run does not validate the
Rust CAS implementation, A/D preservation under QEMU, rollback, resource
footprint or production-image neutrality. The CI #313 ELF and Stack figures
remain historical baselines only. ADR-052 remains Proposed and WP05 Gate
A.2.2.1 remains unaccepted.

## CI #313 — stack telemetry parser and active-table rollback passed

Run `49537074738` tested exact source commit
`7e59ee1ed86908ff129e51d51c9b72790b1df1fd` and completed in 2m06s. All 443
repository Python regressions passed. Project Metadata, both Rustfmt workspaces,
dependency governance (86 packages, zero policy failures), Memory Core host
(89 tests plus one compile-fail doc test), QEMU telemetry (90 tests plus one
compile-fail doc test), freestanding Memory Core, Hosted Platform (33 tests),
both Clippy jobs, Production Kernel Release, ELF/W^X and ISO generation passed.

All nine QEMU profiles passed: Normal, Exception, IST1, CR3 rollback, HHDM NX
rollback and the four Buddy capacity-fallback profiles. The exception profile
completed the active-table NX commit on 11 active page-table frames. The
five-invalidation active-table rollback profile restored all 11 PTEs, executed
all 11 rollback invalidations and verified the original alias topology. The
stack high-water remained 23,736 B with 41,544 B headroom; all active NX
checkpoints retained more than the required 32 KiB reserve.

This run closes the prior host-side stack telemetry parser failure and supplies
the first complete active-table NX rollback evidence. It does **not** close the
hardware A/D correctness review: CI #313 tested the prior volatile PTE update
candidate. The ADR-052 atomic CAS/retry implementation and deterministic
synthetic A/D race probe were subsequently included in commit `7d75fa7`.
Exact-commit CI Run `49587521964` passed 448 Python tests and Project Metadata,
but stopped at Kernel Rustfmt before compilation, Clippy, ELF comparison or
QEMU. Therefore ADR-051 remains Proposed and WP05 A.2.2.1 remains unaccepted.

Production ELF remains 480,304 B with PT_LOAD memory 1,807,743 B and allocated
NOBITS 1,425,408 B. The normal-boot resource report records a 64 KiB bootstrap
stack, 23,736 B high-water and 41,544 B headroom. These are CI #313 baseline
measurements; the new working candidate has not yet been measured.

CI #303 exposed an environmental performance anomaly, not a kernel
regression: the Ubuntu host-tools installation step took about 374.6 seconds
because the selected `azure.archive.ubuntu.com` mirror delivered about
60.9 KB/s. Kernel build and QEMU timings remained near the prior run. Do not
remove validation gates to hide this external download delay.

## CI #312 — active-table NX commit succeeded; stack telemetry parser missed APIC-plan phases

Run `49532606318` tested exact source commit
`6bf92c34b8cd6aa74eecff045ab028d14d06cba5`. The workflow failed after
1m42s in `Test CPU exception handler in QEMU`, but not because the guest
kernel failed. The kernel reached the expected controlled INT3 handler,
emitted all completion diagnostics, and the QEMU harness requested graceful
QMP shutdown. The post-boot stack parser then rejected the first new phase:

`unknown stack telemetry phase 'buddy_apic_active_plan_prepared' at line 382`.

All 439 Python regressions, Project Metadata, both Rustfmt workspaces,
resolved dependency governance (86 packages, zero policy failures), Memory
Core host (89 tests plus one compile-fail doc test), QEMU telemetry (90 tests
plus one compile-fail doc test), freestanding Memory Core, Hosted Platform
(33 tests), both Clippy jobs, Production Kernel Release, ELF/W^X, normal and
exception ISO generation, and Normal QEMU passed.

The exception QEMU kernel completed the active-table alias inventory and NX
transaction. The refreshed active root contained 11 table frames, each with
one 4 KiB identity HHDM alias. The alias report found 11 executable aliases,
zero non-HHDM executable aliases, zero large executable leaves, zero user
aliases and zero duplicate PTE slots. The NX transaction then reported:

`frames=11 ptes_updated=11 tlb_invalidations=11 executable_aliases_before=11 executable_aliases_after=0 cross_frame_duplicate_pte_slots=0 mutation=NX-only status=committed`.

All nine active-table NX transaction checkpoints were present. Bootstrap
stack high-water remained 23,736 B with 41,544 B headroom. The detached APIC
MMIO mapping/reclamation, active transaction plan, Buddy HHDM NX audit,
critical-table reclamation, PMM quiescence, Buddy runtime self-test/stress and
controlled INT3 exception capture all completed. QMP graceful shutdown was
requested successfully. The workflow then failed because the stack parser's
`PHASE_ORDER` and required Buddy phase sequence omitted four checkpoints
already emitted by the kernel: `buddy_apic_active_plan_prepared`,
`buddy_apic_active_plan_frames_allocated`,
`buddy_apic_active_plan_frames_zeroed` and
`buddy_apic_active_plan_frames_released`.

A narrow follow-up registers those four phases in the parser and requires
them in their actual order. The QEMU harness also enforces the existing
32 KiB minimum stack-headroom reserve at each new APIC active-plan checkpoint.
No kernel PTE/NX algorithm, TLB operation, allocator behavior or production
boot behavior changes in this correction.

The workflow stopped at the exception profile. The later IST, CR3 rollback,
active-table HHDM NX five-invalidation rollback and four Buddy capacity-fallback
profiles were not run. No active-table NX rollback proof exists yet. The
independent ADR-051 review of volatile PTE read/modify/write and hardware
Accessed/Dirty preservation remains an acceptance blocker.

Resource footprint: Production ELF remains 480,304 B with PT_LOAD memory
1,807,743 B and allocated NOBITS 1,425,408 B; its SHA-256 is unchanged.
Validation ELF is 643,256 B with PT_LOAD memory 2,127,615 B and allocated
NOBITS 1,609,728 B. Its `.bss` is 1,544,192 B, 184,320 B above Production.
The named validation-only workspaces are the 131,072-byte Buddy test pool and
8,192-byte alias inventory (139,264 B combined); the remaining 45,056 B of
the `.bss` delta is not explained by those two named workspaces and requires
linker-map reconciliation before attribution. These are validation-build
measurements; Production BSS did not increase.

A.2.2.1-NX remains unaccepted until the dedicated rollback profile passes,
all active-table PTE updates are proven safe against hardware A/D changes,
and the complete exact-commit QEMU matrix passes. A.2.2.2 and Gate B remain
NO-GO.

## CI #311 — exception-test build exposed NX rollback feature-gating error

Run `49518310074` tested exact source commit
`8fa1de89b6577dd4f7718cb76695378745f2af86`. The workflow failed after
1m30s in `Build exception-test kernel`, not at formatting.

All 436 Python repository tests and Project Metadata passed. Both Kernel and
Hosted Platform Rustfmt passed. The actual resolved dependency-license audit
ran, inspected 86 packages and reported zero policy failures. Memory Core
host passed 89 tests plus one compile-fail doc test; QEMU telemetry passed 90
tests plus one compile-fail doc test; freestanding Memory Core passed;
Hosted Platform passed 33 tests; both Clippy jobs passed. The Production
Kernel Release build, ELF inspection, W^X check, normal ISO and Normal QEMU
boot all passed.

The exception-test kernel build failed with Rust E0425:
`ACTIVE_TABLE_NX_ROLLBACK_TEST_FAULT_AFTER_INVALIDATIONS` was not found at
`src/arch/x86_64/buddy_page_table.rs:2977`. The constant is correctly
declared under `#[cfg(feature = "qemu-hhdm-nx-rollback-test")]`, and the
fault-injection `match` is under the same feature, but the success-reporting
`if active_table_nx_rollback_test_verified` block was unconditional. The
`qemu-exception-test` feature does not enable the dedicated rollback feature,
so the compiler correctly rejected the unguarded constant reference even
though the non-rollback path sets the verification boolean to false.

A narrow correction is prepared against exact CI #311 commit
`8fa1de89b6577dd4f7718cb76695378745f2af86`: remove the unnecessary
non-rollback `false` binding and place the rollback-success reporting block
under the same `qemu-hhdm-nx-rollback-test` cfg. This changes only
feature-specific validation/reporting reachability; it does not change PTE
mutation, NX logic, TLB operations, allocator behavior, or production code.
A focused regression test protects the feature-gate symmetry.

The exception-test build failed before validation ELF/workspace inventory,
exception ISO generation or any specialized QEMU profile. Therefore no
active-table NX rollback or successful NX commit has yet been observed.
Production ELF remained 480,304 B with PT_LOAD memory 1,807,743 B and
allocated NOBITS 1,425,408 B; its SHA-256 is unchanged. Normal QEMU stack
headroom remained 41,544 B, but this is not a measurement of the NX
validation transaction.

The A/D atomic-update review in ADR-051 remains an independent acceptance
blocker: the current active-table NX transaction still uses volatile
read/modify/write for PTE publication and rollback. A.2.2.1-NX remains
unaccepted; A.2.2.2 and Gate B remain NO-GO.

## CI #310 — active-table NX candidate stopped at Kernel Rustfmt

Run `49511551721` tested exact source commit
`4bbe90f4864af9edab96193e0b75f9b27b390498` and failed after 1m08s at
`scripts/format-rust-workspaces.sh --check`.

All 436 Python repository tests and Project Metadata passed. Hosted Platform
Rustfmt passed. Kernel Rustfmt reported formatting-only differences in
`src/arch/x86_64/buddy_page_table.rs`: 18 trailing commas after block-valued
match arms in `ActiveTableNxCheckpointNamespace::phase` and indentation of
the `commit_active_table_hhdm_nx_transition` rollback-test match expression.
The workflow stopped before dependency governance, Rust compilation, Clippy,
ELF/W^X, ISO generation, resource measurement or QEMU.

The `cargo metadata unavailable` license report printed after the Python
unittest summary is the diagnostic exercised by a repository unit test; the
actual `Audit resolved dependency licenses` workflow step is ordered after
Rustfmt and was not reached. The governance artifact contains only
`platform/Cargo.lock`, not a resolved-dependency report.

A formatting-only correction is prepared against exact commit
`4bbe90f4864af9edab96193e0b75f9b27b390498`. No transaction semantics, PTE
mutation, TLB operations, allocator ownership, static BSS or stack layout
change. The active-table NX candidate remains uncompiled and unaccepted.
Separately, the pre-acceptance review in ADR-051 remains open: volatile
read/modify/write of PTEs must be replaced by atomic compare-exchange/retry
that preserves hardware Accessed/Dirty updates, or justified by a tested
architecture-specific proof. A.2.2.2 and Gate B remain NO-GO.

## CI #309 — transactional NX candidate stopped at Kernel Rustfmt

Run `49504342358` tested exact source commit
`00ea609291225c74144e9b4d7a8cf9c0e359115d` and failed after 1m18s at
`scripts/format-rust-workspaces.sh --check`.

All 436 Python repository tests and Project Metadata passed. Hosted Platform
Rustfmt passed. Kernel Rustfmt reported nine diff blocks, all in
`src/arch/x86_64/buddy_page_table.rs`: checkpoint match-arm layout, one
function signature, long `Err`/`map_err` expressions, a volatile-read
assignment, one boolean condition and the QEMU rollback-test `match`
assignment. These are formatting-only differences emitted by the CI
formatter; no Rust compiler or runtime result exists for this commit.

The real resolved-dependency license audit is ordered after Rustfmt and was
not reached. The uploaded governance artifact therefore contains only
`platform/Cargo.lock`; it does not contain a dependency-license report.
The `cargo metadata unavailable` text after the Python test summary is the
expected diagnostic exercised by the repository's license-audit failure
unit test before Rust is installed, not the real audit step.

Memory Core, Hosted Platform compile/tests, Clippy, Kernel Release, ELF/W^X,
ISO generation, resource-footprint reports and all QEMU profiles were not
reached. No boot-diagnostics or ISO artifact was produced. The 480,304-byte
Production ELF and 629,864-byte Validation ELF values remain the previous
CI #308 measurements, not measurements from CI #309.

A formatting-only correction is prepared against exact commit
`00ea609291225c74144e9b4d7a8cf9c0e359115d`. It does not change NX logic,
PTE bits, TLB operations, allocator ownership, static BSS or stack layout.
The active-table NX transaction remains unaccepted until a fresh exact-commit
CI passes formatting, compilation, rollback/QEMU and the 32 KiB stack budget.
A.2.2.2 active APIC PTE publication and Gate B remain NO-GO.

## CI #308 complete active-table alias topology and NX transaction candidate

Run `49393894924` tested exact source commit
`51f506caefff15a12a9d90fec201636700359348`. The 429 repository Python tests,
Project Metadata, both Rustfmt workspaces, dependency governance (86 packages,
zero policy failures), Memory Core host (89 tests plus one compile-fail doc
test), QEMU telemetry (90 tests plus one compile-fail doc test), freestanding
Memory Core, Hosted Platform contracts, both Clippy jobs, Kernel Release,
ELF inspection, W^X, normal/exception ISO generation and Normal QEMU passed.

Exception QEMU completed the 16-frame Buddy HHDM NX transaction and detached
APIC MMIO mapping checks, then emitted the complete read-only active-table
alias report and failed closed at the active APIC planner. The report covered
ten active table frames and ten HHDM aliases. Every alias is an exact 4 KiB
RW/Supervisor/executable leaf; no non-HHDM executable, large executable or
user-accessible alias was reported. All PTEs are in the level-one table at
`0x0ff75000`, at distinct indices `371, 372, 373, 374, 375, 376, 378, 379,
380, 381`. Index 373 is the table's self-HHDM mapping. The diagnostic's
`duplicate_pte_slots` value was computed within each frame; cross-frame slot
uniqueness is independently checked by the next NX transaction candidate.

The blocker remained fail-closed: no active PTE write and no TLB invalidation
occurred. The QEMU profile stopped before IST, CR3 rollback, HHDM NX rollback
and four Buddy capacity-fallback profiles; they were not run in this workflow.

Resource footprint:
- Production ELF: 480,304 B; SHA-256
  `91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`;
  PT_LOAD memory 1,807,743 B; allocated NOBITS 1,425,408 B.
- Validation ELF: 629,864 B; PT_LOAD memory 2,062,103 B; allocated NOBITS
  1,609,728 B. Validation-only NOBITS delta remains 184,320 B.
- Bootstrap stack high-water 23,736 B; minimum headroom 41,544 B.

A QEMU-only active-table NX transaction candidate is now prepared under
ADR-051. It uses at most 16 stack-local snapshots/plans, rejects extra/large
aliases and cross-frame duplicate PTE slots, sets only NX, executes preplanned
local INVLPG, preserves Accessed/Dirty bits on rollback, and re-audits all
aliases. The existing HHDM NX rollback profile injects failure after five
invalidations before running the normal commit. Exact-commit CI must verify
Rustfmt, compilation, QEMU rollback and at least 32 KiB stack headroom. WP05
A.2.2.1 remains unaccepted; A.2.2.2 and Gate B remain NO-GO.

## CI #307 runtime alias finding and next diagnostic gate

Run `49388657701` tested exact source commit
`4fc25c41ddc6a0f62cff73ce045afd23ccc1fd7f`. The 426 Python regressions,
Project Metadata, both Rustfmt workspaces, dependency governance (86 packages,
zero policy failures), Memory Core host (89 tests plus compile-fail doc test),
QEMU telemetry tests, freestanding Memory Core check, Hosted Platform (33
tests), both Clippy jobs, Kernel Release, ELF inspection, W^X, normal/exception
ISO generation and Normal QEMU boot passed.

The exception-test QEMU profile reached the Buddy-backed page-table experiment.
The 16-frame Buddy HHDM NX transaction completed, detached APIC MMIO mapping
and rollback checks passed, then the active-root planner failed closed:

`[APIC-ACTIVE-TXN-BLOCKER] reason=active_table_hhdm_executable count=10 first_physical=0x000000000ff7d000 first_hhdm_virtual=0xffff80000ff7d000 first_leaf_bytes=4096 policy=fail_closed active_pte_writes=0 tlb_invalidations=0`

The first physical frame is the active CR3 root. The reported 4 KiB leaf
supports a per-entry NX design for that alias, but the diagnostic count does
not reveal every other physical alias or prove that all ten executable
translations are unique 4 KiB leaf slots. The next candidate therefore adds a
read-only, per-frame `collect_physical_aliases` inventory and reports leaf
size, PTE storage frame/slot, raw entry and effective permissions. It does not
write PTEs or invalidate TLB entries.

The exception-test kernel then remains halted after the fail-closed error;
the 30-second QEMU harness timeout is the test failure. The QEMU debug log's
CPU-reset snapshot is shutdown diagnostics, not evidence of a guest triple
fault. IST, CR3 rollback, HHDM-NX rollback and four Buddy capacity-fallback
profiles were not reached because the workflow stopped at the exception
profile.

Production ELF remains 480,304 B with SHA-256
`91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`;
PT_LOAD memory is 1,807,743 B and allocated NOBITS is 1,425,408 B.
Validation ELF is 625,552 B; validation allocated NOBITS is 1,609,728 B.
The 184,320-byte NOBITS delta is validation-only test workspace/code, not a
Production BSS increase. Bootstrap stack high-water is 23,736 B and minimum
headroom is 41,544 B.

Gate A.2.2.1 remains unaccepted. Do not publish active APIC PTEs, enable
interrupts, touch APIC registers, activate Production CR3 or start SMP.

## CI #306 formatting failure and correction

Run `49385424586` tested exact source commit
`1d1458e2c9b4392655fc68df9556e812da7a8674` and stopped after 1m03s at
`scripts/format-rust-workspaces.sh --check`. All 426 Python regressions and
Project Metadata passed. Hosted Platform Rustfmt passed; Kernel Rustfmt
reported two formatting-only differences in
`src/arch/x86_64/interrupts/active_apic_transaction.rs`:

- Collapse `active_table_hhdm_executable_details(self)` onto one line.
- Collapse the `ActiveTableHhdmExecutable { .. }` match arm into one line.

The dependency audit, compilation, Clippy, ELF/W^X, ISO, resource reports and
QEMU were not reached. The diagnostic marker has therefore not yet been
observed at runtime; the CI #305 executable HHDM alias remains the unresolved
runtime blocker. A formatting-only correction is prepared against this exact
commit. Do not advance to active PTE publication.

## CI #305 runtime failure and diagnostic correction

Run `49380721638` tested exact source commit
`2af291fdb6db09b7ca2d3fc12f168b8ea9412e9e`. Python (424), Project Metadata,
both Rustfmt workspaces, dependency governance, Memory Core host/freestanding/
telemetry, Hosted Platform, Clippy, Kernel Release, ELF/W^X, both ISO builds
and Normal QEMU boot passed.

The exception-test QEMU profile reached the Buddy-backed page-table experiment
and failed at the new A.2.2.1 active-table HHDM audit:

`[FAIL] Buddy-backed detached page-table experiment: active page-table HHDM alias is executable`

The planner correctly rejects an active page-table frame whose HHDM alias is
RWX rather than RW/Supervisor/NX. The existing HHDM NX transaction hardens only
the dedicated 16-frame Buddy test zone; it does not yet remediate every active
page-table frame. Do not weaken the NX requirement or proceed to active PTE
publication. The exact physical frame, HHDM virtual address and leaf size are
not present in CI #305 logs; a diagnostic-only follow-up records them while
retaining fail-closed behavior.

Gate A.2.2.1 is not accepted. Gate A.2.2.2 PTE publication, Gate B, interrupt
enablement, SMP and Production CR3 remain NO-GO.

## Historical activation-readiness regression record

- GitHub Actions #153 on commit
  `f92488b53e6ae694016f3d5a63d529f8b6240402` and GitHub Actions #152 on commit
  `28d1daf118f310ebd8a9751f6d7e1582cdd02d20` preserve the read-only
  activation-readiness decision: `failure_mask=0x0000000000000000` while
  `decision=NO-GO` for Production CR3.
- GitHub Actions #142 reported `failure_mask=0x0000000000000014`; the
  activation-readiness rehearsal correctly remained fail-closed.
- GitHub Actions #143 resolved the zero-mask condition with
  `failure_mask=0x0000000000000000`, `kernel_translation=1` and
  `stack_translation=1`. This historical read-only readiness result does not
  authorize Production CR3 activation.
- The HHDM inspector may trigger a hardware-managed Accessed bit while reading
  page tables. This is distinct from a software PTE write and remains covered
  by the Accessed-bit policy. Production CR3 activation remains `NO-GO`.

## Accepted B2.1 WP04 — exact-commit CI #49309782137

- Exact accepted source commit: `91f0c2a3052fd00a7f20c52a6d3d6d5eaf522bcc`.
- 403 Python regressions, Project Metadata, both Rustfmt workspaces,
  dependency governance (86 packages, zero policy failures), Memory Core,
  Hosted Platform (33 tests), Clippy, Kernel Release, ELF/W^X, both ISOs,
  resource inventories and all nine QEMU profiles passed.
- The WP04 APIC detached-mapping marker passed in all eight applicable
  specialized profiles. Normal Boot intentionally excludes the Buddy/APIC test.
- Production ELF: 480,328 B; PT_LOAD memory union: 1,807,775 B; allocated
  NOBITS: 1,425,408 B. QEMU validation-only static storage: 139,264 B; excluded
  from the default Production ELF.
- Stack high-water: 23,736 B; minimum headroom: 41,544 B. PMM peak: 517 frames;
  Buddy peak: 15 frames / five blocks; maximum occupied free-block slots: 58.
- This accepts detached map/translate/rollback/unmap only. No active-root MMIO,
  volatile register access, Production CR3 activation or interrupt enablement.

## Historical WP04 failure — CI #49303399454

- Exact tested commit: `d148540af2bb71d7902739b6595b848983019138`.
- Both Rustfmt workspaces passed; dependency governance audited 86 packages
  with zero policy failures. Memory Core, Hosted Platform and both Clippy
  jobs passed.
- Production Kernel Release, ELF inspection, W^X validation, normal ISO and
  Normal QEMU boot passed.
- The `qemu-exception-test` build failed because nested `apic_mapping.rs`
  resolved `cpu`, `paging_build`, `paging_inspect` and `pat` through the
  immediate `interrupts` module instead of the parent `x86_64` module.
- The normal boot profile intentionally does not compile or execute the
  WP04 Buddy/APIC detached-mapping experiment. The exception build and eight
  specialized QEMU profiles remain unaccepted.
- Proposed correction is limited to import paths and a Python regression test.
  No runtime mapping, rollback, permissions, allocator, CR3/TLB or RAM-capacity
  behavior changes.
- Normal-profile metrics: ELF 480,328 B; PT_LOAD memory union 1,807,775 B;
  NOBITS 1,425,408 B; stack high-water 23,736 B; minimum headroom 41,544 B.
- Production CR3 remains NO-GO.

## Accepted B2.0C PAT/MMIO — CI #49213185875

- Stable WBS: `ZYR.02.01.01.004`; ADR-043 is Accepted for this staged boundary.
- Exact accepted source commit:
  `ae285068c3d1fa332235ec52b9c89e31d2761151`.
- CPUID.PAT is detected; IA32_PAT is captured read-only after the feature check.
  Normal QEMU reported `available=1`, raw `0x0000010500070406`, exact-UC index
  `3`. No `WRMSR` or MTRR change is introduced.
- PAT selectors are decoded for 4 KiB and large leaves. The detached mapper
  requires a matching PAT snapshot and physical-page-bound UC audit token;
  ordinary borrowed-RAM mapping APIs remain prohibited for MMIO.
- Exact-commit CI passed 378 Python regressions, Host Memory Core (89 plus one
  compile-fail Doc Test), QEMU telemetry Memory Core (90 plus one compile-fail
  Doc Test), 33 Hosted Platform tests, 86-package dependency governance,
  both Rustfmt workspaces, both Clippy jobs, Kernel Release, ELF/W^X, resource
  inventory, ISO and all nine QEMU profiles.
- PAT policy contract passed in 9/9 profiles. The synthetic detached UC MMIO
  map/translate/unmap round-trip passed in all eight applicable specialized
  profiles. The Normal profile intentionally omits the Buddy experiment.
- Stack high-water was 23,752 B with 41,528 B minimum headroom across 615
  observations. PMM peak was 517 frames; Buddy peak was 15 frames / five
  blocks; peak occupied free-block slots were 57.
- Production ELF: 461,040 bytes; PT_LOAD memory union: 1,810,711 bytes;
  allocated NOBITS: 1,425,408 bytes; 22 registered production objects;
  99.61% named-BSS coverage; zero workspace overlap.
- **Validation boundary:** the QEMU round-trip uses a synthetic audit token.
  It does not exercise a live active-root alias inventory, activate CR3,
  dereference the synthetic device address or access real hardware. The alias
  collector's `PhysicalAliasStorageFull` result must be treated as an
  incomplete inventory by every future caller.
- No IA32_PAT writes, MTRR changes, active device mappings, APIC/IOAPIC
  register access, interrupt enablement, SMP startup or Production CR3
  activation are authorized. The 256 MiB QEMU guest is not a minimum-RAM
  support claim.

## B2.1 WP01 — APIC candidate-resource registry (Accepted)

- Stable WBS: `ZYR.02.01.02.001-WP01`; parent package `ZYR.02.01.02.001`.
- Exact accepted source commit: `c86157c3d39fa257b4497f7309a04935e60fc057`.
- Exact-commit GitHub Actions Run: `49253447815`.
- Acceptance: repository regressions, project metadata, both Rustfmt workspaces,
  dependency-license audit, host and QEMU Memory Core tests, hosted-platform
  tests, both Clippy jobs, Kernel Release, ELF/W^X, ISO, resource inventory and
  all nine QEMU profiles passed.
- Dependency governance inspected 86 packages with zero policy failures.
- Normal QEMU verified the candidate-only registry against the live MADT and
  BSP snapshot: Local APIC `0xFEE00000`, one IOAPIC at `0xFEC00000`, ID 0,
  GSI base 0. The APIC resource contract marker passed.
- No IA32_APIC_BASE access, APIC register access, MMIO, port I/O, page-table
  mutation, PIC/LINT masking, CR3 transition or interrupt enablement occurred.
- Production ELF: 466,552 bytes; PT_LOAD memory union: 1,811,975 bytes;
  allocated NOBITS: 1,425,408 bytes. The separate QEMU validation ELF is
  larger because it includes validation-only Buddy page-table test workspaces.
- Bootstrap Stack: peak observed high-water 23,736 bytes; minimum headroom
  41,544 bytes across 615 observations and nine QEMU profiles.
- Runtime allocator telemetry: PMM peak 517 frames; Buddy peak 15 frames,
  five blocks and 60 occupied free-block slots. The Buddy free-block
  workspace still requires 64,951 of 65,536 slots; its 585-slot source-derived
  margin does not authorize a capacity reduction.
- The 256 MiB QEMU guest is a test configuration, not a minimum-RAM support
  claim.

## B2.1 WP02 — active-root APIC alias inventory (Accepted)

- Stable WBS: `ZYR.02.01.02.001-WP02`; parent package
  `ZYR.02.01.02.001`; ADR-045.
- Exact accepted source commit:
  `2c0d2572b37373f5941bac6a5b6c76935d516908`.
- Exact-commit GitHub Actions Run: `49262902548`.
- Acceptance: 391 repository Python regressions, both Rustfmt workspaces,
  dependency governance (86 packages; zero policy failures), host and QEMU
  Memory Core, Hosted Platform, both Clippy jobs, Kernel Release, ELF/W^X,
  ISO, resource inventories and all nine QEMU profiles passed.
- The complete active page-table frame inventory precedes physical-alias
  collection. The Local APIC and each IOAPIC page are independently audited
  against one read-only IA32_PAT snapshot.
- Normal QEMU reports Local APIC `0xFEE00000` and IOAPIC `0xFEC00000`, each
  with `aliases=0`, `pat_uc_index=3`, and `audit=passed`. A complete empty
  alias set is valid; it is not a truncated inventory and does not imply that
  the device is mapped or safe to dereference.
- The per-page collector uses 32 fixed records of 56 bytes, reusing the same
  storage sequentially. Temporary stack storage is 1,792 bytes; no permanent
  BSS workspace or heap allocation is added.
- The resulting `ApicAliasAuditSet` binds page-specific audit tokens to one
  PAT snapshot. It does not authorize APIC register access or MMIO by itself.
- Production ELF: 471,752 bytes; PT_LOAD memory union: 1,813,975 bytes;
  allocated NOBITS: 1,425,408 bytes. Static inventory: 22 registered objects,
  1,419,888 tracked symbol bytes, with 99.61% named BSS coverage.
- Bootstrap Stack: peak observed high-water 23,736 bytes; minimum headroom
  41,544 bytes across 615 observations and nine QEMU profiles.
- Runtime allocator telemetry: PMM peak 517 frames; Buddy peak 15 frames.
  The 64,951-slot Buddy free-block requirement still leaves only 585 slots
  in its 65,536-slot capacity; no capacity reduction is authorized.
- The 256 MiB QEMU guest is a test configuration, not a minimum-RAM support
  claim. Normal boot remains interrupt-disabled; no APIC-base read, APIC
  register access, MMIO mapping, page-table mutation or CR3 change occurred
  in WP02.

## B2.1 WP03 — read-only IA32_APIC_BASE mode snapshot (Accepted)

- Stable WBS: `ZYR.02.01.02.001-WP03`; ADR-046.
- Exact accepted source commit: `e1b0646aa23f17ea579a9b8846f863e4a100e74b`.
- Exact-commit GitHub Actions Run: `49281404088`.
- All 395 Python regressions, both Rustfmt workspaces, dependency governance
  (86 packages; zero policy failures), Memory Core, Hosted Platform, Clippy,
  Kernel Release, ELF/W^X, ISO, resource inventories and all nine QEMU profiles
  passed.
- Every QEMU profile reported `mode=xapic`,
  `raw=0x00000000fee00900`, `physical_base=0x00000000fee00000`, `bsp=1` and
  `madt_reconciliation=match`. The APIC base snapshot is read-only.
- Production ELF: 480,328 bytes; PT_LOAD memory union: 1,807,775 bytes;
  allocated NOBITS: 1,425,408 bytes; 22 registered static objects and
  1,419,888 tracked static-symbol bytes. WP03 adds no permanent APIC workspace.
- Bootstrap Stack high-water: 23,736 bytes; minimum headroom: 41,544 bytes
  across 615 observations and nine QEMU profiles.
- Runtime allocator telemetry: PMM peak 517 frames; Buddy peak 15 frames.
  The 64,951-slot Buddy free-block requirement still leaves 585 slots of
  source-derived margin; no capacity reduction is authorized.
- The 256 MiB QEMU guest is a test configuration, not a minimum-RAM support
  claim. WP03 does not map MMIO, access APIC registers, change CR3 or enable
  interrupts.

## B2.1 WP04 — detached test-only APIC UC mapping transaction (Accepted)

- Exact accepted source commit: `91f0c2a3052fd00a7f20c52a6d3d6d5eaf522bcc`;
  GitHub Actions Run `49309782137` passed all nine QEMU profiles.
- The eight applicable specialized profiles proved two-page detached mapping,
  translation, duplicate rejection, rollback, full teardown and empty workspace.
  Each reported ten active table frames, zero aliases, 1,792 bytes of bounded
  alias storage, UC PAT selector 3, fresh alias audit and zero TLB invalidations.
- Production ELF remains 480,328 bytes; no permanent APIC BSS/heap workspace
  was added. The candidate root was never loaded into CR3.
- WP04 does not prove active-root mapping, local TLB invalidation for active
  mappings, volatile MMIO access or APIC register operation.

## B2.1 WP05 — Gate A.1 pure APIC decoders and GSI topology (Accepted)

- Stable WBS: `ZYR.02.01.02.001-WP05`; ADR-048.
- Exact accepted source commit: `9106d521bcb634758a14c0f17290ef3313dfbbe9`.
- Exact-commit GitHub Actions Run: `49338123368`; result: **SUCCESS**.
- 411 Python regressions passed; both Rustfmt workspaces passed; dependency
  governance audited 86 packages with zero policy failures. Memory Core host,
  freestanding and telemetry checks, Hosted Platform (33 tests), Clippy,
  Kernel Release, ELF/W^X, both ISOs, resource inventories and all nine QEMU
  profiles passed.
- The corrected Local APIC Version decoder uses the full eight-bit Max LVT
  field (bits 23:16), EOI-broadcast suppression bit 24 and reserved bits 31:25.
  The discovery contract marker passed in all eight specialized QEMU profiles
  and was absent from Normal Boot.
- Production ELF: 480,328 bytes; PT_LOAD memory union: 1,807,775 bytes;
  allocated NOBITS: 1,425,408 bytes; 22 registered static objects.
- Validation ELF: 615,304 bytes; PT_LOAD memory union: 2,058,343 bytes;
  allocated NOBITS: 1,609,728 bytes; validation-only storage: 139,264 bytes.
  The production ELF/BSS baseline is unchanged.
- Bootstrap Stack high-water: 23,736 bytes; minimum headroom: 41,544 bytes.
  PMM peak: 517 frames; Buddy peak: 15 frames. The 64,951-slot free-block
  requirement leaves 585 slots; no capacity reduction is authorized.
- Gate A.1 proves pure register decoding and checked GSI topology only. It does
  not map the active root, execute TLB invalidation, access volatile MMIO or
  enable interrupts.

## Accepted WP05 Gate A.2.1 — exact-commit CI #303

- Exact tested source commit: `9efdbee84a763d2a56fcccc6be3ec87cad03e063`;
  GitHub Actions Run `49361261614` completed successfully.
- The `TlbCpuState::capture()` snapshot reads CR3/CR4 directly and uses
  CPUID-only PCID/INVPCID queries. It does not call `PagingCpuState::capture()`
  and does not read EFER or another MSR.
- Serial evidence uses `software_pte_writes=0`, not the overbroad
  `page_table_mutations=0`. Hardware-managed Accessed-bit effects on HHDM
  translations remain covered by ADR-031.
- The active-window preflight marker appeared in all eight specialized QEMU
  profiles and remained absent from Normal Boot. Runtime evidence showed two
  APIC pages, leading/trailing guards, unchanged active root, IF clear, zero
  TLB invalidations and zero software PTE writes.
- Production ELF: 480,304 B; SHA-256
  `91558b10d31093afbe7ca84e83ff12de446d2264b33534d01352446567f6d5e1`;
  PT_LOAD memory union 1,807,743 B; allocated NOBITS 1,425,408 B.
- Validation ELF: 615,624 B; PT_LOAD memory union 2,061,183 B; allocated
  NOBITS 1,609,728 B; validation `.bss` 1,544,192 B.
- Stack high-water 23,736 B; minimum headroom 41,544 B. PMM peak 517 frames;
  Buddy peak 15 frames / five blocks. Buddy metadata requires 64,951 of
  65,536 free-block slots, leaving 585 slots.
- Gate A.2.1 is accepted. This does not authorize active PTE mutation,
  APIC register access, interrupt enablement or Production CR3 activation.

## Historical candidate — WP05 Gate A.2.2.1 (CI #305)

- Exact tested commit: `2af291fdb6db09b7ca2d3fc12f168b8ea9412e9e`;
  CI Run `49380721638` passed all static/build/resource gates but failed in
  exception-test QEMU.
- The read-only planner inventories all active page-table frames and requires
  each HHDM alias to be identity-mapped, writable, supervisor-only and NX.
  This is intentional: the later PTE publication must not write through an
  executable page-table alias.
- QEMU found at least one active page-table frame whose HHDM alias is executable.
  The current 16-frame Buddy NX transaction hardens only its dedicated test
  zone, not the complete active page-table inventory.
- The diagnostic follow-up adds the count, first physical frame, HHDM virtual
  address and translation leaf size to the failure report. It does not alter
  permissions, write active PTEs, invalidate TLB entries or relax the check.
- Next engineering dependency: determine whether the offending HHDM mapping
  uses a 4 KiB leaf or a large leaf, inventory every alias and design a
  separately reviewed NX-hardening transaction. If a large leaf is involved,
  either prove the entire large-leaf range may be NX or split it safely; never
  change a shared large mapping based only on the target 4 KiB frame.
- Only after all active table pages have verified RW/Supervisor/NX HHDM access
  may A.2.2.1 be accepted and A.2.2.2 PTE publication begin.

## WP05 gates still blocked

- Gate A.2.2.2 active-root PTE publication/local INVLPG and A.2.2.3 rollback,
  unmap and reclamation remain unaccepted.
- Gate B Local APIC/IOAPIC volatile register discovery and fail-closed masking
  remain blocked until Gate A.2.2 is accepted and a separate first-volatile-
  access review approves the accessors.
- External route enablement, IRQ dispatch, timers, IPI and SMP remain out of
  scope. Production CR3 remains NO-GO.
