/* SPDX-License-Identifier: GPL-3.0-only */
/* OpenGP150 `.ogfx` Position-Independent Cortex-M7F Plugin Linker Script */

ENTRY(ogfx_process)

SECTIONS
{
    . = 0x00000000;

    .text ALIGN(4) : {
        KEEP(*(.text.ogfx_entry))
        *(.text .text.*)
        . = ALIGN(4);
    }

    .rodata ALIGN(4) : {
        *(.rodata .rodata.*)
        . = ALIGN(4);
    }

    .data : {
        *(.data .data.*)
    }

    .bss : {
        *(.bss .bss.* COMMON)
    }

    /DISCARD/ : {
        *(.ARM.exidx* .ARM.extab* .comment .note* .eh_frame* .init_array* .fini_array*)
    }
}

ASSERT(SIZEOF(.data) == 0, "OGFX plugins cannot use mutable globals (.data); store state in void* state")
ASSERT(SIZEOF(.bss) == 0, "OGFX plugins cannot use mutable globals (.bss); store state in void* state")
ASSERT((SIZEOF(.text) + SIZEOF(.rodata)) <= 32512, "OGFX code+rodata exceeds 32,512 B limit")
