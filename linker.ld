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

    .bss ALIGN(4K) (NOLOAD) :
    {
        *(COMMON)
        *(.bss .bss.*)
        __zyros_rw_end = .;
    } :data

    /DISCARD/ :
    {
        *(.eh_frame .eh_frame.*)
        *(.comment)
    }
}
