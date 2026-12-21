PHDRS {
    data PT_LOAD;
}

SECTIONS {
    .data.custom : { *(.data.custom) } :data
} INSERT AFTER .data;
