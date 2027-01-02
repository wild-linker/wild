ENTRY(_start)
SECTIONS {
    .text 0x400000 : { KEEP(*(.text)) }
    .data (after + 0x10000) : { KEEP(*(.data)) }
}
ASSERT(ADDR(.data) == after + 0x10000, "stale symbol address")
