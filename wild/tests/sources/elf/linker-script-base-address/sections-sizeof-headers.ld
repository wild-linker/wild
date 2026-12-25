ENTRY(_start)

SECTIONS {
    . = 0x400000 + SIZEOF_HEADERS;
    .text : {
        *(.text*)
    }
    . = 0x600000;
    .data : {
        *(.data*)
    }
    .bss : {
        *(.bss*)
    }
    /DISCARD/ : { *(.note.*) }
}
