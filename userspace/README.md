# ZyrOS userspace

AD-07 (ADR-099): the independent Rust userspace workspace.
Programs here are freestanding ring-3 ELF64 images, not
kernel code. They build against the frozen ABI v0.17
in `crates/zyros-abi` through its typed `sdk` feature
(AD-09; see `docs/ABI_SDK.md`) and enter through entry
ABI v1 (`rdi = pid`, `rsi = process magic`,
`rsp = STACK_TOP`, no argv/envp/auxv). `hello`, `oksvc`, `netsvc` (NET-01, ADR-112: the
ring-3 network service, image 10) and `init`
(USR-01, ADR-116: pid 1, image 13) all run entirely
on the SDK.

`hello` is the first program: a static, non-PIE,
multi-page ELF (text RX at `0x410000`, rodata R, data/bss
RW; see `hello/linker.ld`) embedded in the kernel image
table as image 11 and spawned by init in every normal
boot. It verifies the loader-published data-page slots,
`getpid`, a multi-page rodata checksum and a multi-page
bss pattern, writes `rust-ok` through the console service
and exits 43.

Build it standalone with:

```sh
bash scripts/build-userspace.sh
```

The kernel build runs the same cargo invocation from
`build.rs` and embeds the resulting ELFs, so every kernel
build path (including CI, with no workflow change) builds
userspace first. `RUSTFLAGS` is set explicitly in both
places because the repository-root `.cargo/config.toml`
carries kernel-only rustflags that must not leak into a
userspace link.

`init` is pid 1: the kernel loads image 13 at boot
through the same `parse_elf` per-process quota path
as a spawned program (14 frames: tables, stack, data
page, 5 segment pages), publishes the scenario in
the ABI v0.15 boot-flags slot (validation script vs
operational operator loop), and enters it through
entry ABI v1. Image 13 is not spawnable. It replaced
the hand-written assembly init blob with the same
syscall sequence, operator replies and lifecycle
behavior; FS-01 (ADR-118) adds its `fs put/get/ls/rm`
operator commands over the SDK named-object wrappers.
The remaining assembly blobs are the
kernel-adjacent child/service programs (console,
ping/pong, waiter, exit/fault children).

Gradual migration: those remaining blobs move here
one at a time, each as its own crate and image id,
only after the loader, quota and supervision
evidence for the previous program is accepted; a
blob path remains until a Rust replacement proves
the same exact totals.
