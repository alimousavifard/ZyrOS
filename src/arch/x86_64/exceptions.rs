//! Minimal x86-64 CPU exception reporting.
//!
//! This installs handlers for architectural exception vectors 0..=31 only.
//! External interrupts remain disabled; this is not a general IRQ subsystem.

use core::arch::asm;
use core::mem::size_of;

use super::serial;
use super::halt_forever;

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct IdtEntry {
    offset_low: u16,
    selector: u16,
    ist: u8,
    attributes: u8,
    offset_middle: u16,
    offset_high: u32,
    reserved: u32,
}

impl IdtEntry {
    const MISSING: Self = Self {
        offset_low: 0,
        selector: 0,
        ist: 0,
        attributes: 0,
        offset_middle: 0,
        offset_high: 0,
        reserved: 0,
    };

    const fn interrupt_gate(handler: u64, code_selector: u16) -> Self {
        Self {
            offset_low: handler as u16,
            selector: code_selector,
            ist: 0,
            attributes: 0x8e, // Present, DPL 0, 64-bit interrupt gate.
            offset_middle: (handler >> 16) as u16,
            offset_high: (handler >> 32) as u32,
            reserved: 0,
        }
    }
}

#[repr(C, packed)]
struct Idtr {
    limit: u16,
    base: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct ExceptionFrame {
    r15: u64,
    r14: u64,
    r13: u64,
    r12: u64,
    r11: u64,
    r10: u64,
    r9: u64,
    r8: u64,
    rbp: u64,
    rdi: u64,
    rsi: u64,
    rdx: u64,
    rcx: u64,
    rbx: u64,
    rax: u64,
    vector: u64,
    error_code: u64,
    rip: u64,
    cs: u64,
    rflags: u64,
}

#[repr(C, align(16))]
struct IdtTable {
    entries: [IdtEntry; 256],
}

static mut IDT: IdtTable = IdtTable {
    entries: [IdtEntry::MISSING; 256],
};

const _: () = assert!(size_of::<IdtEntry>() == 16);
const _: () = assert!(size_of::<IdtTable>() == 4096);
const _: () = assert!(size_of::<Idtr>() == 10);
const _: () = assert!(size_of::<ExceptionFrame>() == 160);

extern "C" {
    fn zyros_isr_0();
    fn zyros_isr_1();
    fn zyros_isr_2();
    fn zyros_isr_3();
    fn zyros_isr_4();
    fn zyros_isr_5();
    fn zyros_isr_6();
    fn zyros_isr_7();
    fn zyros_isr_8();
    fn zyros_isr_9();
    fn zyros_isr_10();
    fn zyros_isr_11();
    fn zyros_isr_12();
    fn zyros_isr_13();
    fn zyros_isr_14();
    fn zyros_isr_15();
    fn zyros_isr_16();
    fn zyros_isr_17();
    fn zyros_isr_18();
    fn zyros_isr_19();
    fn zyros_isr_20();
    fn zyros_isr_21();
    fn zyros_isr_22();
    fn zyros_isr_23();
    fn zyros_isr_24();
    fn zyros_isr_25();
    fn zyros_isr_26();
    fn zyros_isr_27();
    fn zyros_isr_28();
    fn zyros_isr_29();
    fn zyros_isr_30();
    fn zyros_isr_31();
}

/// Install the IDT gates for the 32 architectural CPU exception vectors.
///
/// The current code-segment selector is read from CS. This deliberately avoids
/// introducing a new GDT while the bootloader-provided descriptor tables remain
/// active. Maskable interrupts stay disabled in this milestone.
pub fn initialize() {
    unsafe {
        asm!("cli", options(nomem, nostack));

        let code_selector: u16;
        asm!(
            "mov {selector:x}, cs",
            selector = out(reg) code_selector,
            options(nomem, nostack, preserves_flags)
        );

        let handlers: [unsafe extern "C" fn(); 32] = [
            zyros_isr_0, zyros_isr_1, zyros_isr_2, zyros_isr_3,
            zyros_isr_4, zyros_isr_5, zyros_isr_6, zyros_isr_7,
            zyros_isr_8, zyros_isr_9, zyros_isr_10, zyros_isr_11,
            zyros_isr_12, zyros_isr_13, zyros_isr_14, zyros_isr_15,
            zyros_isr_16, zyros_isr_17, zyros_isr_18, zyros_isr_19,
            zyros_isr_20, zyros_isr_21, zyros_isr_22, zyros_isr_23,
            zyros_isr_24, zyros_isr_25, zyros_isr_26, zyros_isr_27,
            zyros_isr_28, zyros_isr_29, zyros_isr_30, zyros_isr_31,
        ];

        let idt_ptr = core::ptr::addr_of_mut!(IDT.entries).cast::<IdtEntry>();
        for (vector, handler) in handlers.iter().enumerate() {
            let entry = IdtEntry::interrupt_gate(*handler as usize as u64, code_selector);
            idt_ptr.add(vector).write_volatile(entry);
        }

        let idtr = Idtr {
            limit: (size_of::<IdtTable>() - 1) as u16,
            base: idt_ptr as u64,
        };

        asm!(
            "lidt [{descriptor}]",
            descriptor = in(reg) &idtr,
            options(readonly, nostack, preserves_flags)
        );
    }

    serial::write_str("[ OK ] CPU exception IDT installed (vectors 0-31)\r\n");
}

/// Common entry point called by the assembly stubs. It never returns.
#[no_mangle]
pub extern "C" fn zyros_exception_dispatch(frame_ptr: *const ExceptionFrame) -> ! {
    if frame_ptr.is_null() {
        serial::write_str("\r\n[EXCEPTION] Invalid exception-frame pointer\r\n");
        halt_forever();
    }

    // The assembly entry preserves all GPRs and passes a pointer to the frame.
    let frame = unsafe { core::ptr::read_unaligned(frame_ptr) };

    // Capture CR2 before doing serial I/O so a later fault cannot overwrite it.
    let page_fault_address = if frame.vector == 14 {
        let address: u64;
        unsafe {
            asm!(
                "mov {address}, cr2",
                address = out(reg) address,
                options(nomem, nostack, preserves_flags)
            );
        }
        Some(address)
    } else {
        None
    };

    serial::write_str("\r\n[EXCEPTION] vector=");
    serial::write_dec_u64(frame.vector);
    serial::write_str(" error=");
    serial::write_hex_u64(frame.error_code);
    serial::write_str(" rip=");
    serial::write_hex_u64(frame.rip);
    serial::write_str(" cs=");
    serial::write_hex_u64(frame.cs);
    serial::write_str(" rflags=");
    serial::write_hex_u64(frame.rflags);
    serial::write_str("\r\n");

    if let Some(fault_address) = page_fault_address {
        serial::write_str("[EXCEPTION] page_fault_address=");
        serial::write_hex_u64(fault_address);
        serial::write_str("\r\n");
    }

    serial::write_str("[ OK ] CPU exception handler captured exception\r\n");
    serial::write_str("[PANIC] ZyrOS halted after a CPU exception.\r\n");
    halt_forever();
}

core::arch::global_asm!(
    r#"
    .macro ISR_NOERR number
    .global zyros_isr_\number
    .type zyros_isr_\number, @function
zyros_isr_\number:
        push 0
        push \number
        jmp zyros_isr_common
    .endm

    .macro ISR_ERR number
    .global zyros_isr_\number
    .type zyros_isr_\number, @function
zyros_isr_\number:
        push \number
        jmp zyros_isr_common
    .endm

    ISR_NOERR 0
    ISR_NOERR 1
    ISR_NOERR 2
    ISR_NOERR 3
    ISR_NOERR 4
    ISR_NOERR 5
    ISR_NOERR 6
    ISR_NOERR 7
    ISR_ERR   8
    ISR_NOERR 9
    ISR_ERR   10
    ISR_ERR   11
    ISR_ERR   12
    ISR_ERR   13
    ISR_ERR   14
    ISR_NOERR 15
    ISR_NOERR 16
    ISR_ERR   17
    ISR_NOERR 18
    ISR_NOERR 19
    ISR_NOERR 20
    ISR_ERR   21
    ISR_NOERR 22
    ISR_NOERR 23
    ISR_NOERR 24
    ISR_NOERR 25
    ISR_NOERR 26
    ISR_NOERR 27
    ISR_NOERR 28
    ISR_ERR   29
    ISR_ERR   30
    ISR_NOERR 31

    .global zyros_isr_common
    .type zyros_isr_common, @function
zyros_isr_common:
        cld
        push rax
        push rbx
        push rcx
        push rdx
        push rsi
        push rdi
        push rbp
        push r8
        push r9
        push r10
        push r11
        push r12
        push r13
        push r14
        push r15

        mov rdi, rsp
        and rsp, -16
        call zyros_exception_dispatch

.Lzyros_exception_halt:
        cli
        hlt
        jmp .Lzyros_exception_halt
    "#
);
