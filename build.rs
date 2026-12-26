// SPDX-License-Identifier: MIT OR Apache-2.0
//! Resolve target selection once. All isolated profiles imply one of
//! these three roots (checked against the Cargo graph by the host suite).
//!
//! AD-05/06 (ADR-098) scenario classes, resolved here once:
//! `demo` is the bounded validation scenario (`zyros_validation`:
//! four kernel test workers, exact counters, 1024-tick watchdog);
//! `serial` (default, production), `shutdown` and `reboot`
//! (diagnostic power controls) are operational
//! (`zyros_operational`: no kernel test workers, no tick or
//! dispatch cap, progress-based watchdog, indefinite idle).
fn feature(name: &str) -> bool {
    std::env::var_os(format!("CARGO_FEATURE_{name}")).is_some()
}
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=ZYROS_SCENARIO");
    for flag in [
        "zyros_runtime",
        "zyros_unified",
        "zyros_demo",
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
        "shutdown" | "reboot" => {
            println!("cargo:rustc-cfg=zyros_{selection}");
            println!("cargo:rustc-cfg=zyros_operational");
        }
        _ => panic!("ZYROS_SCENARIO must be serial, demo, shutdown or reboot"),
    }
}
