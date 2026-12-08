// SPDX-License-Identifier: MIT OR Apache-2.0
//! x86-64 kernel entry trampoline and bootstrap-stack storage.

pub const BOOTSTRAP_STACK_BYTES: usize = 64 * 1024;
pub const BOOTSTRAP_STACK_FILL_PATTERN: u64 = 0xA55A_A55A_A55A_A55A;

// Limine enters on a bootloader-owned stack. Switch immediately to a
// kernel-owned stack before entering Rust, so subsequent stack pages have
// linker-defined bounds and can be audited as part of the kernel image.
core::arch::global_asm!(
    r#"
    .section .text._start,"ax"
    .global _start
    .type _start, @function
_start:
        cli
        cld
        // Paint the complete bootstrap stack before using it. The x86-64
        // backend scans this pattern later to report conservative high-water
        // usage and verify the reserved bottom canary zone.
        lea rdi, [rip + __zyros_bootstrap_stack_start]
        mov ecx, {stack_words}
        mov rax, {stack_pattern}
        rep stosq
        lea rsp, [rip + __zyros_bootstrap_stack_top]
        and rsp, -16
        xor rbp, rbp
        call zyros_kernel_main

.Lzyros_bootstrap_halt:
        cli
        hlt
        jmp .Lzyros_bootstrap_halt
    .size _start, .-_start
    "#,
    stack_words = const BOOTSTRAP_STACK_BYTES / 8,
    stack_pattern = const BOOTSTRAP_STACK_FILL_PATTERN,
);

#[allow(dead_code)]
extern "C" {
    fn _start();
}

#[allow(dead_code)]
#[repr(C, align(4096))]
struct BootstrapStack([u8; BOOTSTRAP_STACK_BYTES]);

#[used]
#[link_section = ".bootstrap_stack"]
static mut ZYROS_BOOTSTRAP_STACK: BootstrapStack = BootstrapStack([0; BOOTSTRAP_STACK_BYTES]);
