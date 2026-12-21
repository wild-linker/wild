SECTIONS {
    .first : { KEEP(*(.data.first)) }
    . = ALIGN(64);
    __end_first = .;
} INSERT AFTER .data;

SECTIONS {
    . = . + 8;
    __start_second = .;
    .second : { KEEP(*(.data.second)) }
} INSERT AFTER .first;
