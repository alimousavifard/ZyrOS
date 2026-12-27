# ZyrOS userspace

AD-07 (ADR-099): the independent Rust userspace workspace.
Programs here are freestanding ring-3 ELF64 images, not
kernel code. They build against the frozen ABI v0.12
in `crates/zyros-abi` through its typed `sdk` feature
(AD-09; see `docs/ABI_SDK.md`) and enter through entry
ABI v1 (`rdi = pid`, `rsi = process magic`,
`rsp = STACK_TOP`, no argv/envp/auxv). `hello`, `oksvc` and `netsvc` (NET-01, ADR-112:
the ring-3 network service, image 10) all run
entirely on the SDK.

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
`build.rs` and embeds the resulting ELF, so every kernel
build path (including CI, with no workflow change) builds
userspace first. `RUSTFLAGS` is set explicitly in both
places because the repository-root `.cargo/config.toml`
carries kernel-only rustflags that must not leak into a
userspace link.

Gradual migration: init and the supervised services are
still embedded assembly blobs. They move here one at a
time, each as its own crate and image id, only after the
loader, quota and supervision evidence for the previous
program is accepted; the blob path remains until a
service's Rust replacement proves the same exact totals.
