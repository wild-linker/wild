SECTIONS {
    .data.custom : {
        KEEP(*(.data.custom))
    }
} INSERT AFTER .no_such_section;
