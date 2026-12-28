SECTIONS {
    .first : { KEEP(*(.data.first)) }
} INSERT BEFORE .data;
ASSERT(first < data && data >= 0x20000000, "section-start with INSERT failed")
