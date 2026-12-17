SECTIONS {
    .a (NOLOAD) : { a = .; . = . + 8; }
} INSERT AFTER .b;

SECTIONS {
    .b (NOLOAD) : { b = .; . = . + 8; }
} INSERT AFTER .data;
