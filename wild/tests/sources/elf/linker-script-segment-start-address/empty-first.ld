ENTRY(_start)

PHDRS {
    text PT_LOAD FLAGS(5);
    data PT_LOAD FLAGS(6);
}

SECTIONS {
    . = 0x400000 + SIZEOF_HEADERS;
    .empty : {
        empty_start = .;
        *(.empty)
    } :text

    .text 0x404100 : {
        text_start = .;
        *(.text)
    } :text

    . = ALIGN(0x10000);
    .data : {
        KEEP(*(.data))
    } :data

    .bss : {
        KEEP(*(.bss))
    } :data
}
