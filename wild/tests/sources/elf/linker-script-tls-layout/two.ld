PHDRS {
    text PT_LOAD FLAGS(5);
    data PT_LOAD FLAGS(6);
    first PT_TLS;
    second PT_TLS;
}
SECTIONS {
    . = 0x401000;
    .text : { *(.text*) } :text
    . = 0x403000;
    .tdata : { *(.tdata*) } :data :first
    .tbss : { *(.tbss*) } :data :second
    .gap : { *(.gap) } :data
}
