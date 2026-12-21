ENTRY(_start)

SECTIONS {
    . = 0;
    .text : {
        *(.text*)
    }
    . = ALIGN(0x1000);
    .data : {
        *(.data*)
    }
    .bss : {
        *(.bss*)
    }
    /DISCARD/ : { *(.note.*) }
}
