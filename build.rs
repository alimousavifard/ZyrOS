// SPDX-License-Identifier: MIT OR Apache-2.0
//! Resolve target selection once. All isolated profiles imply one of
//! these three roots (checked against the Cargo graph by the host suite).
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
        "serial" => (),
        "demo" | "shutdown" | "reboot" => println!("cargo:rustc-cfg=zyros_{selection}"),
        _ => panic!("ZYROS_SCENARIO must be serial, demo, shutdown or reboot"),
    }
}
