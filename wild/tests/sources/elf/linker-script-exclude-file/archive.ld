SECTIONS {
  .text : { *(.text*) }
  .custom_out : {
    KEEP(*(SORT_BY_NAME(EXCLUDE_FILE(*libs/excluded.a:*linker-script-exclude-file-*) .custom_in)))
  }
  .custom_rest : {
    KEEP(*(.custom_in))
  }
}
