/* SPDX-License-Identifier: GPL-3.0-only */
/* OpenGP150 OCRAM SDP recovery linker script for NXP i.MX RT106x (loaded at 0x2020_8000). */

MEMORY
{
  OCRAM (rwx) : ORIGIN = 0x20208000, LENGTH = 128K
}

ENTRY(RecoverEntry);

SECTIONS
{
  .ivt ORIGIN(OCRAM) :
  {
    KEEP(*(.ivt));
    . = ALIGN(32);
  } > OCRAM

  .boot_data :
  {
    KEEP(*(.boot_data));
    . = ALIGN(64);
  } > OCRAM

  .text :
  {
    KEEP(*(.text.RecoverEntry*));
    *(.text .text.*);
    *(.rodata .rodata.*);
    . = ALIGN(4);
  } > OCRAM

  .data :
  {
    __sdata = .;
    *(.data .data.*);
    . = ALIGN(4);
    __edata = .;
  } > OCRAM

  .bss (NOLOAD) :
  {
    __sbss = .;
    *(.bss .bss.*);
    *(COMMON);
    . = ALIGN(4);
    __ebss = .;
  } > OCRAM

  /DISCARD/ :
  {
    *(.ARM.exidx*);
    *(.ARM.extab*);
  }
}
