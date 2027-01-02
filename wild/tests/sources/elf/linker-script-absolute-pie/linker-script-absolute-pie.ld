abs_outside = 0x5678;
seg_start = SEGMENT_START("text", 0x1000);
seg_start_add = seg_start + 0;
seg_start_align = ALIGN(seg_start, 16);

ENTRY(_start)
PHDRS {
    headers PT_PHDR PHDRS;
    interp PT_INTERP;
    text PT_LOAD FILEHDR PHDRS FLAGS(5);
    data PT_LOAD FLAGS(6);
    dynamic PT_DYNAMIC;
}
SECTIONS {
    pre_sec_abs = 0x1111;
    . = SIZEOF_HEADERS;
    .interp : { *(.interp) } :text :interp
    .dynsym : { *(.dynsym) } :text
    .dynstr : { *(.dynstr) } :text
    .hash : { *(.hash) } :text
    .gnu.hash : { *(.gnu.hash) } :text
    .rela.dyn : { *(.rela.dyn) } :text
    .relr.dyn : { *(.relr.dyn) } :text
    .text : {
        *(.text .text.*)
        absolute_value = ABSOLUTE(0x1233) + 1;
    } :text
    mid_abs = 0x2222;
    . = ALIGN(0x10000);
    .dynamic : { *(.dynamic) } :data :dynamic
    .data : { *(.data .data.*) } :data
    .size_probe : { KEEP(*(.size_probe)) } :data
    probe_size = . - ADDR(.size_probe);
    PROVIDE(probe_payload_size = . - (ADDR(.size_probe) + 4));
}
