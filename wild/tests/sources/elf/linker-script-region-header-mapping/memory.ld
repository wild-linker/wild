MEMORY {
    code : ORIGIN = 0x400800, LENGTH = 0x1000
}

SECTIONS {
    .text : { *(.text*) } > code
    /DISCARD/ : { *(.note.*) }
}
