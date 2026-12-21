SECTIONS {
    .text 0x10000 : { marker = .; *(.text) }
    .data : { *(.data) }
}
