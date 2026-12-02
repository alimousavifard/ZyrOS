# ZyrOS ELF PT_LOAD page-permission fix

This patch replaces only:

- `linker.ld`
- `.cargo/config.toml`

It defines three explicit `PT_LOAD` segments:

- `.text`: read + execute (RX)
- `.limine_requests` and `.rodata`: read-only (R)
- `.data` and `.bss`: read + write (RW)

Every permission boundary starts on a 4 KiB boundary. The linker is also
instructed to use 4 KiB maximum/common page sizes. This is intended to prevent
Limine's ELF loader panic about differently-permissioned program headers
sharing a memory page.

## Apply

Extract this ZIP at the root of the ZyrOS repository, replacing the two files.
Then run:

```bash
cargo clean
./scripts/build.sh
file target/x86_64-unknown-none/release/zyros-kernel
readelf -lW target/x86_64-unknown-none/release/zyros-kernel
```

Check that the ELF has three `LOAD` entries with flags `R E`, `R`, and `RW`,
and that each segment has `Align 0x1000`. No two segments with different
permissions should cover the same 4 KiB virtual page.

If local build passes, commit and push:

```bash
git add linker.ld .cargo/config.toml
git commit -m "Fix ELF load segment page permissions"
git push origin main
```

Then review the GitHub Actions ELF program-header output and QEMU boot test.
This patch has been validated with GNU ld 2.44 using a representative ELF
fixture. The actual Rust kernel build and Limine/QEMU boot must still be
verified by the repository CI.
