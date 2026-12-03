# ZyrOS 0.0.32 compile fix

This correction addresses the three compiler diagnostics reported by GitHub Actions:

1. Removes the second `CR4_GLOBAL_PAGES` definition from `src/arch/x86_64/activation.rs`; the module-level definition near the CR4 constants remains the single source of truth.
2. Obtains the raw pointer to `IDT.entries` once inside a narrowly scoped `unsafe` block in `audit_candidate_exception_path`.
3. Reuses that pointer both to compare the IDT base and to inspect the 32 exception gates. No reference to the `static mut` is created, and no IDT mutation is introduced.

Validation performed in the available environment:
- The patch applies cleanly to the supplied 0.0.32 source package.
- Exactly one `CR4_GLOBAL_PAGES` definition remains.
- The audit function has one unsafe raw-address acquisition and reuses the pointer.
- Shell syntax checks pass for build, ISO, and QEMU test scripts.

Rust compilation and QEMU execution still need to be confirmed by GitHub Actions; Rust/Cargo and QEMU are not installed in this environment.
