SECTIONS {
    before = .;
    . = . + 64;
    after = .;
    .mine 0x600000 : { KEEP(*(.x)) }
} INSERT AFTER .data;

ASSERT(before == ADDR(.data) + SIZEOF(.data), "before must mark the end of .data")
ASSERT(after - before == 64, "incorrect location counter increment")
