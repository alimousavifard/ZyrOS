// SPDX-License-Identifier: MIT OR Apache-2.0
pub(crate) fn port_out8(port: u16, value: u8) {
    // SAFETY: CPL0 port I/O to the audited PCI/virtio ports
    // named by the caller; IF clear in every storage path.
    unsafe {
        core::arch::asm!("out dx, al", in("dx") port, in("al") value,
            options(nomem, nostack, preserves_flags));
    }
}

pub(crate) fn port_in8(port: u16) -> u8 {
    let value: u8;
    // SAFETY: as port_out8, read side.
    unsafe {
        core::arch::asm!("in al, dx", in("dx") port, out("al") value,
            options(nomem, nostack, preserves_flags));
    }
    value
}

pub(crate) fn port_out16(port: u16, value: u16) {
    // SAFETY: as port_out8.
    unsafe {
        core::arch::asm!("out dx, ax", in("dx") port, in("ax") value,
            options(nomem, nostack, preserves_flags));
    }
}

pub(crate) fn port_in16(port: u16) -> u16 {
    let value: u16;
    // SAFETY: as port_out8, read side.
    unsafe {
        core::arch::asm!("in ax, dx", in("dx") port, out("ax") value,
            options(nomem, nostack, preserves_flags));
    }
    value
}

pub(crate) fn port_out32(port: u16, value: u32) {
    // SAFETY: as port_out8.
    unsafe {
        core::arch::asm!("out dx, eax", in("dx") port, in("eax") value,
            options(nomem, nostack, preserves_flags));
    }
}

pub(crate) fn port_in32(port: u16) -> u32 {
    let value: u32;
    // SAFETY: as port_out8, read side.
    unsafe {
        core::arch::asm!("in eax, dx", in("dx") port, out("eax") value,
            options(nomem, nostack, preserves_flags));
    }
    value
}
