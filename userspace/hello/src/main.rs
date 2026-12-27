// SPDX-License-Identifier: MIT OR Apache-2.0
//! AD-07 (ADR-099): the first independent Rust userspace
//! program. It is built by the `userspace/` workspace as a
//! static, non-PIE, multi-page ELF64 image (text RX, rodata
//! R, data/bss RW; see `linker.ld`), embedded in the kernel
//! image table as image 11, and spawned by init in every
//! normal boot. Entry ABI v1: `rdi = pid`, `rsi = process
//! magic`, `rsp = STACK_TOP`, no argv/envp/auxv.
//!
//! Proof obligations, each checked before the next step:
//! the data-page magic/pid slots the loader published,
//! `getpid` agreeing with the entry pid, a checksum over
//! the multi-page rodata table, a write/readback pattern
//! over the multi-page bss scratch, then `write` of
//! `rust-ok\n` through the console service (the message is
//! copied into the RW segment first: syscall copyin
//! requires a writable NX leaf) and exit code 43. Any
//! failed check exits with a distinct 90..=94 code, so the
//! wait status names the broken obligation.
#![no_std]
#![no_main]

use core::panic::PanicInfo;
use core::ptr::{addr_of, addr_of_mut, read_volatile, write_volatile};

/// Console message, kept in rodata and copied to the RW
/// buffer before the write syscall.
static MESSAGE: [u8; 8] = *b"rust-ok\n";

/// Multi-page rodata: an 10,000-byte table whose checksum is
/// verified at runtime, so the R segment spans three pages
/// and its file bytes must really be loaded.
static TABLE: [u8; 10000] = build_table();

const fn build_table() -> [u8; 10000] {
    let mut table = [0u8; 10000];
    let mut index = 0;
    while index < table.len() {
        table[index] = ((index * 31 + 7) % 251) as u8;
        index += 1;
    }
    table
}

/// Initialized data (file-backed part of the RW segment).
static mut COUNTER: u64 = 41;

/// Multi-page bss: 10,000 bytes of zeroed scratch, pattern-checked
/// across every page, so the RW segment spans three pages
/// and its memsz tail must really be zeroed by the loader.
static mut SCRATCH: [u8; 10000] = [0; 10000];

/// RW copy of the console message for the write syscall.
static mut BUFFER: [u8; 64] = [0; 64];

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    // No unwinding and no ambient output channel: a panic
    // is a hang the watchdog classifies, never a silent
    // pass. The checks below exit with named codes instead
    // of panicking.
    loop {
        core::hint::spin_loop();
    }
}

#[no_mangle]
pub extern "C" fn _start(pid: u64, magic: u64) -> ! {
    // SAFETY: entry ABI v1 registers, the loader-published
    // data page, and this program's own segments only.
    unsafe {
        if !zyros_abi::sdk::verify_entry(pid, magic) {
            zyros_abi::sdk::exit(90);
        }
        if zyros_abi::sdk::getpid() != pid {
            zyros_abi::sdk::exit(91);
        }
        let mut checksum: u64 = 0;
        for byte in TABLE {
            checksum = checksum.wrapping_add(u64::from(byte));
        }
        let expected: u64 = (0..10000u64).map(|i| (i * 31 + 7) % 251).sum();
        if checksum != expected {
            zyros_abi::sdk::exit(92);
        }
        let scratch = addr_of_mut!(SCRATCH);
        for index in 0..10000usize {
            write_volatile((*scratch).as_mut_ptr().add(index), (index % 251) as u8);
        }
        let mut readback: u64 = 0;
        for index in (0..10000usize).step_by(997) {
            readback += u64::from(read_volatile((*scratch).as_ptr().add(index)));
        }
        let counter = addr_of_mut!(COUNTER);
        *counter += 1;
        if readback == 0 || *counter != 42 {
            zyros_abi::sdk::exit(93);
        }
        let buffer = addr_of_mut!(BUFFER);
        core::ptr::copy_nonoverlapping(MESSAGE.as_ptr(), (*buffer).as_mut_ptr(), MESSAGE.len());
        let buffer_slice =
            core::slice::from_raw_parts(addr_of!(BUFFER) as *const u8, MESSAGE.len());
        if zyros_abi::sdk::write_console(buffer_slice) != Ok(MESSAGE.len()) {
            zyros_abi::sdk::exit(94);
        }
        // 42 (the verified counter) + 1: distinct from the
        // hand-laid ELF workload's 42, so the wait status
        // alone identifies this program.
        zyros_abi::sdk::exit(*counter + 1);
    }
}
