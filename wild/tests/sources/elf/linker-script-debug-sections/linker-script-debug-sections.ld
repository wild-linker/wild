ENTRY(_start)

SECTIONS {
    . = 0x400000;
    .text : { *(.text .text.*) }
    .BTF 0 : { *(.BTF) }
    .debug_info 0 : { *(.debug_info) }
    .debug_line 0 : { KEEP(*(.debug_line)) }
    .debug_str 0 : { *(.debug_str) }
    .debug_sorted 0 : { *(SORT(.debug_sorted.*)) }
}
