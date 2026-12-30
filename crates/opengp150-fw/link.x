/* SPDX-License-Identifier: GPL-3.0-only */
/* OpenGP150-FW clean-room linker script for NXP i.MX RT10xx (Cortex-M7F). */

MEMORY
{
  ITCM      (rx)  : ORIGIN = 0x00000000, LENGTH = 224K
  DTCM      (rwx) : ORIGIN = 0x20000000, LENGTH = 32K
  OCRAM     (rwx) : ORIGIN = 0x20200000, LENGTH = 512K
  XIP       (rx)  : ORIGIN = 0x80000000, LENGTH = 4M
  SDRAM_BSS (rw)  : ORIGIN = 0x80400000, LENGTH = 28M
}

ENTRY(Reset_Handler);

/* GP-150 bootloader/hardware FlexRAM bank allocation provides 32 KiB DTCM (0x2000_0000..0x2000_8000). */
_stack_start = ORIGIN(DTCM) + LENGTH(DTCM);

SECTIONS
{
  .vector_table ORIGIN(ITCM) :
  {
    KEEP(*(.vector_table));
    . = ALIGN(4);
  } > ITCM

  .itcm :
  {
    *(.text.Reset_Handler*);
    *(.text.Default_Handler*);
    *(.text.itcm*);
    *(.text.__aeabi_mem* .text.*compiler_builtins*mem*);
    *(.rodata.itcm*);
    . = ALIGN(4);
  } > ITCM

  .text ORIGIN(XIP) :
  {
    *(.text.firmware_main*);
    *(.text .text.*);
    *(.rodata .rodata.*);
    . = ALIGN(4);
  } > XIP

  .data :
  {
    __sdata = .;
    *(.data .data.*);
    . = ALIGN(4);
    __edata = .;
  } > DTCM AT > XIP

  __sidata = LOADADDR(.data);

  .bss (NOLOAD) :
  {
    __sbss = .;
    *(.bss .bss.*);
    *(COMMON);
    . = ALIGN(4);
    __ebss = .;
  } > DTCM

  .ocram_dma (NOLOAD) :
  {
    . = ALIGN(32);
    __socram_dma = .;
    *(.ocram_dma .ocram_dma.*);
    . = ALIGN(32);
    __eocram_dma = .;
  } > OCRAM

  .ocram_bss (NOLOAD) :
  {
    /* Keep cacheable BSS strictly outside non-cacheable MPU Region 6. */
    . = MAX(., ORIGIN(OCRAM) + 16K);
    . = ALIGN(32);
    __socram_bss = .;
    *(.ocram_bss .ocram_bss.*);
    . = ALIGN(4);
    __eocram_bss = .;
  } > OCRAM

  .sdram_bss (NOLOAD) :
  {
    /* Non-DSP buffers in cacheable MPU Region 7 (0x8000_0000..0x8200_0000). */
    . = ALIGN(32);
    __ssdram_bss = .;
    *(.sdram_bss .sdram_bss.*);
    . = ALIGN(32);
    __esdram_bss = .;
  } > SDRAM_BSS

  /DISCARD/ :
  {
    *(.ARM.exidx*);
    *(.ARM.extab*);
  }
}

ASSERT(__ebss <= ORIGIN(DTCM) + 16K, "DTCM .data+.bss must leave at least 16 KiB stack headroom");
ASSERT(__eocram_dma <= ORIGIN(OCRAM) + 16K, "OCRAM DMA buffers must fit inside MPU Region 6 (16 KiB non-cacheable)");
ASSERT(__eocram_bss <= ORIGIN(OCRAM) + LENGTH(OCRAM) - 256, "OCRAM cacheable BSS overflowed (top 256 B reserved for crash mailbox)");
