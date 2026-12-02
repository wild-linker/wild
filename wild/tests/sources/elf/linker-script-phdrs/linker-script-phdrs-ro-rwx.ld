PHDRS {
    ro  PT_LOAD FLAGS(4);
    rwx PT_LOAD FLAGS(7);
}

SECTIONS {
    .rodata : {
        *(.rodata*)
    } :ro

    .text : {
        *(.text*)
    } :rwx
}
