SECTIONS {
    .data.before_data : {
        PROVIDE_HIDDEN(__before_data_start = .);
        KEEP(*(.data.before_data))
        PROVIDE_HIDDEN(__before_data_end = .);
    }
} INSERT BEFORE .data;
