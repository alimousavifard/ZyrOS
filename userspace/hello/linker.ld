/* SPDX-License-Identifier: MIT OR Apache-2.0 */
/* AD-07 userspace layout (ADR-099): static, non-PIE ELF64
 * above the blob code/data/guard/stack window. Each PT_LOAD
 * is page-aligned and W^X: text RX, rodata R, data/bss RW.
 * The rodata table and the bss scratch each span more than
 * two pages, so the loader's multi-page segment path and
 * proportional frame allocation are exercised for real. */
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
