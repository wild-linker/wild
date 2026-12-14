SECTIONS {
  .text : { *(.text*) }
  .custom_out : {
    KEEP(*(SORT_BY_NAME(EXCLUDE_FILE(*linker-script-exclude-file-2*.a:*linker-script-exclude-file-2*) .custom_in)))
  }
  .custom_rest : {
    KEEP(*(.custom_in))
  }
}
