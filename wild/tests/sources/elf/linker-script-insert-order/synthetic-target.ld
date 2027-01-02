SECTIONS { .foo : { *(.data.first) } } INSERT AFTER .bss;
SECTIONS { .bar : { *(.data.second) } } INSERT BEFORE .got;
ASSERT(first > data, "incorrect placement after .bss")
ASSERT(second < data, "incorrect placement before .got")
