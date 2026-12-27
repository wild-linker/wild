SECTIONS {
  . = 0x400000;
  .text : { *(.text*) }
  . = 0x402000;
  .init_array : {
    KEEP(*(SORT_BY_INIT_PRIORITY(.init_array.*)))
    KEEP(*(.init_array))
  }
}
