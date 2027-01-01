// SPDX-License-Identifier: MIT OR Apache-2.0
//! Resolve target selection once. All isolated profiles imply one of
//! these three roots (checked against the Cargo graph by the host suite).
//!
//! AD-05/06 (ADR-098) scenario classes, resolved here once:
//! `demo` is the bounded validation scenario (`zyros_validation`:
//! four kernel test workers, exact counters, 1024-tick watchdog);
//! `serial` (default, production), `shutdown` and `reboot`
//! (diagnostic power controls) and `keyboard` (q35 local input) are operational
//! (`zyros_operational`: no kernel test workers, no tick or
//! dispatch cap, progress-based watchdog, indefinite idle).
//!
//! AD-07 (ADR-099): a normal-boot kernel build first builds
//! the independent `userspace/` workspace (the Rust hello
//! program, a static multi-page ELF64) and embeds the
//! resulting ELF in the image table. Building it here, in
//! the one build script every cargo invocation runs, means
//! every existing build path -- `scripts/build.sh`, the CI
//! demo/serial builds, local cargo builds -- produces the
//! userspace image with no workflow change. Isolated
//! profiles never spawn it and skip the build.
use std::path::PathBuf;
use std::process::Command;

fn feature(name: &str) -> bool {
    std::env::var_os(format!("CARGO_FEATURE_{name}")).is_some()
}

/// Build the userspace workspace and export each ELF
/// path (`ZYROS_HELLO_ELF` etc.) for `include_bytes!`
/// in the guest.
fn build_userspace() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    for relative in [
        "userspace/Cargo.toml",
        "userspace/Cargo.lock",
        "userspace/hello/Cargo.toml",
        "userspace/hello/build.rs",
        "userspace/hello/linker.ld",
        "userspace/hello/src/main.rs",
        "userspace/oksvc/Cargo.toml",
        "userspace/oksvc/build.rs",
        "userspace/oksvc/linker.ld",
        "userspace/oksvc/src/main.rs",
        "userspace/netsvc/Cargo.toml",
        "userspace/netsvc/build.rs",
        "userspace/netsvc/linker.ld",
        "userspace/netsvc/src/main.rs",
        "userspace/init/Cargo.toml",
        "userspace/init/build.rs",
        "userspace/init/linker.ld",
        "userspace/init/src/main.rs",
        "userspace/uidprobe/Cargo.toml",
        "userspace/uidprobe/build.rs",
        "userspace/uidprobe/linker.ld",
        "userspace/uidprobe/src/main.rs",
        "crates/zyros-abi/src/sdk.rs",
        "crates/zyros-abi/src/lib.rs",
        "crates/zyros-abi/src/numbers.rs",
    ] {
        println!("cargo:rerun-if-changed={relative}");
    }
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let target_dir = out_dir.join("userspace-target");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let status = Command::new(&cargo)
        .args([
            "build",
            "--locked",
            "--offline",
            "--release",
            "--manifest-path",
        ])
        .arg(root.join("userspace/Cargo.toml"))
        .args(["--target", "x86_64-unknown-none"])
        .env("CARGO_TARGET_DIR", &target_dir)
        // The repository-root .cargo/config.toml carries
        // kernel-only rustflags (kernel linker script and
        // code model) that cargo would merge into this
        // build; an explicit RUSTFLAGS replaces them.
        .env(
            "RUSTFLAGS",
            "-C relocation-model=static -C code-model=small \
             -C no-redzone=yes",
        )
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env("CARGO_TERM_COLOR", "never")
        .status()
        .expect("failed to run cargo for the userspace workspace");
    assert!(
        status.success(),
        "userspace workspace build failed; see scripts/build-userspace.sh"
    );
    let elf = target_dir.join("x86_64-unknown-none/release/zyros-hello");
    assert!(elf.is_file(), "userspace ELF missing: {}", elf.display());
    println!("cargo:rustc-env=ZYROS_HELLO_ELF={}", elf.display());
    // PERF-10 (ADR-105): oksvc, the first supervised service
    // migrated to Rust userspace, embedded as image 8.
    let oksvc = target_dir.join("x86_64-unknown-none/release/zyros-oksvc");
    assert!(oksvc.is_file(), "oksvc ELF missing: {}", oksvc.display());
    println!("cargo:rustc-env=ZYROS_OKSVC_ELF={}", oksvc.display());
    // NET-01 (ADR-112): netsvc migrated from the
    // hand-laid blob to Rust userspace, embedded as
    // image 10 with the same supervisor entry/grants.
    let netsvc = target_dir.join("x86_64-unknown-none/release/zyros-netsvc");
    assert!(netsvc.is_file(), "netsvc ELF missing: {}", netsvc.display());
    println!("cargo:rustc-env=ZYROS_NETSVC_ELF={}", netsvc.display());
    // USR-01 (ADR-116): init migrated from the assembly
    // blob to Rust userspace, embedded as image 13 and
    // loaded by the kernel at boot.
    let init = target_dir.join("x86_64-unknown-none/release/zyros-init");
    assert!(init.is_file(), "init ELF missing: {}", init.display());
    println!("cargo:rustc-env=ZYROS_INIT_ELF={}", init.display());
    // USR-03 (ADR-157): uid probe, embedded as
    // image 14 for `spawn-as <user>`.
    let uidprobe = target_dir.join("x86_64-unknown-none/release/zyros-uidprobe");
    assert!(
        uidprobe.is_file(),
        "uidprobe ELF missing: {}",
        uidprobe.display()
    );
    println!("cargo:rustc-env=ZYROS_UIDPROBE_ELF={}", uidprobe.display());
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=ZYROS_SCENARIO");
    for flag in [
        "zyros_runtime",
        "zyros_unified",
        "zyros_demo",
        "zyros_keyboard",
        "zyros_reboot",
        "zyros_shutdown",
        "zyros_validation",
        "zyros_operational",
    ] {
        println!("cargo:rustc-check-cfg=cfg({flag})");
    }
    let isolated = [
        "QEMU_BUDDY_PAGE_TABLE_TEST",
        "QEMU_IRQ_ENTRY_TEST",
        "QEMU_PM_CLOCK_TEST",
    ]
    .into_iter()
    .any(feature);
    if !isolated || feature("QEMU_UNIFIED_SCHED_TEST") {
        println!("cargo:rustc-cfg=zyros_unified");
    }
    if isolated {
        return;
    }
    println!("cargo:rustc-cfg=zyros_runtime");
    let selection = std::env::var("ZYROS_SCENARIO").unwrap_or_else(|_| "serial".into());
    match selection.as_str() {
        "serial" => println!("cargo:rustc-cfg=zyros_operational"),
        "demo" => {
            println!("cargo:rustc-cfg=zyros_demo");
            println!("cargo:rustc-cfg=zyros_validation");
        }
        "shutdown" | "reboot" | "keyboard" => {
            println!("cargo:rustc-cfg=zyros_{selection}");
            println!("cargo:rustc-cfg=zyros_operational");
        }
        _ => panic!("ZYROS_SCENARIO must be serial, keyboard, demo, shutdown or reboot"),
    }
    build_userspace();
}
