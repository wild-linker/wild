SECTIONS { .foo : { *(.data.first) } } INSERT BEFORE .eh_frame;
SECTIONS { .bar : { *(.data.second) } } INSERT AFTER .eh_frame;
