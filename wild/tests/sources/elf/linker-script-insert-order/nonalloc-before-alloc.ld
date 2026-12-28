SECTIONS {
    .my_nonalloc : { KEEP(*(.my_nonalloc)) }
} INSERT BEFORE .data;
