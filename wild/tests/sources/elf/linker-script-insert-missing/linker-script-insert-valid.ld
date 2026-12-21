SECTIONS {
    .data.custom : { KEEP(*(.data.custom)) }
} INSERT AFTER .data;
