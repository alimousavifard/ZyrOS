// SPDX-License-Identifier: MIT OR Apache-2.0
//! Minimal x86-64 CPU exception reporting.
//!
//! This installs handlers for architectural exception vectors 0..=31 only.
//! External interrupts remain disabled; this is not a general IRQ subsystem.

use core::arch::asm;
use core::mem::size_of;

use super::halt_forever;
use super::paging_build::DetachedPageTable;
use super::serial;
use crate::memory::VirtualAddress;

#[repr(C, packed)]
#[derive(Clone, Copy)]
#[cfg_attr(
    any(
        feature = "qemu-irq-entry-test",
        feature = "qemu-lapic-delivery-prep-test",
        feature = "qemu-lapic-delivery-test",
        feature = "qemu-lapic-periodic-test",
        feature = "qemu-kernel-sched-test",
        feature = "qemu-kernel-sched-policy-test",
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ),
    derive(PartialEq, Eq)
)]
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

    const fn interrupt_gate(handler: u64, code_selector: u16, ist: u8) -> Self {
        Self {
            offset_low: handler as u16,
            selector: code_selector,
            ist,
            attributes: 0x8e, // Present, DPL 0, 64-bit interrupt gate.
            offset_middle: (handler >> 16) as u16,
            offset_high: (handler >> 32) as u32,
            reserved: 0,
        }
    }

    /// UM-01 (ADR-080): present DPL3 interrupt gate for the exit
    /// mechanism proof. IST=0: entry lands on TSS rsp0.
    #[cfg(any(
        feature = "qemu-user-mode-test",
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    const fn user_interrupt_gate(handler: u64, code_selector: u16) -> Self {
        Self {
            offset_low: handler as u16,
            selector: code_selector,
            ist: 0,
            attributes: 0xee, // Present, DPL 3, 64-bit interrupt gate.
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

/// Install an IST0-only bootstrap IDT before the kernel replaces the GDT.
/// This keeps ordinary exception reporting available throughout the descriptor
/// handoff, without referencing an IST before the kernel TSS is loaded.
pub fn initialize_bootstrap() {
    install_idt(false);
    serial::write_str(
        "[ OK ] Bootstrap CPU exception IDT installed for descriptor-table handoff\r\n",
    );
}

/// Install the final IDT for the 32 architectural CPU exception vectors.
/// Double Fault uses the kernel-owned IST1 stack. Maskable interrupts remain
/// disabled; this is not a general IRQ subsystem.
pub fn initialize() {
    install_idt(true);
    serial::write_str("[ OK ] CPU exception IDT installed (vectors 0-31)\r\n");
    serial::write_str("[ OK ] Double Fault exception gate configured with IST1\r\n");
}

fn install_idt(enable_ist: bool) {
    unsafe {
        asm!("cli", options(nomem, nostack));

        let code_selector: u16;
        asm!(
            "mov {selector:x}, cs",
            selector = out(reg) code_selector,
            options(nomem, nostack, preserves_flags)
        );

        let handlers: [unsafe extern "C" fn(); 32] = [
            zyros_isr_0,
            zyros_isr_1,
            zyros_isr_2,
            zyros_isr_3,
            zyros_isr_4,
            zyros_isr_5,
            zyros_isr_6,
            zyros_isr_7,
            zyros_isr_8,
            zyros_isr_9,
            zyros_isr_10,
            zyros_isr_11,
            zyros_isr_12,
            zyros_isr_13,
            zyros_isr_14,
            zyros_isr_15,
            zyros_isr_16,
            zyros_isr_17,
            zyros_isr_18,
            zyros_isr_19,
            zyros_isr_20,
            zyros_isr_21,
            zyros_isr_22,
            zyros_isr_23,
            zyros_isr_24,
            zyros_isr_25,
            zyros_isr_26,
            zyros_isr_27,
            zyros_isr_28,
            zyros_isr_29,
            zyros_isr_30,
            zyros_isr_31,
        ];

        let idt_ptr = core::ptr::addr_of_mut!(IDT.entries).cast::<IdtEntry>();
        for (vector, handler) in handlers.iter().enumerate() {
            let ist = if enable_ist
                && (vector == 8 || (cfg!(feature = "qemu-ist-test") && vector == 3))
            {
                1
            } else {
                0
            };
            let entry = IdtEntry::interrupt_gate(*handler as usize as u64, code_selector, ist);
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
}

/// Errors returned while checking that the live exception path survives a
/// future detached-root transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExceptionPathAuditError {
    IdtBaseMismatch,
    IdtLimitMismatch,
    IdtPageMissing,
    IdtPageUnsafe,
    MissingGate(u8),
    InvalidGate(u8),
    SelectorMismatch(u8),
    IstNotSupported(u8),
    TssNotInstalled,
    TssIstPointerMismatch,
    IstStackNotMapped,
    IstStackUnsafe,
    HandlerNotCanonical(u8),
    HandlerOutsideKernelText(u8),
    HandlerNotMapped(u8),
    HandlerNotExecutable(u8),
    HandlerWritable(u8),
    HandlerUserAccessible(u8),
}

impl ExceptionPathAuditError {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::IdtBaseMismatch => "current IDTR does not point at the ZyrOS exception IDT",
            Self::IdtLimitMismatch => {
                "current IDTR limit does not cover the complete 256-entry IDT"
            }
            Self::IdtPageMissing => "candidate root does not map the complete exception IDT",
            Self::IdtPageUnsafe => "candidate exception IDT mapping is not supervisor RW/NX",
            Self::MissingGate(_) => "one of the architectural exception gates is not present",
            Self::InvalidGate(_) => {
                "an architectural exception gate has invalid type, DPL, or reserved bits"
            }
            Self::SelectorMismatch(_) => {
                "an exception gate does not use the current kernel code selector"
            }
            Self::IstNotSupported(_) => {
                "an exception gate IST index does not match the kernel-owned TSS policy"
            }
            Self::TssNotInstalled => "the kernel-owned GDT/TSS contract is not active",
            Self::TssIstPointerMismatch => {
                "the live TSS IST1 pointer does not match the dedicated Double Fault stack"
            }
            Self::IstStackNotMapped => {
                "the complete Double Fault IST1 stack is not mapped in the candidate root"
            }
            Self::IstStackUnsafe => {
                "the Double Fault IST1 stack is not supervisor RW/NX in the candidate root"
            }
            Self::HandlerNotCanonical(_) => "an exception handler target is not canonical",
            Self::HandlerOutsideKernelText(_) => {
                "an exception handler target is outside the linker-defined kernel text segment"
            }
            Self::HandlerNotMapped(_) => {
                "an exception handler target is not mapped in the candidate root"
            }
            Self::HandlerNotExecutable(_) => {
                "an exception handler target is not executable in the candidate root"
            }
            Self::HandlerWritable(_) => {
                "an exception handler target is writable in the candidate root"
            }
            Self::HandlerUserAccessible(_) => {
                "an exception handler target is user-accessible in the candidate root"
            }
        }
    }
}

/// Successful audit of the 32 installed architectural exception gates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExceptionPathAuditReport {
    gate_count: u64,
    distinct_handler_pages: u64,
    ist_gate_count: u64,
}

impl ExceptionPathAuditReport {
    pub const fn gate_count(self) -> u64 {
        self.gate_count
    }
    pub const fn distinct_handler_pages(self) -> u64 {
        self.distinct_handler_pages
    }
    pub const fn ist_gate_count(self) -> u64 {
        self.ist_gate_count
    }
}

/// Verify that every installed exception gate, handler, and the dedicated
/// Double Fault IST1 stack survive in the detached candidate. Vector 8 always
/// uses IST1; the qemu-ist-test build also routes vector 3 through IST1 to
/// exercise the stack-switch path without deliberately causing a Double Fault.
///
/// This routine reads the live IDT/TSS and the detached candidate only. It never
/// executes LIDT, changes CR3, or mutates either page-table hierarchy.
pub fn audit_candidate_exception_path(
    candidate: &mut DetachedPageTable<'_, '_, '_>,
    idt_base: u64,
    idt_limit: u16,
    code_selector: u16,
    kernel_text_start: u64,
    kernel_text_end: u64,
) -> Result<ExceptionPathAuditReport, ExceptionPathAuditError> {
    // SAFETY: IDT is initialized once by `initialize()` before this audit,
    // maskable interrupts remain disabled, and the current single-CPU boot
    // path has no concurrent writer. `addr_of!` creates a raw pointer without
    // creating a reference to the mutable static.
    let entries = unsafe { core::ptr::addr_of!(IDT.entries).cast::<IdtEntry>() };
    let expected_base = entries as u64;
    if idt_base != expected_base {
        return Err(ExceptionPathAuditError::IdtBaseMismatch);
    }
    if idt_limit as usize + 1 != size_of::<IdtTable>() {
        return Err(ExceptionPathAuditError::IdtLimitMismatch);
    }

    let first = candidate
        .translate(VirtualAddress::new(idt_base))
        .map_err(|_| ExceptionPathAuditError::IdtPageMissing)?
        .ok_or(ExceptionPathAuditError::IdtPageMissing)?;
    let last_address = idt_base
        .checked_add(idt_limit as u64)
        .ok_or(ExceptionPathAuditError::IdtPageMissing)?;
    let last = candidate
        .translate(VirtualAddress::new(last_address))
        .map_err(|_| ExceptionPathAuditError::IdtPageMissing)?
        .ok_or(ExceptionPathAuditError::IdtPageMissing)?;
    if !first.is_writable()
        || first.is_executable()
        || first.is_user_accessible()
        || !last.is_writable()
        || last.is_executable()
        || last.is_user_accessible()
    {
        return Err(ExceptionPathAuditError::IdtPageUnsafe);
    }

    if !super::descriptor_tables::active_contract_valid() {
        return Err(ExceptionPathAuditError::TssNotInstalled);
    }
    let (ist_stack_start, ist_stack_end) = super::descriptor_tables::double_fault_ist_stack_range();
    if ist_stack_end <= ist_stack_start
        || ist_stack_end - ist_stack_start != 16 * 1024
        || ist_stack_start & 0xf != 0
        || super::descriptor_tables::double_fault_ist1_top() != ist_stack_end
        || ist_stack_end & 0xf != 0
    {
        return Err(ExceptionPathAuditError::TssIstPointerMismatch);
    }
    let mut ist_page = ist_stack_start & !0xfff;
    let ist_last_page = (ist_stack_end - 1) & !0xfff;
    loop {
        let translation = candidate
            .translate(VirtualAddress::new(ist_page))
            .map_err(|_| ExceptionPathAuditError::IstStackNotMapped)?
            .ok_or(ExceptionPathAuditError::IstStackNotMapped)?;
        if !translation.is_writable()
            || translation.is_executable()
            || translation.is_user_accessible()
        {
            return Err(ExceptionPathAuditError::IstStackUnsafe);
        }
        if ist_page == ist_last_page {
            break;
        }
        ist_page = ist_page
            .checked_add(0x1000)
            .ok_or(ExceptionPathAuditError::IstStackNotMapped)?;
    }

    let mut handler_pages = [0u64; 32];
    let mut distinct_handler_pages = 0usize;
    let mut ist_gate_count = 0u64;

    for vector in 0..32usize {
        // SAFETY: IDT is a fixed 256-entry static object installed by
        // initialize(); the current IDTR base/limit were checked above.
        let entry = unsafe { core::ptr::read_volatile(entries.add(vector)) };
        let attributes = entry.attributes;
        if attributes & 0x80 == 0 {
            return Err(ExceptionPathAuditError::MissingGate(vector as u8));
        }
        if attributes & 0x0f != 0x0e
            || (attributes >> 5) & 0x03 != 0
            || entry.ist & 0xf8 != 0
            || entry.reserved != 0
        {
            return Err(ExceptionPathAuditError::InvalidGate(vector as u8));
        }
        if entry.selector != code_selector || code_selector & 0x07 != 0 {
            return Err(ExceptionPathAuditError::SelectorMismatch(vector as u8));
        }
        let expected_ist = if vector == 8 || (cfg!(feature = "qemu-ist-test") && vector == 3) {
            1
        } else {
            0
        };
        if entry.ist & 0x07 != expected_ist {
            return Err(ExceptionPathAuditError::IstNotSupported(vector as u8));
        }
        if expected_ist != 0 {
            ist_gate_count += 1;
        }

        let handler = (entry.offset_low as u64)
            | ((entry.offset_middle as u64) << 16)
            | ((entry.offset_high as u64) << 32);
        let linear_bits = if candidate.levels() == 5 { 57 } else { 48 };
        if !is_canonical(handler, linear_bits) {
            return Err(ExceptionPathAuditError::HandlerNotCanonical(vector as u8));
        }
        if kernel_text_end <= kernel_text_start
            || handler < kernel_text_start
            || handler >= kernel_text_end
        {
            return Err(ExceptionPathAuditError::HandlerOutsideKernelText(
                vector as u8,
            ));
        }

        let translation = candidate
            .translate(VirtualAddress::new(handler))
            .map_err(|_| ExceptionPathAuditError::HandlerNotMapped(vector as u8))?
            .ok_or(ExceptionPathAuditError::HandlerNotMapped(vector as u8))?;
        if !translation.is_executable() {
            return Err(ExceptionPathAuditError::HandlerNotExecutable(vector as u8));
        }
        if translation.is_writable() {
            return Err(ExceptionPathAuditError::HandlerWritable(vector as u8));
        }
        if translation.is_user_accessible() {
            return Err(ExceptionPathAuditError::HandlerUserAccessible(vector as u8));
        }

        let page = handler & !0xfff;
        if !handler_pages[..distinct_handler_pages].contains(&page) {
            handler_pages[distinct_handler_pages] = page;
            distinct_handler_pages += 1;
        }
    }

    Ok(ExceptionPathAuditReport {
        gate_count: 32,
        distinct_handler_pages: distinct_handler_pages as u64,
        ist_gate_count,
    })
}

fn is_canonical(address: u64, linear_address_bits: u8) -> bool {
    if !(48..=57).contains(&linear_address_bits) {
        return false;
    }
    let lower_mask = (1u64 << linear_address_bits) - 1;
    let upper_mask = !lower_mask;
    let sign_bit = 1u64 << (linear_address_bits - 1);
    let expected_upper = if address & sign_bit == 0 {
        0
    } else {
        upper_mask
    };
    address & upper_mask == expected_upper
}

/// Common entry point called by the assembly stubs.
///
/// Ordinary exceptions never return. The dedicated CR3 rollback QEMU profile
/// has one narrowly authorized exception-return path: a verified #UD probe
/// after the candidate root was loaded and the old root was restored.
#[no_mangle]
pub extern "C" fn zyros_exception_dispatch(frame_ptr: *const ExceptionFrame) -> u64 {
    // Roll back before dereferencing the exception frame or doing diagnostics.
    // The candidate was audited to preserve this stack and dispatcher, but
    // restoring the old root first minimizes work under the candidate root.
    let rollback_outcome = unsafe { super::activation::rollback_on_exception() };
    if let Some(outcome) = rollback_outcome {
        serial::write_str("\r\n[TRANSITION-ROLLBACK] status=");
        if outcome.restored() {
            serial::write_str("restored");
        } else {
            serial::write_str("FAILED");
        }
        serial::write_str(" candidate_active=");
        serial::write_dec_u64(outcome.candidate_was_active() as u64);
        serial::write_str(" expected_cr3=");
        serial::write_hex_u64(outcome.expected_cr3());
        serial::write_str(" active_before=");
        serial::write_hex_u64(outcome.active_before_rollback_cr3());
        serial::write_str(" observed_cr3=");
        serial::write_hex_u64(outcome.observed_cr3());
        serial::write_str("\r\n");
        if !outcome.restored() {
            serial::write_str(
                "[PANIC] CR3 rollback verification failed; stopping before further diagnostics.\r\n",
            );
            halt_forever();
        }
    }

    if frame_ptr.is_null() {
        serial::write_str("\r\n[EXCEPTION] Invalid exception-frame pointer\r\n");
        halt_forever();
    }

    // The assembly entry preserves all GPRs and passes a pointer to the frame.
    let frame = unsafe { core::ptr::read_unaligned(frame_ptr) };

    // UM-01 user-mode profile: the DPL3 exit gate and the phase-B
    // isolation-probe #PF are authorized exactly once by the profile
    // handler, which switches back to the boot context and never
    // returns here. Any mismatch returns and falls through to the
    // non-returning diagnostic halt. Kernel CPL0 faults never enter
    // this branch (cs RPL check), so they cannot be misclassed.
    #[cfg(feature = "qemu-user-mode-test")]
    if frame.vector == crate::usermode::EXIT_VECTOR || (frame.vector == 14 && frame.cs & 0x3 == 0x3)
    {
        // CPL3-to-CPL0 entry additionally pushed user rsp/ss above
        // the 160-byte frame.
        let user_rsp =
            unsafe { core::ptr::read_unaligned((frame_ptr as *const u8).add(160) as *const u64) };
        let user_ss =
            unsafe { core::ptr::read_unaligned((frame_ptr as *const u8).add(168) as *const u64) };
        let cr2 = if frame.vector == 14 {
            let address: u64;
            unsafe {
                asm!(
                    "mov {address}, cr2",
                    address = out(reg) address,
                    options(nomem, nostack, preserves_flags)
                );
            }
            address
        } else {
            0
        };
        crate::boot::orchestrator::user_mode::dispatch_user_event(crate::usermode::FrameEvidence {
            vector: frame.vector,
            error_code: frame.error_code,
            rip: frame.rip,
            cs: frame.cs,
            ss: user_ss,
            user_rsp,
            rflags: frame.rflags,
            rax: frame.rax,
            rdi: frame.rdi,
            cr2,
            observed_cr3: super::activation::observed_cr3(),
            frame_ptr: frame_ptr as u64,
        });
    }

    // UM-02a user-process profile: the DPL3 syscall gate and CPL3
    // #PFs forward the full GPR set plus transition fields to the
    // profile handler, which authorizes conjunctively against the
    // running PCB, saves the resume frame, transitions state and
    // switches back to the dispatcher (never returning here). An
    // unauthorized user event is a classed retained halt inside
    // the handler. Kernel CPL0 faults never enter this branch.
    #[cfg(any(
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    if frame.vector == crate::process::TIMER_VECTOR
        || frame.vector == crate::process::SPURIOUS_VECTOR
    {
        return userpreempt::handle(&frame, frame_ptr as u64);
    }

    #[cfg(any(
        feature = "qemu-user-process-test",
        feature = "qemu-user-preempt-test",
        not(any(
            feature = "qemu-buddy-page-table-test",
            feature = "qemu-irq-entry-test",
            feature = "qemu-pm-clock-test"
        ))
    ))]
    if frame.vector == crate::process::SYSCALL_VECTOR
        || (frame.vector == 14 && frame.cs & 0x3 == 0x3)
    {
        // CPL3-to-CPL0 entry additionally pushed user rsp/ss above
        // the 160-byte frame.
        let user_rsp =
            unsafe { core::ptr::read_unaligned((frame_ptr as *const u8).add(160) as *const u64) };
        let user_ss =
            unsafe { core::ptr::read_unaligned((frame_ptr as *const u8).add(168) as *const u64) };
        let cr2 = if frame.vector == 14 {
            let address: u64;
            unsafe {
                asm!(
                    "mov {address}, cr2",
                    address = out(reg) address,
                    options(nomem, nostack, preserves_flags)
                );
            }
            address
        } else {
            0
        };
        crate::execution::dispatch_user_event(crate::process::UserEvent {
            vector: frame.vector,
            error_code: frame.error_code,
            frame: crate::process::UserFrame {
                rax: frame.rax,
                rbx: frame.rbx,
                rcx: frame.rcx,
                rdx: frame.rdx,
                rsi: frame.rsi,
                rdi: frame.rdi,
                rbp: frame.rbp,
                r8: frame.r8,
                r9: frame.r9,
                r10: frame.r10,
                r11: frame.r11,
                r12: frame.r12,
                r13: frame.r13,
                r14: frame.r14,
                r15: frame.r15,
                rip: frame.rip,
                rsp: user_rsp,
                rflags: frame.rflags,
            },
            cs: frame.cs,
            ss: user_ss,
            cr2,
            observed_cr3: super::activation::observed_cr3(),
            frame_ptr: frame_ptr as u64,
        });
    }

    // CR3-02 scheduler-under-candidate profile: exactly one
    // authorized guard #PF kills the sacrificial victim worker and
    // switches to boot; it never resumes the faulting context. Any
    // field or engine-state mismatch falls through to the
    // non-returning diagnostic halt (retained, no kill, no EOI).
    #[cfg(feature = "qemu-cr3-scheduler-test")]
    if frame.vector == 14 {
        let fault_address: u64;
        unsafe {
            asm!(
                "mov {address}, cr2",
                address = out(reg) fault_address,
                options(nomem, nostack, preserves_flags)
            );
        }
        crate::schedpol::guard_kill(
            frame.vector,
            frame.error_code,
            frame.rip,
            frame.cs,
            frame.rdi,
            fault_address,
            frame_ptr as u64,
        );
    }

    // CR3-01 sustained profile: exactly one authorized guard #PF resumes
    // while the candidate root is still active. No transition rollback is
    // armed in this profile, so `rollback_outcome` is None here; any
    // field mismatch falls through to the non-returning diagnostic halt.
    #[cfg(feature = "qemu-cr3-sustained-test")]
    if frame.vector == 14 {
        let fault_address: u64;
        unsafe {
            asm!(
                "mov {address}, cr2",
                address = out(reg) fault_address,
                options(nomem, nostack, preserves_flags)
            );
        }
        if let Some(resume_rip) = super::activation::authorize_sustained_guard_fault(
            frame.vector,
            frame.error_code,
            frame.rip,
            fault_address,
            frame.cs,
        ) {
            let frame_mut = frame_ptr as *mut ExceptionFrame;
            unsafe {
                core::ptr::addr_of_mut!((*frame_mut).rip).write_unaligned(resume_rip);
            }
            serial::write_str("[CR3S-FAULT] vector=14 error=0 cr2=");
            serial::write_hex_u64(fault_address);
            serial::write_str(" candidate_active=1 authorized=1 status=resume\r\n");
            return 1;
        }
    }

    if frame.vector == 6 {
        if let Some(outcome) = rollback_outcome {
            // Only resume the exact test UD2 after a verified candidate->old
            // root rollback. Check the privilege level, error code and opcode
            // before consuming the one-shot authorization.
            if outcome.restored()
                && outcome.candidate_was_active()
                && frame.cs & 0x3 == 0
                && frame.error_code == 0
                && super::activation::is_cr3_rollback_probe_rip(frame.rip)
            {
                let opcode = unsafe { core::ptr::read_unaligned(frame.rip as *const u16) };
                if opcode == 0x0b0f {
                    if let Some(resume_rip) = frame.rip.checked_add(2) {
                        if super::activation::authorize_cr3_rollback_probe_resume(
                            outcome, frame.rip,
                        ) {
                            let frame_mut = frame_ptr as *mut ExceptionFrame;
                            unsafe {
                                core::ptr::addr_of_mut!((*frame_mut).rip)
                                    .write_unaligned(resume_rip);
                            }
                            serial::write_str(
                                "[TRANSITION-ROLLBACK-IRETQ] opcode=ud2 rip_advanced=2 rollback_verified=1 status=resume\r\n",
                            );
                            return 1;
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "qemu-ist-test")]
    if frame.vector == 3 {
        let (stack_start, stack_end) = super::descriptor_tables::double_fault_ist_stack_range();
        let frame_start = frame_ptr as u64;
        let frame_end = frame_start.checked_add(size_of::<ExceptionFrame>() as u64);
        if frame_start >= stack_start && frame_end.map(|end| end <= stack_end).unwrap_or(false) {
            serial::write_str("[IST-TEST] vector=3 frame_on_ist1=1\r\n");
            serial::write_str("[ OK ] Dedicated IST1 stack switch verified\r\n");
        } else {
            serial::write_str("[IST-TEST] vector=3 frame_on_ist1=0\r\n");
            serial::write_str("[FAIL] Dedicated IST1 stack switch was not observed\r\n");
        }
        halt_forever();
    }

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
    .section .text.zyros_cr3_rollback_probe,"ax"
    .global zyros_cr3_rollback_ud2_probe
    .type zyros_cr3_rollback_ud2_probe, @function
zyros_cr3_rollback_ud2_probe:
        ud2
        ret
    .size zyros_cr3_rollback_ud2_probe, .-zyros_cr3_rollback_ud2_probe
    .previous
    "#
);

#[cfg(any(
    feature = "qemu-cr3-sustained-test",
    feature = "qemu-cr3-scheduler-test"
))]
core::arch::global_asm!(
    r#"
    .section .text.zyros_cr3_sustained_probe,"ax"
    .global zyros_cr3_sustained_guard_probe
    .type zyros_cr3_sustained_guard_probe, @function
zyros_cr3_sustained_guard_probe:
        mov rax, qword ptr [rdi]
        ret
    .size zyros_cr3_sustained_guard_probe, .-zyros_cr3_sustained_guard_probe
    .previous
    "#
);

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

        // Preserve the exact exception-frame stack pointer in a callee-saved
        // register. The dispatcher may return only for the test-only verified
        // CR3 rollback path; all ordinary exceptions remain non-returning.
        mov r12, rsp
        mov rdi, rsp
        and rsp, -16
        call zyros_exception_dispatch
        test eax, eax
        jnz .Lzyros_exception_resume

.Lzyros_exception_halt:
        cli
        hlt
        jmp .Lzyros_exception_halt

.Lzyros_exception_resume:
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
        add rsp, 16
        iretq
    "#
);

// UM-01 (ADR-080): borrow IDT slot 0x80 as a DPL3 interrupt gate
// inside the isolated profile window. Vacant-check, write, readback,
// restore-to-vacant, retain-on-error, mirroring the 0x40/0xff gate
// pattern. IF stays clear throughout.
#[cfg(any(
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
pub(crate) fn user_exit_gate_vacant() -> bool {
    unsafe {
        let table = core::ptr::addr_of!(IDT.entries).cast::<IdtEntry>();
        table.add(0x80).read_volatile() == IdtEntry::MISSING
    }
}

#[cfg(any(
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
pub(crate) fn install_user_exit_gate() -> bool {
    use super::activation;
    extern "C" {
        fn zyros_umode_exit_entry();
    }
    if activation::interrupts_enabled() {
        return false;
    }
    unsafe {
        let table = core::ptr::addr_of_mut!(IDT.entries).cast::<IdtEntry>();
        let idtr = activation::read_current_idtr();
        let cs = activation::read_current_cs_selector();
        if idtr.base() != table as u64
            || idtr.limit() as usize + 1 != size_of::<IdtTable>()
            || cs == 0
            || cs & 7 != 0
            || table.add(0x80).read_volatile() != IdtEntry::MISSING
        {
            return false;
        }
        let gate = IdtEntry::user_interrupt_gate(zyros_umode_exit_entry as *const () as u64, cs);
        table.add(0x80).write_volatile(gate);
        table.add(0x80).read_volatile() == gate && !activation::interrupts_enabled()
    }
}

#[cfg(any(
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
pub(crate) fn remove_user_exit_gate() -> bool {
    unsafe {
        let table = core::ptr::addr_of_mut!(IDT.entries).cast::<IdtEntry>();
        table.add(0x80).write_volatile(IdtEntry::MISSING);
        table.add(0x80).read_volatile() == IdtEntry::MISSING
    }
}

#[cfg(any(
    feature = "qemu-user-mode-test",
    feature = "qemu-user-process-test",
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
core::arch::global_asm!(
    r#"
    .section .text.zyros_umode_exit,"ax"
    .global zyros_umode_exit_entry
    .type zyros_umode_exit_entry, @function
zyros_umode_exit_entry:
        push 0
        push 128
        jmp zyros_isr_common
    .size zyros_umode_exit_entry, .-zyros_umode_exit_entry
    .previous
    "#
);

// Keep IDT storage private. This separate test path borrows only slot 255.
#[cfg(feature = "qemu-irq-entry-test")]
pub(crate) mod irq;

// WP06-12. Install, verify and remove the timer (0x40) and spurious
// (0xff) gates inside the APIC transaction lifetime, with IF clear
// throughout. No delivery is enabled: LVTT stays masked and the
// stubs only halt if ever entered, which would itself be the
// retained failure. Both slots are restored to vacant on every
// path, including a readback mismatch.
#[cfg(feature = "qemu-lapic-delivery-prep-test")]
pub(crate) fn probe_delivery_gates() -> bool {
    use super::activation;

    extern "C" {
        fn zyros_delivery_prep_timer_entry();
        fn zyros_delivery_prep_spurious_entry();
    }
    if activation::interrupts_enabled() {
        return false;
    }
    // SAFETY: the final IDT belongs exclusively to the BSP with IF
    // clear, no other CPU is online, and both slots must be vacant
    // before either is borrowed. The slots are restored below on
    // every path out of this block.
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
        let timer = table.add(0x40);
        let spurious = table.add(0xff);
        if timer.read_volatile() != IdtEntry::MISSING
            || spurious.read_volatile() != IdtEntry::MISSING
        {
            return false;
        }
        let timer_gate =
            IdtEntry::interrupt_gate(zyros_delivery_prep_timer_entry as *const () as u64, cs, 0);
        let spurious_gate = IdtEntry::interrupt_gate(
            zyros_delivery_prep_spurious_entry as *const () as u64,
            cs,
            0,
        );
        timer.write_volatile(timer_gate);
        spurious.write_volatile(spurious_gate);
        let installed =
            timer.read_volatile() == timer_gate && spurious.read_volatile() == spurious_gate;
        spurious.write_volatile(IdtEntry::MISSING);
        timer.write_volatile(IdtEntry::MISSING);
        installed
            && timer.read_volatile() == IdtEntry::MISSING
            && spurious.read_volatile() == IdtEntry::MISSING
            && !activation::interrupts_enabled()
    }
}

#[cfg(feature = "qemu-lapic-delivery-prep-test")]
core::arch::global_asm!(
    r#"
    .section .text.delivery_prep,"ax"
    .global zyros_delivery_prep_timer_entry
    .type zyros_delivery_prep_timer_entry,@function
zyros_delivery_prep_timer_entry:
    cli
    hlt
    jmp zyros_delivery_prep_timer_entry
    .size zyros_delivery_prep_timer_entry, .-zyros_delivery_prep_timer_entry
    .global zyros_delivery_prep_spurious_entry
    .type zyros_delivery_prep_spurious_entry,@function
zyros_delivery_prep_spurious_entry:
    cli
    hlt
    jmp zyros_delivery_prep_spurious_entry
    .size zyros_delivery_prep_spurious_entry, .-zyros_delivery_prep_spurious_entry
    "#
);

// WP06-13. Live delivery gates and handler. The timer handler may
// only claim ownership exactly once, tick exactly once, read ISR
// bank 2 as in-service evidence and write exactly one EOI through
// the published cell; it never logs, allocates, locks or
// re-enables IF. The spurious handler counts and never
// acknowledges (ADR-034). A duplicate or out-of-window timer entry
// halts with IF clear and no EOI: retained failure, never acked.
// The EOI cell is zero outside the installed window, so a stray
// entry cannot touch the device.
#[cfg(feature = "qemu-lapic-delivery-test")]
pub(crate) mod delivery {
    use super::{IdtEntry, IdtTable, IDT};
    use crate::arch::x86_64::activation;
    use core::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};

    // Ownership states mirror the host model in delivery_prep.rs.
    const IDLE: u8 = 0;
    const ARMED: u8 = 1;
    const IN_SERVICE: u8 = 2;
    const ACKED: u8 = 3;
    const CLOSED: u8 = 4;
    const RETAINED: u8 = 5;

    static STATE: AtomicU8 = AtomicU8::new(IDLE);
    static TICKS: AtomicU32 = AtomicU32::new(0);
    static EOIS: AtomicU32 = AtomicU32::new(0);
    static SPURIOUS: AtomicU32 = AtomicU32::new(0);
    static ISR_EVIDENCE: AtomicU32 = AtomicU32::new(0);
    static BASE: AtomicU64 = AtomicU64::new(0);

    extern "C" {
        fn zyros_delivery_timer_entry();
        fn zyros_delivery_spurious_entry();
    }

    // Returns 1 to resume, 0 to halt with IF clear.
    extern "C" fn dispatch(vector: u64) -> u32 {
        if vector == 0xff {
            SPURIOUS.fetch_add(1, Ordering::SeqCst);
            return 1;
        }
        if vector != 0x40
            || STATE
                .compare_exchange(ARMED, IN_SERVICE, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            || TICKS
                .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return 0;
        }
        let base = BASE.load(Ordering::SeqCst);
        if base == 0 {
            return 0;
        }
        // SAFETY: base is the audited UC APIC window published by
        // install while the mapping owner holds every frame; the
        // offsets are the aligned ISR bank 2 and EOI registers.
        unsafe {
            let isr = core::ptr::read_volatile(core::ptr::without_provenance::<u32>(
                (base + 0x120) as usize,
            ));
            if isr & (1 << (0x40 % 32)) != 0 {
                ISR_EVIDENCE.store(1, Ordering::SeqCst);
            }
            if EOIS
                .compare_exchange(0, 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return 0;
            }
            core::ptr::write_volatile(
                core::ptr::without_provenance_mut::<u32>((base + 0xb0) as usize),
                0,
            );
        }
        let _ = STATE.compare_exchange(IN_SERVICE, ACKED, Ordering::SeqCst, Ordering::SeqCst);
        1
    }

    fn slots() -> Option<(*mut IdtEntry, *mut IdtEntry, u16)> {
        // SAFETY: the final IDT belongs exclusively to the BSP with
        // IF clear and no other CPU is online.
        unsafe {
            let table = core::ptr::addr_of_mut!(IDT.entries).cast::<IdtEntry>();
            let idtr = activation::read_current_idtr();
            let cs = activation::read_current_cs_selector();
            if idtr.base() != table as u64
                || idtr.limit() as usize + 1 != size_of::<IdtTable>()
                || cs == 0
                || cs & 7 != 0
            {
                return None;
            }
            Some((table.add(0x40), table.add(0xff), cs))
        }
    }

    pub(crate) fn install(base: u64) -> bool {
        if activation::interrupts_enabled()
            || STATE.load(Ordering::SeqCst) != IDLE
            || TICKS.load(Ordering::SeqCst) != 0
            || EOIS.load(Ordering::SeqCst) != 0
            || SPURIOUS.load(Ordering::SeqCst) != 0
            || BASE.load(Ordering::SeqCst) != 0
            || base == 0
        {
            return false;
        }
        let Some((timer, spurious, cs)) = slots() else {
            return false;
        };
        // SAFETY: both slots must be vacant before either is
        // borrowed; IF is clear and the caller retains the mapping
        // until remove or retained failure.
        unsafe {
            if timer.read_volatile() != IdtEntry::MISSING
                || spurious.read_volatile() != IdtEntry::MISSING
            {
                return false;
            }
            let timer_gate =
                IdtEntry::interrupt_gate(zyros_delivery_timer_entry as *const () as u64, cs, 0);
            let spurious_gate =
                IdtEntry::interrupt_gate(zyros_delivery_spurious_entry as *const () as u64, cs, 0);
            timer.write_volatile(timer_gate);
            spurious.write_volatile(spurious_gate);
            let installed =
                timer.read_volatile() == timer_gate && spurious.read_volatile() == spurious_gate;
            if installed {
                BASE.store(base, Ordering::SeqCst);
            }
            installed && !activation::interrupts_enabled()
        }
    }

    pub(crate) fn arm() -> bool {
        !activation::interrupts_enabled()
            && STATE
                .compare_exchange(IDLE, ARMED, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
    }

    pub(crate) struct Window {
        pub(crate) polls: u32,
        pub(crate) tick_seen: bool,
        pub(crate) if_clear: bool,
        pub(crate) last_zero_pm: u32,
        pub(crate) end_pm: u32,
    }

    // The one bounded STI window: poll the tick cell with `pause`
    // until delivery, the PM budget or the poll cap, then `cli`
    // on every path and verify IF clear.
    pub(crate) fn window(pm: &mut dyn FnMut() -> u32, budget_pm: u64, mask: u32) -> Window {
        let start = pm();
        let mut last_zero_pm = start;
        let mut polls = 0u32;
        let mut tick_seen = false;
        // SAFETY: gates are installed, ownership is armed, the
        // producer is the one masked-then-unmasked one-shot timer
        // and every other LVT entry is masked; IF is cleared again
        // below before returning on every path.
        unsafe {
            core::arch::asm!("sti", options(nomem, nostack));
            loop {
                // Sample PM before the tick cell: if the tick is
                // still zero after the sample, delivery is after
                // it, so last_zero_pm is a valid lower bound. The
                // reverse order could stamp a time after delivery.
                let now = pm();
                if TICKS.load(Ordering::SeqCst) != 0 {
                    tick_seen = true;
                    break;
                }
                last_zero_pm = now;
                polls += 1;
                if polls >= 131_072
                    || u64::from(last_zero_pm.wrapping_sub(start) & mask) > budget_pm
                {
                    break;
                }
                core::arch::asm!("pause", options(nomem, nostack));
            }
            core::arch::asm!("cli", options(nomem, nostack));
        }
        Window {
            polls,
            tick_seen,
            if_clear: !activation::interrupts_enabled(),
            last_zero_pm,
            end_pm: pm(),
        }
    }

    pub(crate) fn snapshot() -> (u32, u32, u32, u32) {
        (
            TICKS.load(Ordering::SeqCst),
            EOIS.load(Ordering::SeqCst),
            SPURIOUS.load(Ordering::SeqCst),
            ISR_EVIDENCE.load(Ordering::SeqCst),
        )
    }

    pub(crate) fn remove() -> bool {
        if activation::interrupts_enabled()
            || STATE
                .compare_exchange(ACKED, CLOSED, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return false;
        }
        let Some((timer, spurious, _)) = slots() else {
            return false;
        };
        // SAFETY: closure already proved the producer stopped and
        // IRR/ISR idle with IF clear; no entry can arrive while
        // the slots are restored.
        unsafe {
            spurious.write_volatile(IdtEntry::MISSING);
            timer.write_volatile(IdtEntry::MISSING);
            let vacant = timer.read_volatile() == IdtEntry::MISSING
                && spurious.read_volatile() == IdtEntry::MISSING;
            if vacant {
                BASE.store(0, Ordering::SeqCst);
            }
            vacant && !activation::interrupts_enabled()
        }
    }

    pub(crate) fn retain() {
        // SAFETY: clearing IF is always safe; gates, mapping and
        // ownership stay retained for diagnosis.
        unsafe {
            core::arch::asm!("cli", options(nomem, nostack));
        }
        STATE.store(RETAINED, Ordering::SeqCst);
    }

    core::arch::global_asm!(
        r#"
        .section .text.delivery,"ax"
        .macro DELIVERY_ENTRY name, vector
        .global \name
        .type \name,@function
        \name:
            cld
            push \vector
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
            mov rdi, [rsp + 120]
            and rsp, -16
            call {handler}
            cmp eax, 1
            jne .Ldelivery_halt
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
        .endm
        DELIVERY_ENTRY zyros_delivery_timer_entry, 64
        DELIVERY_ENTRY zyros_delivery_spurious_entry, 255
        .Ldelivery_halt:
            cli
            hlt
            jmp .Ldelivery_halt
        "#,
        handler = sym dispatch,
    );
}

// TM-01. Periodic tick gates and handler. The timer handler may
// only claim ownership by CAS each period, tick exactly once per
// claimed entry, read ISR bank 2 as in-service evidence every
// tick, set the need-resched flag, and write exactly one EOI per
// tick through the published cell; on the final tick it first
// writes initial-count zero, stopping the periodic timer in
// hardware before the EOI, so no further expiry can race closure.
// It never logs, allocates, locks or re-enables IF. The spurious
// handler counts and never acknowledges (ADR-034). A duplicate or
// out-of-window timer entry halts with IF clear and no EOI:
// retained failure, never acked. The base cell is zero outside
// the installed window, so a stray entry cannot touch the device.
// The tick cell and need-resched flag are the KS-01 seam: nobody
// clears or acts on the flag in this package.
#[cfg(feature = "qemu-lapic-periodic-test")]
pub(crate) mod periodic {
    use super::{IdtEntry, IdtTable, IDT};
    use crate::arch::x86_64::activation;
    use core::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};

    // Ownership states mirror the host cycle model in periodic.rs.
    const IDLE: u8 = 0;
    const ARMED: u8 = 1;
    const IN_SERVICE: u8 = 2;
    const ACKED: u8 = 3;
    const CLOSED: u8 = 4;
    const RETAINED: u8 = 5;
    const TICKS: u32 = 16;

    static STATE: AtomicU8 = AtomicU8::new(IDLE);
    static TICK_CELL: AtomicU32 = AtomicU32::new(0);
    static EOIS: AtomicU32 = AtomicU32::new(0);
    static SPURIOUS: AtomicU32 = AtomicU32::new(0);
    static ISR_EVIDENCE: AtomicU32 = AtomicU32::new(0);
    static NEED_RESCHED: AtomicU32 = AtomicU32::new(0);
    static BASE: AtomicU64 = AtomicU64::new(0);

    extern "C" {
        fn zyros_periodic_timer_entry();
        fn zyros_periodic_spurious_entry();
    }

    // Returns 1 to resume, 0 to halt with IF clear.
    extern "C" fn dispatch(vector: u64) -> u32 {
        if vector == 0xff {
            SPURIOUS.fetch_add(1, Ordering::SeqCst);
            return 1;
        }
        if vector != 0x40
            || STATE
                .compare_exchange(ARMED, IN_SERVICE, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return 0;
        }
        let tick = TICK_CELL.load(Ordering::SeqCst);
        if tick >= TICKS
            || TICK_CELL
                .compare_exchange(tick, tick + 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return 0;
        }
        let base = BASE.load(Ordering::SeqCst);
        if base == 0 {
            return 0;
        }
        NEED_RESCHED.store(1, Ordering::SeqCst);
        // SAFETY: base is the audited UC APIC window published by
        // install while the mapping owner holds every frame; the
        // offsets are the aligned ISR bank 2, initial-count and
        // EOI registers.
        unsafe {
            let isr = core::ptr::read_volatile(core::ptr::without_provenance::<u32>(
                (base + 0x120) as usize,
            ));
            if isr & (1 << (0x40 % 32)) != 0 {
                ISR_EVIDENCE.fetch_add(1, Ordering::SeqCst);
            }
            if tick + 1 == TICKS {
                // Controlled stop, exactly once: no N+1 expiry can
                // occur while the main loop is still polling, and
                // no masked-expiry IRR latch can form at closure.
                core::ptr::write_volatile(
                    core::ptr::without_provenance_mut::<u32>((base + 0x380) as usize),
                    0,
                );
            }
            if EOIS
                .compare_exchange(tick, tick + 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return 0;
            }
            core::ptr::write_volatile(
                core::ptr::without_provenance_mut::<u32>((base + 0xb0) as usize),
                0,
            );
        }
        // Acked is transient inside the handler: re-arm for the
        // next period, or close after the final tick.
        let next = if tick + 1 == TICKS { CLOSED } else { ARMED };
        if STATE
            .compare_exchange(IN_SERVICE, ACKED, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
            || STATE
                .compare_exchange(ACKED, next, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return 0;
        }
        1
    }

    fn slots() -> Option<(*mut IdtEntry, *mut IdtEntry, u16)> {
        // SAFETY: the final IDT belongs exclusively to the BSP with
        // IF clear and no other CPU is online.
        unsafe {
            let table = core::ptr::addr_of_mut!(IDT.entries).cast::<IdtEntry>();
            let idtr = activation::read_current_idtr();
            let cs = activation::read_current_cs_selector();
            if idtr.base() != table as u64
                || idtr.limit() as usize + 1 != size_of::<IdtTable>()
                || cs == 0
                || cs & 7 != 0
            {
                return None;
            }
            Some((table.add(0x40), table.add(0xff), cs))
        }
    }

    pub(crate) fn install(base: u64) -> bool {
        if activation::interrupts_enabled()
            || STATE.load(Ordering::SeqCst) != IDLE
            || TICK_CELL.load(Ordering::SeqCst) != 0
            || EOIS.load(Ordering::SeqCst) != 0
            || SPURIOUS.load(Ordering::SeqCst) != 0
            || ISR_EVIDENCE.load(Ordering::SeqCst) != 0
            || NEED_RESCHED.load(Ordering::SeqCst) != 0
            || BASE.load(Ordering::SeqCst) != 0
            || base == 0
        {
            return false;
        }
        let Some((timer, spurious, cs)) = slots() else {
            return false;
        };
        // SAFETY: both slots must be vacant before either is
        // borrowed; IF is clear and the caller retains the mapping
        // until remove or retained failure.
        unsafe {
            if timer.read_volatile() != IdtEntry::MISSING
                || spurious.read_volatile() != IdtEntry::MISSING
            {
                return false;
            }
            let timer_gate =
                IdtEntry::interrupt_gate(zyros_periodic_timer_entry as *const () as u64, cs, 0);
            let spurious_gate =
                IdtEntry::interrupt_gate(zyros_periodic_spurious_entry as *const () as u64, cs, 0);
            timer.write_volatile(timer_gate);
            spurious.write_volatile(spurious_gate);
            let installed =
                timer.read_volatile() == timer_gate && spurious.read_volatile() == spurious_gate;
            if installed {
                BASE.store(base, Ordering::SeqCst);
            }
            installed && !activation::interrupts_enabled()
        }
    }

    pub(crate) fn arm() -> bool {
        !activation::interrupts_enabled()
            && STATE
                .compare_exchange(IDLE, ARMED, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
    }

    pub(crate) struct Window {
        pub(crate) polls: u32,
        pub(crate) ticks_seen: u32,
        pub(crate) if_clear: bool,
        pub(crate) last_below_pm: u32,
        pub(crate) end_pm: u32,
        pub(crate) coalesced: u32,
        pub(crate) max_jump: u32,
        pub(crate) interval_min_pm: u64,
        pub(crate) interval_max_pm: u64,
    }

    // The one bounded STI window: poll the tick cell with `pause`
    // until TICKS ticks, the PM budget or the poll cap, recording
    // each distinct tick observation, then `cli` on every path and
    // verify IF clear.
    pub(crate) fn window(pm: &mut dyn FnMut() -> u32, budget_pm: u64, mask: u32) -> Window {
        let start = pm();
        let mut window = Window {
            polls: 0,
            ticks_seen: 0,
            if_clear: false,
            last_below_pm: start,
            end_pm: start,
            coalesced: 0,
            max_jump: 0,
            interval_min_pm: u64::MAX,
            interval_max_pm: 0,
        };
        let mut previous_tick = 0;
        let mut previous_pm = start;
        // SAFETY: gates are installed, ownership is armed, the
        // producer is the one periodic timer and every other LVT
        // entry is masked; the handler stops the producer on the
        // final tick and IF is cleared again below before
        // returning on every path.
        unsafe {
            core::arch::asm!("sti", options(nomem, nostack));
            loop {
                // Sample PM before the tick cell: if the tick is
                // still below target after the sample, the final
                // delivery is after it, so last_below_pm is a
                // valid lower bound. The reverse order could stamp
                // a time after delivery.
                let now = pm();
                let ticks = TICK_CELL.load(Ordering::SeqCst);
                if ticks > previous_tick {
                    let jump = ticks - previous_tick;
                    let interval = u64::from(now.wrapping_sub(previous_pm) & mask);
                    window.interval_min_pm = window.interval_min_pm.min(interval);
                    window.interval_max_pm = window.interval_max_pm.max(interval);
                    window.max_jump = window.max_jump.max(jump);
                    if jump == 2 {
                        window.coalesced += 1;
                    }
                    previous_tick = ticks;
                    previous_pm = now;
                }
                window.ticks_seen = ticks;
                if ticks >= TICKS {
                    break;
                }
                window.last_below_pm = now;
                window.polls += 1;
                if window.polls >= TICKS * 131_072
                    || u64::from(window.last_below_pm.wrapping_sub(start) & mask) > budget_pm
                {
                    break;
                }
                core::arch::asm!("pause", options(nomem, nostack));
            }
            core::arch::asm!("cli", options(nomem, nostack));
        }
        window.if_clear = !activation::interrupts_enabled();
        window.end_pm = pm();
        window
    }

    pub(crate) fn snapshot() -> (u32, u32, u32, u32, u32) {
        (
            TICK_CELL.load(Ordering::SeqCst),
            EOIS.load(Ordering::SeqCst),
            SPURIOUS.load(Ordering::SeqCst),
            ISR_EVIDENCE.load(Ordering::SeqCst),
            NEED_RESCHED.load(Ordering::SeqCst),
        )
    }

    pub(crate) fn remove() -> bool {
        // The final handler cycle already closed ownership; gate
        // removal only verifies that terminal state.
        if activation::interrupts_enabled() || STATE.load(Ordering::SeqCst) != CLOSED {
            return false;
        }
        let Some((timer, spurious, _)) = slots() else {
            return false;
        };
        // SAFETY: closure already proved the producer stopped and
        // IRR/ISR idle with IF clear; no entry can arrive while
        // the slots are restored.
        unsafe {
            spurious.write_volatile(IdtEntry::MISSING);
            timer.write_volatile(IdtEntry::MISSING);
            let vacant = timer.read_volatile() == IdtEntry::MISSING
                && spurious.read_volatile() == IdtEntry::MISSING;
            if vacant {
                BASE.store(0, Ordering::SeqCst);
            }
            vacant && !activation::interrupts_enabled()
        }
    }

    pub(crate) fn retain() {
        // SAFETY: clearing IF is always safe; gates, mapping and
        // ownership stay retained for diagnosis.
        unsafe {
            core::arch::asm!("cli", options(nomem, nostack));
        }
        STATE.store(RETAINED, Ordering::SeqCst);
    }

    core::arch::global_asm!(
        r#"
        .section .text.periodic,"ax"
        .macro PERIODIC_ENTRY name, vector
        .global \name
        .type \name,@function
        \name:
            cld
            push \vector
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
            mov rdi, [rsp + 120]
            and rsp, -16
            call {handler}
            cmp eax, 1
            jne .Lperiodic_halt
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
        .endm
        PERIODIC_ENTRY zyros_periodic_timer_entry, 64
        PERIODIC_ENTRY zyros_periodic_spurious_entry, 255
        .Lperiodic_halt:
            cli
            hlt
            jmp .Lperiodic_halt
        "#,
        handler = sym dispatch,
    );
}

// KS-01a. Preemptive scheduler gates and handler. The timer handler
// follows TM-01 discipline exactly, in order: CAS ownership claim,
// tick cell +1 exactly once, need-resched set, ISR bank-2 evidence,
// stop-write on the tick-cap tick, exactly one EOI, ownership
// re-arm (or close at the cap), need-resched clear, and only then
// schedule() on the IRQ exit path. EOI before switch is what makes
// the next period deliverable to the incoming worker. The full
// interrupted frame is on the outgoing worker's own stack (gate IST
// index 0); schedule switches callee-saved state with the KT-01
// routine and the incoming worker resumes through its own IRQ exit
// (iretq, IF=1) or its first-run trampoline (sti). The handler
// never logs (except retained failure inside schedule), allocates,
// locks or re-enables IF. Spurious counts and never acknowledges
// or switches. A duplicate or out-of-window entry halts with IF
// clear and no EOI: retained failure, never acked.
#[cfg(feature = "qemu-kernel-sched-test")]
pub(crate) mod sched {
    use super::{IdtEntry, IdtTable, IDT};
    use crate::arch::x86_64::activation;
    use core::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};

    // Ownership states mirror the host cycle model in sched.rs.
    const IDLE: u8 = 0;
    const ARMED: u8 = 1;
    const IN_SERVICE: u8 = 2;
    const ACKED: u8 = 3;
    const CLOSED: u8 = 4;
    const RETAINED: u8 = 5;
    const TICK_CAP: u32 = crate::sched::TICK_CAP as u32;

    static STATE: AtomicU8 = AtomicU8::new(IDLE);
    static TICK_CELL: AtomicU32 = AtomicU32::new(0);
    static EOIS: AtomicU32 = AtomicU32::new(0);
    static SPURIOUS: AtomicU32 = AtomicU32::new(0);
    static ISR_EVIDENCE: AtomicU32 = AtomicU32::new(0);
    static NEED_RESCHED: AtomicU32 = AtomicU32::new(0);
    static BASE: AtomicU64 = AtomicU64::new(0);

    extern "C" {
        fn zyros_sched_timer_entry();
        fn zyros_sched_spurious_entry();
    }

    // Returns 1 to resume through iretq, 0 to halt with IF clear.
    // A preempting tick switches stacks inside schedule(); this
    // dispatch frame then returns only when the outgoing worker is
    // dispatched again, and its saved r12 still names its IRQ frame.
    extern "C" fn dispatch(vector: u64) -> u32 {
        if vector == 0xff {
            SPURIOUS.fetch_add(1, Ordering::SeqCst);
            return 1;
        }
        if vector != 0x40
            || STATE
                .compare_exchange(ARMED, IN_SERVICE, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return 0;
        }
        let tick = TICK_CELL.load(Ordering::SeqCst);
        if tick >= TICK_CAP
            || TICK_CELL
                .compare_exchange(tick, tick + 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return 0;
        }
        let base = BASE.load(Ordering::SeqCst);
        if base == 0 {
            return 0;
        }
        NEED_RESCHED.store(1, Ordering::SeqCst);
        let stop = tick + 1 == TICK_CAP;
        // SAFETY: base is the audited UC APIC window published by
        // install while the mapping owner holds every frame; the
        // offsets are the aligned ISR bank 2, initial-count and
        // EOI registers.
        unsafe {
            let isr = core::ptr::read_volatile(core::ptr::without_provenance::<u32>(
                (base + 0x120) as usize,
            ));
            if isr & (1 << (0x40 % 32)) != 0 {
                ISR_EVIDENCE.fetch_add(1, Ordering::SeqCst);
            }
            if stop {
                // Tick-cap controlled stop, exactly once, before
                // the EOI: no further expiry can form while boot
                // reports the retained failure.
                core::ptr::write_volatile(
                    core::ptr::without_provenance_mut::<u32>((base + 0x380) as usize),
                    0,
                );
            }
            if EOIS
                .compare_exchange(tick, tick + 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return 0;
            }
            core::ptr::write_volatile(
                core::ptr::without_provenance_mut::<u32>((base + 0xb0) as usize),
                0,
            );
        }
        // Acked is transient inside the handler: re-arm for the
        // next period before switching, or close at the cap, so the
        // incoming worker's first tick claims cleanly.
        let next = if stop { CLOSED } else { ARMED };
        if STATE
            .compare_exchange(IN_SERVICE, ACKED, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
            || STATE
                .compare_exchange(ACKED, next, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return 0;
        }
        // Schedule acts on need-resched and clears it; a tick
        // latched during the switch delivers after iretq and sets
        // it again against the incoming worker.
        NEED_RESCHED.store(0, Ordering::SeqCst);
        if crate::sched::on_tick(stop) {
            1
        } else {
            0
        }
    }

    fn slots() -> Option<(*mut IdtEntry, *mut IdtEntry, u16)> {
        // SAFETY: the final IDT belongs exclusively to the BSP with
        // IF clear and no other CPU is online.
        unsafe {
            let table = core::ptr::addr_of_mut!(IDT.entries).cast::<IdtEntry>();
            let idtr = activation::read_current_idtr();
            let cs = activation::read_current_cs_selector();
            if idtr.base() != table as u64
                || idtr.limit() as usize + 1 != size_of::<IdtTable>()
                || cs == 0
                || cs & 7 != 0
            {
                return None;
            }
            Some((table.add(0x40), table.add(0xff), cs))
        }
    }

    pub(crate) fn install(base: u64) -> bool {
        if activation::interrupts_enabled()
            || STATE.load(Ordering::SeqCst) != IDLE
            || TICK_CELL.load(Ordering::SeqCst) != 0
            || EOIS.load(Ordering::SeqCst) != 0
            || SPURIOUS.load(Ordering::SeqCst) != 0
            || ISR_EVIDENCE.load(Ordering::SeqCst) != 0
            || NEED_RESCHED.load(Ordering::SeqCst) != 0
            || BASE.load(Ordering::SeqCst) != 0
            || base == 0
        {
            return false;
        }
        let Some((timer, spurious, cs)) = slots() else {
            return false;
        };
        // SAFETY: both slots must be vacant before either is
        // borrowed; IF is clear and the caller retains the mapping
        // until remove or retained failure.
        unsafe {
            if timer.read_volatile() != IdtEntry::MISSING
                || spurious.read_volatile() != IdtEntry::MISSING
            {
                return false;
            }
            let timer_gate =
                IdtEntry::interrupt_gate(zyros_sched_timer_entry as *const () as u64, cs, 0);
            let spurious_gate =
                IdtEntry::interrupt_gate(zyros_sched_spurious_entry as *const () as u64, cs, 0);
            timer.write_volatile(timer_gate);
            spurious.write_volatile(spurious_gate);
            let installed =
                timer.read_volatile() == timer_gate && spurious.read_volatile() == spurious_gate;
            if installed {
                BASE.store(base, Ordering::SeqCst);
            }
            installed && !activation::interrupts_enabled()
        }
    }

    pub(crate) fn arm() -> bool {
        !activation::interrupts_enabled()
            && STATE
                .compare_exchange(IDLE, ARMED, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
    }

    /// Normal closure after the last exit: boot has stopped and
    /// masked the timer with IF clear, so no entry can arrive.
    /// Already closed at the tick cap is also accepted.
    pub(crate) fn close() -> bool {
        if activation::interrupts_enabled() {
            return false;
        }
        match STATE.load(Ordering::SeqCst) {
            CLOSED => true,
            ARMED => STATE
                .compare_exchange(ARMED, CLOSED, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok(),
            _ => false,
        }
    }

    pub(crate) fn snapshot() -> (u32, u32, u32, u32, u32) {
        (
            TICK_CELL.load(Ordering::SeqCst),
            EOIS.load(Ordering::SeqCst),
            SPURIOUS.load(Ordering::SeqCst),
            ISR_EVIDENCE.load(Ordering::SeqCst),
            NEED_RESCHED.load(Ordering::SeqCst),
        )
    }

    pub(crate) fn remove() -> bool {
        if activation::interrupts_enabled() || STATE.load(Ordering::SeqCst) != CLOSED {
            return false;
        }
        let Some((timer, spurious, _)) = slots() else {
            return false;
        };
        // SAFETY: closure already proved the producer stopped and
        // ISR idle with IF clear (one named IRR bit may stay
        // latched, which cannot deliver with IF clear and the
        // timer masked); no entry can arrive while slots restore.
        unsafe {
            spurious.write_volatile(IdtEntry::MISSING);
            timer.write_volatile(IdtEntry::MISSING);
            let vacant = timer.read_volatile() == IdtEntry::MISSING
                && spurious.read_volatile() == IdtEntry::MISSING;
            if vacant {
                BASE.store(0, Ordering::SeqCst);
            }
            vacant && !activation::interrupts_enabled()
        }
    }

    pub(crate) fn retain() {
        // SAFETY: clearing IF is always safe; gates, mapping and
        // ownership stay retained for diagnosis.
        unsafe {
            core::arch::asm!("cli", options(nomem, nostack));
        }
        STATE.store(RETAINED, Ordering::SeqCst);
    }

    core::arch::global_asm!(
        r#"
        .section .text.sched,"ax"
        .macro SCHED_ENTRY name, vector
        .global \name
        .type \name,@function
        \name:
            cld
            push \vector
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
            mov rdi, [rsp + 120]
            and rsp, -16
            call {handler}
            cmp eax, 1
            jne .Lsched_halt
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
        .endm
        SCHED_ENTRY zyros_sched_timer_entry, 64
        SCHED_ENTRY zyros_sched_spurious_entry, 255
        .Lsched_halt:
            cli
            hlt
            jmp .Lsched_halt
        "#,
        handler = sym dispatch,
    );
}

// KS-01b. Scheduler-policy gates and handler. The timer handler
// follows TM-01 discipline exactly, in order: CAS ownership claim,
// tick cell +1 exactly once, need-resched set, ISR bank-2 evidence,
// stop-write on the tick-cap tick, exactly one EOI, ownership
// re-arm (or close at the cap), need-resched clear, and only then
// schedule() on the IRQ exit path. EOI before switch is what makes
// the next period deliverable to the incoming worker. The full
// interrupted frame is on the outgoing worker's own stack (gate IST
// index 0); schedule switches callee-saved state with the KT-01
// routine and the incoming worker resumes through its own IRQ exit
// (iretq, IF=1) or its first-run trampoline (sti). The handler
// never logs (except retained failure inside schedule), allocates,
// locks or re-enables IF. Spurious counts and never acknowledges
// or switches. A duplicate or out-of-window entry halts with IF
// clear and no EOI: retained failure, never acked.
// NV-01b: production no longer installs these gates (the
// unified dispatcher uses the userpreempt gates for every
// entity kind); KS-01b/CR3-02/unified profiles keep them via
// the sched-policy feature they imply.
#[cfg(feature = "qemu-kernel-sched-policy-test")]
pub(crate) mod schedpol {
    use super::{IdtEntry, IdtTable, IDT};
    use crate::arch::x86_64::activation;
    use core::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};

    // Ownership states mirror the host cycle model in schedpol.rs.
    const IDLE: u8 = 0;
    const ARMED: u8 = 1;
    const IN_SERVICE: u8 = 2;
    const ACKED: u8 = 3;
    const CLOSED: u8 = 4;
    const RETAINED: u8 = 5;
    const TICK_CAP: u32 = crate::schedpol::TICK_CAP as u32;

    static STATE: AtomicU8 = AtomicU8::new(IDLE);
    static TICK_CELL: AtomicU32 = AtomicU32::new(0);
    static EOIS: AtomicU32 = AtomicU32::new(0);
    static SPURIOUS: AtomicU32 = AtomicU32::new(0);
    static ISR_EVIDENCE: AtomicU32 = AtomicU32::new(0);
    static NEED_RESCHED: AtomicU32 = AtomicU32::new(0);
    static BASE: AtomicU64 = AtomicU64::new(0);

    extern "C" {
        fn zyros_schedpol_timer_entry();
        fn zyros_schedpol_spurious_entry();
    }

    // Returns 1 to resume through iretq, 0 to halt with IF clear.
    // A preempting tick switches stacks inside schedule(); this
    // dispatch frame then returns only when the outgoing worker is
    // dispatched again, and its saved r12 still names its IRQ frame.
    extern "C" fn dispatch(vector: u64) -> u32 {
        if vector == 0xff {
            SPURIOUS.fetch_add(1, Ordering::SeqCst);
            return 1;
        }
        if vector != 0x40
            || STATE
                .compare_exchange(ARMED, IN_SERVICE, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return 0;
        }
        let tick = TICK_CELL.load(Ordering::SeqCst);
        if tick >= TICK_CAP
            || TICK_CELL
                .compare_exchange(tick, tick + 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return 0;
        }
        let base = BASE.load(Ordering::SeqCst);
        if base == 0 {
            return 0;
        }
        NEED_RESCHED.store(1, Ordering::SeqCst);
        let stop = tick + 1 == TICK_CAP;
        // SAFETY: base is the audited UC APIC window published by
        // install while the mapping owner holds every frame; the
        // offsets are the aligned ISR bank 2, initial-count and
        // EOI registers.
        unsafe {
            let isr = core::ptr::read_volatile(core::ptr::without_provenance::<u32>(
                (base + 0x120) as usize,
            ));
            if isr & (1 << (0x40 % 32)) != 0 {
                ISR_EVIDENCE.fetch_add(1, Ordering::SeqCst);
            }
            if stop {
                // Tick-cap controlled stop, exactly once, before
                // the EOI: no further expiry can form while boot
                // reports the retained failure.
                core::ptr::write_volatile(
                    core::ptr::without_provenance_mut::<u32>((base + 0x380) as usize),
                    0,
                );
            }
            if EOIS
                .compare_exchange(tick, tick + 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return 0;
            }
            core::ptr::write_volatile(
                core::ptr::without_provenance_mut::<u32>((base + 0xb0) as usize),
                0,
            );
        }
        // Acked is transient inside the handler: re-arm for the
        // next period before switching, or close at the cap, so the
        // incoming worker's first tick claims cleanly.
        let next = if stop { CLOSED } else { ARMED };
        if STATE
            .compare_exchange(IN_SERVICE, ACKED, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
            || STATE
                .compare_exchange(ACKED, next, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return 0;
        }
        // Need-resched stays pending across quantum ticks; the
        // engine clears it when a switch acts on it (preempt,
        // idle dispatch, yield, sleep, exit, deferred check at
        // lock unlock). A tick latched during a switch delivers
        // after iretq and sets it again.
        if crate::schedpol::on_tick(stop) {
            1
        } else {
            0
        }
    }

    fn slots() -> Option<(*mut IdtEntry, *mut IdtEntry, u16)> {
        // SAFETY: the final IDT belongs exclusively to the BSP with
        // IF clear and no other CPU is online.
        unsafe {
            let table = core::ptr::addr_of_mut!(IDT.entries).cast::<IdtEntry>();
            let idtr = activation::read_current_idtr();
            let cs = activation::read_current_cs_selector();
            if idtr.base() != table as u64
                || idtr.limit() as usize + 1 != size_of::<IdtTable>()
                || cs == 0
                || cs & 7 != 0
            {
                return None;
            }
            Some((table.add(0x40), table.add(0xff), cs))
        }
    }

    pub(crate) fn install(base: u64) -> bool {
        if activation::interrupts_enabled()
            || STATE.load(Ordering::SeqCst) != IDLE
            || TICK_CELL.load(Ordering::SeqCst) != 0
            || EOIS.load(Ordering::SeqCst) != 0
            || SPURIOUS.load(Ordering::SeqCst) != 0
            || ISR_EVIDENCE.load(Ordering::SeqCst) != 0
            || NEED_RESCHED.load(Ordering::SeqCst) != 0
            || BASE.load(Ordering::SeqCst) != 0
            || base == 0
        {
            return false;
        }
        let Some((timer, spurious, cs)) = slots() else {
            return false;
        };
        // SAFETY: both slots must be vacant before either is
        // borrowed; IF is clear and the caller retains the mapping
        // until remove or retained failure.
        unsafe {
            if timer.read_volatile() != IdtEntry::MISSING
                || spurious.read_volatile() != IdtEntry::MISSING
            {
                return false;
            }
            let timer_gate =
                IdtEntry::interrupt_gate(zyros_schedpol_timer_entry as *const () as u64, cs, 0);
            let spurious_gate =
                IdtEntry::interrupt_gate(zyros_schedpol_spurious_entry as *const () as u64, cs, 0);
            timer.write_volatile(timer_gate);
            spurious.write_volatile(spurious_gate);
            let installed =
                timer.read_volatile() == timer_gate && spurious.read_volatile() == spurious_gate;
            if installed {
                BASE.store(base, Ordering::SeqCst);
            }
            installed && !activation::interrupts_enabled()
        }
    }

    pub(crate) fn arm() -> bool {
        !activation::interrupts_enabled()
            && STATE
                .compare_exchange(IDLE, ARMED, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
    }

    /// Normal closure after the last exit: boot has stopped and
    /// masked the timer with IF clear, so no entry can arrive.
    /// Already closed at the tick cap is also accepted.
    pub(crate) fn close() -> bool {
        if activation::interrupts_enabled() {
            return false;
        }
        match STATE.load(Ordering::SeqCst) {
            CLOSED => true,
            ARMED => STATE
                .compare_exchange(ARMED, CLOSED, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok(),
            _ => false,
        }
    }

    pub(crate) fn snapshot() -> (u32, u32, u32, u32, u32) {
        (
            TICK_CELL.load(Ordering::SeqCst),
            EOIS.load(Ordering::SeqCst),
            SPURIOUS.load(Ordering::SeqCst),
            ISR_EVIDENCE.load(Ordering::SeqCst),
            NEED_RESCHED.load(Ordering::SeqCst),
        )
    }

    /// Current tick-cell value, read by the engine with IF
    /// clear to compute sleep deadlines and wake due sleepers.
    pub(crate) fn tick_cell() -> u32 {
        TICK_CELL.load(Ordering::SeqCst)
    }

    /// Tick ownership is armed (not in service). The CR3-02 guard
    /// kill authorizes only in this state: a fault inside the tick
    /// handler is a retained failure, never a kill.
    #[cfg(feature = "qemu-cr3-scheduler-test")]
    pub(crate) fn ownership_armed() -> bool {
        STATE.load(Ordering::SeqCst) == ARMED
    }

    pub(crate) fn clear_need_resched() {
        NEED_RESCHED.store(0, Ordering::SeqCst);
    }

    pub(crate) fn remove() -> bool {
        if activation::interrupts_enabled() || STATE.load(Ordering::SeqCst) != CLOSED {
            return false;
        }
        let Some((timer, spurious, _)) = slots() else {
            return false;
        };
        // SAFETY: closure already proved the producer stopped and
        // ISR idle with IF clear (one named IRR bit may stay
        // latched, which cannot deliver with IF clear and the
        // timer masked); no entry can arrive while slots restore.
        unsafe {
            spurious.write_volatile(IdtEntry::MISSING);
            timer.write_volatile(IdtEntry::MISSING);
            let vacant = timer.read_volatile() == IdtEntry::MISSING
                && spurious.read_volatile() == IdtEntry::MISSING;
            if vacant {
                BASE.store(0, Ordering::SeqCst);
            }
            vacant && !activation::interrupts_enabled()
        }
    }

    pub(crate) fn retain() {
        // SAFETY: clearing IF is always safe; gates, mapping and
        // ownership stay retained for diagnosis.
        unsafe {
            core::arch::asm!("cli", options(nomem, nostack));
        }
        STATE.store(RETAINED, Ordering::SeqCst);
    }

    core::arch::global_asm!(
        r#"
        .section .text.schedpol,"ax"
        .macro SCHEDPOL_ENTRY name, vector
        .global \name
        .type \name,@function
        \name:
            cld
            push \vector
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
            mov rdi, [rsp + 120]
            and rsp, -16
            call {handler}
            cmp eax, 1
            jne .Lschedpol_halt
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
        .endm
        SCHEDPOL_ENTRY zyros_schedpol_timer_entry, 64
        SCHEDPOL_ENTRY zyros_schedpol_spurious_entry, 255
        .Lschedpol_halt:
            cli
            hlt
            jmp .Lschedpol_halt
        "#,
        handler = sym dispatch,
    );
}

// UM-02b timer/spurious gates. Full-frame entry via zyros_isr_common
// so CPL3 ticks carry the complete user context. Ownership CAS,
// ISR evidence, bounded-scenario cap stop before exactly one EOI
// (operational scenarios are uncapped, ADR-098), re-arm, then the
// engine classifies (wake-before-decision) and either resumes the
// same frame (quantum/solo/idle/kernel) or switches to the
// dispatcher (preempt). Spurious counts, never EOI/switch.
#[cfg(any(
    feature = "qemu-user-preempt-test",
    not(any(
        feature = "qemu-buddy-page-table-test",
        feature = "qemu-irq-entry-test",
        feature = "qemu-pm-clock-test"
    ))
))]
pub(crate) mod userpreempt {
    use super::{ExceptionFrame, IdtEntry, IdtTable, IDT};
    use crate::arch::x86_64::activation;
    use core::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};

    const IDLE: u8 = 0;
    const ARMED: u8 = 1;
    const IN_SERVICE: u8 = 2;
    const ACKED: u8 = 3;
    const CLOSED: u8 = 4;
    const RETAINED: u8 = 5;
    const TICK_CAP: u64 = crate::process::TICK_CAP;
    /// AD-05/06 (ADR-098): the tick cap bounds only the
    /// isolated profiles and the validation (`demo`)
    /// scenario. Operational scenarios (`serial` production,
    /// `shutdown`/`reboot` diagnostic) tick without bound;
    /// counters are u64 so a persistent node does not wrap
    /// at 2^32 ticks (~49 days at 1 ms).
    const BOUNDED: bool = !cfg!(zyros_operational);

    static STATE: AtomicU8 = AtomicU8::new(IDLE);
    static TICK_CELL: AtomicU64 = AtomicU64::new(0);
    static EOIS: AtomicU64 = AtomicU64::new(0);
    static SPURIOUS: AtomicU64 = AtomicU64::new(0);
    static ISR_EVIDENCE: AtomicU64 = AtomicU64::new(0);
    static NEED_RESCHED: AtomicU32 = AtomicU32::new(0);
    static BASE: AtomicU64 = AtomicU64::new(0);

    extern "C" {
        fn zyros_upreempt_timer_entry();
        fn zyros_upreempt_spurious_entry();
    }

    pub(super) fn handle(frame: &ExceptionFrame, frame_ptr: u64) -> u64 {
        if frame.vector == 0xff {
            SPURIOUS.fetch_add(1, Ordering::SeqCst);
            return 1;
        }
        if frame.vector != 0x40
            || STATE
                .compare_exchange(ARMED, IN_SERVICE, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return 0;
        }
        let tick = TICK_CELL.load(Ordering::SeqCst);
        if (BOUNDED && tick >= TICK_CAP)
            || TICK_CELL
                .compare_exchange(tick, tick + 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return 0;
        }
        let base = BASE.load(Ordering::SeqCst);
        if base == 0 {
            return 0;
        }
        NEED_RESCHED.store(1, Ordering::SeqCst);
        let stop = BOUNDED && tick + 1 == TICK_CAP;
        // SAFETY: audited UC APIC window; ISR bank 2, initial-count
        // (cap stop only, before EOI) and EOI registers.
        unsafe {
            let isr = core::ptr::read_volatile(core::ptr::without_provenance::<u32>(
                (base + 0x120) as usize,
            ));
            if isr & (1 << (0x40 % 32)) != 0 {
                ISR_EVIDENCE.fetch_add(1, Ordering::SeqCst);
            }
            if stop {
                core::ptr::write_volatile(
                    core::ptr::without_provenance_mut::<u32>((base + 0x380) as usize),
                    0,
                );
            }
            if EOIS
                .compare_exchange(tick, tick + 1, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                return 0;
            }
            core::ptr::write_volatile(
                core::ptr::without_provenance_mut::<u32>((base + 0xb0) as usize),
                0,
            );
        }
        let next = if stop { CLOSED } else { ARMED };
        if STATE
            .compare_exchange(IN_SERVICE, ACKED, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
            || STATE
                .compare_exchange(ACKED, next, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
        {
            return 0;
        }
        // EOI is complete before any classification or CR3 switch.
        let (user_rsp, user_ss) = if frame.cs & 0x3 == 0x3 {
            // SAFETY: CPL3 entry pushed user rsp/ss above the frame.
            unsafe {
                (
                    core::ptr::read_unaligned((frame_ptr as *const u8).add(160) as *const u64),
                    core::ptr::read_unaligned((frame_ptr as *const u8).add(168) as *const u64),
                )
            }
        } else {
            (0, 0)
        };
        let event = crate::process::UserEvent {
            vector: frame.vector,
            error_code: frame.error_code,
            frame: crate::process::UserFrame {
                rax: frame.rax,
                rbx: frame.rbx,
                rcx: frame.rcx,
                rdx: frame.rdx,
                rsi: frame.rsi,
                rdi: frame.rdi,
                rbp: frame.rbp,
                r8: frame.r8,
                r9: frame.r9,
                r10: frame.r10,
                r11: frame.r11,
                r12: frame.r12,
                r13: frame.r13,
                r14: frame.r14,
                r15: frame.r15,
                rip: frame.rip,
                rsp: user_rsp,
                rflags: frame.rflags,
            },
            cs: frame.cs,
            ss: user_ss,
            cr2: 0,
            observed_cr3: activation::observed_cr3(),
            frame_ptr,
        };
        if crate::execution::dispatch_timer_event(event, tick + 1, stop) {
            1
        } else {
            0
        }
    }

    fn slots() -> Option<(*mut IdtEntry, *mut IdtEntry, u16)> {
        // SAFETY: final IDT, single BSP, IF clear.
        unsafe {
            let table = core::ptr::addr_of_mut!(IDT.entries).cast::<IdtEntry>();
            let idtr = activation::read_current_idtr();
            let cs = activation::read_current_cs_selector();
            if idtr.base() != table as u64
                || idtr.limit() as usize + 1 != core::mem::size_of::<IdtTable>()
                || cs == 0
                || cs & 7 != 0
            {
                return None;
            }
            Some((table.add(0x40), table.add(0xff), cs))
        }
    }

    pub(crate) fn install(base: u64) -> bool {
        if activation::interrupts_enabled()
            || STATE.load(Ordering::SeqCst) != IDLE
            || TICK_CELL.load(Ordering::SeqCst) != 0
            || EOIS.load(Ordering::SeqCst) != 0
            || SPURIOUS.load(Ordering::SeqCst) != 0
            || ISR_EVIDENCE.load(Ordering::SeqCst) != 0
            || NEED_RESCHED.load(Ordering::SeqCst) != 0
            || BASE.load(Ordering::SeqCst) != 0
            || base == 0
        {
            return false;
        }
        let Some((timer, spurious, cs)) = slots() else {
            return false;
        };
        // SAFETY: slots vacant-checked; IF clear; mapping retained
        // by caller until remove/retain.
        unsafe {
            if timer.read_volatile() != IdtEntry::MISSING
                || spurious.read_volatile() != IdtEntry::MISSING
            {
                return false;
            }
            let timer_gate =
                IdtEntry::interrupt_gate(zyros_upreempt_timer_entry as *const () as u64, cs, 0);
            let spurious_gate =
                IdtEntry::interrupt_gate(zyros_upreempt_spurious_entry as *const () as u64, cs, 0);
            timer.write_volatile(timer_gate);
            spurious.write_volatile(spurious_gate);
            let installed =
                timer.read_volatile() == timer_gate && spurious.read_volatile() == spurious_gate;
            if installed {
                BASE.store(base, Ordering::SeqCst);
            }
            installed && !activation::interrupts_enabled()
        }
    }

    pub(crate) fn arm() -> bool {
        !activation::interrupts_enabled()
            && STATE
                .compare_exchange(IDLE, ARMED, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
    }

    pub(crate) fn close() -> bool {
        if activation::interrupts_enabled() {
            return false;
        }
        match STATE.load(Ordering::SeqCst) {
            CLOSED => true,
            ARMED => STATE
                .compare_exchange(ARMED, CLOSED, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok(),
            _ => false,
        }
    }

    pub(crate) fn snapshot() -> (u64, u64, u64, u64, u32) {
        (
            TICK_CELL.load(Ordering::SeqCst),
            EOIS.load(Ordering::SeqCst),
            SPURIOUS.load(Ordering::SeqCst),
            ISR_EVIDENCE.load(Ordering::SeqCst),
            NEED_RESCHED.load(Ordering::SeqCst),
        )
    }

    pub(crate) fn tick_cell() -> u64 {
        TICK_CELL.load(Ordering::SeqCst)
    }

    pub(crate) fn clear_need_resched() {
        NEED_RESCHED.store(0, Ordering::SeqCst);
    }

    pub(crate) fn remove() -> bool {
        if activation::interrupts_enabled() || STATE.load(Ordering::SeqCst) != CLOSED {
            return false;
        }
        let Some((timer, spurious, _)) = slots() else {
            return false;
        };
        // SAFETY: timer stopped/masked, IF clear; restore vacant.
        unsafe {
            spurious.write_volatile(IdtEntry::MISSING);
            timer.write_volatile(IdtEntry::MISSING);
            let vacant = timer.read_volatile() == IdtEntry::MISSING
                && spurious.read_volatile() == IdtEntry::MISSING;
            if vacant {
                BASE.store(0, Ordering::SeqCst);
            }
            vacant && !activation::interrupts_enabled()
        }
    }

    pub(crate) fn retain() {
        // SAFETY: clearing IF is always safe.
        unsafe {
            core::arch::asm!("cli", options(nomem, nostack));
        }
        STATE.store(RETAINED, Ordering::SeqCst);
    }

    core::arch::global_asm!(
        r#"
        .section .text.zyros_upreempt,"ax"
        .global zyros_upreempt_timer_entry
        .type zyros_upreempt_timer_entry, @function
zyros_upreempt_timer_entry:
            push 0
            push 64
            jmp zyros_isr_common
        .size zyros_upreempt_timer_entry, .-zyros_upreempt_timer_entry
        .global zyros_upreempt_spurious_entry
        .type zyros_upreempt_spurious_entry, @function
zyros_upreempt_spurious_entry:
            push 0
            push 255
            jmp zyros_isr_common
        .size zyros_upreempt_spurious_entry, .-zyros_upreempt_spurious_entry
        .previous
        "#
    );
}
