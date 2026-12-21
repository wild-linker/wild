SECTIONS {
    current = .;
    . = 0x600000;
    .data : { *(.data .data.*) }
}
ASSERT(current == previous, "location counter changed between scripts")
