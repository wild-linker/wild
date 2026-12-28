SECTIONS {
  . = 0x400000;
  .text : { *(.text*) }
  .init_array 0x402000 : {
    __init_array_start = .;
    KEEP(*(SORT_BY_INIT_PRIORITY(.init_array*)))
    __init_array_end = .;
  }
}
