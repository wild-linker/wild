SECTIONS {
    .second : { KEEP(*(.data.second)) }
} INSERT AFTER .first;

SECTIONS {
    .first : { KEEP(*(.data.first)) }
} INSERT AFTER .data;

SECTIONS {
    .third : { KEEP(*(.data.third)) }
} INSERT AFTER .first;
