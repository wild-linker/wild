SECTIONS {
    .data.after_bss : {
        KEEP(*(.data.after_bss))
    }
} INSERT AFTER .bss;
