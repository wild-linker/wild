SECTIONS {} INSERT AFTER .missing;

SECTIONS {
    .second : { KEEP(*(.data.second)) }
} INSERT AFTER .first;

SECTIONS {
    .first : { KEEP(*(.data.first)) }
} INSERT BEFORE .data;

SECTIONS {
    .third : { KEEP(*(.data.third)) }
} INSERT AFTER .first;

SECTIONS {
    .anchor : { *(.unmatched) }
} INSERT AFTER .third;

ASSERT(first < third && third < data && data < second, "incorrect INSERT order")
