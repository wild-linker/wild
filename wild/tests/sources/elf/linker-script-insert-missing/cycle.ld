SECTIONS {
    .one : { *(.data.custom) }
} INSERT AFTER .two;

SECTIONS {
    .two : { *(.data) }
} INSERT BEFORE .one;
