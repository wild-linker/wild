SECTIONS {
    .text : { *(.text .text.*) }
    . = . + 16;
    previous = .;
}
