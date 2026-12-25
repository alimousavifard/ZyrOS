# ADR-089 — ELF loader in normal boot (NV-04)

Status: accepted (PR #27, exact-commit CI green,
squash-merged to `main` as `8107443`). WBS `ZYR.02.03` and `ZYR.03.03`. Version stays
0.0.80. Default ELF (local release build): 578,880 B, sha256
`8431e46c8b03b18f5b321eafe058de29f456ba253a49a36a9c8152c63f5cec8a`.

## Context

NV-03 acceptance is bundled with this package: PR #26;
exact-commit CI Run #440 failed only on the known
`lapic-expiry` host flake; Run #441 failed on a stale
`[RT-INIT-WRITE]` count pin (1 instead of 2) in the APIC
replay checker, caught by full replay and fixed; Run #442
passed (5m13s, all 34 profiles) and the Governance check
was green; squash-merged to `main` as `46297a7`. IPC and
the console service (ABI v0.3, capability grant masks,
console-owned serial output, polled input with labelled
injected script) are the accepted production service
channel.

Node v0 next needs real compiled workloads, not only
kernel-adjacent assembly blobs: a static ELF64 loader over
the embedded image table, still with no filesystem
dependency. Spawn/wait/reap accounting (NV-02) and the
console channel (NV-03) are trusted, so loader bugs are
diagnosable against exact totals.

## Decision

1. **Scope: static, non-PIE ELF64 only.** `ET_EXEC`,
   `EM_X86_64`, little-endian, `EI_OSABI` 0, no section
   header use. `PT_LOAD` segments only; `PT_NULL` is the
   one ignored header, every other type (`PT_INTERP`,
   `PT_DYNAMIC`, ...) is rejected, so dynamic linking and
   PIE are classed rejections, not silent misloads. Caps:
   file 8192 bytes, 8 program headers, 4 `PT_LOAD`
   segments, 8192 bytes total mapped memory.
2. **Validation classes, fixed order.** The pure parser
   `parse_elf` in `src/process.rs` (existing standalone
   `MODEL=` CI step reused; no `ci.yml` change) rejects
   with exactly one class: `size`, `magic`, `class`,
   `data`, `version`, `type`, `machine`, `phdr`,
   `phdr-type`, `segments`, `segment` (flags outside
   R/W/X, missing read, `filesz > memsz`, zero `memsz`,
   file range past the image, `vaddr + memsz` overflow,
   bad `p_align` or alignment congruence), `wx`
   (writable+executable; only R, RX and RW segments
   survive, so W^X holds by construction), `overlap`,
   `placement` and `entry` (outside the file-backed part
   of an executable segment).
3. **Placement is the existing child window.** Each
   segment lies inside the code page (executable) or the
   data page (writable; read-only either), and the first
   16 data-page bytes stay reserved for the magic/pid
   slots. A child therefore still claims exactly 10 Buddy
   frames and reap returns exactly 10; the guest copies
   each segment's file bytes into the claimed frame at
   `vaddr - page_base` and the zeroed frame supplies the
   `memsz` bss tail. Wider placement (multi-page images)
   is a later package, not silently approximated.
4. **Entry ABI v1, versioned.** `rip = e_entry`,
   `rsp = STACK_TOP`, `rdi = pid`, `rsi = process magic`,
   other registers zero, no argv/envp/auxv on the stack.
   Grants work as for blob images: the ELF workload is
   spawned with the console-out send grant and its
   `write` is IPC to the console service.
5. **Embedded image table.** Image 6 is a real 535-byte
   ELF64 program (RX text at `0x400000`, entry
   `0x4000b0`; RW data at `0x401200` with a bss tail):
   it verifies the magic/pid slots, `getpid`, the RW
   segment magic and zero bss, writes `elf-ok\n` through
   the console, computes sum 1..=8 + 6 and exits 42.
   The source assembly is the program documented here;
   the bytes are a hand-laid-out container checked with
   `readelf` at authoring time and pinned by checksum in
   the checker. Image 7 is its malformed twin, differing
   only in text flags (RWX).
6. **Rejection is spawn-time and survivable.** ELF images
   validate in the dispatcher service before any frame
   claim: a malformed image returns `-EINVAL` to init,
   emits `[RT-ELF-REJECT] image=7 class=wx errno=22
   frames=0`, claims no Buddy frames and does not kill
   init. A valid load emits `[RT-ELF-LOAD]` with pid,
   entry, segment count, file/memory sizes and the image
   FNV-1a checksum. Init spawns image 7 (rejected), then
   image 6 (pid 21), waits and reaps exit 42, all before
   the console shutdown, alongside the blob services.
7. **Malformed-ELF suite.** Host tests mutate the fixture
   across every rejection class; `tests/test_elf_loader.py`
   extracts the embedded bytes from `src/process.rs` and
   replays the same classes through an independent Python
   validator, so fixture, parser and checker cannot drift
   silently. The runtime and APIC replay checkers pin the
   exact `[RT-ELF-LOAD]`/`[RT-ELF-REJECT]` records and
   counts (the NV-03 stale-pin lesson: every checker and
   fixture pinning a changed count was updated).
8. **Totals are exact.** Children 20, spawn_ok/wait_ok/
   reaps 20, child_exits 19, child_kills 1, exits 25,
   init syscalls 62, total syscalls 282,
   `resumes + wait_blocks + ipc_blocks = 260` (split not
   pinned), ipc_send_ok 78 (write enqueues are not send
   syscalls), ipc_recv_ok 91, console_out 12 messages /
   47 bytes, elf_loads 1, elf_rejects 1,
   `[RT-INIT-WRITE]` still exactly 2. Profile count stays
   34; no `ci.yml` change.

## Consequences

Init can now spawn a real ELF64 workload whose segments,
entry and exit status are verified end to end, and a
malformed image is a classed, survivable rejection.
Embedded-blob spawn remains for kernel-adjacent services.
Still missing for Node v0: service supervision (NV-05),
operator commands and clean shutdown (NV-06), minimal
persistent storage (NV-07), and the demo gate (NV-08).
ZyrOS remains experimental and is not a usable server OS.
