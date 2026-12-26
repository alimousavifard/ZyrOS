# ADR-099: Independent Rust userspace program, multi-page ELF loader and per-process quota (AD-07)

Status: AD-07 accepted at exact commit `94b9e65` by CI Run
[#474](https://github.com/alimousavifard/ZyrOS/actions/runs/51980094239)
(run ID `51980094239`; full workflow and QEMU runtime replay
passed, 34-profile baseline; version stays `0.2.0`). AD-05+06 is accepted:
PR #37, merged to `main` as `a09df2d`, version `0.2.0`
(no CI run number is recorded here; none was available
to this package). This package is based on `a09df2d`
and bundles that acceptance record (STATUS, README,
PROJECT_COMPLETION, WBS, ADR-098 and the decisions
index).

## Context

Through AD-05+06 every ring-3 program except the
hand-laid NV-04 ELF workload was a kernel-embedded
assembly blob confined to one code page, and the ELF
loader placed segments only in the blob code/data
pages with a flat 8 KiB mapped-memory cap. Every child
claimed exactly 10 Buddy frames regardless of its
image. There was no way to write a userspace program
in Rust, no multi-page segment, and no per-process
memory quota: a program's memory claim was a constant
of the loader, not a property of the program.

## Decision

- **Userspace workspace.** `userspace/` is an
  independent Cargo workspace (own `Cargo.lock`,
  format and license gates). Its first program,
  `zyros-hello` (`userspace/hello/`), is `no_std` /
  `no_main`, depends only on `crates/zyros-abi` for
  syscall numbers, and links with its own linker
  script (`ENTRY(_start)`, explicit `PHDRS`, W^X):
  text RX at `0x410000`, rodata R and data/bss RW on
  following page-aligned segments. Entry ABI v1 is
  unchanged (`rdi=pid`, `rsi=process magic`,
  `rsp=STACK_TOP`, no argv/envp/auxv).
- **Build integration, no `ci.yml` change.** The
  kernel `build.rs` builds the userspace workspace
  (`--locked --offline --release
  --target x86_64-unknown-none`, nested target dir
  under `OUT_DIR`) for every non-isolated runtime
  build and embeds the ELF as image 11 via
  `ZYROS_HELLO_ELF`; `scripts/build-userspace.sh`
  builds it standalone and `scripts/build.sh` runs
  that first. The root `.cargo/config.toml` carries
  kernel-only rustflags, so both paths pass explicit
  `RUSTFLAGS` (static relocation, small code model,
  no red zone), which replaces config rustflags.
  Isolated profiles skip the userspace build; they
  never spawn it. No LTO: LTO against the sysroot
  `core` produced code-model/bitcode conflicts in
  this setup.
- **Multi-page placement.** The user window widens to
  `0x400000..0x500000` (still one user page table).
  A segment may span many pages anywhere in the
  window except the guard/stack pages, the first 16
  data-page bytes (reserved magic/pid slots), and —
  for executable segments — the data page. Two
  segments sharing a page must agree on flags, or
  the image is a `placement` rejection: one leaf
  carries one permission set, never a silent
  widening. W^X is still enforced per segment.
  File cap rises to 64 KiB; phdr/segment caps are
  unchanged (8 / 4).
- **Per-process quota.** Before any frame is claimed,
  `parse_elf` quota-checks total segment `memsz`
  (32 KiB), distinct segment pages (15) and the
  resulting child frame claim (24). Validation order
  is header classes, per-segment classes, quota,
  overlap, placement, entry, so an over-quota image
  is classed `quota` even if its span would also
  fail placement. Quota is the one `-ENOMEM` (12)
  rejection; every other class stays `-EINVAL` (22).
  `ENOMEM` is added to `zyros-abi`.
- **Proportional allocation.** A child claims page
  tables (4) + stack (4) + the data page when no
  segment covers it + exactly the distinct pages its
  segments cover, each mapped with its segment's
  permissions (RX / R-NX / RW-NX), file bytes copied
  page by page, bss from zeroed frames, every leaf
  audited by `walk_leaf`, guard absent. Reap frees
  exactly the recorded claim. Blob and hand-laid ELF
  children keep the identity claim of 10 frames;
  hello claims 16 (7 segment pages: text 1, rodata
  3, data/bss 3). `[RT-SPAWN]`/`[RT-REAP]` print the
  variable claim; `[RT-ELF-LOAD]` gains `pages=`
  before `frames=`.
- **Proof in normal boot.** Init spawns the
  over-quota fixture (image 12, one RX segment with
  `memsz` 40000) and expects `-ENOMEM` with
  `[RT-ELF-REJECT] image=12 class=quota errno=12
  frames=0`, then spawns hello (image 11, pid 22)
  in every normal boot (serial, diagnostic, demo).
  Hello verifies the loader-published magic/pid
  slots, `getpid` against the entry pid, a checksum
  over its 10,000-byte rodata table, a pattern over
  its 10,000-byte bss scratch and its initialized
  counter (41 -> 42), copies `rust-ok\n` into RW
  memory (syscall copyin requires a writable NX
  leaf), writes it through the console service and
  exits 43; distinct failure exits 90-94 name the
  broken obligation. Syscall authorization now
  requires the RIP to be in the user window outside
  the data/guard/stack range, and the guest walks
  the caller root requiring an executable user leaf
  at the RIP.
- **Exact totals.** Children 31 -> 32, exits 36 ->
  37, init syscalls 166 -> 169, spawn attempts
  34 -> 38, waits 33, ELF loads 2 -> 3, ELF rejects
  1 -> 2, console out 174 -> 175 messages
  (879 -> 887 bytes fresh-note, 885 -> 893
  note-at-boot), IPC recv 270 -> 271, total
  syscalls 797 -> 805 with NIC / 751 -> 759
  absent, resumes+wait+ipc+net blocks 765 -> 772 /
  719 -> 726. Pids after hello shift by one
  (faultsvc 23-25, oksvc 26-27, oncesvc 28, netsvc
  29, operator ELF 30, killsvc 31-32, netsvc
  restart 33). The init blob is 3,914 B with 182 B
  spare in its code page. Hello's exact
  filesz/memsz/checksum are compiler-dependent and
  are pinned structurally (entry, 3 segments,
  7 pages, 16 frames, quota bounds), not exactly.

## Gradual migration path

Init and the services (console, ping/pong, faultsvc,
oksvc, oncesvc, killsvc, netsvc) remain assembly
blobs for now. They move one at a time, each as its
own `userspace/` crate and image id, each proving
the same spawn/supervision/exit totals and console
bytes before its blob is removed; simple workloads
first, console/net/supervisor last because init
itself is the spawner. No filesystem, dynamic
linking, PIE, argv/envp/auxv or general program
loading is introduced: images stay embedded in the
kernel table, statically linked, quota-bounded.

## Evidence and honest bounds

Local QEMU 8.2.2 evidence is recorded in STATUS and
COMMIT_INFO, including the bounded demo harness
reaching `terminal=watchdog` at the UDP phase
locally — reproduced identically on unmodified
`a09df2d`, so not established as an AD-07
regression — while serial production, diagnostic
shutdown/reboot and storage-failure controls pass
clean with hello running in normal boot. Require
exact-commit CI with all 34 profiles before
accepting AD-07. Honest bound: still a single
native node in QEMU, not a usable server OS; no
TCP/DHCP/DNS/IPv6/sockets, static addressing,
polling.
