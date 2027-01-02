SECTIONS { .one : { *(.data.first) } } INSERT AFTER .two;
SECTIONS { .two : { *(.data.second) } } INSERT BEFORE .one;
ASSERT(second < first, "incorrect INSERT order")
