SECTIONS { .foo : { *(.data.first) } } INSERT BEFORE .data;
SECTIONS { .foo : { *(.data.second) } } INSERT BEFORE .data;
ASSERT(first < data && data < second, "duplicate INSERT order mismatch")
