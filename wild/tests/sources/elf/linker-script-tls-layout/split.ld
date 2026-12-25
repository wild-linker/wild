SECTIONS {
    . = 0x401000;
    .text : { *(.text*) }
    .tdata : { *(.tdata*) }
    .gap : { *(.gap) }
    .tbss : { *(.tbss*) }
}
