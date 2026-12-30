# Target identity and dry-run install plan (STO-05, streamed STO-06)

Candidate for WBS 02.01 / delivery-plan phase 3 (persistent
storage, fifth increment; STO-06 streams the inputs over
all GPT entries). Dry-run only: no format, no write,
no installer execution, and no command accepts consent yet.
The identity digest is FNV-1a, **not** cryptographic; it binds
a future confirmation token to the exact layout the operator
saw, nothing more.

## Contract

After STO-02 GPT discovery, STO-03 ESP/FAT inspection and
STO-04 bootloader verification, a valid GPT disk additionally
gets one bounded plan record, still inside the
`mount=partitioned` write refusal:

- Inputs are only the read-only facts already proved: disk
  capacity, GPT disk GUID (now required non-zero, classed
  `disk-guid` otherwise), every used GPT entry streamed in
  index order during the mount scan (STO-06, up to the
  128-entry bound; whole records are not stored — the
  builder keeps class counts, the ESP and data candidates,
  a fixed 128-entry range array for overlap checks, and
  the running identity digest), and ESP FAT/bootloader
  verification results. The first ESP is tracked wherever
  it sits in the entry array, so ESP inspection no longer
  depends on the bounded four-partition boot report.
- Target identity is FNV-1a 64-bit over a canonical encoding
  (v2 since STO-06): domain separator, capacity, disk GUID,
  each partition tuple (index, class, first/last LBA, type
  GUID, unique GUID) in entry order, the streamed partition
  count, and bootloader facts (FAT ok, verified, size,
  digest). The count moved after the tuples so the digest
  can stream before the used count is known; identity
  values differ from STO-05 for the same layout. Any layout
  change changes the identity and therefore the
  confirmation suffix (last eight hex digits).
- Ready requires all of: a complete streamed scan
  (`partition-list-truncated` only when the streamed count
  differs from the GPT used count or exceeds the bound),
  sane non-overlapping ranges inside the disk, exactly one
  ESP (`no-esp` / `multiple-esp`) with verified FAT32 volume
  and bootloader (`boot-unverified`), exactly one data
  partition of at least 64 MiB (`no-data-partition` /
  `data-too-small` / `multiple-data-candidates`; one
  eligible plus smaller data partitions is still exactly
  one candidate), and no unknown partitions
  (`unknown-partition`) a future format might endanger.
  Recognised reserved partitions (Microsoft Reserved, BIOS
  boot; STO-06 class `reserved`) are counted in the
  identity but neither block nor are format candidates, so
  layouts with more than four partitions can be ready.
- Ready record example:
  `[INFO] install-plan identity=0x... partitions=2
  reserved=0 esp=p0:16384 data=p1:131072 ready=1
  steps=verify-identity,preserve-esp,format-data,write-store-identity,verify-readback
  confirm=xxxxxxxx execution=dry-run store=refused`
  (sizes in sectors). Blocked plans print classed blockers and
  `confirm=none`; the suffix is never issued for a blocked
  plan.
- Consent model (host-tested, no guest command): a future
  destructive execution would require the exact phrase
  `INSTALL ZYROS` plus the identity suffix, compared without
  early exit, against a ready plan. Even then the model only
  yields `consent=accepted execution=unavailable-dry-run` in
  this increment.
- Legacy store, fresh and non-GPT disks are untouched and get
  no plan record; demo counters are unchanged.

## Limits

- Dry-run only: `format-data`, `write-store-identity` and
  `verify-readback` are enumerated, never executed. There is
  no consent command, no partition editor and no filesystem
  creation.
- Boot/data separation is partition-level on the single
  virtio-blk disk; separate boot and data devices, AHCI/NVMe
  data paths and physical-hardware claims are future work.
- Identity is non-cryptographic integrity evidence, not
  authenticity; a hostile disk can forge any GUID or digest.
- The boot GPT record still reports only the first four
  partitions (bounded log); the plan itself streams all
  entries. Unknown partition types still block, so a
  typical Windows/Linux layout with extra filesystem
  partitions is not ready until those classes are
  recognised deliberately.

## Proof

`scripts/test_install_plan.py` boots the serial guest with
Python-built GPT layouts carrying the verified STO-04
bootloader: ready (identity and suffix computed in Python),
ESP-only (`no-data-partition`), two eligible data
partitions (`multiple-data-candidates`), five partitions
with three reserved (ready), five with an unknown fifth
(`unknown-partition`), and ESP as the fifth entry after
four reserved partitions (ready, ESP inspected beyond the
bounded report). Each boot must answer
health/device, refuse writes, shut down cleanly and leave the
disk byte-identical. Guest-proof CI wiring rides the pending
manual workflow package; acceptance after exact-commit CI.
