// SPDX-License-Identifier: MIT OR Apache-2.0
//! One synchronous, ring-zero software INT. No active APIC window.

use super::super::{IdtEntry, IdtTable, IDT};
use super::{Frame, DF, IF};
use crate::arch::x86_64::{activation, debugcon, halt_forever, serial};
#[cfg(not(feature = "qemu-irq-timer-test"))]
use core::sync::atomic::{AtomicBool, Ordering};

#[cfg(feature = "qemu-irq-timer-test")]
const SLOT: u64 = super::TIMER;
#[cfg(feature = "qemu-irq-timer-test")]
static PROBE: super::accounting::OneShot = super::accounting::OneShot::new();

#[cfg(not(feature = "qemu-irq-timer-test"))]
const SLOT: u64 = super::SPURIOUS;
#[cfg(not(feature = "qemu-irq-timer-test"))]
static SEEN: AtomicBool = AtomicBool::new(false);

extern "C" {
    fn zyros_irq_entry();
    fn zyros_irq_invoke() -> u32;
    fn zyros_irq_resume();
}

// Only the selected slot may enter. There is no hardware EOI,
// logging, allocation, scheduling or lock acquisition. Never resume a
// malformed frame. The failure branch in assembly halts with IF clear.
extern "C" fn dispatch(frame: &Frame, call_rsp: u64, flags: u64) -> u32 {
    let base = core::ptr::from_ref(frame) as u64;
    // SAFETY: entry is a DPL0 gate on the bootstrap CPU.
    let (cs, ss) = unsafe {
        (
            activation::read_current_cs_selector(),
            activation::read_current_ss_selector(),
        )
    };
    let valid = flags & (IF | DF) == 0
        && call_rsp == base & !15
        && frame.accepts_probe(
            zyros_irq_resume as *const () as u64,
            cs as u64,
            ss as u64,
            base + size_of::<Frame>() as u64,
            SLOT,
        );
    #[cfg(feature = "qemu-irq-timer-test")]
    let accepted = valid && PROBE.record(frame.vector);
    #[cfg(not(feature = "qemu-irq-timer-test"))]
    let accepted = valid && !SEEN.swap(true, Ordering::Relaxed);
    u32::from(accepted)
}

fn probe() -> bool {
    #[cfg(feature = "qemu-irq-timer-test")]
    let unused = PROBE.counts() == (0, 0);
    #[cfg(not(feature = "qemu-irq-timer-test"))]
    let unused = !SEEN.load(Ordering::Relaxed);
    if activation::interrupts_enabled() || !unused {
        return false;
    }
    // SAFETY: the final IDT belongs exclusively to the BSP with IF clear.
    // The selected slot is unused and no other CPU or handler can access that slot.
    // The only caller runs before the final stack audit, after GDT/TSS setup.
    unsafe {
        let table = core::ptr::addr_of_mut!(IDT.entries).cast::<IdtEntry>();
        let idtr = activation::read_current_idtr();
        let cs = activation::read_current_cs_selector();
        if idtr.base() != table as u64
            || idtr.limit() as usize + 1 != size_of::<IdtTable>()
            || cs == 0
            || cs & 7 != 0
        {
            return false;
        }
        let slot = table.add(SLOT as usize);
        if slot.read_volatile() != IdtEntry::MISSING {
            return false;
        }
        let gate = IdtEntry::interrupt_gate(zyros_irq_entry as *const () as u64, cs, 0);
        slot.write_volatile(gate);
        let returned = slot.read_volatile() == gate && zyros_irq_invoke() == 1;
        let intact = slot.read_volatile() == gate;
        slot.write_volatile(IdtEntry::MISSING);
        #[cfg(feature = "qemu-irq-timer-test")]
        let complete = PROBE.counts() == (1, 1);
        #[cfg(not(feature = "qemu-irq-timer-test"))]
        let complete = SEEN.load(Ordering::Relaxed);
        slot.read_volatile() == IdtEntry::MISSING
            && returned
            && intact
            && complete
            && !activation::interrupts_enabled()
    }
}

pub(crate) fn run() {
    if !probe() {
        serial::write_str("[FAIL] Software IRQ entry or gate restoration failed.\r\n");
        debugcon::write_str("[DEBUG] ZYROS_IRQ_ENTRY_FAILED\r\n");
        halt_forever();
    }
    serial::write_str("[IRQ-PROBE] source=software vector=");
    serial::write_dec_u64(SLOT);
    serial::write_str(" frame_bytes=168 gprs=15 rsp_restored=1 flags_restored=1 df_clear_on_call=1 if=0 eoi=0 gate_restored=1 status=passed\r\n");
    #[cfg(feature = "qemu-irq-timer-test")]
    {
        let (ticks, eois) = PROBE.counts();
        serial::write_str("[IRQ-TIMER] source=software ticks=");
        serial::write_dec_u64(ticks.into());
        serial::write_str(" mock_eoi=");
        serial::write_dec_u64(eois.into());
        serial::write_str(" hardware_eoi=0 if=0 status=passed\r\n");
        debugcon::write_str("[DEBUG] ZYROS_IRQ_TIMER_PASSED\r\n");
    }
    #[cfg(not(feature = "qemu-irq-timer-test"))]
    debugcon::write_str("[DEBUG] ZYROS_IRQ_ENTRY_PASSED\r\n");
}

core::arch::global_asm!(
    r#"
    .section .text.irq_probe,"ax"
    .global zyros_irq_entry
    .type zyros_irq_entry,@function
zyros_irq_entry:
    cld
    push {vector}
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
    mov r12, rsp
    mov rdi, rsp
    and rsp, -16
    mov rsi, rsp
    pushfq
    pop rdx
    call {handler}
    cmp eax, 1
    jne .Lirq_halt
    mov rsp, r12
    pop r15
    pop r14
    pop r13
    pop r12
    pop r11
    pop r10
    pop r9
    pop r8
    pop rbp
    pop rdi
    pop rsi
    pop rdx
    pop rcx
    pop rbx
    pop rax
    add rsp, 8
    iretq
.Lirq_halt:
    cli
    hlt
    jmp .Lirq_halt
    .size zyros_irq_entry, .-zyros_irq_entry

    .global zyros_irq_invoke
    .type zyros_irq_invoke,@function
zyros_irq_invoke:
    push rbx
    push rbp
    push r12
    push r13
    push r14
    push r15
    // Align the interrupted stack and save the expected RSP and flags.
    sub rsp, 24
    mov [rsp], rsp
    std
    stc
    pushfq
    pop rax
    mov [rsp+8], rax
    mov rax, -1
    mov rbx, -2
    mov rcx, -3
    mov rdx, -4
    mov rsi, -5
    mov rdi, -6
    mov rbp, -7
    mov r8, -8
    mov r9, -9
    mov r10, -10
    mov r11, -11
    mov r12, -12
    mov r13, -13
    mov r14, -14
    mov r15, -15
    int {vector}
    .global zyros_irq_resume
zyros_irq_resume:
    pushfq
    cld
    cmp rax, -1
    jne .Lirq_halt
    pop rax
    cmp rsp, [rsp]
    jne .Lirq_halt
    cmp rax, [rsp+8]
    jne .Lirq_failed
    cmp rbx, -2
    jne .Lirq_failed
    cmp rcx, -3
    jne .Lirq_failed
    cmp rdx, -4
    jne .Lirq_failed
    cmp rsi, -5
    jne .Lirq_failed
    cmp rdi, -6
    jne .Lirq_failed
    cmp rbp, -7
    jne .Lirq_failed
    cmp r8, -8
    jne .Lirq_failed
    cmp r9, -9
    jne .Lirq_failed
    cmp r10, -10
    jne .Lirq_failed
    cmp r11, -11
    jne .Lirq_failed
    cmp r12, -12
    jne .Lirq_failed
    cmp r13, -13
    jne .Lirq_failed
    cmp r14, -14
    jne .Lirq_failed
    cmp r15, -15
    jne .Lirq_failed
    mov eax, 1
    jmp .Lirq_done
.Lirq_failed:
    xor eax, eax
.Lirq_done:
    add rsp, 24
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbp
    pop rbx
    ret
    .size zyros_irq_invoke, .-zyros_irq_invoke
    "#,
    vector = const SLOT,
    handler = sym dispatch,
);
