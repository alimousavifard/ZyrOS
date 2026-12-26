// SPDX-License-Identifier: MIT OR Apache-2.0
//! Minimal 16550-compatible COM1 serial output for QEMU's serial console.

use core::arch::asm;
use core::hint::spin_loop;
use core::sync::atomic::{AtomicU64, Ordering};

/// PERF-01 (ADR-100): total COM1 bytes written this boot.
/// The trace-volume baseline; counting is one relaxed
/// increment per byte on the existing polled path.
static BYTES_WRITTEN: AtomicU64 = AtomicU64::new(0);

pub fn bytes_written() -> u64 {
    BYTES_WRITTEN.load(Ordering::Relaxed)
}

const COM1: u16 = 0x3F8;
const INTERRUPT_ENABLE: u16 = COM1 + 1;
const LINE_CONTROL: u16 = COM1 + 3;
const FIFO_CONTROL: u16 = COM1 + 2;
const MODEM_CONTROL: u16 = COM1 + 4;
const LINE_STATUS: u16 = COM1 + 5;

pub fn initialize() {
    unsafe {
        write_port(INTERRUPT_ENABLE, 0x00);
        write_port(LINE_CONTROL, 0x80); // Enable divisor latch.
        write_port(COM1, 0x03); // Divisor low: 38400 baud.
        write_port(INTERRUPT_ENABLE, 0x00);
        write_port(LINE_CONTROL, 0x03); // 8 data bits, no parity, one stop bit.
        write_port(FIFO_CONTROL, 0xC7);
        write_port(MODEM_CONTROL, 0x0B);
    }
}

/// NV-03 console input polling: read one received byte if the
/// 16550 data-ready bit is set, without blocking or enabling
/// interrupts (IOAPIC routing is deferred). Returns None when
/// no byte is present; the caller counts every poll.
/// True when a received byte is waiting (data-ready bit).
pub fn data_ready() -> bool {
    // SAFETY: COM1 line-status port read, no side effects.
    unsafe { read_port(LINE_STATUS) & 0x01 != 0 }
}

pub fn read_byte_nonblocking() -> Option<u8> {
    // SAFETY: COM1 line-status/data ports, initialized by
    // initialize(); reading data only when data-ready is set.
    unsafe {
        if read_port(LINE_STATUS) & 0x01 == 0 {
            return None;
        }
        Some(read_port(COM1))
    }
}

/// Write raw bytes (console service output path).
pub fn write_bytes(bytes: &[u8]) {
    for byte in bytes {
        write_byte(*byte);
    }
}

pub fn write_str(message: &str) {
    for byte in message.bytes() {
        write_byte(byte);
    }
}

/// Write a 64-bit value as a fixed-width hexadecimal number.
pub fn write_hex_u64(value: u64) {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    write_str("0x");

    for shift in (0..64).step_by(4).rev() {
        let digit = ((value >> shift) & 0x0f) as usize;
        write_byte(HEX[digit]);
    }
}

/// Write a 64-bit unsigned integer in decimal without allocation.
pub fn write_dec_u64(mut value: u64) {
    let mut buffer = [0u8; 20];
    let mut cursor = buffer.len();

    loop {
        cursor -= 1;
        buffer[cursor] = b'0' + (value % 10) as u8;
        value /= 10;

        if value == 0 {
            break;
        }
    }

    for byte in &buffer[cursor..] {
        write_byte(*byte);
    }
}

fn write_byte(byte: u8) {
    BYTES_WRITTEN.fetch_add(1, Ordering::Relaxed);
    unsafe {
        while read_port(LINE_STATUS) & 0x20 == 0 {
            spin_loop();
        }
        write_port(COM1, byte);
    }
}

unsafe fn write_port(port: u16, value: u8) {
    asm!(
        "out dx, al",
        in("dx") port,
        in("al") value,
        options(nomem, nostack, preserves_flags)
    );
}

unsafe fn read_port(port: u16) -> u8 {
    let value: u8;
    asm!(
        "in al, dx",
        in("dx") port,
        out("al") value,
        options(nomem, nostack, preserves_flags)
    );
    value
}
