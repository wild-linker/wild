SECTIONS {
    . = 0x401000;
    .text : { *(.text*) }
    .tdata : { *(.tdata*) }
    .tbss : { *(.tbss*) }
    .gap : { *(.gap) }
}
