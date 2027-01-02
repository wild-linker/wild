SECTIONS {
    .er : { KEEP(*(.unmatched)) er_sym = .; }
} INSERT AFTER .text;
SECTIONS {
    .payload : { *(.data.first) }
    .end : { KEEP(*(.unmatched2)) end_sym = .; }
    .e1 : { *(.unmatched3) }
} INSERT AFTER .data;
SECTIONS {
    .e2 : { KEEP(*(.unmatched4)) e2_sym = .; }
} INSERT AFTER .e1;
