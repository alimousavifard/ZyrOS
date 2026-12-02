//! Minimal 16550-compatible COM1 serial output for QEMU's serial console.

use core::arch::asm;
use core::hint::spin_loop;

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
        write_port(COM1, 0x03);         // Divisor low: 38400 baud.
        write_port(INTERRUPT_ENABLE, 0x00);
        write_port(LINE_CONTROL, 0x03); // 8 data bits, no parity, one stop bit.
        write_port(FIFO_CONTROL, 0xC7);
        write_port(MODEM_CONTROL, 0x0B);
    }
}

pub fn write_str(message: &str) {
    for byte in message.bytes() {
        write_byte(byte);
    }
}

fn write_byte(byte: u8) {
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
