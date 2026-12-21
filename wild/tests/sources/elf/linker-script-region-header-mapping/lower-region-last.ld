MEMORY {
    code : ORIGIN = 0x600000, LENGTH = 0x1000
    ram : ORIGIN = 0x400800, LENGTH = 0x1000
}

SECTIONS {
    .text : { *(.text*) } > code
    .data : { KEEP(*(.data*)) } > ram
    /DISCARD/ : { *(.note.*) }
}
