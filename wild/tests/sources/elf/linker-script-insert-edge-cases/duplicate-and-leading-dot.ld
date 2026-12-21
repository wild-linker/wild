SECTIONS {
    .foo : { KEEP(*(.foo.1)) }
    .foo : { KEEP(*(.foo.2)) }
    . = ALIGN(64);
    PROVIDE(__before_aligned = .);
    .data.aligned : { KEEP(*(.data.aligned)) }
    . = ALIGN(64);
    PROVIDE(__after_aligned = .);
} INSERT AFTER .data;

SECTIONS {
    PROVIDE(__before_ro = .);
    .ro.custom : { KEEP(*(.ro.custom)) }
} INSERT AFTER .rodata;
