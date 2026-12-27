ENTRY(_start)

SECTIONS {
  . = 0x400000;
  .text : { *(.text*) }
  .init_array : {
    KEEP(*(SORT_BY_INIT_PRIORITY(.init_array.*) SORT_BY_INIT_PRIORITY(.init_array)))
  }
}
