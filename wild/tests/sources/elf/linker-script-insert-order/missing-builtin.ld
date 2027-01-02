SECTIONS { .foo : { KEEP(*(.data.custom)) } } INSERT AFTER .tdata;
