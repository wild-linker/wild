SECTIONS {
  .text : { *(.text*) }
  .custom_out : {
    KEEP(*(EXCLUDE_FILE(libs/libexcluded.a:*) .custom_in))
  }
  .custom_rest : { KEEP(*(.custom_in)) }
  /DISCARD/ : { *(EXCLUDE_FILE(libs/libexcluded.a:*) .discard_in) }
  .protected : { KEEP(*(.discard_in)) }
}
