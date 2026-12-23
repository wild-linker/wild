abs_outside = 0x5678;
seg_start = SEGMENT_START("text", 0x1000);
seg_start_add = seg_start + 0;
seg_start_align = ALIGN(seg_start, 16);

ENTRY(_start)
PHDRS {
    headers PT_PHDR PHDRS;
    text PT_LOAD FILEHDR PHDRS FLAGS(5);
    data PT_LOAD FLAGS(6);
}
SECTIONS {
    pre_sec_abs = 0x1111;
    . = 0x400000 + SIZEOF_HEADERS;
    .text : {
        *(.text .text.*)
        absolute_value = ABSOLUTE(0x1233) + 1;
    } :text
    mid_abs = 0x2222;
    . = ALIGN(0x10000);
    .data : { *(.data .data.*) } :data
    .size_probe : { KEEP(*(.size_probe)) } :data
    probe_size = . - ADDR(.size_probe);
}
