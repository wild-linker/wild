ENTRY(_start)

MEMORY {
    ROM : ORIGIN = 0x500000, LENGTH = 40
    RAM : ORIGIN = 0x800000, LENGTH = 0x100000
}

SECTIONS {
    .text : { *(.text .text.*) } > ROM
    .data : { *(.data .data.*) } > RAM
}
