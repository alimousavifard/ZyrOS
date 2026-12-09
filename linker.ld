OUTPUT_FORMAT(elf64-x86-64)
OUTPUT_ARCH(i386:x86-64)
ENTRY(_start)

/*
 * Every loadable region starts on its own 4 KiB page.
 * The Limine request page is writable because the bootloader fills in
 * response pointers before transferring control to the kernel.
 */
PHDRS
{
    text     PT_LOAD FLAGS(5); /* PF_R | PF_X */
    requests PT_LOAD FLAGS(6); /* PF_R | PF_W */
    rodata   PT_LOAD FLAGS(4); /* PF_R */
    data     PT_LOAD FLAGS(6); /* PF_R | PF_W */
}

SECTIONS
{
    . = 0xffffffff80000000;

    .text ALIGN(4K) :
    {
        __zyros_text_start = .;
        KEEP(*(.text._start))
        *(.text .text.*)
        __zyros_text_end = .;
    } :text

    .limine_requests ALIGN(4K) :
    {
        __zyros_requests_start = .;
        KEEP(*(.limine_requests_start))
        KEEP(*(.limine_requests))
        KEEP(*(.limine_requests_end))
        __zyros_requests_end = .;
    } :requests

    .rodata ALIGN(4K) :
    {
        __zyros_rodata_start = .;
        *(.rodata .rodata.*)
        __zyros_rodata_end = .;
    } :rodata

    .data ALIGN(4K) :
    {
        __zyros_rw_start = .;
        *(.data .data.*)
        *(.got .got.*)
    } :data

    /*
     * BUDDY_PAGE_TABLE_TEST_MEMORY is a 64 KiB-aligned object in .bss.
     * Align the output section itself to the maximum required input alignment;
     * a 4 KiB-only section start causes rust-lld to emit a misalignment warning
     * even when the individual input object is padded inside the section.
     */
    .bss ALIGN(64K) (NOLOAD) :
    {
        __zyros_bss_start = .;
        *(COMMON)
        *(.bss .bss.*)
        . = ALIGN(4K);
        __zyros_rw_end = .;
        __zyros_bss_end = .;
    } :data

    ASSERT((ADDR(.bss) & 0xffff) == 0,
           "ZyrOS BSS output section must be 64 KiB aligned")

    /*
     * A kernel-owned stack replaces Limine's temporary handoff stack before
     * Rust code runs. Keep it page-aligned and separate from general BSS so
     * the page-table audit can assign the dedicated KernelStack role.
     */
    .bootstrap_stack ALIGN(4K) (NOLOAD) :
    {
        __zyros_bootstrap_stack_start = .;
        KEEP(*(.bootstrap_stack))
        . = ALIGN(4K);
        __zyros_bootstrap_stack_end = .;
        __zyros_bootstrap_stack_top = .;
    } :data

    ASSERT((__zyros_bootstrap_stack_start & 0xfff) == 0,
           "ZyrOS bootstrap stack start must be 4 KiB aligned")
    ASSERT((__zyros_bootstrap_stack_end & 0xfff) == 0,
           "ZyrOS bootstrap stack end must be 4 KiB aligned")
    ASSERT((__zyros_bootstrap_stack_end - __zyros_bootstrap_stack_start) == 65536,
           "ZyrOS bootstrap stack must be exactly 64 KiB")

    /DISCARD/ :
    {
        *(.eh_frame .eh_frame.*)
        *(.comment)
    }
}
