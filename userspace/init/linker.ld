/* SPDX-License-Identifier: MIT OR Apache-2.0 */
/* USR-01 init layout (ADR-116): same AD-07 userspace
 * layout as hello/oksvc/netsvc -- static, non-PIE ELF64
 * above the blob code/data/guard/stack window, each
 * PT_LOAD page-aligned and W^X: text RX, rodata R,
 * data/bss RW. The kernel loads it through parse_elf
 * under the per-process quota like every Rust program. */
ENTRY(_start)
PHDRS {
  text PT_LOAD FLAGS(5);
  rodata PT_LOAD FLAGS(4);
  data PT_LOAD FLAGS(6);
}
SECTIONS {
  . = 0x410000;
  .text : {
    *(.text .text.*)
  } :text
  . = ALIGN(4096);
  .rodata : {
    *(.rodata .rodata.*)
  } :rodata
  . = ALIGN(4096);
  .data : {
    *(.data .data.*)
  } :data
  .bss : {
    *(.bss .bss.*)
    *(COMMON)
  } :data
  /DISCARD/ : {
    *(.eh_frame*)
    *(.note*)
    *(.comment*)
  }
}
