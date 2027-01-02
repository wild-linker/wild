SECTIONS { .tbss : { KEEP(*(.tbss)) } } INSERT AFTER .bss;
SECTIONS {
    .data.after_bss : {
        KEEP(*(.data.after_bss))
    }
} INSERT AFTER .tbss;
