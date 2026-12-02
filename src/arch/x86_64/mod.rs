pub mod exceptions;
pub mod serial;

use core::arch::asm;

/// Stop the bootstrap processor without enabling interrupts.
pub fn halt_forever() -> ! {
    loop {
        unsafe {
            asm!("cli", "hlt", options(nomem, nostack));
        }
    }
}
